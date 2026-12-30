# What Commy can do

- **Servers and channels.** Create a server from scratch or a starter
  template, add text and voice channels, forum channels for posts with tags,
  group servers into folders, and invite people with a link, and list a
  public server in Discover so others can find it. A Ctrl+K quick switcher
  jumps to any channel, conversation or server by name. Mark a channel age-restricted and it asks people to confirm
  they are 18 or older before showing anything. Copy any server's channels,
  roles and rules as a template code so others can start from the same
  layout, and hand a server you own to another member. Onboarding questions
  ask new members what they are here for and hand out the roles, and so the
  channels, that match; answers can be changed later.
- **Roles and moderation.** Colored roles with fine-grained permissions,
  down to who may embed links, read message history, start threads, post
  polls or schedule events, kick, ban and timeouts, per-server nicknames, server mute and deafen,
  moving people between voice channels from their menu or by dragging them,
  pinned messages and announcements,
  and auto moderation that holds messages with blocked words, links, too many
  mentions or flooding. A moderation bot you run yourself can remove new ones
  for everyone ([crates/commy-bot](../crates/commy-bot/README.md)), and bots can
  register slash commands that members pick from the composer with option
  hints; using one posts a compact "used /name" line that the bot answers.
  Channels can be limited to roles. Messages sent in a private channel are
  encrypted so only those roles and admins can read them.
- **Rich chat.** Replies, reactions, edits, named threads that can be
  archived or locked, emoji (including custom server emoji), images and
  files shown inline, voice messages recorded from the composer and played
  back in place, `/tts` messages that readers can have read aloud, clickable
  links, polls with a closing time, and a GIF picker when the server operator
  has set up a GIF provider key. A server owner can connect file storage
  on their own Cloudflare account so shared files load even while everyone
  who has them is offline ([apps/file-store](../apps/file-store/README.md)).
  Owners and admins of servers with fewer than ten people see a short
  three-step explainer about it when they next sign in, until they turn it
  on or tick "Don't show this again". Accounts less than a day old and
  servers made or joined in the same session are left alone. See how it
  works in File Backup settings opens it again.
- **Message search.** Search a server by keyword, phrase, author, mention or
  channel, or your direct messages and groups, scoped to the conversation you
  are viewing or all of them. Search runs on your device over the history it
  keeps, pages through results fifty at a time newest first, and a result
  jumps straight to the message, even weeks back. Save any message to a
  per-device Saved list, or ask for a reminder about it in 20 minutes, an
  hour, three hours, tomorrow morning or at a time you pick; the reminder
  shows a notification when it is due.
- **Voice.** Opus voice with one-click noise cancellation and echo
  cancellation toggles, per-person volume, shared mute and deafen, priority
  speakers who turn everyone else down while they talk, a status line per
  voice channel, a soundboard with per-server clips, and voice filters
  (higher, lower, robot, radio, cave and whisper) that a server can switch
  off for some roles or everyone. Invite a friend or
  a channel to a call with a card that shows who is in it right now and a
  Join button. Stage channels seat an audience that only listens and can
  raise a hand; hosts invite people up to speak. Activities in a
  voice channel: watch or listen together to a YouTube link, a direct video
  link or an attached video, kept within a second or two of each other, with
  an "Up next" queue anyone who joined can add to, a small player that keeps
  going while you chat, and the video turned down while people talk. The
  YouTube tab lists the videos shared in the channel and the ones you watched
  together recently, so you can pick one without pasting a link. YouTube
  only loads for each person after they choose to load it. Works with Plex:
  browse your libraries as rows of posters, search them with filters for
  shows, movies, episodes, sort order and unwatched titles, pick a movie or
  episode, and everyone who joins streams
  it from that server with their own Plex sign-in, on desktop, phone or the
  web app. Commy only shares which title is playing, never the Plex sign-in;
  your own devices pick up your Plex sign-in through end-to-end encrypted sync,
  and on desktop the movie's sound is fed to echo cancellation so it stays out
  of your microphone. Or play
  tic-tac-toe while the rest of the channel watches.
- **Screen and game streaming.** Share a whole monitor or a single window with
  a Sharp, Balanced or Smooth quality preset. Windows uses Windows Graphics
  Capture, so games stream cleanly, and can send what your computer plays
  along with the picture; viewers set their own stream volume.
- **Direct messages.** Private conversations between two people, delivered
  straight to their devices, with offline messages that arrive when the other
  person comes back. Pin the conversations you use most, and the channels too,
  so they stay at the top of the list on that device.
- **Presence and notifications.** Status, Do Not Disturb with a "back at"
  time, appear offline, notification toasts, and a notification level or a
  timed mute for each server and each channel. An optional toast when a
  friend comes online, for everyone or just the few you pick, quiet while
  you are Do Not Disturb. A red "NEW" line marks where
  you left off in a channel, any message can be marked unread, and read
  positions follow you between your devices in the same encrypted sync as
  your server list.
- **Game overlay.** On Windows, an in-game overlay shows who is talking and
  recent chat, in the screen corner you choose.
- **Settings you can find.** Settings are grouped into You, Voice & Video,
  Alerts & Sounds, App and Advanced, and a search box at the top of the list
  jumps straight to any setting.
- **Accessibility.** Settings > Accessibility has reduced motion (on by
  default when your system asks for it), a colour saturation slider for role
  and status colours, and high contrast. Settings > Appearance has a light
  theme or follow-system theme and a language picker. The app is translated into Spanish,
  Brazilian Portuguese, German, French and Simplified Chinese; the dictionaries live in `apps/desktop/ui/scripts/locales/`, one file per
  language, and only the chosen one is loaded. Everything here is per device.
- **Safety tools.** Block and report people, an audit log of server changes,
  and invite links that expire or can be revoked. Choose who can see your
  profile details (everyone, friends and the servers you share, or friends
  only); your name and avatar always show. Friend requests can carry a short
  note so the other person knows who is asking.
- **Apple TV.** Commy for Apple TV puts a voice room on the big screen. Sign
  in with a code from your phone, read and write in channels and direct
  messages with profile pictures, custom emoji, stickers, reactions and
  moving GIFs shown, see who is in a server, a voice room or a watch party,
  listen in voice rooms, watch screen shares and cameras full screen, and
  join Watch together or Listen together in a theater view with the remote.
  Pick from your Plex libraries on the TV
  to start a Watch together or add to Up next; a Plex sign-in from your other
  devices carries over, or scan a code with your phone. When you are already
  in the room on your phone or computer, the TV joins as your screen: it
  plays the picture and its sound, your other device keeps your voice and
  shows a small remote, and neither one drops the other. With a Plex movie,
  the desktop and phone apps take the TV's sound out of your mic so the room
  hears you, not the movie. To talk without
  another device, use a nearby iPhone as the TV's microphone through
  Continuity Camera. YouTube videos do not play inside the app on Apple TV.

Windows is the primary platform today. macOS and Linux builds are published
with each release; a few features, such as the game overlay and notification
toasts, are Windows only for now.
