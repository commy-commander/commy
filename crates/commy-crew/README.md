# commy-crew

The bots in the Commy Store, and Buddy, built on [commy-bot](../commy-bot). Each bot
is a member with its own key and the **BOT** badge, joins a server with an
invite, and can only do what its role allows. Every member's app checks its
bans, timeouts and role changes against that role.

Run one bot per data folder:

```sh
commy-crew --data ./airlock init Airlock
commy-crew --data ./airlock join commy...
commy-crew --data ./airlock run
```

The invite comes from **Invite People > Copy Invite Code** in the app. After it
joins, give the bot a role with the permissions its section lists. The folder
holds the bot's key and its settings, so keep it as private as an account
password.

When a bot is removed from a server it deletes its copy of that server at
once. What the bot saved for the server, such as cases, levels or settings,
is kept for 30 days in case the bot is added back, and then deleted.

Each bot wears its own picture from the store. To give it another one, run
`commy-bot --data ./airlock avatar picture.png` with the same folder; it takes
effect from the bot's next start.

In every bot, the person using a command needs the permission in the table,
and so does the bot unless the table says otherwise. Bots that hand out roles
only hand out roles that give no permissions beyond what everyone already
has, and only roles below their own.

## Airlock

Moderation with numbered cases.

| Command | What it does | Needs |
| --- | --- | --- |
| `/warn member [reason]` | Warn and keep a case | Manage Messages |
| `/timeout member minutes [reason]` | Up to 40320 minutes (28 days) | Time Out Members |
| `/end-timeout member [reason]` | End a timeout early | Time Out Members |
| `/kick member [reason]` | Remove; they can join again | Kick Members |
| `/ban member [hours] [reason]` | For some hours, or with no end | Ban Members |
| `/unban who [reason]` | By name or id | Ban Members |
| `/case number` | Show one case | Manage Messages |
| `/cases member` | A member's latest 10 cases | Manage Messages |
| `/clean count` | Remove up to 50 of the latest messages here | Manage Messages |
| `/modlog [channel]` | Log cases in a channel; leave out to stop | Manage Server |

For `/warn`, `/case`, `/cases` and `/modlog` Airlock only needs Send Messages.
Airlock never acts on the server owner or on itself, and only the owner can
use it on moderators. Cases are kept in `airlock-cases.json`, the newest 5000
per server, and case numbers never repeat.

## Hatch

Welcomes and goodbyes.

| Command | What it does | Needs |
| --- | --- | --- |
| `/welcome channel [message]` | Greet newcomers there | Manage Server |
| `/welcome-off` | Stop greeting | Manage Server |
| `/welcome-test` | Post the welcome for yourself | Manage Server |
| `/goodbye channel [message]` | Say goodbye when someone leaves | Manage Server |
| `/goodbye-off` | Stop saying goodbye | Manage Server |
| `/join-role [role]` | Give newcomers a role; leave out to stop | Manage Roles |

Messages can use `{member}` (a mention), `{name}`, `{server}` and `{count}`.
Hatch only needs Send Messages, plus Manage Roles for a join role. It does not
say goodbye to people who were banned.

## Patches

Roles members pick for themselves, worn like mission patches.

| Command | What it does | Needs |
| --- | --- | --- |
| `/patches` | List the patches | |
| `/patch role` | Put a patch on or take it off | |
| `/patch-add role emoji [note]` | Offer a role as a patch, up to 20 | Manage Roles |
| `/patch-remove role` | Stop offering it | Manage Roles |
| `/patch-board channel` | Post a board people react on | Manage Roles |

Reacting on the board puts the patch on, and taking the reaction off removes
it. Patches needs Manage Roles.

## Altitude

Levels for taking part.

| Command | What it does | Needs |
| --- | --- | --- |
| `/rank [member]` | Altitude, XP and place | |
| `/top` | The 10 highest flyers | |
| `/level-reward level role` | Give a role at a level, up to 25 | Manage Roles |
| `/level-reward-remove level` | Stop giving it | Manage Roles |
| `/level-announce [channel]` | Announce level ups there, or where they happen | Manage Server |
| `/level-quiet` | Stop announcing level ups | Manage Server |

A message earns 15 XP, at most once a minute. Altitude 1 takes 100 XP, and each
level takes 100 more than the last (altitude 10 is at 5500). Altitude needs Send
Messages, plus Manage Roles for rewards.

## Supply Drop

Giveaways.

| Command | What it does | Needs |
| --- | --- | --- |
| `/giveaway prize minutes [winners]` | Start one here, up to 30 days and 20 winners | Manage Events |
| `/giveaways` | List running giveaways | |
| `/giveaway-end number` | End one now | Manage Events |
| `/giveaway-reroll number [winners]` | Pick more winners for an ended one | Manage Events |

People enter by reacting with 🎉. Winners are picked at random from entrants
who are still members, and a reroll never picks the same person twice. Up to
10 can run at once. Supply Drop needs Send Messages and Add Reactions.

## Telemetry

Live server numbers.

| Command | What it does | Needs |
| --- | --- | --- |
| `/stats` | Members, online, in voice, joined this week, messages in the last day | |
| `/telemetry channel` | Post a card that keeps itself up to date | Manage Server |
| `/telemetry-off` | Take the card down | Manage Server |

The card is edited at most every 5 minutes, and only when a number changes.
Messages are counted from what the bot can read. Telemetry needs Send Messages.

## Moonrock

A moonrock economy with small games.

| Command | What it does | Needs |
| --- | --- | --- |
| `/daily` | Collect 100 moonrocks every 20 hours | |
| `/balance [member]` | Show moonrocks | |
| `/give member amount` | Give some away | |
| `/flip amount side` | Heads or tails, double or nothing | |
| `/dice amount guess` | Guess the roll and win five times the bet | |
| `/richest` | The 10 richest members | |
| `/grant member amount` | Add or take away moonrocks | Manage Server |

Moonrocks belong to one server and have no value outside it. Moonrock needs
Send Messages.

## Mission Control

Support tickets in private channels.

| Command | What it does | Needs |
| --- | --- | --- |
| `/ticket [topic]` | Open a private ticket with the support team | |
| `/claim` | Take on this ticket | Support role |
| `/ticket-add member` | Let another member see this ticket | Support role |
| `/close [reason]` | Close this ticket and save its record | Opener or support role |
| `/tickets` | List open tickets | Support role |
| `/ticket-setup support [category] [log]` | Choose who answers tickets and where they go | Manage Server |

Each ticket gets its own channel and a role that only the person who opened it,
anyone added, the support team and the bot hold; both are removed when it
closes. With a log channel, the ticket's messages (up to 300) are posted there
when it closes. Members can have one ticket open at a time, and up to 50 can be
open at once. Mission Control needs Manage Channels and Manage Roles, with its
role above the ticket roles it makes, and anyone with Manage Channels counts as
support.

## Holo

Speak as your roleplay characters.

| Command | What it does | Needs |
| --- | --- | --- |
| `/character-add name` | Make a character you can speak as | |
| `/character-picture name` | Give one of your characters a picture | |
| `/characters` | List your characters | |
| `/say character text` | Say something as one of your characters | |
| `/character-remove name` | Remove one of your characters | |

Start a message with a character's name and a colon, like `Vega: Hold the
line!`, and Holo posts it as Vega and removes the original. Every app shows the
character's name and picture on the message, marked "via Holo, written by" the
person who wrote it, so nobody can pass a character off as someone else. The
writer can take a line back by reacting with ❌. After `/character-picture`,
post the picture (PNG, JPEG or GIF, up to 512 KB) in the same channel within 5
minutes; Holo keeps its own copy so the picture shows when the writer is
offline. Members can have up to 10 characters and a server up to 500. Holo
needs Attach Files for pictures and Manage Messages for the name shortcut and
to tidy away `/say`.

## Orbit FM

A shared music queue in voice.

| Command | What it does | Needs |
| --- | --- | --- |
| `/play [name]` | Play the newest music file posted here, or one by name | In a voice channel |
| `/radio url` | Play an internet radio station | In a voice channel |
| `/queue` | See what is playing and what is next | |
| `/np` | See what is playing now | |
| `/skip` | Vote to skip the song that is playing | Listening |
| `/pause` | Pause the music | Listening |
| `/resume` | Carry on playing | Listening |
| `/stop` | Stop the music and clear the queue | Listening |
| `/volume percent` | Set how loud the music is, from 1 to 100 | Listening |
| `/leave` | Send Orbit FM out of the voice channel | Listening |

Orbit FM joins the voice channel of whoever asks and plays to everyone there,
straight from the bot to each listener. It plays music files members post in
the server (MP3, AAC, M4A, Ogg, FLAC or WAV, up to 40 MB): `/play` takes the
newest one in the channel, `/play name` finds one by part of its name, and
reacting 🎵 to a message with music queues it. `/radio` plays a station's
stream address, and follows `.m3u` and `.pls` playlists; it only reaches
public internet addresses. The voice channel shows what is playing. Whoever
queued a song can skip it at once; otherwise a skip needs votes from half the
listeners. Anyone with Move Members can control the music without being in the
channel. Up to 50 songs can wait in the queue, and Orbit FM leaves when
everyone else has gone. It needs a role that can Connect and Speak in the
voice channel.

When Commy runs Orbit FM for a server, the station's stream passes through
Commy's computers. Stations set their own rules on rebroadcasting, so pick ones
that allow it.

## Buddy

An AI buddy to chat with. It is not in the Store: you run it yourself, and
your own [OpenRouter](https://openrouter.ai) account pays for its answers.

| Command | What it does | Needs |
| --- | --- | --- |
| `/ask question` | Ask Buddy something | |
| `/buddy` | What Buddy does and what it sends | |

Buddy also answers when someone mentions it or replies to it. It stays quiet
otherwise, and only needs Send Messages.

```sh
commy-crew --data ./buddy init Buddy
commy-crew --data ./buddy connect
commy-crew --data ./buddy join commy...
commy-crew --data ./buddy run
```

`connect` prints a page where you sign in to OpenRouter and choose a spending
limit, then asks for the code that page shows. The key it gets is saved as
`openrouter.key` in the bot's folder. You can set `OPENROUTER_API_KEY` instead.
`connect --model MODEL` picks another model from
[OpenRouter's list](https://openrouter.ai/models), and `disconnect` forgets the
key.

What Buddy sends to OpenRouter, and through it to the company that runs the
model:

- Messages that mention Buddy, reply to it or use `/ask`, and its own answers
  to them, up to the last 12 in that channel. Other messages are never sent.
- No account names, ids or server names. Whoever is talking becomes "Member 1",
  and so do people they @mention. A name typed without the @ is sent as written.
- A request to use only providers that do not store messages or train on them.
  Some of those still keep what their own safety checks flag, and OpenRouter's
  [privacy settings](https://openrouter.ai/settings/privacy) for your account
  apply too.

Buddy keeps a conversation in memory for an hour after the last question, and
never writes it to its folder or its log. Deleting a question makes Buddy forget
it and its answer. A member can ask 30 times an hour and a server 300 times a
day. An answer from Buddy never pings anyone.

## Running the whole crew

`commy-crew serve` runs all of the bots above except Buddy in one process, each in its own
folder inside the data folder, and takes install requests from the Store:

```sh
commy-crew --data ./crew serve --listen 127.0.0.1:47700 --allow-origin https://app.commy.chat
```

| Request | What it does |
| --- | --- |
| `GET /bots` | The crew's names, member ids and public keys, so the store can tell which are already in a server and lock invites for them |
| `POST /install` | `{"bot", "sealed"}`: open the request with the bot's key and join with the invite inside |
| `GET /healthz` | `{"ok": true}` |

`sealed` is an `InstallLetter` (the invite, the `request` and the server's
sync host) that the app locks with the bot's public key. The account server
passes it on without being able to read it, and a request that is not locked
is refused. The `request` is a `BotInstall` signed by the person adding the bot. After
joining, the bot checks the signature against that person's key in the server
and that they have Manage Server. If either check fails, it leaves. Requests
are good for a day, and the service takes 30 a minute.

The `Dockerfile` here builds an image that serves on port 47700 with its data
in `/data`.
