# Sync and reliability

People open Commy on a phone in the morning and a computer at night. What a
bot does has to be there on both, whether or not anyone was online when it
happened. This page says how that works and what a bot must not assume.

## Turn sync on

Start the bot with a sync service:

```sh
commy-bot run --sync commy.chat
```

or set `COMMY_SYNC_URL`. `commy_bot::start` reads the same setting. A server
that picked its own sync host is read from that host.

With sync on, the bot saves to and reads from the sync service the way the
apps do:

- **It joins with nobody online.** The bot only trusts a copy of the server
  that the owner signed. It takes that copy from the sync service, then
  replays what happened after it. A copy can be up to 90 days old.
- **What it does is stored for everyone.** Its join, its bot badge, its
  commands and what it posts are written in order. Members who were away see
  them when they come back.
- **It catches up.** The bot remembers how far it read. After a restart it
  gets what it missed and does not join a second time.
- **It forgets when removed.** A bot that is kicked or banned stops reading
  the server and deletes its copy within about a second.

Everything the bot stores is sealed with the server's keys, as the apps'
entries are. The sync service cannot read it.

Without sync the bot only reaches members who are online at the same time,
and its first start waits for the owner's app. Use sync for any bot other
people depend on.

## What goes direct

Voice audio and file transfers go straight between the bot and each person,
as they do between people. So do live signals such as typing and who is in a
voice channel. They are not stored.

## What a handler should expect

- **Late messages.** After a restart or a reconnect the bot gets messages it
  missed. `ctx.is_late(message)` is true when a message was written more
  than two minutes ago. Decide for each feature: a greeting should skip late
  messages, a counter should count them. The JavaScript library skips them
  unless you pass `includeLate: true`.
- **One day of messages.** The bot keeps messages for a day. To edit a
  message or see reactions on it later, post it with
  `Act::Post { id: ctx.message_id(), .. }` and return its id from
  `Handler::keeps`.
- **Timers.** A Rust handler gets `BotEvent::Tick` for each server about
  every 45 seconds, with `ctx.now` set. Use it to end a giveaway or refresh
  a card. Do not start your own threads for this. Bridge clients use their
  own timers.
- **Ready more than once.** `BotEvent::Ready` arrives when the bot gets its
  copy of a server, and can arrive again. Setting commands there is safe to
  repeat.
- **Your own data.** The kit syncs the server. It does not sync files your
  handler writes. Save after each change, and write a file in one step so a
  crash cannot leave half of it. See [Saving data](patterns.md#saving-data).
- **Leaving.** `Handler::forget(server)` is called when the bot leaves a
  server or is removed. Delete that server's data there.

## What not to assume

- **Do not assume anyone is online.** With sync on the bot works anyway.
  Never wait for a member's app before answering.
- **Do not assume an action worked.** Each `Act` is checked against the
  bot's roles first. If it fails, the reason is logged and the rest of the
  list still runs. Check the bot's permissions in the handler when the answer
  to the person depends on it, as the [moderation example](patterns.md#a-moderation-action)
  does.
- **Do not assume order between servers.** A handler is called for one
  server at a time, with that server's `ctx`. Keep data apart for each
  server.
- **Channels with daily keys.** Some servers change their channel keys every
  day. The bot's join shows at once, but it reads and posts in those
  channels only after a member who holds the keys has been online.
- **Quiet channels.** A channel with nothing new for ten minutes is only
  watched, and wakes when someone posts. A handler sees no difference.

## If the sync service is away

The bot keeps what it could not save, up to 500 entries for an hour, and
sends it when the service answers again. It keeps talking to members who are
online in the meantime.

## Check it yourself

Add the bot to a test server while only one app is open. Use a command. Then
open Commy on a second device that was closed the whole time. The bot, its
role, its commands and its reply should all be there.
