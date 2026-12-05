# Plugins

A plugin is a helper on a person's own computer that talks to their Commy
app. It can do what that person can already do in the app, such as mute,
play a soundboard sound or join a voice channel. It never talks to a server
or to other people's apps, and it holds no keys.

The Stream Deck plugin in [`apps/streamdeck`](../../apps/streamdeck) is the
example. Any helper can use the same link.

## The local link

- **This computer only.** The app listens on `127.0.0.1`, port 47615. It is
  off until the person turns on **Stream Deck** in **Settings >
  Integrations**. That switch opens the link for every helper.
- **The person approves each helper.** The first time a helper connects, the
  app asks the person to allow it by name. Without that, nothing is
  answered.
- **A token after that.** Allowing a helper gives it a token. The helper
  sends the token each time it connects. Removing the helper in the app's
  settings ends the token, and the connection closes at its next request.
  The app remembers up to eight helpers.
- **Only this protocol.** A line that is not part of the protocol, such as a
  web page posting to the port, closes the connection with no answer.

## Connect

Each side sends one JSON object per line.

1. Send `{"type":"hello","version":1,"name":"My helper","token":"..."}`.
   Leave `token` out the first time.
2. With a known token the app answers `{"type":"ready","version":1}`.
   Without one it answers `{"type":"waiting"}` and asks the person. Allow
   sends `{"type":"paired","token":"..."}` and then `ready`. Anything else
   sends `{"type":"denied","reason":"declined"}` and closes.
3. Keep the token somewhere private to that person's account on the
   computer, and send it next time.

## What a helper can ask

| Send | Get back |
|---|---|
| `{"type":"status"}` | Mute, deafen, input mode, the voice channel, camera, sharing, volumes, devices, unread count and member counts |
| `{"type":"directory"}` | Servers with their text and voice channels, people whose volume can be set, and audio devices |
| `{"type":"list"}` | The soundboards |
| `{"type":"play","id":1,"server":"...","sound":"..."}` | `played`, or `failed` with a message |
| `{"type":"control","id":2,"control":{"action":"toggle_mute"}}` | `done` with the new status, or `failed` |

Control actions: `toggle_mute`, `toggle_deafen`, `talk` and `hold_mute` with
`down`, `toggle_input_mode`, `toggle_camera`, `toggle_stream`, `volume`,
`user_volume`, `device`, `join_voice`, `open_channel` and `open_app`. The
[Stream Deck plugin's notes](../../apps/streamdeck/README.md#how-it-talks-to-commy)
list every field.

## Rules for a plugin

- Ask for nothing the person did not start. A key press plays a sound. A
  timer should not.
- If your helper loses the app while it holds push to talk or push to mute,
  the app lets go. Do the same on your side.
- Poll `status` only while something on screen shows it, and about once a
  second at most.
- Do not send what you read from the app to another service.
- Say in your plugin's own description what it does and that it runs on the
  person's computer.

## What a plugin cannot do

It cannot read messages, act as a moderator, or do anything while the app is
closed. For that, build a [bot](first-bot.md).
