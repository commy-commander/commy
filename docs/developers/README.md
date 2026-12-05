# Build for Commy

There are three ways to add something to Commy. Pick the one that fits what
you want to make.

| Kind | What it is | Who can make one | Start with |
|---|---|---|---|
| **Bot** | A member that acts in a server on its own: it answers commands, moderates, posts, plays music. | Anyone | [Your first bot](first-bot.md) |
| **Plugin** | A helper on a person's own computer that talks to their Commy app, such as keys on a control deck. | Anyone | [Plugins](plugins.md) |
| **Add-on** | A Commy feature that a server turns on. Nothing joins the server and no outside code runs. | Commy, for now | [Add-ons](add-ons.md) |

## Which one to build

- It should work for everyone in a server, whether or not you are online:
  build a **bot**.
- It should control one person's own app, such as mute or the soundboard:
  build a **plugin**.
- It changes what the apps themselves show: that is an **add-on**. Add-ons
  ship inside Commy, so open an issue to propose one.

Commy does not run code from other developers inside the apps. A bot runs on
a computer you choose, and a plugin runs on its user's computer.

## The pages

1. [Your first bot](first-bot.md): create one, add it to a test server and
   run it. About ten minutes.
2. [Patterns](patterns.md): one short, working example for each common job.
3. [Sync and reliability](sync.md): how what a bot does reaches every device,
   and what happens after a restart.
4. [Privacy rules](privacy.md): what a bot can read, what it may keep, and
   what a listing must say.
5. [List it in the Store](listing.md): the form, the review, updates and
   reports.
6. [Plugins](plugins.md): the local link between a helper and the app.
7. [Add-ons](add-ons.md): how a Commy feature is turned on for each server.

## Where the code is

- The bot kit is [`crates/commy-bot`](../../crates/commy-bot). Its
  [guide](../../crates/commy-bot/README.md) lists every option, action and
  event.
- The examples on these pages are in
  [`crates/commy-bot/examples`](../../crates/commy-bot/examples). They are
  built and tested with the kit, so they match it.
- Commy's own ten bots are in [`crates/commy-crew`](../../crates/commy-crew).
  Each pattern links to the bot that uses it for real.
- The JavaScript library is in
  [`crates/commy-bot/clients/node`](../../crates/commy-bot/clients/node).

Everything here is under the repository's license, AGPL-3.0-only.
