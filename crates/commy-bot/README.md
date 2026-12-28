# commy-bot

A Commy member that runs on its own, without a window. It keeps chat tidy, runs
bot code you write or bring over from elsewhere, and posts webhooks from other
services into your channels.
It joins a server with an invite like anyone else, has its own identity key,
and shows a **BOT** badge next to its name. Everything it does is signed with
that key, and it only removes or bans when its roles allow it. Members' apps
check bans and role changes against its roles; message removal is not yet
checked by other members (any member's signed removal is honored today), so
keep the data folder as private as an account password.

New here? Start with [Build for Commy](../../docs/developers/README.md): a
first bot in ten minutes, a worked example for each common job, and the rules
for bots in the Store. This page is the full reference.

Out of the box it enforces the server's **Auto Moderation** rules
(Server Settings > Auto Moderation). Auto moderation already hides messages
that break the rules from members; the bot removes them for everyone, can post
a short note in a channel you choose, and can ban someone after repeated
removals. On top of that:

- **Your own bot code**, in any language, connects to it over a local bridge
  (`--bridge`). A JavaScript library is in [clients/node](clients/node). See
  [Porting a bot](#porting-a-bot).
- **Incoming webhooks** let other services (build servers, feeds, monitoring)
  post into a channel (`--webhooks`). See [Webhooks](#webhooks).
- **Slash commands** your bot registers show up in the composer of every
  member with a description and option hints. See [Slash commands](#slash-commands).
- **Voice**: a bot can sit in a voice channel and play shared music files or
  internet radio to everyone there. See [Voice](#voice).

## Hosting

Commy does not host bots. A bot is online only while the computer running it
is, so run it on a machine that stays on: your own PC, a home server or a small
VPS. It needs no open ports; it connects out like the desktop app.

Start it with `--sync` and it also saves to and reads from the sync service,
as the apps do. Then it joins a server while nobody there is online, members
who were away see what it posted, and after a restart it answers what it
missed. Without `--sync` it only reaches members who are online at the same
time. What it saves is sealed with the server's keys, so the sync service
cannot read it.

A bot that was limited to some channels in the Store is held to them by keys.
It is never given the server's key. Members' apps hand it one key for the
server's settings and one for each channel in its limit, and the Store invite
carries the same keys so it can start while nobody is online. With those it
follows and writes only its own channels on the sync service. It still sees
member names, roles and channel names, because those are in the settings.

What this means for a bot you build on this kit:

- A limited bot needs `--sync`. Sending straight to members' devices is
  locked with the server's key, which it does not hold.
- You change nothing in your code. `commy-bot` picks up the keys, moves to new
  ones when the server's key changes, and handlers only ever see messages from
  the bot's channels.
- If the bot is off while the server's key changes twice, or for more than two
  weeks, it can no longer find its new keys. Add it again from the Store.
- Until every member has updated Commy, an older app can still hand a limited
  bot the server's key. Server settings, Bots shows whether a bot's limit is
  kept by keys right now. Once the member updates, the key is changed and the
  bot is back to its own channels.

## Set up

Download `commy-bot` from the [latest release](https://github.com/commy-commander/commy/releases/latest):

| Platform | File |
|----------|------|
| Windows x64 | `commy-bot-windows-x64.zip` |
| macOS (Apple Silicon and Intel) | `commy-bot-macos-universal.tar.gz` |
| Linux x64 | `commy-bot-linux-x64.tar.gz` |

Unpack it into a folder and run the commands below from a terminal in that
folder. In PowerShell, type `.\commy-bot` instead of `commy-bot`; on macOS and
Linux, type `./commy-bot`. On macOS, clear the download quarantine once with
`xattr -d com.apple.quarantine commy-bot`. Check the file against
`SHA256SUMS.txt` from the same release.

Or build it from this repository:

```sh
cargo build --release -p commy-bot
```

The binary is `target/release/commy-bot` (`commy-bot.exe` on Windows).

1. **Create the bot.** This makes a data folder holding its keys.

   ```sh
   commy-bot init Tidy
   ```

2. **Invite it.** In the app, open the server, choose **Invite People** and press
   **Copy Invite Code** (the code starts with `commy`). Then:

   ```sh
   commy-bot join "commy..."
   ```

3. **Start it.**

   ```sh
   commy-bot run --log-channel mod-log --ban-after 3
   ```

   The bot only trusts a copy of the server signed by the owner. With `--sync`
   it takes that copy from the sync service, so it joins at once. Without it,
   the first start waits until the owner's app is online. After that it
   remembers the server.

   A server with **Ask to join** on does not let a bot in from an invite.
   Adding the bot from the Store lets it in, when the person adding it is
   someone who lets new people in. A bot you start yourself cannot join such
   a server yet. Turning Ask to join off while it joins works, but people who
   are waiting then have to ask again.

4. **Give it a role.** In Server Settings > Roles, create a role with
   **Manage Messages** (and **Ban Members** if you use `--ban-after`), and assign
   it to the bot. Without Manage Messages it joins but does nothing.

Stop it with Ctrl+C. `commy-bot servers` shows each server and what the bot may
do there.

To give the bot a profile picture, save a PNG, JPEG or GIF of up to 512 KB in
its folder:

```sh
commy-bot avatar tidy.png
```

The bot wears it from its next start and shares it with members itself, so
keep it running for the picture to load. `commy-bot avatar --clear` removes it.

## Options

| Option | What it does |
|---|---|
| `--data FOLDER` | Where the bot keeps its keys and servers. Defaults to `$COMMY_BOT_DATA`, then `./commy-bot-data`. One bot per folder. |
| `--log-channel NAME` | Posts "Removed a message from NAME: blocked word" in that text channel. The bot needs permission to post there. |
| `--ban-after COUNT` | Bans a member after COUNT removed messages within an hour. Needs Ban Members. Moderators and the owner are never banned. |
| `--bridge [PORT]` | Lets bot code connect on 127.0.0.1 (port 47620 unless given). Only programs on the same machine that know the token can connect. |
| `--webhooks [ADDRESS]` | Accepts webhook posts on 127.0.0.1:47621, or on the port or address given. |
| `--sync ADDRESS` | The sync service to save to and read from, such as `commy.chat`. Defaults to `$COMMY_SYNC_URL`. A server that picked its own sync host is read from that host instead. |
| `--installs [ADDRESS]` | Answers Store installs on 127.0.0.1:47622, or on the port or address given. See [List it in the Store](#list-it-in-the-store). |

`COMMY_RELAY_URLS` picks relays the same way as the desktop app.

## What it does and does not do

- It acts on messages and edits that break the rules and were written after it
  joined the server, up to a day old. That includes ones it only learns about
  when it starts again or reconnects and catches up with other members. It does
  not sweep older history, so changing the rules never deletes old messages on
  its own.
- Messages from the owner, from anyone with Manage Messages or Manage Server,
  and from exempt roles are never touched, the same as auto moderation.
- Removals and bans are signed by the bot and are permanent like any
  moderator's.
- The data folder holds the bot's private keys. Keep it private and back it up;
  a new folder is a new bot.

## Porting a bot

Most bots are a script that signs in, listens for events and calls actions.
`commy-bot` does the signing in, the networking and the signatures; your code
talks to it over the bridge, a newline-delimited JSON connection on 127.0.0.1.

1. Start the bot with the bridge on:

   ```sh
   commy-bot run --bridge
   ```

   The first run writes a token to `bridge.token` in the data folder.
   `commy-bot token` prints it and `commy-bot token --reset` replaces it.

2. Connect your code. In JavaScript, with the library in
   [clients/node](clients/node):

   ```js
   import { Client } from "./clients/node/index.mjs";

   const client = new Client({ prefix: "!" });
   client.on("messageCreate", message => {
     if (message.content === "hello") message.reply(`hi ${message.author}`);
   });
   client.command("ping", message => message.reply("pong"));
   await client.login({ data: "commy-bot-data" });
   ```

   Other languages speak the protocol directly; see [The bridge protocol](#the-bridge-protocol).
   Rust code can skip the bridge: write a function or implement
   `commy_bot::Handler`, and run it with `commy_bot::start(handler)`.

3. Give the bot the roles its actions need: Send Messages to post, Manage
   Messages to delete other people's messages, Kick Members, Ban Members,
   Time Out Members, Manage Roles. Every action is signed with the bot's key, and members' apps
   check kicks, bans and role changes against the bot's roles (message removal
   is not checked by other members yet, as noted above). The bot checks its own
   roles before acting, so a missing role fails with a reason such as "the bot
   needs a role with Ban Members" instead of being sent.

### What carries over

| Familiar idea | In Commy |
|---|---|
| Prefix commands (`!ping`) | Work as they are. `client.command(name, run)` routes them. |
| Slash commands with a picker | `client.registerCommands(server, [...])` once the server is ready, then `client.slashCommand(name, run)`. See [Slash commands](#slash-commands). |
| Message, edit, delete and reaction events | `messageCreate`, `messageUpdate`, `messageDelete`, `messageReactionAdd`, `messageReactionRemove` |
| Member joins and leaves | `memberJoin`, `memberLeave` |
| Reply, react, edit or delete a message | `message.reply`, `react`, `unreact`, `edit`, `delete` (edits only on the bot's own messages) |
| Kick, ban, add or remove a role | `member.kick()`, `member.ban()`, `member.roles.add(role)`, `member.roles.remove(role)` |
| Ban for a while, unban | `member.ban({ minutes })`, `server.unban(user)` |
| Time out, end a timeout | `member.timeout(minutes)`, `member.endTimeout()` |
| Mentions written as `<@id>`, `<@!id>`, `<#id>`, `<@&id>` | Turned into `@name`, `#channel` and `@role` before sending. `${member}` and `${channel}` produce these. |
| Timestamps written as `<t:1700000000>` | Turned into a UTC date and time. |
| Custom emoji written as `<:name:id>` | This server's emoji of that name, or `:name:`. |
| Rich cards ("embeds" with title, description, fields, url, image, footer) | Flattened into plain lines under the message text. Commy messages are plain text with links; image links show as click-to-load images. Objects with `toJSON()` are accepted. |
| Servers, channels and roles by id | Ids are Commy ids. Channels and roles can also be given by name. |

Messages the bot learns about late (written more than two minutes ago, for
example while it was offline) arrive with `late: true`. The JavaScript library
skips them unless you pass `includeLate: true`, so a restarted bot does not
answer old commands.

### Not supported yet

- Buttons, menus and pop-up forms.
- Replies that only one person can see, direct messages to or from bots,
  threads, and bots in voice channels.
- Card layouts for rich messages (they are flattened to text).
- Reading history older than one day, or from before the bot joined.
- Hosting. Commy does not run bots for you; a bot is online while its machine is.
- Plugins that run inside the Commy app.

### The bridge protocol

One JSON object per line, UTF-8, at most 64 KiB per line. The first line from
your code must be `{"op": "hello", "token": "..."}`. The bot answers with
`{"type": "hello", "version": 1, "me": {...}, "servers": [...]}`, or
`{"type": "denied", "error": "..."}` and closes.

After that, the bot sends events:

| `type` | Fields |
|---|---|
| `server_ready` | `server` (the bot just got its copy of a server) |
| `message_create`, `message_update` | `server`, `message` |
| `message_delete` | `server`, `channel`, `message` (id) |
| `reaction_add`, `reaction_remove` | `server`, `channel`, `message` (id), `user`, `emoji` |
| `member_join` | `server`, `member` |
| `member_leave` | `server`, `user` (id) |
| `command_invoked` | `server`, `message`, `command` (name), `options` (`{name: value}`) |
| `lagged` | `missed`: events dropped because your code read too slowly |

A server is `{id, name, ready, owner, channels: [{id, name, kind}], roles: [{id, name, position}], members: [...]}`.
A member is `{id, name, username, bot, owner, roles: [role ids]}`.
A message is `{id, server, channel, channel_name, author, content, created_at, edited_at, reply_to, attachments, reactions, mentions, late}`.

Your code sends actions. Each may carry a `nonce` of your choice, which comes
back in its `{"type": "result", "nonce": ..., "ok": true}` or
`{"type": "result", "nonce": ..., "ok": false, "error": "..."}` answer.

| `op` | Fields | Answer |
|---|---|---|
| `send` | `server`, `channel`, `content` and/or `embeds`, optional `reply_to` | `message` |
| `edit` | `server`, `message`, `content` and/or `embeds` | |
| `delete` | `server`, `message` | |
| `react`, `unreact` | `server`, `message`, `emoji` | |
| `kick` | `server`, `user` | |
| `ban` | `server`, `user`, optional `minutes` (up to a year; without it the ban has no end) | |
| `unban` | `server`, `user` (a banned person's id or name) | |
| `timeout` | `server`, `user`, optional `minutes` (up to a year; without it the timeout ends now) | |
| `add_role`, `remove_role` | `server`, `user`, `role` | |
| `server` | `server` | `server` with its members |
| `set_commands` | `server`, `commands` (see [Slash commands](#slash-commands)) | |

`server` may be an id or a server name, `channel` an id, `#name` or `<#id>`,
`user` an id, `@name` or `<@id>`, and `role` an id, a name or `<@&id>`.

## Slash commands

A bot can tell each server which commands it answers. Members then see them
when they type `/` in the composer, with the description and the options as
hints, and sending `/name ...` posts a normal signed message that carries a
small command marker. The bot gets a `CommandInvoked` event with the options
already parsed; everyone else sees a compact "used /name" line.

A command has a `name` (up to 32 lowercase letters, digits and dashes), a
`description` (up to 100 characters) and up to 10 ordered `options`, each with
a `name`, a `description`, `required` and a `kind` of `string`, `integer`,
`user` or `channel`. Required options come first. A bot registers up to 25
commands per server, and only the bot itself can change its list. Members
need Send Messages in the channel to use one, the same as for any message.

In Rust, register on `Ready` and answer `CommandInvoked`:

```rust
use commy_bot::{Act, BotEvent, Ctx};
use commy_core::{BotCommand, CommandOption, OptionKind};

fn dice(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::Ready => vec![Act::SetCommands {
            commands: vec![BotCommand {
                name: "roll".into(),
                description: "Roll some dice".into(),
                options: vec![CommandOption { name: "sides".into(), description: "How many sides".into(), required: false, kind: OptionKind::Integer }],
            }],
        }],
        BotEvent::CommandInvoked(used) if used.command == "roll" => {
            let sides = used.option("sides").and_then(|s| s.parse::<u32>().ok()).unwrap_or(6);
            vec![used.reply(format!("{} rolled a {sides}-sided die", ctx.name_of(used.message.author)))]
        }
        _ => Vec::new(),
    }
}
```

`Bot::register_commands(server, commands, now)` does the same outside a
handler. Over the bridge, send `{"op": "set_commands", "server": ..., "commands": [...]}`
and listen for `command_invoked`; in JavaScript that is
`client.registerCommands(server, commands)` and `client.slashCommand("roll", (message, options) => ...)`.
The list is signed by the bot and reaches members who were offline when it
was set, and the bot repeats it whenever it connects.

A Rust handler also gets `BotEvent::Tick` for each connected server about
every 45 seconds, with `ctx.now` set, for anything that runs on a timer such as
ending a giveaway or refreshing a stats card. It is not sent over the bridge;
bridge clients use their own timers.

To post something the handler will come back to, such as a board people react
on, use `Act::Post { id: ctx.message_id(), .. }` and remember the id. The bot
keeps one day of messages; a handler that returns ids from `Handler::keeps`
keeps those messages longer, so it can still edit them and see reactions.

`handle` answers at once and must not wait. For work that takes a while, such
as asking a web service, keep a future in your handler and hand it over from
`Handler::errands` with the server it is for. The bot runs it in the background
and carries out the acts it returns.

When the bot leaves a server or is removed from it, the bot deletes its copy
of that server at once and calls `Handler::forget(server)`. If your handler
saves anything of its own for a server, such as scores or settings, delete it
there, or keep it only for a set time that your listing states.

## Voice

A Rust handler can take a seat in a voice channel and play audio to everyone
there. `Act::JoinVoice { channel }` seats the bot (it needs Connect and Speak
there, and it sits deafened), and `Act::LeaveVoice` stands it up. While seated,
`Act::Play { track }` plays a `Track` with an `id`, a `title` and a source:

- `TrackSource::File { blob, provider, size, name }` plays a file a member
  shared, fetched from the member who posted it or from the bot's neighbors,
  up to 40 MB. MP3, AAC, M4A, Ogg, FLAC and WAV work.
- `TrackSource::Stream { url }` plays an internet radio stream and follows
  `.m3u` and `.pls` playlists. Only public internet addresses are fetched.

`Act::Pause { paused }`, `Act::StopPlaying` and `Act::SetVolume { percent }`
control what is playing, and a new `Play` replaces it. When a track finishes,
stops or fails, the handler gets `BotEvent::TrackEnded { id, error }`. Audio
goes straight from the bot to each listener, like members' voices.
`Act::SetVoiceStatus { text }` shows a line (up to 80 characters) on the
channel, such as what is playing. The bot keeps its seat while it runs, follows
a moderator who moves it, and stands up when it stops. Voice is not offered
over the bridge yet.

## Webhooks

A webhook is a secret URL that posts into one channel as the bot.

```sh
commy-bot webhook add "Rust Hangout" builds "Build server"
commy-bot run --webhooks
```

`webhook add` saves the secret URL to `webhooks/ID.url` in the data folder,
so it does not end up in your terminal history. Send it a POST with a JSON body:

```sh
curl -X POST -H "Content-Type: application/json" \
  -d '{"content": "Build 512 passed", "embeds": [{"title": "main", "url": "https://example.com/builds/512"}]}' \
  http://127.0.0.1:47621/webhooks/ID/SECRET
```

`content` and `embeds` work as in [What carries over](#what-carries-over); other
fields are ignored. Answers: 204 posted, 400 not JSON, 404 unknown or removed
webhook, 413 body over 32 KiB, 422 empty or blocked by auto moderation,
429 more than 30 posts a minute, 403 the bot lacks permission to post there,
410 the channel or server is gone, 503 the bot has no copy of the server yet.

`commy-bot webhook list` shows them (without their secrets), and `commy-bot webhook remove ID` stops one
working at once. Webhooks listen on 127.0.0.1 only unless you pass an address.
For a service on the internet to reach one, put the port behind a reverse proxy
with HTTPS on the machine that runs the bot, and treat each URL like a password.

## List it in the Store

The Store in the apps can list your bot next to Commy's own. When a server
owner picks **Add**, the account server asks your bot to join their server.
Your bot keeps running on your computer as before.

1. **Answer installs.** Start the bot with `--installs`:

   ```sh
   commy-bot run --installs
   ```

   It then answers on 127.0.0.1:47622:

   | Request | Answer |
   |---|---|
   | `GET /healthz` | `{"ok": true}` |
   | `GET /bots` | The bot's name, member id and public key |
   | `POST /install` | Takes a locked install request, and joins the server it names |

   The app of the person adding the bot locks the invite with the bot's
   public key, so nothing that passes the request on can read it. The bot
   checks that the request is signed by someone in that server who may add
   bots. If not, it leaves again. It takes 30 installs a minute at most.

2. **Serve it over HTTPS.** The Store only calls an `https://` address with no
   port, so put the bot behind a reverse proxy on the same machine. With Caddy:

   ```
   bots.example.org {
       handle_path /tidy/* {
           reverse_proxy 127.0.0.1:47622
       }
   }
   ```

   Your install address is then `https://bots.example.org/tidy`. Check it with
   `curl https://bots.example.org/tidy/healthz`.

3. **Add the listing.** Sign in on the account server's website and open
   **/bots/developer**. Fill in the bot's name exactly as `commy-bot init` set
   it, a description, its commands, the install address, a support contact
   and a privacy page that says what the bot keeps. Also say in one or two
   plain sentences what the bot keeps and for how long, or that it keeps
   nothing. The Store shows those words on the bot's page before someone adds
   it, next to who runs the bot. Add a square PNG or JPEG picture if you like.

4. **Send it for review.** **Check and send for review** checks that the
   address answers, that `/bots` lists a bot with that name, and that the
   support and privacy links work. A person then reviews the listing, and you
   get an email with the result. Each later change is reviewed again, and the
   Store keeps showing the last approved version until then.

People can report a listed bot from the Store. A reviewer can then take it out
of the Store, and you get an email with the reviewer's note if they left one.
