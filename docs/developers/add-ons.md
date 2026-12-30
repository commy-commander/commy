# Add-ons

An add-on is a Commy feature that a server turns on from the Store. Nothing
joins the server and no outside code runs: the feature already ships inside
the apps, and the server's setting decides whether its members see it.

Use an add-on when a feature only makes sense for some servers. Use a
[bot](first-bot.md) when something has to act in the server
on its own, such as answering commands or moderating.

## How it works

- Each add-on has a slug: lowercase letters, digits and dashes, up to 32
  characters, such as `tuner`.
- Turning one on or off is a signed server event,
  `AddonSet { server, addon, on }`. It is saved with the server and reaches
  every member's devices like any other server setting. Apps that do not know
  the event ignore it.
- Only someone with Add Bots or Manage Server can change it. A server can
  have up to 50 add-ons on.
- An add-on gets no key, no role and no account. It can see nothing a member
  of the server could not already see in their own app.

## List one in the Store

1. Add an entry to `STORE_ADDONS` in
   `apps/desktop/ui/scripts/bot-store.js`:

   ```js
   { slug: "tuner", name: "Tuner", category: "music", tint: "#2fd06a" }
   ```

   `category` is one of `STORE_CATEGORIES`.
2. Add its picture at `apps/desktop/ui/images/addons/<slug>.svg`.
3. Add its texts to every locale file: `store.<slug>.tagline`,
   `store.<slug>.about` and `store.<slug>.needs`. `needs` is shown under
   "What each person needs", so say what a member must have for it to work.

The Store then shows it in its category and under the Add-ons filter, with an
Add-on label and a Turn on or Turn off button for each server the person can
change.

## Show the feature only where it is on

In the apps' interface, every server view carries the slugs that are on:

```js
if (addonOn(state.currentServer, "tuner")) {
  showTunerTab();
}
```

In Rust, ask the server state:

```rust
if commy_core::addon::is_on(&state.server, "tuner") {
    // accept or build the feature's events
}
```

Check it on both sides. The interface check hides the feature, and the Rust
check keeps a changed app from using it on a server that has it off.

## Rules

- Say plainly on the Store page who made it and what each person needs.
- An add-on must not send anything about a server or its members to another
  service unless the page says so before it is turned on.
- Turning it off must put the server back as it was. Leave nothing switched
  on behind it.

## Spotify

The Spotify add-on puts a Spotify tab in Listen together. It never signs in
to Spotify and calls no Spotify API.

- A share is a `MediaWatch` with provider `spotify`, a `library` of `track`,
  `album`, `playlist`, `episode` or `show`, and the 22-character id from the
  link as its `item`. Its `note` carries a short subtitle and, when the
  starter adds one, their Jam link (`https://spotify.link/<code>` or
  `https://open.spotify.com/socialsession/<code>`).
- Music plays in each person's own Spotify app through Open in Spotify or Join
  the Jam. Nothing is streamed through Commy.
- The starter's app reads the title from the link only when Send link
  previews is on. Other people's apps load the cover only after they tap Show
  the cover.
- A share is refused where the add-on is off, and turning the add-on off ends
  a running one.

## Cosmo, the server pet

Cosmo is listed as an add-on, but it has no slug on the server. A server has
it when it has a pet, so `pet: true` in `STORE_ADDONS` makes the Store ask for
a look and a name and send the pet's own events instead of `AddonSet`. It needs
Manage Server. A server without a pet shows nothing about it, and Server
settings gets its Server Pet card only once a pet lives there.
