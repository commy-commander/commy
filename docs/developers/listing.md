# List it in the Store

The Store in the apps can show your bot next to Commy's own. When someone
presses **Add to server**, the account server asks your bot to join their
server. Your bot keeps running on your computer.

Read [Privacy rules](privacy.md) first. A listing has to say what the bot
keeps.

## 1. Answer installs

Start the bot with `--installs`:

```sh
commy-bot run --installs --sync commy.chat
```

It then answers on `127.0.0.1:47622`:

| Request | Answer |
|---|---|
| `GET /healthz` | `{"ok": true}` |
| `GET /bots` | The bot's name, member id and public key |
| `POST /install` | Takes a locked request, and joins the server it names |

The request holds an invite and a note signed by the person who pressed Add.
Their app locks both with the bot's public key, so only your bot can open
them. The account server that passes the request on cannot read the invite,
and neither can anything else on the way. The kit opens it for you with the
key in the bot's folder. A request that is not locked is refused.

Once the bot is in the server it checks that the person who signed is a
member there and may add bots. If not, it leaves again. A request is good
for one day, and the bot takes 30 a minute at most. Sending the same request
twice does not make it join twice.

## 2. Serve it over HTTPS

The Store only calls an `https://` address with no port, so put the bot
behind a reverse proxy on the same computer. With Caddy:

```
bots.example.org {
    handle_path /stellar/* {
        reverse_proxy 127.0.0.1:47622
    }
}
```

Your install address is then `https://bots.example.org/stellar`. Check it:

```sh
curl https://bots.example.org/stellar/healthz
```

People's apps never see this address. Only the account server calls it.

## 3. Fill in the listing

Sign in on the account server's website and open **/bots/developer**.

| Field | What to write |
|---|---|
| Bot name | Exactly the name you gave `commy-bot init`. A listed bot keeps its name. |
| Made by | Your name or your team's. |
| One-line description | Up to 80 characters. |
| What it does | The full description, in plain words, up to 600 characters. |
| Category | Where the Store lists it. |
| Commands | Up to 25, such as `/sky /planet`. |
| What it needs | The role it needs, such as "A role with Send Messages and Manage Messages." |
| Install address | The `https://` address from step 2. |
| Support contact | An email address or a web page. |
| What it keeps, and for how long | One or two plain sentences, up to 300 characters. If it keeps nothing, say so. |
| Privacy page | A web page with the full details. |
| Picture | A square PNG or JPEG, if you like. |

## 4. Send it for review

**Check and send for review** checks that the address answers, that `/bots`
lists a bot with that name and its key, and that the support and privacy
links work. The key is saved with the listing, and apps lock invites with
it. If you ever start the bot again from a new folder it has a new key, so
send the listing for review again. A
person then reviews the listing and you get an email with the result.

Each later change is reviewed again. The Store keeps showing the last
approved version until then.

## What people see

On your bot's page the Store shows your words, your name, and a list under
**What it can see and keep**: that you run it on your own computers, which
channels it can read, and what you said it keeps. A person can limit the bot
to channels they pick. See [the channel limit](privacy.md#the-channel-limit).

While the bot joins, the person sees a card that ticks over to "joined". If
it has not joined after three minutes the card says so and points to your
support contact. So keep the bot running, and keep sync on so that it can
join while nobody in that server is online.

## Servers with Ask to join

A server with **Ask to join** on does not let a bot in from an invite alone.
Adding the bot from the Store lets it in, when the person adding it is
someone who lets new people in there. You do not need to do anything for
this.

## Reports and removal

People can report a listed bot from its page. A reviewer can take it out of
the Store, and you get an email with the reviewer's note if they left one.
A bot that is removed from a server deletes its copy of that server at once.
Delete what your handler saved for it too: see
[what a bot may keep](privacy.md#what-a-bot-may-keep).
