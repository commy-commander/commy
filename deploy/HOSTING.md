# Hosting Commy

Voice, video, screen shares and files in Commy go straight between people's
apps. What a server holds is accounts, the website, and the sync service,
which keeps each community's messages and settings sealed end to end so
members who were offline catch up.

There are two ways to host:

- **Run a sync host** (most people): your server keeps your communities'
  messages and history. People keep their Commy accounts, and the community
  owner moves a community to your server in Server Settings > Sync Server.
  One script sets it up in about 15 minutes.
- **Run the whole stack** (advanced): accounts, the website and sync on your
  own domain. See [Run the whole stack](#run-the-whole-stack-advanced) below.

## Run a sync host

The sync host bundle runs four containers with Docker Compose:

| Service    | What it does                                                        |
|------------|---------------------------------------------------------------------|
| `caddy`    | HTTPS on ports 80 and 443, with certificates from Let's Encrypt     |
| `sync`     | The sync service at `wss://<your domain>/sync`                      |
| `relay`    | Helps members' apps reach each other in your communities' voice channels |
| `postgres` | The sync database, on a private network only                        |

Every image is built by Commy's release pipeline and signed. The setup script
checks the signature before it starts anything and pins each image by digest,
so nothing is built on your server.

While someone is in a voice channel of a community on your server, their app
uses your relay instead of Commy's, so that community's calls and streams
never pass through Commy. If your relay does not answer, or stops answering during a
call, voice in your communities pauses within about 15 seconds (the app says
why) instead of moving to Commy's relay, so keep it running.
With `SYNC_RELAY_FALLBACK=public`, voice moves to the free public relays instead
until yours answers again. Commy's relay is never used for your communities.

### What you need

- A Linux server with at least 1 GB of memory and 10 GB of disk, with
  [Docker Engine](https://docs.docker.com/engine/install/) and its Compose
  plugin installed
- A domain or subdomain (for example `sync.example.org`) with an A record,
  and an AAAA record if the server has IPv6, pointing at the server. Behind
  Cloudflare, set it to DNS only (grey cloud)
- These ports open to the internet: TCP 80 and 443, and UDP 7842
- An email address for certificate notices, and an abuse contact (an email
  address or an `https://` page) where people can reach you about what your
  server stores

### Set it up

```sh
curl -fsSLO https://git.commy.chat/commy/commy/raw/branch/main/deploy/sync-host/setup.sh
sudo sh setup.sh
```

The script asks for your domain, the two email addresses, and whether to turn
on the admin page. Then it:

1. checks that your domain points at this server and that ports 80, 443 and
   UDP 7842 are free
2. downloads the newest Commy release's bundle into `/srv/commy-sync`
3. downloads the images, checks they are signed by Commy for that release, and
   pins them by digest
4. writes every setting and generated password to `/srv/commy-sync/.env`,
   readable only by root
5. starts everything, waits until the sync service and relay answer over
   HTTPS, and stores and reads back a test entry

When it finishes it prints the address to use. To skip the questions, pass
everything at once:

```sh
sudo sh setup.sh --domain sync.example.org --email you@example.org \
  --contact abuse@example.org --admin --yes
```

Other options: `--no-admin`, `--version 0.2.5` to install a specific
release, and `--dir` to use another folder than `/srv/commy-sync`.

### Move a community to it

The community's owner opens Server Settings > Sync Server in Commy and enters `https://<your domain>`. The app checks your server, copies the
community's setup and its recent history, and every member's app follows on
its own. People keep their accounts, direct messages and phone notifications
where they were; your server only sees the communities that use it.

Your server tells apps which release it runs. If it is older than the owner's
app, Server Settings says so. If it is newer than a member's app can talk to,
that member is asked to update Commy.

### Update

Run the script again:

```sh
sudo sh /srv/commy-sync/setup.sh
```

It keeps your settings and data, moves to the newest release, and checks the
new images' signatures first. If a signature does not match, nothing is
changed.

### The admin page

With the admin page on, the sync service serves a small page that shows:

- the release you run and whether a newer one is out
- whether the database and relay answer, how many apps are connected, and
  totals of stored streams, entries and database size
- the certificate in use, who issued it and when it expires
- open reports, where you can read each one, dismiss it, or remove that
  community from your server

It only listens on the server itself (`127.0.0.1:8790`) and answers only to a
`localhost` address. To open it, start an SSH tunnel from your own computer:

```sh
ssh -L 8790:127.0.0.1:8790 you@sync.example.org
```

then open `http://localhost:8790` and sign in with `SYNC_ADMIN_PASSWORD` from
`/srv/commy-sync/.env`. Turn it on or off at any time with
`sudo sh /srv/commy-sync/setup.sh --admin` or `--no-admin`. The page never
gets control of Docker.

### Use your own certificate

Caddy gets and renews a certificate from Let's Encrypt on its own. To use a
certificate of your own instead, open the admin page, choose **Use your own
certificate**, and paste the certificate (with any intermediates after it) and
its private key, both in PEM format. The page checks that the key belongs to
the certificate, that it covers your domain and that it has not expired, then
Caddy and the relay switch to it. If Caddy refuses it, the page puts the old
setup back. **Go back to automatic certificates** undoes it. You will need to
upload a new certificate before yours expires.

### Reports

People can report messages or members of a community on your server. Each
report reaches the community's owner and moderators and you. Read them on the admin page, or
from the server:

```sh
cd /srv/commy-sync
docker compose exec sync commy-sync reports          # open reports
docker compose exec sync commy-sync show <report>    # one report in full
docker compose exec sync commy-sync drop <report>    # remove that community
docker compose exec sync commy-sync dismiss <report> # close it, no action
```

Removing a community deletes everything it stored on your server and refuses
it from then on. It cannot be undone. To have reports emailed to your abuse
contact as well, add `SMTP_HOST`, `SMTP_PORT`, `SMTP_USER`, `SMTP_PASSWORD`
and `EMAIL_FROM` (or `SMTP_URL`) to `.env` and run the setup script again.
[Sync service](#sync-service) has what a report contains.

### Settings

Change any of these in `/srv/commy-sync/.env`, then run the setup script
again:

| Setting                | Default              | What it does                                      |
|------------------------|----------------------|---------------------------------------------------|
| `SYNC_DOMAIN`          | asked                | The domain your server answers on                 |
| `ACME_EMAIL`           | asked                | Where Let's Encrypt sends certificate notices     |
| `SYNC_ABUSE_CONTACT`   | asked                | Email or `https://` page shown to people who report |
| `SYNC_OPERATOR_NAME`   | your domain          | The name apps show for whoever runs the server    |
| `SYNC_REPORT_KEY`      | empty                | Apps seal reports to this key (see Reports below) |
| `SYNC_RETENTION_DAYS`  | `90`                 | How long entries are kept, `0` keeps everything   |
| `SYNC_RELAY_FALLBACK`  | `pause`              | `public` moves voice to the free public relays while yours is down |
| `SYNC_ADMIN_PASSWORD`  | generated            | The admin page password; empty turns the page off |
| `ADMIN_PORT`           | `8790`               | The admin page's port on `127.0.0.1`              |
| `SMTP_*`, `EMAIL_FROM` | unset                | Email reports to your abuse contact               |
| `SYNC_LOG`             | `info`               | Log detail for the sync service                   |

`POSTGRES_PASSWORD`, `SYNC_DB_PASSWORD`, `SYNC_DB_OWNER_PASSWORD`,
`COMMY_VERSION`, `SYNC_IMAGE` and `RELAY_IMAGE` are managed by the setup
script; leave them as they are.

### Back up and restore

```sh
cd /srv/commy-sync
docker compose exec -T postgres pg_dump -U commy commy_sync > sync-backup.sql
```

Keep that file together with `.env` and the `custom-tls` folder. To restore on
a new server, copy `.env` (and `custom-tls`, if you use your own certificate)
into `/srv/commy-sync` first, run the setup script, then load the backup:

```sh
cd /srv/commy-sync
docker compose stop sync
docker compose exec -T postgres dropdb -U commy commy_sync
docker compose exec -T postgres createdb -U commy commy_sync
docker compose exec -T postgres psql -q -U commy commy_sync < sync-backup.sql
docker compose run --rm --no-deps db-roles
docker compose start sync
```

### Check the images yourself

The setup script does this for you. To check an image by hand with
[cosign](https://docs.sigstore.dev/cosign/system_config/installation/):

```sh
curl -fsSLO https://git.commy.chat/commy/commy/raw/branch/main/deploy/agent/cosign.pub
cosign verify --key cosign.pub -a release=0.2.5 git.commy.chat/commy/commy-sync:0.2.5
```

### When something goes wrong

- **"does not resolve yet"**: the DNS record is missing or has not spread
  yet. Check with `getent hosts sync.example.org` and run the script again.
- **"port 80 is already used"**: another web server runs on this machine.
  Stop it, or use a separate server for the sync host.
- **"did not answer within 300 seconds"**: Let's Encrypt could not reach the
  server on port 80. Check your firewall, your provider's firewall, and any
  router port forwarding.
- **"is not signed by Commy"**: the image was not the one Commy published.
  Nothing was changed; tell the Commy team.
- **Logs**: `cd /srv/commy-sync && docker compose logs -f sync` (or `caddy`,
  `relay`).
- **Stop or remove**: `docker compose down` stops it and keeps the data.
  `docker compose down -v` also deletes the database and certificates, which
  cannot be undone.

### What your server can see

Messages reach your server sealed end to end, so it cannot read them or tell
who wrote them, and it stores no IP addresses. It can see how many streams
exist and how busy each one is. Your relay sees the addresses of apps in your
communities' voice channels while they are connected, and how much they send;
calls and streams through it stay encrypted end to end. Reports are the exception: they arrive in
plain text, because the reporter's app opens the messages they chose to send
you. [What the operator can see](#what-the-operator-can-see) has the details.

# Run the whole stack (advanced)

This folder can also run accounts, the website and sync on one machine with
Docker Compose:

| Service    | Image                 | Role                                                  |
|------------|-----------------------|-------------------------------------------------------|
| `caddy`    | `caddy:2.11-alpine`   | Public entry on ports 80/443, automatic HTTPS         |
| `web`      | `git.commy.chat/commy-private/commy-web` | Website and docs (Next.js, own repository) |
| `auth`     | built from `auth/Dockerfile` | Better Auth server: accounts, desktop sign-in, devices, web app |
| `postgres` | `postgres:16-alpine`  | Auth database, private network only                   |

Routing on `https://<DOMAIN>`: `/api/auth/*`, `/.well-known/commy-auth.json` and
the account pages (`/account`, `/signup`, `/device`, `/i/<CODE>`,
`/delete-account`) and the web app (`/web`) go to `auth`, everything else to
`web`. `docs.<DOMAIN>` redirects to `/docs`.

## Requirements

- A Linux VPS with Docker Engine and the Compose plugin (1 GB RAM is enough)
- A domain with an A (and optionally AAAA) record pointing at the server, plus
  one for `docs.<DOMAIN>` if you want the docs redirect
- Ports 80 and 443 open (Caddy needs 80 to get certificates)

## Install

```bash
git clone https://git.commy.chat/commy/commy.git
cd commy/deploy
cp .env.example .env
```

Edit `.env`: set `DOMAIN`, `ACME_EMAIL`, and generate the secrets:

```bash
openssl rand -hex 24      # POSTGRES_PASSWORD, and again for each of
                          # AUTH_DB_PASSWORD, AUTH_DB_OWNER_PASSWORD,
                          # SYNC_DB_PASSWORD and SYNC_DB_OWNER_PASSWORD
openssl rand -base64 32   # BETTER_AUTH_SECRET
```

`POSTGRES_PASSWORD` belongs to the database administrator, which only the
`db-roles` step uses. That step runs before the account and sync servers
start: it gives each of them its own database and two logins, an owner that
updates the tables at startup and a service login that can only read and write
rows in that one database.

Then start everything:

```bash
docker compose up -d --build
docker compose logs -f auth
```

The auth server creates its tables on first boot. Open `https://<DOMAIN>/account`
to create the first account.

Dockhand (or Portainer) can deploy the same stack: point it at this repository
with `deploy/docker-compose.yml` as the compose path and paste your `.env`
values into its environment editor.

## Sign-in providers

Email and password works with no extra setup. The rest are optional:

- **Google**: in https://console.cloud.google.com, configure the OAuth consent
  screen (External, scopes `openid`, `email`, `profile`), then create an
  OAuth client of type Web application with authorised JavaScript origin
  `https://<DOMAIN>` and redirect URI `https://<DOMAIN>/api/auth/callback/google`.
  Set `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET`.
- **Twitch**: register an application at https://dev.twitch.tv/console/apps
  (category Website Integration, client type Confidential) with OAuth Redirect
  URL `https://<DOMAIN>/api/auth/callback/twitch`, then set `TWITCH_CLIENT_ID`
  and `TWITCH_CLIENT_SECRET`. Commy asks Twitch for the account email; a
  Twitch sign-in joins an existing Commy account only when Twitch reports that
  email as verified.
- **Apple**: the Commy iPhone app offers Sign in with Apple with no setup
  (`APPLE_APP_BUNDLE_IDS` empty accepts `chat.commy.mobile`; `off` turns it
  off). An Apple ID that matches no account is only signed up after the person
  confirms in the app, so a private relay address never quietly makes a second
  account. For the website button, create a Services ID in the Apple developer
  portal with return URL `https://<DOMAIN>/api/auth/callback/apple` and a Sign in
  with Apple key, then set `APPLE_CLIENT_ID` (the Services ID), `APPLE_TEAM_ID`,
  `APPLE_KEY_ID` and `APPLE_PRIVATE_KEY` (the .p8 text, `\n` between lines).
  To email private relay addresses, register your sending address under Sign in
  with Apple for Email Communication.
- **Phone apps**: the Commy phone apps sign in with Google and Twitch in a
  sign-in sheet over the app, using the same Google and Twitch settings as the
  website. For passkeys inside the apps the server publishes
  `/.well-known/apple-app-site-association` (the Commy iPhone app by default;
  `IOS_APP_IDS` lists others or `off`) and, when `ANDROID_APP_CERT_SHA256` is
  set to the Android app's signing certificate fingerprints,
  `/.well-known/assetlinks.json`. The same Apple file lets the store iPhone app
  open `commy.chat/i/...` invite links straight in the app.
- **Email** (verification, password reset, magic links): set `SMTP_HOST`,
  `SMTP_PORT` (587 for STARTTLS, 465 for TLS), `SMTP_USER`, `SMTP_PASSWORD`
  and `EMAIL_FROM`, or a single `SMTP_URL`. Many providers want an
  app-specific SMTP token as the password, and `EMAIL_FROM` must be an address
  that user may send from. With SMTP set, new email accounts must verify their
  address before signing in; a sign-in attempt with an unverified address sends
  a fresh link, and the sign-in page offers a resend. Verification links last
  24 hours, reset links 1 hour, and a reset signs out every other session.
  Without SMTP, accounts work unverified and password reset is unavailable (the
  emails are dropped, never logged).
  `EMAIL_REPLY_TO` optionally sends replies to another mailbox, and
  `EMAIL_POSTAL_ADDRESS` prints your postal address at the bottom of every
  email. Every email links to a page where the person manages their emails and
  carries one-click unsubscribe headers. Unsubscribing turns off marketing
  emails only; account emails (sign-in links, resets, codes and security
  alerts) always arrive. To keep these
  emails out of spam, send from your own domain through your mail provider and
  publish the SPF, DKIM and DMARC records it gives you for that domain.

Every redirect URI follows the site's public URL, so a staging copy on
`staging.<DOMAIN>` needs its own redirect URIs added to the same Google client
and Twitch application (both accept several).
- **Bot check**: set `TURNSTILE_SITE_KEY` and `TURNSTILE_SECRET_KEY` from a
  Cloudflare Turnstile widget for your domain to put a bot check on sign-up,
  sign-in, magic links and password reset. Recommended for any public instance.
- **Throwaway email**: new accounts, magic links for new addresses and email
  changes refuse addresses from known throwaway email services, using the list
  bundled in `auth/assets/throwaway-email-domains.txt`. Set
  `BLOCK_THROWAWAY_EMAILS=false` to allow them.
- **Passwords**: new passwords need at least 12 characters, and the auth server
  refuses ones found in known data breaches by asking the Have I Been Pwned
  range API. Only the first 5 characters of the password's SHA-1 hash leave the
  server. If the API cannot be reached in 3 seconds, the password is allowed and
  the auth log says the check was skipped. Existing passwords keep working. Set
  `CHECK_LEAKED_PASSWORDS=false` to turn the check off.
- **Never-verified accounts**: with SMTP set, email and password accounts whose
  address is still unverified after 7 days are removed every few hours.

See [GIF search and Twitch](#gif-search-and-twitch) below for GIFs, game
search and the Twitch app they share.

Set `ALLOW_SIGNUP=false` to close registration on a private instance, or set
`ACCESS_CODE` to let in only people you give a code to: the website asks for it
before showing any page except the privacy policy, and the auth server refuses
new accounts from anyone who has not entered it. Each browser asks once, then
remembers it for 90 days.

The auth server serves the account pages itself: sign in and sign up, account
settings, two-step sign-in, password reset, email confirmation, account
deletion, desktop sign-in approval and invite links. They show
`COMMY_INSTANCE_NAME` and, when set, `COMMY_LOGO_URL`, `COMMY_TERMS_URL` and
`COMMY_PRIVACY_URL`, so they carry your own name and legal pages. A website of
your own can show the same pages inside its layout instead: it asks
`/api/auth/commy/pages/render?path=<page>` for the rendered page, its title and
the script that brings it to life, and can name its own legal links in the
`X-Commy-Site-Links` header. `COMMY_PAGES=false` stops the auth server serving
the pages directly while that keeps working.

`ADULTS_ONLY=true` (the default) makes sign-up ask people to confirm they are
18 or older and agree to the Terms. The auth server refuses new accounts without
that confirmation and stores when it was given, plus `TERMS_VERSION` when set.
Set it to `false` if your instance welcomes younger people and you handle their
accounts yourself.

The auth server also serves the web app at `/web`. Its image builds the app
from the same commit, so the web app always matches the servers. Building the
image compiles the web app too, which takes several minutes the first time. It uses the
production relay unless `COMMY_RELAY_URLS` names another one; a staging site
sets it to its staging relay so browsers meet the test builds there. The
page only lets the web app reach the relays it was built with, set by the
`COMMY_WEB_RELAYS` build argument (the commy.chat production and staging relays
unless you change it), so build the auth image with your own relay listed. Phones
are sent to `COMMY_DOWNLOAD_URL` instead, since the web app is made for
computers. Running auth from source, build the app into `auth/web` with
`COMMY_WEB_OUT=auth/web COMMY_WEB_BASE=/web/ node apps/web/build.mjs`.
Run `docker compose up -d` after any `.env` change.

## GIF search and Twitch

Signed in apps search GIFs and stickers (KLIPY) and games (IGDB, which uses a Twitch
application) through your account server. The keys stay in your `.env`: apps
only ever get results, so your users need no keys of their own and nothing
worth extracting ships in the app. The GIF and sticker files and game covers load through
the server as well (`/api/auth/commy/media`), so apps talk only to their
account server and KLIPY and IGDB never see your users' addresses. That route
needs a signed in app and fetches only from `static.klipy.com`,
`images.igdb.com`, the GIPHY image hosts (`media*.giphy.com`,
`i.giphy.com`) and emoji.gg's emoji images (`cdn3.emoji.gg/emojis/`), so it
is not an open proxy; it holds up to 64 MB of recent images in memory. Budget
for the image traffic: a chat GIF is usually 1 to 3 MB. The discovery document lists what is set up
under `features`, and the app hides a search your server does not offer
(GIF button, game suggestions) unless the user adds a key of their own.

Emoji search (`/api/auth/commy/emojis/search`, used when adding server emojis
and stickers) needs no key. The server downloads emoji.gg's public catalog
(about 2 MB) on the first search, keeps it in memory for six hours, leaves out
the adult category and searches it locally, so emoji.gg sees only your
server, never your users.

1. **Twitch app** (sign-in and game search). Sign in at
   https://dev.twitch.tv/console/apps (Twitch asks you to turn on two-factor
   sign-in first) and choose Register Your Application:
   - Name: anything unique, such as your instance name
   - OAuth Redirect URLs: `https://<DOMAIN>/api/auth/callback/twitch`
     (add one per hostname, for example a staging copy, with Add)
   - Category: Website Integration
   - Client Type: Confidential

   Open Manage, copy the Client ID, press New Secret and copy the secret.
2. **KLIPY key** (GIFs and stickers). Sign in at https://partner.klipy.com/api-keys, choose
   Add Platform, then Create API Key, and copy it. Test keys are rate limited;
   use Request Production in the key menu before opening to the public.
3. Fill in `deploy/.env`:

   ```sh
   TWITCH_CLIENT_ID=<client id>
   TWITCH_CLIENT_SECRET=<client secret>
   KLIPY_API_KEY=<klipy key>
   ```

   Leave `IGDB_CLIENT_ID` and `IGDB_CLIENT_SECRET` blank: game search reuses
   the Twitch app. Set them only to use a separate Twitch app for IGDB, for
   example to offer game search without Twitch sign-in.
4. Run `docker compose up -d`, then check the start of the auth log with
   `docker compose logs auth | head`. It prints one line such as
   `[auth] google=off twitch=on email=on turnstile=on gifs=on games=on (twitch app) doorbell=on redis=on signup=on`
   and a warning naming any half-filled pair, such as a client id without its
   secret. `https://<DOMAIN>/.well-known/commy-auth.json` should show
   `"features":{"gifs":true,"games":true}`.

Apps already signed in pick up a change the next time they start. Leaving a
value blank turns that part off cleanly: the search answers 404 ("not set up on
this account server") and the app hides it. Search terms are forwarded to
KLIPY or IGDB and never logged or stored; failed upstream calls are logged
with the key masked.

## Pointing the desktop app at your server

The app reads `https://<DOMAIN>/.well-known/commy-auth.json`, which lists the
API base, the enabled providers and the device sign-in endpoints. Set the
account server in the app to `https://<DOMAIN>` (or launch it with
`COMMY_AUTH_URL=https://<DOMAIN>`).

Sign-in uses the OAuth device flow (RFC 8628): the app shows a short code and
opens `https://<DOMAIN>/device`, you approve it in the browser, and the app
receives a bearer token. The approval page warns when the request came from a
different network than the browser approving it, the usual sign of someone
phishing an approval.

To link its iroh node id, the app asks `POST /api/auth/commy/devices/challenge`
for a challenge, signs the returned `message` with its node secret key
(ed25519), and sends `nodeId`, `challenge`, the hex `signature` and its `kind`
(`desktop`, `android`, `ios` or `browser`) to
`POST /api/auth/commy/devices/register`. Only the holder of a node key can link
that node id, and the message names the server URL, so a signature for one
server cannot be replayed on another. The account page names each device by its
kind only, never by the computer's or phone's own name.

## Invite links

The app turns a server invite into a short link on its account server,
`https://<DOMAIN>/i/<CODE>#<KEY>`. The page there shows the server name and
opens the app with `commy://i/<DOMAIN>/<CODE>#<KEY>`, so the code is always
resolved on the server that issued it. People can also paste the link into Add
a Server.

The app seals the invite with `<KEY>` (AES-256-GCM) before sending it, and the
key only travels in the link's `#` fragment, which browsers and the app never
send to a server. The account server stores the code, the sealed invite and
its expiry, so it cannot tell which Commy server an invite opens, what it is
called, or who shared it. The invite page opens the sealed invite in the
visitor's browser to show the server name. Links made by older app versions
have no key; they keep working until they expire, and the server no longer
accepts new ones.

- Whoever creates a link picks when it expires: in 1 hour, 1 day, 7 days or
  30 days. On a server its owner marked public, the app also offers links
  that never expire; the account server keeps those, only for signed in
  apps and with the account that made each one,
  up to `INVITES_MAX_PERMANENT` of them (20000 by default). The app seals the
  expiry inside the invite as well, so a row kept past its expiry still will
  not open. Creating links is limited to 30 per hour per IP; set
  `INVITES_REQUIRE_ACCOUNT=true` to only allow signed in apps.
- Someone who can manage a server can pick a custom name instead of a random
  code, like `https://<DOMAIN>/i/pixel-pioneers#<KEY>`. Custom names need a
  signed in app, are first come first served, and each account holds up to 10.
  They still carry a short key, so the account server cannot tell which server
  a name opens.
- A server can set an invite background. The app seals the image with the
  link's key and sends it with the link (only from a signed in app), so the
  account server stores it as unreadable bytes next to the code and drops it
  when the link expires or is revoked.
- Each link also gets a revoke secret that only the server's members hold; the
  account server keeps a SHA-256 hash of it. Server Settings > Invites lists a
  server's active links, and its managers can revoke any of them from there.
- The app warns before joining from a link whose server is not the account
  server it is set to, since anyone can run a Commy server.
- Inside the seal is what any Commy invite contains: the server id and name,
  and the network addresses of the member who created it. Only people with the
  link can read it.

## Message doorbell

Commy messages travel only between members' devices, so a message sent while
its recipient is offline waits on the devices that hold it (the sender's, and
those of members who were online when it was sent) until one of them and the
recipient are online at the same time. The doorbell closes that gap without carrying any message:
the sender's app rings the recipient's doorbell on the recipient's account
server. When the recipient's app is running it hears the ring, shows the
messages as on their way and fetches them from its peers directly once one of
them has the messages.

Each app picks a random key for every Commy server it is in and shares it only
with that server's members, peer to peer. From the key both sides derive a
token that changes every day and a blinded id for each message, so the account
server only ever sees random values:

- `POST /api/auth/commy/doorbell/ring` with `{ token, ids }` stores up to 50
  blinded ids for one token. An empty list is a hello: it wakes an app that is
  listening right now and is never stored.
- `POST /api/auth/commy/doorbell/take` with `{ token, wait }` returns and
  deletes the ids stored for one token, waiting up to 25 seconds for a ring.
  Apps keep one take open per Commy server.

Neither needs a session, and every request carries exactly one token, so no
request ties two tokens together.

- **What it stores:** random tokens and blinded ids with the time they
  arrived, at most 1000 per token and 200,000 in all (rings beyond that are
  refused until there is room). A take deletes what it returns, and an hourly
  sweep deletes anything older than 14 days.
- **Where:** in the stack's Redis (`REDIS_URL`, set by `docker-compose.yml`),
  as one sorted set per token. Rings are taken in one atomic step and fanned
  out over Redis pub/sub, so a take waiting on one auth instance wakes from a
  ring on another. Without `REDIS_URL` the auth server keeps rings in its
  `doorbellRing` table instead, which it creates when it starts; see
  [Redis](#redis) below.
- **Setting it up:** nothing to do. It is on by default and `deploy/Caddyfile`
  keeps no access log. If you put your own proxy in front, leave
  `/api/auth/commy/doorbell/*` out of its access log, as `deploy/edge/Caddyfile`
  does.
- **What it never sees:** Commy server ids, accounts or sessions, message
  content, who sent or receives a message, or who is in which server. It
  stores no IP address or user agent; addresses are used in memory for rate
  limits only (300 rings and 600 takes per minute per IP), and the edge proxy
  never logs doorbell calls.
- **Turning it off:** set `DOORBELL=false` in `.env` and run
  `docker compose up -d`. The startup log then shows `doorbell=off`, the
  discovery document shows `"doorbell":false` under `features`, the endpoints
  answer 404, and messages for apps signed in to this server arrive only when
  sender and recipient are online together. Rings already stored stay until
  you delete them:
  `docker compose exec redis redis-cli --scan --pattern 'doorbell:*' | xargs docker compose exec -T redis redis-cli del`
  (or, without Redis,
  `docker compose exec postgres psql -U commy commy_auth -c 'delete from "doorbellRing"'`).

## Redis

The stack runs a small Redis (`redis:8-alpine`, 128 MB cap, reachable only
from the auth server) for the two kinds of state that are short-lived and hot:

- **Doorbell rings:** random tokens and blinded ids with their arrival time,
  as described above. Expiry: taken by an app or swept after 14 days.
- **Rate-limit counters:** one counter per caller and endpoint. Before a
  counter is written its key (IP address and path) is hashed with
  `BETTER_AUTH_SECRET`, so Redis holds a keyed hash and a number, never an
  address, and the counter expires with its window (at most one hour).
  Counters are shared by every auth instance and survive a restart.

Everything durable (accounts, sessions, linked devices, invite links, the
sealed server lists) stays in Postgres. Redis snapshots to its `redisdata`
volume once a minute, so rings survive a restart; losing the volume loses at
most undelivered rings, which the apps send again when both sides are online.

**Redis is optional.** To run without it, set `REDIS_URL=` (empty) in `.env`
and remove the `redis` service and the auth service's `depends_on: redis`
entry from `docker-compose.yml`. Rings then go to the `doorbellRing` table and
rate limits are counted in each auth process's memory, as before. The startup
log says which: `redis=on` or `redis=off`. The auth server does not wait for
Redis to start. If Redis is configured but unreachable, sign-in keeps working;
doorbell calls fail until it is back, rate limits are off meanwhile (the edge
proxy keeps its own), and `/healthz` reports `"redis":false`.

## Link safety list

The apps warn before opening a link from a message, and block sites that are
on a public list of phishing and malware domains. They check each link on the
device: the auth server only hands every app the whole list at
`/api/auth/commy/link-blocklist`, so no link or domain anyone opens is ever
sent to it or to anyone else.

- **Where the list comes from:** the auth server downloads the lists named in
  `LINK_BLOCKLIST_URLS` (comma-separated `https://` addresses of plain domain
  lists, hosts files or filter lists) at start and every 12 hours, merges them
  and serves the result with an `ETag`. A list that fails to download keeps its
  last good copy. Unset, it uses the
  [phishing-filter](https://gitlab.com/malware-filter/phishing-filter)
  (CC BY-SA 4.0) and
  [urlhaus-filter](https://gitlab.com/malware-filter/urlhaus-filter) (CC0)
  domain lists. `LINK_BLOCKLIST_URLS=off` turns it off.
- **How apps find it:** the discovery document lists it under
  `endpoints.linkBlocklist` and shows `"linkBlocklist":true` under `features`.
  The desktop and phone apps keep the last copy on the device and refresh it
  every 12 hours; the web app loads it when it opens.

## Sync service

The stack can run a sync service (`sync`, from `crates/commy-sync-server`) at
`wss://<DOMAIN>/sync`. It keeps ordered logs of entries that the apps seal
end to end before sending, and hands each new entry to every device following
that log. It cannot open an entry, and it never learns which account, Commy
server or channel a log belongs to.

- **How apps find it:** set `SYNC_URL=wss://<DOMAIN>/sync` in `.env`. The
  discovery document then lists it under `endpoints.sync` and shows
  `"sync":true` under `features`. Without `SYNC_URL` apps do not use it.
- **How a device gets in:** every log is named by a stream id that the apps
  derive, together with a write key and a read token, from a secret only its
  members hold. The service checks that the stream id matches the write key and
  read token it is shown, and that each new entry is signed by that write key.
  It takes no account, session or cookie.
- **What the apps keep there:** one log per account, sealed with the account's
  server list key, for the server list, read positions, saved messages and
  notification settings, so every signed-in device follows changes within
  seconds; and one log per pair of people per month for direct messages, so a
  DM reaches all of each person's devices. The apps still sync the server list
  through the account server too, so older versions keep working.
- **What it stores:** in the `commy_sync` database (created on first start in
  the stack's Postgres): for each log, its random stream id, the number of
  entries so far and the time of the last one; for each entry, its number,
  arrival time, a random retry nonce and the sealed bytes, padded to one of a
  few fixed sizes so lengths say little. For the logs of a Commy server, it
  also keeps one eraser key per log, registered by the server owner's app.
- **How long:** `SYNC_RETENTION_DAYS` (90 by default, `0` keeps everything).
  An hourly sweep deletes older entries, and a log with no entries left is
  forgotten.
- **Deleting a server:** when its owner deletes a Commy server, the owner's app
  erases every log of that server at once, keeping only the deletion notice so
  members who were away still learn of it. Every member holds a log's write
  key, so erasing takes a separate eraser key that only the owner's account can
  derive. The owner's app registers it the first time it opens each log (first
  come, first kept), and the service erases entries, or lets the key go when the
  server passes to a new owner, only for a request signed with that key in the
  last 10 minutes.
- **New server passes:** creating a server, channel or conversation starts new
  logs, and the service cannot tell whose they are. So each account can hold a
  small number of passes for new logs, handed out by the auth server: 30 at
  once, then 1 every 2 minutes, and none to a suspended account. The app blinds
  each pass before asking for it (RSA blind signatures, RFC 9474), so the auth
  server signs without seeing it and cannot match a pass the sync service later
  takes to the account it was given to. A pass counts for its week and the next
  one, once. Apps keep a few in hand, so getting one does not line up in time
  with spending it. The bundled stack turns this on: `SYNC_PASS_ISSUER` names
  the auth server whose passes the sync service takes, and its keys are read
  from `SYNC_PASS_KEYS_URL` every hour. `SYNC_PASSES_REQUIRED=true` refuses new
  logs without a pass; leave it off while older apps are in use.
- **What it never sees:** what an entry says, who wrote it, which account or
  Commy server a log belongs to, or which logs one person follows. It stores no
  IP address. Addresses are used in memory for rate limits only, under a keyed
  hash with a secret that changes on every restart. The edge proxy never logs
  `/sync`.
- **Waking phones through Commy:** the official phone apps only accept
  wake-ups sent with Commy's push keys. Set `SYNC_PUSH_VIA=https://commy.chat`
  and your sync service asks commy.chat to send them, signed with your server
  key. Only the push token and sealed previews go there. A new server can send
  500 wake-ups a day to at most 25 new phones; that grows to 5,000 after a
  week and 50,000 after a month with a clean record. A server that keeps
  sending far past its cap is cut off.
- **Waking phones (optional):** with `FCM_SERVICE_ACCOUNT` set to a Firebase
  service account key (the JSON, or its base64), the service can wake the
  Android app with an empty push when something new arrives. With `APNS_KEY`
  (an Apple push key, the .p8 text or its base64), `APNS_KEY_ID` and
  `APNS_TEAM_ID` set, it does the same for iPhones through Apple: the push
  shows a fixed "New messages in Commy" line and carries nothing else readable. A phone registers
  short-lived wake tags (`POST /sync/wake/register`), each derived from a log's
  secret, the person it wakes and the day, so a tag cannot be tied to a stream
  id and changes daily. A device that writes to a log rings its members' tags
  (`POST /sync/wake/ring`) in a separate request. The service then sends one
  push with no content to each phone registered on those tags, at most one
  every 15 seconds per phone; rings inside that window are folded into one
  push sent when it ends. Google keeps an undelivered push for up to an hour
  and only the newest one per phone. It stores each tag with the push token and the
  last day it is valid (2 days ahead at most), and drops tokens Google reports
  as gone. A phone drops tags it no longer wants (`POST /sync/wake/forget`),
  for example after muting a server. Server messages ring tags shared by the
  members who want every message, @everyone or a role, split into groups of a
  few members each, plus a tag for each person named. It keeps no record of who
  rang, but an operator watching live traffic could pair the address that rang
  with the phones it woke. Without the key, `GET /sync/wake` answers 404 and
  apps do not register.
- **Pictures:** avatars, banners, server icons and banners, emoji, stickers,
  soundboard sounds and link preview pictures (up to 1 MB each) are kept so
  they load while whoever shared them is offline. An app seals each picture
  with a key derived from its content hash, which only appears inside the
  sealed logs, and stores it under an id derived the same way
  (`PUT`/`GET /sync/pictures/<id>`). Sizes are rounded up to 16 KB, 64 KB,
  256 KB or 1 MB. A picture nobody fetched or stored for the retention period
  is removed. The service cannot open a picture or tell whose it is; someone
  who already holds the exact same file could check whether it is stored.
  Files, voice messages and videos stay peer to peer.
- **First messages:** a first message, friend request, group invite or
  report to someone who does not follow a conversation with the sender yet is
  left in that person's inbox log on a server both are in. The inbox is named
  from the server's key, so the service cannot tell whose it is, and each
  entry is sealed to the recipient alone with a one-time key. Other members of
  that server could count what arrives in an inbox but cannot read it or tell
  who sent it.
- **Live signals:** who is online, typing, in a voice channel, sharing a screen
  or a camera reaches the other members' open connections on the same log and
  is never stored. Each signal is sealed like a log entry, signed with the
  log's write key and at most 4 KB. Apps send a presence beat every 5 minutes
  and members heard this way stay shown online for 11 minutes. Signals have
  their own allowance per address (60 at once, then 2 a second) and count
  toward the daily byte limit.
- **Last word:** an app can leave one sealed signal per open log, its "gone
  offline" note, which the service keeps in memory only and passes to the other
  open connections if that connection drops without closing the log, so an app
  that crashes or is killed shows offline at once. It is never stored and is
  forgotten when the log is closed or the connection ends.
- **Setting it up:** `docker compose up -d sync`, then add `SYNC_URL` and
  recreate auth: `docker compose up -d --no-deps auth`. The service answers
  `GET /sync/healthz`. It logs only totals (connections, live logs, opens,
  appends, stored pictures and live signals per 10 minutes, and wake-ups when
  they are on).
- **Syncing one community:** a Commy server's owner can move that server's
  logs to a sync service they run, in Server Settings > Sync Server.
  [Run a sync host](#run-a-sync-host) sets one up on its own domain; accounts
  stay on the members' account server. Before moving,
  the owner's app registers the server's eraser keys on the new service,
  refusing a service too old to erase or one where someone else already holds
  a key. It then leaves a note about the move on the old service, records the
  new address in the owner's account log, and copies the server's setup to the
  new service. The owner's desktop app also copies the last 1,000 messages per
  channel. Every member's app follows the note and records the new address in
  its own account log. Invites made after the move carry the new address
  inside the sealed invite. The account log, direct messages, pictures and
  phone wake-ups stay with each member's account server, so this service needs
  no push keys and sees only that community's logs. Copies left on the old
  service expire with its retention period.
- **Reports and your abuse contact:** set `SYNC_ABUSE_CONTACT` to an email
  address or an `https://` page where people can reach you about content you
  store, and `SYNC_OPERATOR_NAME` to the name apps show for you (by default
  `COMMY_INSTANCE_NAME`). `GET /sync/about` publishes both. When someone reports
  a person or messages in a community on your service, their app sends the
  report to the community's owner and moderators and to you. Your copy carries the community's
  id and name, the owner, reporter and reported person, the reason and note,
  up to 10 messages the reporter picked, as their app showed them (sealed to
  your report key once you set one, see Sealed reports below), and the stream ids of that community's logs. The service cannot check
  that those messages are real: it only ever holds sealed entries. Reports are
  kept in the `commy_sync` database, at most 5 a reporter's address per 10
  minutes and 5,000 open at once; settled reports are removed after 180 days.
  With `SMTP_HOST` (or `SMTP_URL`) and `EMAIL_FROM` set, as for the auth server,
  each report is also emailed to `SYNC_ABUSE_CONTACT` when it is an email
  address. Read and act on them from the server:

  ```sh
  docker compose exec sync commy-sync reports          # open reports
  docker compose exec sync commy-sync show <report>    # one report in full
  docker compose exec sync commy-sync drop <report>    # remove that community
  docker compose exec sync commy-sync dismiss <report> # close it, no action
  ```

  `drop` deletes every stored entry of the logs the report listed and refuses
  them from then on (running services stop within a minute), so that community
  can no longer sync through your service. Other communities are untouched.
  Accounts stay with their account server, so a report about an account itself
  goes to that account server's operator. Blocking a person works on the
  reporter's own devices and needs nothing from any server.

  When the reported person's account lives on your own account server, `show`
  (or `open`, for a sealed report) ends with the command that suspends it. Suspending signs the account out on
  every device, refuses new sign-ins with a note that names
  `COMMY_ABUSE_CONTACT`, and hides its Discover listings and invite links until
  you lift it:

  ```sh
  docker compose exec auth node src/suspension-cli.js find <commy id|email>
  docker compose exec auth node src/suspension-cli.js suspend <commy id|email> "<reason>"
  docker compose exec auth node src/suspension-cli.js lift <commy id|email>
  docker compose exec auth node src/suspension-cli.js list
  ```

  The account server learns which Commy id an account uses when its app asks
  for a home card, which every app does after signing in and again each week.
  A Commy id claimed by more than one account suspends all of them.

  **Sealed reports.** Make a report key once with
  `docker compose run --rm --no-deps sync commy-sync report-key`. Put the
  `SYNC_REPORT_KEY=` line it prints in `.env` and restart the sync service,
  and save the `commy-report-secret1.` line on your own computer, not on the
  server: it is shown only once. From then on apps seal everything in a report
  except the community id, the reason, the time and the log ids, so the
  database, backups, `show` and the report email hold nothing else, and `drop`
  and `dismiss` work as before. Open a sealed report on the admin page by
  pasting the secret line into its box (it is used for that page only and not
  kept), or pipe it in from your computer:

  ```sh
  ssh <server> 'cd <stack> && docker compose exec -T sync commy-sync open <report>' < report-secret.txt
  ```

  Apps from before sealed reports keep sending plain reports, and those are
  still taken. Keep the old secret line if you ever make a new key, since
  reports sealed before the change only open with it.

## iroh relay

The stack runs its own [iroh](https://iroh.computer) relay. It answers at
`https://<DOMAIN>/relay` on port 443, like the [sync host](#run-a-sync-host)
bundle, and at `https://relay.<DOMAIN>:8443`. Apps use only this relay while it
answers, which keeps them reachable from the web app. If it stays out of reach
for 30 seconds, or turns the app away, apps add n0's public relays as a
fallback. Relays help peers
find each other and carry traffic only when a direct connection is impossible,
always end to end encrypted.

- **Communities on your sync service:** the sync service tells apps to use
  this relay for voice in the communities it holds (`SYNC_RELAY_URL`,
  `https://<DOMAIN>` by default), so members signed in to other account
  servers use your relay there too. If it does not answer, voice in those
  communities pauses (the app says so). With `SYNC_RELAY_FALLBACK=public`,
  voice moves to the free public relays instead until yours answers again.
  Commy's relay is never used for your communities. Members whose account is
  on another server get in with that server's relay ticket (see below), so
  the access check can stay on `enforce`.
- **Members from other account servers:** each account server signs a relay
  ticket for every device linked to it, and apps hand it to their relays and
  community relays (never to n0's). `relay-proxy` passes it to
  `relay-access`, which asks your auth to check the signature against that
  server's published key and refuses servers on your server blocklist. Tickets
  last 30 days. `RELAY_OTHER_HOMES` is `any` by default, `none` admits only
  your own accounts, or a list such as `friends.example.org,club.example.net`
  admits only those servers. `RELAY_DEVICES_PER_HOME` (200) caps how many
  devices one other server can bring each day, and
  `RELAY_OTHER_HOME_DEVICES` (5000) caps all of them together. `access.json`
  counts the day's `guests` and `guestHomes`.
- **DNS:** an A record for `relay.<DOMAIN>`, DNS only (not proxied) in
  Cloudflare, plus an AAAA record if the server has IPv6. Open `8443/tcp`
  (relay over HTTPS, certificate via port 80) and `7842/udp` (address
  discovery), over IPv6 too. `<DOMAIN>` itself also needs DNS only for address
  discovery to work there. The shared relay in `docker-compose.relay.yml`
  runs on an IPv6 network so apps on IPv6-only networks get address discovery.
- **Address discovery:** apps ask the relay on `7842/udp` which public address
  their packets come from, so two apps behind home routers can connect
  directly instead of through the relay. The relay reuses Caddy's certificate
  for `RELAY_DOMAIN` (read only, restarting when Caddy renews it) and runs
  without address discovery until that certificate exists. Apps that reach it
  at `https://<DOMAIN>/relay` only get address discovery with
  `RELAY_DOMAIN=<DOMAIN>`; otherwise they still relay, but connect directly
  less often. Apps built with `COMMY_RELAY_QAD_PORT` set ask another port,
  which test builds use for the staging relay on `7843/udp`.
- **Admin page:** with `SYNC_ADMIN_PASSWORD` set (16 characters or more), the
  sync service's admin page listens on `127.0.0.1:8790`
  (`SYNC_ADMIN_HOST_PORT`) and shows whether the relay answers. Open it through
  an SSH tunnel as for the [sync host](#run-a-sync-host).
- **Bandwidth budget:** `relay-meter` adds up relayed bytes each month (UTC).
  At `RELAY_WARN_PERCENT` of `RELAY_MONTHLY_LIMIT_GB` it posts to
  `ALERT_WEBHOOK_URL`; at `RELAY_PAUSE_PERCENT` it stops the relay until the
  1st, and apps move to the fallback relays on their own. Set the limit below
  your VPS plan's allowance to leave room for the website.
- **Usage so far:** `docker compose exec relay-meter cat /data/usage.json`.
- **Pause or resume by hand:** `docker compose exec relay-meter touch /flags/relay-paused`
  stops the relay until you delete that file; the meter only clears pauses it set.
- **Several environments on one server:** run one shared relay with
  `docker-compose.relay.yml`; the per environment stacks leave the relay out.
  [DEPLOYING.md](DEPLOYING.md) has the commands.
- **Apps:** `COMMY_RELAY_URLS=https://relay.example.org:8443` points a build at
  another relay, `none` uses only n0's.
- **Commy servers on one VPS:** the per environment stacks announce no relay,
  and members from other account servers use the shared relay with their
  relay ticket ([DEPLOYING.md](DEPLOYING.md)).

The relay must run the same iroh version as the app (`IROH_RELAY_VERSION` in
`relay/Dockerfile`), so the two are upgraded together.

## What the operator can see

Voice, video, screen shares and files go straight between apps and never
reach this stack. Messages reach the sync service only sealed end to end. The
auth database holds:

- accounts: email, display name, avatar URL, password hash (scrypt)
- Google sign-ins: provider account id, with OAuth tokens encrypted at rest
- sessions: token and expiry only (IP address and user agent are not stored)
- linked devices: iroh node id, first and last link time (no device or
  computer name; apps no longer send one and older names are dropped at startup)
- invite links: the code, the sealed invite (unreadable without the link),
  creator account if the app was signed in, expiry, a hash of its revoke
  secret, and the sealed invite background if the server set one
- server directory listings: the invite code, server name, description,
  category, a rounded member count, and the account that listed it. A listing
  also carries its invite link's key so anyone browsing can join, which means
  the operator can open that one invite too
- each account's sealed server list (`vaultItem`): bytes sealed with a key
  only that account's devices hold, plus a version and the last change time.
  The operator can see its size, not which servers are in it
- the relay: IP addresses and node ids of connected apps while they are
  connected, and monthly byte totals; relayed traffic is encrypted end to end
- short-lived rows for verification, device sign-in codes, and a keyed hash
  of the requesting network (deleted after 15 minutes, never the raw IP)

Emails, display names, avatar URLs, session tokens, provider account ids and
ID tokens, linked node ids, passkey names, device sign-in codes and
verification values are encrypted in the database with AES-256-GCM under a
key derived from `BETTER_AUTH_SECRET`. Columns the server looks rows up by
(email, session token, provider account id, node id, device code) use a
deterministic nonce, so equal values encrypt to the same bytes and nothing
else about them shows. Email links (sign-in, password reset, two-step
challenges) are stored only as hashes. A database dump or a copy of `pgdata`
without the `.env` therefore holds no readable account data. The operator
who holds the `.env` can still read it all. Rows written by an older auth
server stay readable to the new one and are encrypted ten minutes after it
starts, once the container it replaced has stopped.

The sync service database (`commy_sync`) holds random stream ids, entry
numbers, times, retry nonces and sealed, padded entries, sealed pictures under
random-looking ids with the day they were last used, plus wake tags with push
tokens when wake-ups are on. The operator can see how many logs exist and
how busy each one is, not whose they are or what they say. With wake-ups on,
the operator can also see how many tags a phone has registered and when they
are rung, not which logs or people they stand for.
It also holds the reports people send. Without a report key these are in
plain text, with the names and account ids of the people involved and the
messages the reporter chose to include, because the reporter's app opens them
before sending. With `SYNC_REPORT_KEY` set, all of that is sealed to the key
and the database keeps only the community id, reason, time and log ids.

Redis holds the message doorbell (random tokens and blinded message ids with
the time they arrived, deleted when an app takes them or after 14 days) and
rate-limit counters under keyed hashes of IP address and path, which expire
with their window. Without Redis the doorbell lives in the database and the
counters in memory. No IP address is written anywhere. The single server
Caddyfile writes no access logs. The shared edge proxy (`edge/`) writes JSON
access logs to `/var/log/commy-caddy`, except for invite pages, invite
lookups, doorbell calls and the sync service, which are never logged. The auth server logs no
emails, links or tokens.

## Abuse controls

To have your server shown in the apps' list of servers, sign the pledge and
apply as [LISTING.md](LISTING.md) describes. Set `COMMY_ABUSE_CONTACT` either
way: it is published in your discovery document.

- Rate limits per IP: sign-up 5 per 10 minutes, sign-in 10 per minute, magic
  links and password resets 5 per 10 minutes, device codes 10 per minute,
  device code lookups 30 per 10 minutes, doorbell rings 300 and takes 600 per
  minute. Counted in Redis when the
  stack has one, so they hold across restarts and auth instances.
- Sync service, per IP: 1,024 open connections, 20 new entries a second
  (bursts of 300), 30 new logs (bursts, then 1 every 2 minutes) and 64 MB of
  entries a day (`SYNC_CONNECTIONS_PER_ADDRESS`,
  `SYNC_DAILY_BYTES_PER_ADDRESS`); per connection, 3 new entries a second
  (bursts of 60); per log, 10 entries a second; 16 logs per connection; 12,000
  connections in all (`SYNC_MAX_CONNECTIONS`). A new log that comes with a
  new server pass counts against a looser 300 per IP (then 1 every 2 seconds)
  instead (see "New server passes"). Entries must be padded and at most 64 KB. Wake registrations
  and rings share 1 a second per IP (bursts of 120), 16 phones per tag and 8
  tags per ring.
- Optional Turnstile bot check and `ALLOW_SIGNUP=false` (see above).
- Device codes expire after 10 minutes and must be approved by a signed-in user.
- The auth server counts a visitor by the address in `X-Forwarded-For` only
  when the connection comes from a trusted proxy (`TRUSTED_PROXIES`, by
  default private and loopback networks, which covers the bundled Caddy), and
  by the connection's own address otherwise. If your proxy reaches the auth
  server from a public address, list it in `TRUSTED_PROXIES`.
- Behind another proxy or CDN (for example Cloudflare), rate limits only see
  the real client IP if that proxy's address forwarding reaches Caddy.

## Operations

```bash
docker compose ps                                   # health of every service
git pull && docker compose up -d --build         # update to the latest release
docker compose exec postgres pg_dump -U commy commy_auth > backup.sql
docker compose exec -T postgres psql -U commy commy_auth < backup.sql
docker compose exec postgres pg_dump -U commy commy_sync > sync-backup.sql
```

To have the server update itself whenever GitHub publishes new images, or to run
dev, staging and prod side by side, see [DEPLOYING.md](DEPLOYING.md).

Volumes: `pgdata` holds accounts, `caddy_data` holds TLS certificates. Back up
`pgdata` and your `.env` separately: a backup is only readable together with
`BETTER_AUTH_SECRET`, so losing the secret loses every account.

To change `BETTER_AUTH_SECRET` or go back to an auth image from before
encryption at rest, decrypt the rows first with the current secret, then
switch. The new server encrypts them again under its own secret when it
starts. Changing the secret still signs everyone out and resets two-step
sign-in.

```bash
docker compose stop auth
docker compose run --rm --no-deps auth node src/open-sealed-rows.js
```

## Trying it locally

```bash
# deploy/.env with DOMAIN=localhost, ACME_EMAIL=you@example.org, both secrets, plus:
#   PUBLIC_URL=https://localhost:8443
#   HTTP_PORT=8080
#   HTTPS_PORT=8443
docker compose up -d --build
```

Caddy serves `localhost` with its own local certificate authority, so the
browser will warn until you trust it. Auth server unit tests run with
`cd ../auth && npm install && npm test`.

To work on the auth server itself, `docker compose -f auth/docker-compose.dev.yml up -d --build`
(from the repository root) runs it with Postgres, Redis, a mail catcher and
Prisma Studio, all reachable from this machine only: the auth server on
`http://localhost:3001` (start the desktop app with
`COMMY_AUTH_URL=http://localhost:3001`), verification and sign-in mail on
`http://localhost:8025`, the tables on `http://localhost:5555` and Redis on
port 6380.
