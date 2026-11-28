# How Commy works

## Where things live

```
apps/desktop            Tauri 2 desktop app
  src-tauri             Rust shell: commands, app state, network event loop
  ui                    Frontend (plain HTML, CSS and JavaScript)
apps/web                Browser build: the same UI on a WebAssembly backend
crates/commy-core       Domain model: servers, channels, messages,
                        permissions, replicated state (no I/O)
crates/commy-net        Peer to peer transport: invite tickets, gossip
                        protocol, node wrapper, blob transfer
crates/commy-view       The view models the UI renders, shared by both apps
crates/commy-audio      Voice processing: noise cancellation, mute gate,
                        voice activity detection, voice filters, Opus codec
crates/commy-media      Device I/O: microphone, playback mixing with jitter
                        buffers, screen and window capture
crates/commy-bot        Headless member that enforces auto moderation
crates/commy-privacy    Per-device keys for private conversations: device
                        lists, one-time keys and ratcheting sessions
crates/commy-sync       Sealed sync streams: key derivation, padding, wire
                        format and a native client
crates/commy-sync-server
                        Sync service that orders and fans out sealed
                        entries it cannot read
auth                    Account server: Better Auth, Postgres, Redis
deploy                  Self-hosting stack and deploy pipeline
```

## How it fits together

- Every running app is identified by an Ed25519 key. Connections between
  members are direct and encrypted; relays are only a fallback for people who
  cannot reach each other directly, never a place where content is stored.
- A Commy server is a gossip topic. Every change is an event broadcast to the
  topic and applied idempotently to each member's copy of the server state.
- Messages and server state also go through the sync service as sealed
  entries, so they reach members who were offline. The service orders and
  fans them out without being able to read them.
- Private conversations add a key for each device. Each account signs the
  list of its devices, and each device leaves one-time keys with the sync
  service. A device that wants to talk privately takes one key for each of
  the other person's devices, opens a ratcheting session with each, and puts
  one sealed copy per device inside the direct message. Older apps see a note
  to update in place of the message. A person who has never published a
  device list is on an older version, so messages to them go out the regular
  way. Once a device has seen someone's list, it keeps sealing for them even
  if the sync service later stops returning it. Until a device has read both its own
  setting and the other person's from the sync service, it holds messages
  rather than sending them plainly.
- When a device joins an account, an older device of the same account seals
  its private conversations for the new device in small parts and leaves them
  in a mailbox on the sync service that only the new device can open.
- A private backup uses a random backup key that only the person keeps. The
  backup stream and its seal both come from that key, so the sync service can
  neither read nor add to it. A full copy is written every 30 days and new
  messages every few hours, and a restore reads the stream and adds what is
  missing.
- In a private group each device has its own sender key that moves on with
  every message. It hands that key to every member device through the same
  per-device mailboxes, sealed with the session between the two devices, and
  makes a new one when someone leaves, when a device is removed, and every
  week. Apps that can't read it see a locked message.
- Invites are self-contained tickets. Short invite links store the ticket
  sealed with a key that only the link carries, so the account server cannot
  read it.
- Files, avatars, emoji and soundboard clips move as content-addressed blobs;
  chat messages carry only the hash.
- What the app keeps on disk (messages, direct messages, keys, the sign-in
  token, cached pictures) is encrypted with AES-256-GCM under a key that
  Windows (DPAPI) or the macOS Keychain holds for your user account. If that
  key is ever lost, the unreadable files are moved to an `unreadable` folder
  instead of being deleted, and a signed-in account can get its identity and
  server list back from another device signed in to it.
- Voice and screen shares use direct media connections between members. What
  the account server does hold is listed in
  [deploy/HOSTING.md](../deploy/HOSTING.md#what-the-operator-can-see).
