# Commy in the browser

The web client runs the desktop UI (`apps/desktop/ui`) on a WebAssembly build
of the same Rust code the desktop app uses. It is a preview: sign in, open
your servers, chat in text channels, send files and voice messages, use direct
messages and group DMs, call people, join voice channels and invite people
to them, pick your mic and speakers (speakers where the browser lets a page
choose them), set your own volumes and each person's, test your mic, turn the
browser's noise, echo and mic level handling on or off, create servers,
arrange their channels, make and open invite links, manage roles, moderate
members, set the rules, tag the games a server features, delete or hand over
a server, and edit your profile (name, status, About Me, avatar, banner,
pronouns, a status that runs out and who sees your profile details), set server, channel and role pictures,
add custom emoji, stickers, emoticons and sounds, play the soundboard, plan
events and RSVP, post in forums, run stage channels (speakers, raised hands,
server mute and deafen), set voice channel statuses, set up onboarding
questions, AutoMod and the Activities switch, run activities in a voice
channel (Watch together with YouTube links or attached videos, and
Tic-tac-toe), export a server as a template,
report members to the server owner, set message reminders, and browse or list
servers in Discover. Invite links from another account server open in the
browser too: the page reads only that server's invite answers, which any site
may read. Video and screen sharing and direct video links in Watch together
still need the desktop app.

Pictures (avatars, server icons and banners, custom emoji) come from the sync
service's encrypted picture copies when it has them, and otherwise straight
from the member who shared them. A file or voice message sent from the browser
is served by that tab, so others can open it while the tab stays open.

Message, DM and friend notices use the browser's own notifications, following
the same notification settings as the desktop. The browser asks once for
permission, on your first click after your servers open, and shows notices
only while the tab is in the background. Clicking one opens that channel or DM.
Closing the tab while server messages are still waiting to be sent asks first,
because the browser only keeps them while the tab is open.

## How it fits together

- `src/` is the backend, compiled to `wasm32-unknown-unknown`. It answers the
  same commands the desktop backend answers (`list_servers`, `get_messages`,
  `send_message` and so on) with the same JSON, using `commy-core`,
  `commy-net` and `commy-view`.
- `ui/web-bridge.js` loads before the app's scripts and stands in for the
  desktop bridge, so `apps/desktop/ui/scripts/app.js` runs unchanged.
  `ui/web-commands.js` holds the answers for desktop-only commands.
- The page must be served from the same site as the account server, because
  it signs in with that site's session cookie and talks to `/api/auth`.
- A browser cannot open UDP sockets, so every connection goes through the
  relay. The relay only forwards encrypted traffic.
- Signing in opens your servers: a new browser gets your server list key
  from the copy your account server keeps for your account, locked with a key
  it hands only to your signed-in sessions. Every device that opens your
  list keeps that copy current. If the copy is not there yet, the browser keeps
  checking for it and asks your own signed-in devices, which show an Allow
  prompt with a short code. If neither turns up within 90 seconds, the browser
  says so and offers Try again and your recovery code (Settings, Commy Account
  on a device that has your servers). An account with no server list yet gets
  a new one from the browser, named after the account. Once open, it asks
  one of your own devices for a copy of each server; that request is signed with your
  account identity, so the account server alone cannot obtain messages.
  Missing history comes from other members through the usual catch-up.
- When the account server names a sync service (`endpoints.sync` in
  `/.well-known/commy-auth.json`, on the same site), the browser also follows
  the same end-to-end encrypted streams as the desktop app, through
  `commy-sync`'s client over the browser's WebSocket: your account log (server
  list and community keys) and each server's state and text channel streams.
  A server can then open from its owner's signed snapshot with none of your
  devices online, and messages you send are also added to the channel's
  stream. The stream keys come from your server list key and the community
  keys; the page's session is never sent to the sync service.
- Watch together plays Plex titles straight from the browser: the page talks
  to `plex.tv`, `clients.plex.tv` and each server's secure `*.plex.direct`
  addresses (including Plex's relay), which the page policy allows. A server
  that only answers over plain http on the home network can't be reached from
  the page. The Plex sign-in key is kept in this browser's local storage. It
  also travels in your account log, sealed end to end like the rest of it,
  so signing in to Plex on one device signs you in on your others; the
  account server and the sync service can't read it.
- Between visits the browser keeps a copy in IndexedDB (`commy-web-copy`):
  each server as it last saw it, how far it read each stream, and your account
  log. Every record is sealed with your server list key, so the copy opens only
  for your account. On the next visit your servers open from the copy and each
  stream picks up where it stopped, so only what changed is downloaded. A
  stream read on a different sync service starts over. Signing out, deleting
  the account, or opening the page signed out deletes the copy.

## Build

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --locked --version "$(cargo metadata --format-version 1 --locked | jq -r '.packages[] | select(.name == "wasm-bindgen") | .version')"
node apps/web/build.mjs
```

The bundle lands in `apps/web/dist`. The page loads its scripts, stylesheets,
fonts and WebAssembly from `assets/`, joined into a few files named after a
hash of their content, so a server can let browsers and caches keep everything
under `assets/` for a year and only revalidate the page itself. Scripts are
joined in page order, and a script that opens with `"use strict"` never shares
a file with one that does not. Build settings:

- `COMMY_WEB_RELAYS`: a comma-separated list of relays the page may use. The
  page's content security policy allows these relays in full. Any other relay,
  such as a public relay or a community's own, is reached only over a secure
  websocket and at its `/ping` timing check, which the browser needs before it
  can make that relay its home.
  The first one is the page's relay unless the site serving it says otherwise.
  Without it, `COMMY_DEFAULT_RELAY` or `https://relay.commy.chat:8443`.
- `COMMY_WEB_BASE`: the path the page is served under, such as `/web/`.
- `COMMY_WEB_OUT`: where to write the bundle.

The page names its relay in `<meta name="commy-relays">`. A site serving one
bundle for several environments rewrites that tag's `content` to pick the
relay, as long as the relay is one the bundle was built to allow.

## Tests

```sh
cargo test -p commy-web-client
node --test "apps/web/tests/**/*.test.mjs"
```
