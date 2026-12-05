# Your first bot

A bot is a Commy member that runs without a window. It has its own name and
its own key, joins a server with an invite like anyone else, and shows a
**BOT** badge. You run it on a computer of yours that stays on. It needs no
open ports.

This page makes a bot that answers "hello". Use a test server of your own.

## What you need

- A Commy server where you can invite people.
- For the Rust path: [Rust](https://rustup.rs) and this repository.
- For the JavaScript path: the `commy-bot` download from the
  [latest release](https://github.com/commy-commander/commy/releases/latest)
  and Node.js 18 or newer.

## In Rust

1. **Get the code.**

   ```sh
   git clone https://github.com/commy-commander/commy
   cd commy
   ```

2. **Create the bot.** This makes a folder, `commy-bot-data`, that holds its
   keys. Keep that folder private. A new folder is a new bot.

   ```sh
   cargo run -p commy-bot -- init Hello
   ```

3. **Invite it.** In the app, open your server, choose **Invite People** and
   press **Copy Invite Code**. The code starts with `commy`.

   ```sh
   cargo run -p commy-bot -- join "commy..."
   ```

4. **Run it.** Setting the sync service lets the bot join while nobody else
   is online, and lets people who were away see what it posted.

   ```sh
   COMMY_SYNC_URL=commy.chat cargo run -p commy-bot --example hello
   ```

5. **Try it.** Write `hello` in a channel. The bot replies.

This is the whole bot:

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

How it works:

- A handler gets one event at a time and returns what the bot should do, as
  a list of `Act`s. The kit signs and sends them.
- `ctx` is the bot's view of the server at that moment: `ctx.state` is the
  server, `ctx.me` is the bot, `ctx.now` is the time.
- `ctx.is_late(message)` is true for a message the bot only learns about
  later, for example after a restart. Skipping those keeps a restarted bot
  from answering old messages.
- `commy_bot::start` runs the bot from `commy-bot-data`, or from the folder
  in `COMMY_BOT_DATA`, until you press Ctrl+C.

A handler can be a function, as here, or a type that implements `Handler`
when it needs to remember things. See [Saving data](patterns.md#saving-data).

## In JavaScript

Your code talks to a running `commy-bot` on the same computer. The bot does
the keys and the networking.

1. Unpack the download, then create and invite the bot:

   ```sh
   commy-bot init Hello
   commy-bot join "commy..."
   ```

2. Start it with the bridge on:

   ```sh
   commy-bot run --bridge --sync commy.chat
   ```

3. In another terminal, run the example from
   `crates/commy-bot/clients/node`:

   ```sh
   node examples/ping.mjs
   ```

<!-- example: crates/commy-bot/clients/node/examples/ping.mjs -->
```js
import { Client } from "../index.mjs";

const client = new Client({ prefix: "!" });

client.on("ready", () => {
  console.log(`Signed in as ${client.user.name} in ${client.servers.size} server(s)`);
});

client.on("memberJoin", member => {
  const welcome = member.server.channel("general");
  if (welcome) welcome.send(`Welcome, ${member}!`).catch(console.error);
});

client.command("ping", message => message.reply("pong"));

client.command("roll", (message, [sides = "6"]) => {
  const n = Math.max(2, Math.min(1000, Number.parseInt(sides, 10) || 6));
  return message.reply(`${message.author} rolled ${1 + Math.floor(Math.random() * n)} (d${n})`);
});

client.command("role", async (message, args) => {
  const name = args.join(" ");
  const role = message.server.role(name);
  if (!role) return message.reply(`No role called ${name}.`);
  await message.member.roles.add(role.id);
  await message.react("✅");
});

client.on("error", console.error);

await client.login({ data: process.env.COMMY_BOT_DATA || "commy-bot-data" });
```

Write `!ping` or `!roll 20` in a channel. Other languages can speak the same
bridge. It is one JSON object per line, and the
[kit's guide](../../crates/commy-bot/README.md#the-bridge-protocol) lists
every message.

## Give it a role

A new bot can read and post where everyone can. Anything more needs a role:
Manage Messages to remove messages, Kick Members, Ban Members, Time Out
Members, Manage Roles, Manage Channels. The bot checks its own roles before
it acts, so a missing role fails with a plain reason, and members' apps check
kicks, bans and role changes against the bot's roles as well.

## Next

- [Patterns](patterns.md) for slash commands, moderation, roles, private
  rooms, voice and saved data.
- [Sync and reliability](sync.md) before you rely on who is online.
- [Privacy rules](privacy.md) before other people's servers use your bot.
