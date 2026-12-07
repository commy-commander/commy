# Privacy rules

A bot is trusted with other people's conversations. These are the rules for
bots in the Store, and good practice for every bot.

## What a bot can read

A bot is a member, and nothing more.

| | Can a bot read it? |
|---|---|
| Channels everyone can see | Yes |
| Member names, roles and channel names | Yes |
| A private channel | Only if a role of the bot was given access. Private channels have their own keys. |
| Direct messages between people | Never |
| Voice | The kit does not listen. A bot that plays audio takes a seat deafened. |
| Older messages | The kit keeps one day of messages and does not go back further. |

## The channel limit

When someone adds a bot from the Store they can pick **Only channels I
pick**. Be exact about what that means:

- The limit is kept by keys. A limited bot gets a key for each channel it
  may read and a key for the server's settings. It does not get the
  server's own key, so it cannot open the other channels, whatever its code
  does. This is the same for Commy's bots and for yours.
- It still sees member names, roles, the channel list and the names of
  files in the server's drive. Those are part of the server's settings,
  which every member needs.
- For private channels nothing changes: without access the bot never gets
  the key.
- A member whose Commy app is older than 1.2.5 does not know about the
  limit, and that app can still hand the bot the server's key. While the
  bot holds it, it can open every channel that everyone can see. The bot's
  card in Server settings, Bots says so, and Commy changes the server's key
  once that member updates.
- A limited bot works through the sync service only, so start it with sync
  on.

A bot built on this kit also keeps to the limit in its own code. It does
not ask for the other channels, drops messages from them, and saves nothing
from them. So do not change the kit to read outside the limit, and do not
tell people the limit is more than it is. The Store tells them the same
thing in plain words.

## What a bot may keep

- **Keep what the feature needs and no more.** A level bot needs a number
  for each member. It does not need what they wrote.
- **Do not write message text to logs.**
- **Say what you keep and for how long.** A listing must say it in one or
  two plain sentences, and the Store shows those words on the bot's page
  before anyone adds it. If the bot keeps nothing, say so.
- **Delete it when the bot leaves.** `Handler::forget(server)` is called
  when the bot leaves a server or is removed. Delete that server's data
  there, or after a set time that your listing states. Commy's own bots
  delete it after 30 days, so that a bot removed by mistake can be added
  back.
- **Keep the bot's folder private.** It holds the bot's keys. Anyone with
  the folder is the bot.
- **Do not send what the bot reads to another service** unless the listing
  says so. If a command fetches something from the internet, such as a radio
  stream, say that too.

## What a listing must say

- Who makes the bot.
- What it does, and the role it needs.
- What it keeps and for how long.
- A support contact.
- A privacy page with the full details.

The Store adds its own lines: that you run the bot on your own computers and
Commy does not, which channels it can read, that private channels stay locked
unless its role is given access, and that it never sees direct messages
between other people.

## What review checks

- The install address answers, and it lists a bot with the listing's name.
- The support and privacy links work.
- A person reads the listing, including what it says the bot keeps.
- Every later change is reviewed again. The Store shows the last approved
  version until then.

Review does not read your code and cannot see what your bot really keeps.
The words on the listing are your promise to the people who add it.

## Reports

Anyone can report a listed bot from its Store page. A reviewer can take it
out of the Store, and you get an email with the reviewer's note.

## People can always run it themselves

Each of Commy's own bots can be run by the server's owner on their own
computer, so what it reads never leaves that computer. If your bot is open
source, say how to do the same.
