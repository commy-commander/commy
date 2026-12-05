# Patterns

One short, working example for each common job. Every Rust example is a file
in [`crates/commy-bot/examples`](../../crates/commy-bot/examples) that is
built and tested with the kit. Run one with:

```sh
cargo run -p commy-bot --example roll
```

Each section also names the Commy bot that does the same job for real, in
[`crates/commy-crew`](../../crates/commy-crew).

- [A slash command](#a-slash-command)
- [Replying to a message](#replying-to-a-message)
- [A moderation action](#a-moderation-action)
- [Giving a role](#giving-a-role)
- [A private room](#a-private-room)
- [Playing audio in voice](#playing-audio-in-voice)
- [Saving data](#saving-data)
- [A webhook](#a-webhook)
- [The JavaScript library](#the-javascript-library)

## A slash command

Tell the server which commands the bot answers when it is ready. Members then
see them when they type `/`, with the description and the options as hints.
The bot gets `CommandInvoked` with the options already read.

<!-- example: crates/commy-bot/examples/roll.rs -->
```rust
use commy_bot::{Act, BotEvent, Ctx};
use commy_core::{BotCommand, CommandOption, OptionKind};

pub fn roll(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::Ready => vec![Act::SetCommands {
            commands: vec![BotCommand {
                name: "roll".into(),
                description: "Roll a die".into(),
                options: vec![CommandOption { name: "sides".into(), description: "How many sides, 2 to 100".into(), required: false, kind: OptionKind::Integer }],
            }],
        }],
        BotEvent::CommandInvoked(used) if used.command == "roll" => {
            let sides = used.option("sides").and_then(|text| text.parse::<u32>().ok()).filter(|sides| (2..=100).contains(sides)).unwrap_or(6);
            let landed = rand::random::<u32>() % sides + 1;
            vec![used.reply(format!("{} rolled {landed} on a {sides}-sided die", ctx.name_of(used.message.author)))]
        }
        _ => Vec::new(),
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    commy_bot::start(roll).await
}
```

- A command name is up to 32 lowercase letters, digits and dashes. A bot can
  offer 25 commands, each with up to 10 options. Required options come first.
- An option's kind is `String`, `Integer`, `User` or `Channel`. A `User` or
  `Channel` option arrives as an id.
- Check every option yourself, as the example does for `sides`.

In Commy's bots: every one of them. [Moonrock](../../crates/commy-crew/src/moonrock.rs)
is a small one to read.

## Replying to a message

`Act::Send` with `reply_to` set posts a reply. `used.reply(text)` does the
same for a slash command. The bot from [Your first bot](first-bot.md) replies
to a plain message:

<!-- example: crates/commy-bot/examples/hello.rs -->
```rust
use commy_bot::{Act, BotEvent, Ctx};

pub fn hello(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::MessageCreate(message) if message.author != ctx.me && !ctx.is_late(message) && message.content.eq_ignore_ascii_case("hello") => {
            vec![Act::Send { channel: message.channel, content: format!("hi {}", ctx.name_of(message.author)), reply_to: Some(message.id) }]
        }
        _ => Vec::new(),
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    commy_bot::start(hello).await
}
```

To post something the bot will come back to, such as a board that people
react on, use `Act::Post { id: ctx.message_id(), .. }` and remember the id.
The bot keeps one day of messages. Return the ids of messages you still need
from `Handler::keeps` and the bot keeps those for longer.

In Commy's bots: [Patches](../../crates/commy-crew/src/patches.rs) keeps a
role board that people react on.

## A moderation action

Check two things before acting: that the person who asked may do it, and
that the bot may. Then act, and say what happened.

<!-- example: crates/commy-bot/examples/quiet.rs -->
```rust
use chrono::Duration;
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx};
use commy_core::{BotCommand, CommandOption, OptionKind, Permissions, UserId};

pub fn quiet(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::Ready => vec![Act::SetCommands {
            commands: vec![BotCommand {
                name: "quiet".into(),
                description: "Time a member out".into(),
                options: vec![
                    CommandOption { name: "member".into(), description: "Who to time out".into(), required: true, kind: OptionKind::User },
                    CommandOption { name: "minutes".into(), description: "For how long, up to a day".into(), required: false, kind: OptionKind::Integer },
                ],
            }],
        }],
        BotEvent::CommandInvoked(used) if used.command == "quiet" => time_out(ctx, used),
        _ => Vec::new(),
    }
}

fn time_out(ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
    let server = &ctx.state.server;
    if !server.permissions_for(used.message.author).allows(Permissions::TIME_OUT_MEMBERS) {
        return vec![used.reply("You need Time Out Members to use /quiet.")];
    }
    if !server.permissions_for(ctx.me).allows(Permissions::TIME_OUT_MEMBERS) {
        return vec![used.reply("Give this bot a role with Time Out Members first.")];
    }
    let Some(user) = used.option("member").and_then(|text| text.parse::<UserId>().ok()).filter(|user| server.is_current_member(*user)) else {
        return vec![used.reply("Pick someone who is in this server.")];
    };
    let minutes = used.option("minutes").and_then(|text| text.parse::<i64>().ok()).filter(|minutes| (1..=1440).contains(minutes)).unwrap_or(10);
    vec![
        Act::Timeout { user, until: Some(ctx.now + Duration::minutes(minutes)) },
        used.reply(format!("{} is timed out for {minutes} minutes.", ctx.name_of(user))),
    ]
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    commy_bot::start(quiet).await
}
```

- `Act::Kick`, `Act::Ban`, `Act::BanFor`, `Act::Unban` and `Act::Remove` work
  the same way, each with its own permission.
- The bot cannot act on the owner or on itself, and members' apps check each
  action against the bot's roles.

In Commy's bots: [Airlock](../../crates/commy-crew/src/airlock.rs), which
also saves each action as a numbered case.

## Giving a role

A bot with Manage Roles can give and take roles below its own. Never hand out
a role that gives permissions: anyone who can use the command would get them.

<!-- example: crates/commy-bot/examples/team.rs -->
```rust
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx};
use commy_core::{BotCommand, CommandOption, OptionKind, Permissions};

pub fn team(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::Ready => vec![Act::SetCommands {
            commands: vec![BotCommand {
                name: "team".into(),
                description: "Join a team".into(),
                options: vec![CommandOption { name: "name".into(), description: "The team's role".into(), required: true, kind: OptionKind::String }],
            }],
        }],
        BotEvent::CommandInvoked(used) if used.command == "team" => join(ctx, used),
        _ => Vec::new(),
    }
}

fn join(ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
    let server = &ctx.state.server;
    let wanted = used.option("name").unwrap_or_default().trim().trim_start_matches('@');
    let Some(role) = server.roles.iter().filter(|role| !role.is_everyone()).find(|role| role.name.eq_ignore_ascii_case(wanted)) else {
        return vec![used.reply("There is no role by that name.")];
    };
    let extra = role.permissions & !server.everyone_permissions() & !Permissions::RESTRICTIONS;
    if extra != Permissions::NONE {
        return vec![used.reply(format!("{} gives permissions, so a bot does not hand it out.", role.name))];
    }
    if !server.may_hand_out(ctx.me, role) {
        return vec![used.reply(format!("Move {} below this bot's own role first.", role.name))];
    }
    vec![Act::AddRole { user: used.message.author, role: role.id }, used.reply(format!("You are on {} now.", role.name))]
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    commy_bot::start(team).await
}
```

In Commy's bots: [Patches](../../crates/commy-crew/src/patches.rs) for roles
people pick, and [Altitude](../../crates/commy-crew/src/altitude.rs) for
roles earned by level.

## A private room

A channel is private when it lists the roles that can see it. Make a role,
give it to the bot and to the person, and make the channel visible to that
role only. A private channel has its own key, and only the people who can see
it get that key.

<!-- example: crates/commy-bot/examples/help_room.rs -->
```rust
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx};
use commy_core::{BotCommand, ChannelId, Permissions, RoleId};

const PREFIX: &str = "help-";

pub fn help_room(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::Ready => vec![Act::SetCommands {
            commands: vec![
                BotCommand { name: "help-room".into(), description: "Open a private room for you and the bot".into(), options: Vec::new() },
                BotCommand { name: "done".into(), description: "Close this help room".into(), options: Vec::new() },
            ],
        }],
        BotEvent::CommandInvoked(used) if used.command == "help-room" => open(ctx, used),
        BotEvent::CommandInvoked(used) if used.command == "done" => close(ctx, used),
        _ => Vec::new(),
    }
}

fn open(ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
    let perms = ctx.state.server.permissions_for(ctx.me);
    if !perms.allows(Permissions::MANAGE_CHANNELS) || !perms.allows(Permissions::MANAGE_ROLES) {
        return vec![used.reply("Give this bot a role with Manage Channels and Manage Roles first.")];
    }
    let by = used.message.author;
    let name: String = format!("{PREFIX}{}", ctx.name_of(by)).chars().take(32).collect();
    let role = RoleId::new();
    let channel = ChannelId::new();
    vec![
        Act::CreateRole { id: role, name: name.clone() },
        Act::AddRole { user: ctx.me, role },
        Act::CreateChannel { id: channel, name: name.clone(), parent: None, view: vec![role] },
        Act::AddRole { user: by, role },
        Act::Send { channel, content: "Only you and this bot can read this room. Use /done to close it.".into(), reply_to: None },
        used.reply(format!("Opened #{name} for you.")),
    ]
}

fn close(ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
    let server = &ctx.state.server;
    let Some(room) = server.channel(used.message.channel).filter(|room| room.name.starts_with(PREFIX)) else {
        return vec![used.reply("Use /done inside a help room.")];
    };
    let Some(role) = server.roles.iter().find(|role| role.name == room.name && room.view_roles.contains(&role.id)) else {
        return vec![used.reply("This room was not opened by this bot.")];
    };
    vec![Act::DeleteChannel { channel: room.id }, Act::DeleteRole { role: role.id }]
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    commy_bot::start(help_room).await
}
```

The bot needs Manage Channels and Manage Roles. Give the role to the bot
before making the channel, as the example does, so that the bot can read and
post there.

In Commy's bots: [Mission Control](../../crates/commy-crew/src/mission_control.rs),
which adds a support team, claiming and a saved record.

## Playing audio in voice

A Rust handler can take a seat in a voice channel and play to everyone there.
Audio goes straight from the bot to each listener, like members' voices.

<!-- example: crates/commy-bot/examples/radio.rs -->
```rust
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx, Track, TrackSource};
use commy_core::{BotCommand, CommandOption, OptionKind};

pub fn radio(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::Ready => vec![Act::SetCommands {
            commands: vec![
                BotCommand {
                    name: "radio".into(),
                    description: "Play an internet radio station where you are sitting".into(),
                    options: vec![CommandOption { name: "address".into(), description: "The station's stream address".into(), required: true, kind: OptionKind::String }],
                },
                BotCommand { name: "radio-off".into(), description: "Stop the radio".into(), options: Vec::new() },
            ],
        }],
        BotEvent::CommandInvoked(used) if used.command == "radio" => tune_in(ctx, used),
        BotEvent::CommandInvoked(used) if used.command == "radio-off" => vec![Act::StopPlaying, Act::LeaveVoice, used.reply("The radio is off.")],
        BotEvent::TrackEnded { .. } => vec![Act::LeaveVoice],
        _ => Vec::new(),
    }
}

fn tune_in(ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
    let Some(room) = ctx.state.voice_states.get(&used.message.author).copied() else {
        return vec![used.reply("Join a voice channel first.")];
    };
    let Some(address) = used.option("address").map(str::trim).filter(|address| address.starts_with("https://")) else {
        return vec![used.reply("Give the station's address, starting with https://.")];
    };
    let mut acts = Vec::new();
    if ctx.state.voice_states.get(&ctx.me) != Some(&room) {
        acts.push(Act::JoinVoice { channel: room });
    }
    acts.push(Act::Play { track: Track { id: 1, title: "Radio".into(), source: TrackSource::Stream { url: address.into() } } });
    acts.push(Act::SetVoiceStatus { text: "Playing the radio".into() });
    acts.push(used.reply("Tuning in."));
    acts
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    commy_bot::start(radio).await
}
```

- `TrackSource::Stream` plays an internet radio stream. Only public internet
  addresses are fetched.
- `TrackSource::File` plays a music file a member shared, up to 40 MB.
- `BotEvent::TrackEnded` arrives when a track finishes, stops or fails.
- Voice is not offered over the bridge yet, so this pattern is Rust only.

In Commy's bots: [Orbit FM](../../crates/commy-crew/src/orbit_fm.rs), with a
queue, skip votes and volume.

## Saving data

When a bot has to remember something, make the handler a type, keep the data
in a file next to the bot, and delete a server's data when the bot leaves
that server.

<!-- example: crates/commy-bot/examples/tally.rs -->
```rust
use commy_bot::{Act, BotEvent, Ctx, Handler};
use commy_core::{BotCommand, ServerId};
use std::collections::BTreeMap;
use std::path::PathBuf;

type Counts = BTreeMap<String, BTreeMap<String, u64>>;

pub struct Tally {
    path: PathBuf,
    counts: Counts,
}

impl Tally {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let counts = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Self { path, counts }
    }

    fn save(&self) {
        match serde_json::to_vec(&self.counts) {
            Ok(bytes) => {
                if let Err(e) = std::fs::write(&self.path, bytes) {
                    tracing::warn!("could not save {}: {e}", self.path.display());
                }
            }
            Err(e) => tracing::warn!("could not save the tally: {e}"),
        }
    }
}

impl Handler for Tally {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        match event {
            BotEvent::Ready => vec![Act::SetCommands {
                commands: vec![BotCommand { name: "tally".into(), description: "How many messages you have written".into(), options: Vec::new() }],
            }],
            BotEvent::CommandInvoked(used) if used.command == "tally" => {
                let mine = self.counts.get(&ctx.server.to_string()).and_then(|server| server.get(&used.message.author.to_string()));
                vec![used.reply(format!("You have written {} messages since this bot joined.", mine.copied().unwrap_or(0)))]
            }
            BotEvent::MessageCreate(message) if message.author != ctx.me && !ctx.state.is_bot(message.author) => {
                *self.counts.entry(ctx.server.to_string()).or_default().entry(message.author.to_string()).or_default() += 1;
                self.save();
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn forget(&mut self, server: ServerId) {
        if self.counts.remove(&server.to_string()).is_some() {
            self.save();
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    commy_bot::start(Tally::open("tally.json")).await
}
```

- `Handler::forget(server)` is called when the bot leaves a server or is
  removed from it. Delete what you saved for that server there, or keep it
  for a set time that your listing states. See [Privacy rules](privacy.md).
- Save what the feature needs and no more. This example saves a number for
  each member, not what they wrote.
- Commy's bots share small helpers for this in
  [`kit.rs`](../../crates/commy-crew/src/kit.rs): a file that is replaced in
  one step, and one record for each server.

In Commy's bots: [Altitude](../../crates/commy-crew/src/altitude.rs).

## A webhook

A webhook is a secret address that posts into one channel as the bot. It
needs no code of yours at all.

```sh
commy-bot webhook add "My Server" builds "Build server"
commy-bot run --webhooks
```

`webhook add` saves the secret address in the bot's folder. Send it a POST
with a JSON body:

```sh
curl -X POST -H "Content-Type: application/json" \
  -d '{"content": "Build 512 passed"}' \
  http://127.0.0.1:47621/webhooks/ID/SECRET
```

Webhooks listen on this computer only. For a service on the internet to
reach one, put the port behind a reverse proxy with HTTPS, and treat each
address like a password. The
[kit's guide](../../crates/commy-bot/README.md#webhooks) lists the answers.

## The JavaScript library

The library in [`clients/node`](../../crates/commy-bot/clients/node) talks to
a bot started with `--bridge`. It has no dependencies. This example offers a
slash command and answers a plain message:

<!-- example: crates/commy-bot/clients/node/examples/slash.mjs -->
```js
import { Client } from "../index.mjs";

const PING = { name: "ping", description: "Check that the bot is awake", options: [] };

const client = new Client();

function offer(server) {
  client.registerCommands(server, [PING]).catch(error => console.warn(`${server.name}: ${error.message}`));
}

client.on("ready", () => {
  console.log(`Signed in as ${client.user.name}`);
  for (const server of client.servers.values()) if (server.ready) offer(server);
});
client.on("serverReady", offer);

client.slashCommand("ping", message => message.reply("pong"));

client.on("messageCreate", message => {
  if (message.content.toLowerCase() === "hello") message.reply(`hi ${message.author}`);
});

client.on("error", console.error);

await client.login();
```

It covers messages, reactions, joins and leaves, slash commands, kick, ban,
timeout and roles. Its [README](../../crates/commy-bot/clients/node/README.md)
lists every event and object.
