# Voice seats

A seat is the answer to "who is in which voice channel right now". Every app
(desktop, phone, browser) keeps its own copy in `ServerState::voice_states`
and must reach the same answer from the same news. These are the rules.
Change them only together with the tests named at the end.

## Who speaks for a seat

1. An account can be signed in on several devices, but only one of them is in
   voice at a time: the **voice device**.
2. Each device says where it is with a signed `DeviceAnnounce { node, voice,
   since }`. `since` is the moment that device joined, in milliseconds.
3. The device registry (`commy_core::devices`) holds at most one voice device
   per account. A device that announces a voice room takes the seat when
   nobody holds it, when it already holds it, or when its `since` is later
   than the holder's (a tie keeps the holder). Every other device of that account is then stood up.
   An older join heard late does not take the seat back. Neither does a
   device's own join heard after that device left it: each device remembers
   the join (`since`) it last left, and a `DeviceAnnounce` naming that join
   or an earlier one is a beat sent before the leave that arrived late (a
   slow path through a relay, or the leave going through the sync service
   ahead of it). A seat ended by silence keeps no such mark, so the same
   join heard again after a short drop takes the seat back. The devices
   themselves follow the same rule (`devices::takes_over`), so the device that
   loses stops its call on its own.
4. While a voice device is known, the registry decides the room. A
   `VoiceState` that names a different room, or `None`, is ignored, because
   it came from a device that is not in voice or from before a hand-over. A
   `VoiceState` for the same room still updates mute, deafen and the time
   joined.
5. When the voice device changes, the per-account freshness mark for
   `voice:{user}` is cleared. This lets the new device's `VoiceState` count
   even when its clock is behind the old device's.
6. Members whose apps never announce devices keep the older behaviour:
   `VoiceState` alone seats them, moves them and clears them.

## Joining, moving and leaving

- Join or move: stamp the join with `ServerState::voice_join_stamp`, which is
  the local time but always later than the seat it takes over, so a device
  with a slow clock still wins the hand-over. Then send `DeviceAnnounce` with
  the room first, and `VoiceState` after it.
- Leave: send `DeviceAnnounce` with `voice: None` and `VoiceState` with
  `channel: None`. The announce is what ends the seat for apps that know the
  device. The `VoiceState` is for older apps.
- Hand-over to another device of the same account: the old device stops
  locally and announces `voice: None`. It never sends `VoiceState None`.
- Moves by a moderator (`VoiceMove`) never change seats. Only the moved
  member's voice device follows and re-announces. AFK works the same way: only
  the voice device moves itself (`commy_view::afk::idle_voice_step`).
- The AFK room mutes and deafens whoever sits in it, however they got there.
  Each app gates its own mic and speakers through `VoiceGates::afk` and leaves
  the member's own mute and deafen settings alone, so they come back when the
  member joins another room. `VoiceState` keeps carrying those own settings;
  every app shows anyone in the AFK room as muted and deafened
  (`commy_view::afk::shown_voice_flags`), so no wire field changes.
  The camera turns off on reaching the AFK room and can't be turned on there
  (`commy_view::afk::camera_allowed`).

## Joining waits for a current server

By default (the voice setting "Wait for a steady connection before joining
voice", `VoiceSettings::wait_for_connection`) a device does not join voice in
a server until it can see that server as it is now. `voice_gate` checks, once
a second and again on every join:

- the network has started and, when relays are set up, one is connected;
- the server is not waiting for its first snapshot;
- the server's state stream on the sync service is caught up on a link that
  is still connected (`community_sync::state_link`). A link that drops makes
  the server wait again until the service has caught it up;
- for a server that does not use the sync service, someone else in it
  answered (a gossip neighbor), or 20 seconds passed with nobody around.

The app shows why voice is waiting in a pill at the bottom of the channel list and in the
channel row's tooltip; a click explains it too. Moving between channels of
the server a device is already talking in never waits, and leaving never
waits. The gate only decides when a join may start: a join still follows the
rules above, `DeviceAnnounce` with the room first.

The rules live in `commy_net::voice_gate` (`wait_for`, `link_of`), so the
desktop, phone and browser wait for the same things. The browser always
waits (its settings page has no switch) and tracks its state streams in
`sync_book::Book::state_link`, from the sync service's catch-up, disconnect
and refusal events.

## How a seat ends without a goodbye

A seat must never outlive the device holding it. `commy_view::liveness` ends
a seat when any of these happens:

- the voice device's own `PresenceUpdate` says `Offline` and nothing takes it
  back within `GOODBYE_GRACE` (10 seconds, ended on the next sweep). This
  covers the sync service's will when a connection drops. A short drop and
  reconnect re-greets with the seat, and that news, or a newer presence from
  the same device, takes the goodbye back, so nobody sees or hears the member
  leave and join again. An audio link that is still open does not take it
  back. Quitting the app ends the seat at once through its leave messages.
  A goodbye signed before something newer from that device is stale and
  ignored. Appearing offline (`Invisible`) never ends a seat.
- nobody has heard from the member for `EXPIRE` (2 minutes), or 11 minutes
  when they were last heard only through the sync service.
- the member is still heard from another device, but the voice device itself
  has been quiet for `EXPIRE`, also when it is heard only through the sync
  service, because the voice device beats there too.
- nobody has re-confirmed the seat for `EXPIRE` (2 minutes), whichever way the
  member is heard. A leave is a live message with no replay, so an app whose
  sync link or relay was down when it went out never gets it, and this is the
  window that clears the seat then. A seat is confirmed
  only by news that names the room the member is in: a `VoiceState` or a
  `DeviceAnnounce` for that room, or live media from them in our own call.
  This ends seats we learned without their device (a snapshot's hearsay) and
  seats whose leave we missed, for example while our app was restarting,
  even when the member stays online.

Your own seat follows the same rules on every device of yours that is not in
voice there (`Liveness::sweep_from_device`), so a phone that missed your
desktop's leave while it was in the background does not keep showing you in
the room. The device that is in voice never ends its own seat this way, and
your own presence never times out on your own devices.

"Heard" means any live signed word from the member (presence beat, seat
news, typing and so on) or live media from them in our own call. The voice
device repeats its `DeviceAnnounce` and `VoiceState` every `BEAT` (45
seconds), also while appearing offline, so a live seat never times out.
Quitting the desktop app sends the leave messages before `Offline`.

## Audio links follow seats

An app that quits without saying goodbye (an update install, a crash) leaves
the others holding a dead audio link to it for a while. A link must never
stop a fresh call from forming:

- when the device a link goes to says it is not in our room, the link ends;
- each link remembers the join (`since`) its device had when the link was
  made, read from the device registry, so it is known even when we joined
  voice after them;
- when that device announces a different join and the link is more than two
  seconds old, the link belonged to its last session and ends, so the dialer
  calls the new one;
- every few seconds, links to members no longer seated in our room end.

These link rules live in `commy_view::voice_links`, so the desktop, phone and
browser drop a dead link the same way. The browser also answers a new join
into its room, made after its own, with its seat (`voice_links::new_join`).

The app log says when a voice link comes up, ends, is dropped for a new
join, or is refused at the door, so a bench run can show which side failed.

## Who dials

- The device with the lower node id dials (`commy_view::calls::should_dial`).
- When that dial never arrives, for example because the dialer sits on the
  public relays and cannot use ours, the other device dials after 15 seconds
  (`commy_view::calls::Unanswered`), so every pair links from one side.
- Calls and screen views look for the other device on our relays, the
  community's relay and the public relays (`Relays::dial_hints`), because a
  member whose home signs no relay tickets waits on a public relay.
- Apps carry a relay ticket from their account server (`relays::with_ticket`,
  `Relays::present_ticket`) to Commy and community relays, so members from
  different homes meet on the same relay. The app keeps its ticket and puts it
  on its own relays when it starts, because a relay connection keeps the token
  it first had; a brand new device gets onto its other-home relays from its
  next start, and community relays joined later get the ticket at once.
- Joining voice checks the relay the new community uses, not the one the app
  is leaving, and gives a reconnecting relay a few seconds before refusing.

## Late joiners

- Every device's greeting (`here`) carries its `DeviceAnnounce` and, when in
  voice, its `VoiceState`. Members answer a newcomer with their greeting.
- A peer that restarted without a goodbye dials in again under the same node
  id while the others still hold its dead gossip connection and count it as
  a neighbor, so they ignore its join. When a node we already count as a
  neighbor connects again, we ask it to join us (`GossipDoor` in
  commy-net), which makes it see us as a neighbor again within a second or
  so instead of after the old connection times out. Two seconds after that
  renewal we greet it as if it were a new neighbor (devices, seat, catch-up),
  because anything we sent it before the renewal never reached it.
- An app that restarted without a goodbye is no newcomer to the others, so
  nobody greets it. Members in voice therefore answer each new join into
  their room (a `since` they have not answered yet) with their own seat
  (`DeviceAnnounce` and `VoiceState`). Otherwise the restarted device would
  refuse their calls until their next beat, because it would not yet know
  their device or seat.
- Your own other devices are no newcomers either: you are already online, so
  nobody greets a phone that opens or comes back from the background, and the
  snapshot leaves your own seat out. When your device in voice hears another
  of your devices greet a server it is talking in (a `DeviceAnnounce` without
  a room), it answers with its seat, at most once every
  `SIBLING_ANSWER_GAP` (5 seconds) per device, so the other device shows you
  in the room at once instead of after the next beat.
- A server snapshot's voice list is the sender's hearsay. It only fills seats
  the receiver does not already know. Seats nobody then hears from end
  through the liveness rules above.
- Rebuilding a server from a snapshot keeps the live seats and the device
  registry (`ServerState::carry_live_voice`), including our own seat.

## One seat per person

Seats are keyed by account, never by device, so a person shows once in a
channel however many devices they have. Dial their media through
`ServerState::voice_node`, never through `profile.node`.

## The screen seat

An account can sit in a room on a second device that shows the picture and
never carries voice: the **screen device**. Today that is the Apple TV app.

- A device asks for it with `screen: Some(room)` in its `DeviceAnnounce`
  (a later wire field, so older apps read the announce as a plain device).
- The registry holds at most one screen device per account. The newest ask
  wins. A screen device never takes, moves or ends the voice seat, and the
  device in voice is never the screen.
- A screen counts only in the room where the account's voice device sits
  (`ServerState::screen_device`). When the voice device leaves or moves, the
  screen stops counting without any further news.
- A screen repeats its announce every `BEAT`. One that has not been heard for
  `devices::SCREEN_EXPIRE_MS` (2 minutes) is forgotten on the next liveness
  sweep, so a TV that lost power does not keep the picture.
- The device in voice takes the picture back by announcing its own room as
  `screen` once. That clears the account's screen on every app.
- When the device in voice leaves, the TV apps (Google TV and Apple TV) take
  the voice seat themselves as a muted listener instead of closing. A Watch together run its account
  started ends with the seat everywhere, so the TV holds its player for up to
  10 seconds and sets the same run again once it sits, then sends the room
  the current position and lineup.
- When another device of the account joins the room a TV app (Google TV or
  Apple TV) sits in, the TV becomes its screen and sets its own running Watch together again.
  A run is a live signal, not part of the snapshot, so this is how the
  joining device learns what is playing. Becoming the screen is tried up to
  four times, a second apart, while the TV holds its player.
- Members carry `voice_screen` in their view. The phone, desktop and browser
  never ask for the screen themselves, so for your own account it means the
  picture is on another device: they stop playing the Watch together video,
  stop keeping its queue, and show a remote instead.
- In the browser session a screen room stands in for the voice room for
  Watch together commands and inputs (`Session::room_here`). The session
  watches its screen room and says why it ended (`screen-ended`: the voice
  device left, moved, or took the picture back).
- Watch together input numbers start from the clock and each device stays
  above the numbers it hears from its own account, so two devices of one
  account never look stale to the room.

### The TV's sound and your mic

While the TV plays a Plex movie, its speakers reach the mic of the device in
voice. The desktop and phone apps take that sound out of the mic:

- The device in voice plays the same Plex stream on a hidden, silent player
  about a second ahead of the room (`watch-echo.js`). Its sound goes to the
  echo remover with `x-commy-room: 1`, never to the speakers, and the copy
  never sends a Watch together input.
- The page says how far ahead its copy runs (`x-commy-room` carries the
  milliseconds, today 1000), and the echo remover holds the copy back by that
  much at once, so a TV with little delay of its own is already close.
- The rest of the TV's delay (its sound, the room and the gap between two
  players) is not known, so the echo remover finds it:
  `room_delay::DelayFinder` compares how the movie's loudness changes with how
  the mic's loudness changes, over the last six seconds, for delays from half
  a second early to three seconds late. It looks at changes from one 10 ms
  frame to the next and, when those don't stand out, at changes over 100 ms of
  50 ms averages, which survive a room's echo and a small TV speaker. Once the
  same delay is found twice in a row, the copy is held back so it reaches the
  echo remover 40 ms before the TV's sound reaches the mic. A later finding
  within 80 ms of the current place leaves the copy where it is, because every
  move makes the echo remover learn the room again.
- TVs boost dialogue and squash loudness, so some of the movie's dialogue
  gets past the echo remover. A dialogue gate (`dialogue_gate.rs`) runs right
  after it: a speech finder listens to the copy for dialogue, the gate learns
  how loud the movie is in the mic band by band, and while the movie has
  dialogue and nobody in the room is louder than the movie explains, the mic
  is faded out. As soon as someone talks over the movie the gate opens and
  stays open for 0.4 s, so a voice gets through even with a little dialogue
  under it. The playback report says how many dialogue frames it dropped.
- `crates/commy-audio/tests/tv_echo.rs` plays a real movie clip through a
  small TV speaker, a living room and a TV 120 ms to 1.3 s late into the
  phone's whole voice chain, and needs more than 25 dB of the movie gone from
  12 seconds in. It also plays dialogue through a TV that boosts and squashes
  its sound and drifts in time, and needs the dialogue cut by more than 30 dB
  while a voice between lines keeps its level within 3 dB.
- Only Plex gets a copy. YouTube and shared files keep playing on the device
  in voice, and link videos often refuse to share their sound. The browser
  app has no echo remover of its own, so it gets no copy.

## Tests that pin these rules

- `commy-core` `devices`: a screen sits beside the voice device, one screen
  per account and never the voice device, the voice device takes the picture
  back, a quiet screen is forgotten. `store`: a screen counts only in the
  room the account sits in. `event`: older builds read a screen announce.
- `commy-web-client` `client`: a second device sits as the screen beside the
  one in voice and learns why that ended.
- `commy-audio` `room_delay`: the TV's delay is found from loudness, and
  nothing is found while the mic only hears someone talking. `echo`: the
  movie from the TV is removed once its delay is found (TV 0.3, 0.9 and 1.6 s
  behind), also with voices from the phone on top, and stays in the mic
  without the finder.
- `layout-tests/watch-echo.test.mjs`: the hidden copy plays a second ahead,
  is never drawn or muted, sends no input, marks every piece as room sound,
  and ends with Watch here.

- `commy-core` `devices`: a later join takes the seat, an older join heard
  late does not, a device's own join heard after it left does not, a seat
  ended by silence comes back, a tie keeps the holder, a join stamp beats the seat it takes
  over, standing up clears every seat.
- `commy-core` `store`: only the device in voice can end the seat, the device
  in voice decides the room whatever its clock says, members without devices,
  ending voice, a fresh copy keeps who is in voice.
- `commy-view` `liveness`: a quiet voice device, a seat that keeps beating,
  a seat nobody confirms, news about another room, someone appearing
  offline, a seat beating only through the sync service, a missed leave while
  the service still hears them, going offline on the voice device and a
  stale goodbye, a goodbye taken back by a reconnect, waking from sleep, our
  own seat on another of our devices, our own seat on the device holding it.
- `commy-view` `voice_links` and the desktop `devices`: our other device's
  greeting is answered, once per burst.

The app also holds the leave sound for `LEAVE_CUE_HOLD_MS` (2.5 seconds) and
drops it, and the join sound, when that person is back in the room by then
(`cuesAfterHold` in `alert-sounds.js`).
- `commy-web-client` `client`: the browser's greeting seats it for late
  joiners, a bare leave does not unseat the voice device.
