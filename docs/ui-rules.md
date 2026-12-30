# UI rules

Read this before any change to `apps/desktop/ui`. These rules come from the Commy design guide 2.2 Touch first, accepted on 6 December 2026. Its section 16, Rules that are checked, is the one numbered list of rules; this page says how each one is checked here. Where this page and the guide disagree, the guide wins and this page gets fixed.

Phones come first. Most UI bugs are a desktop habit carried onto a touch screen: a small key, a control that only shows on hover, a floating menu, copy that says "click". Build the phone version as a touch screen from the start, then check the wider layouts.

The rules in machine-readable form are in `apps/desktop/ui/layout-tests/style-check/rules.json`. The style check reads that file, opens the browser build on all eight layouts in Night and Day, and reports every place a rule is broken.

## The guide's rules and their checks

| No. | Guide rule | Checks |
|---|---|---|
| 01 | Touch targets | `tap-target` |
| 02 | Touch, not hover | `hover-only`, `hover-needs-focus`, `desktop-words` |
| 03 | Phone patterns | `phone-sheets`, `phone-edges` (by eye) |
| 04 | Keyboard | `keyboard-cover` |
| 05 | Fit | `fits-screen`, `whole-words` |
| 06 | Four keys | `four-keys` |
| 07 | Reach | the feature journeys, not this check |
| 08 | Gestures | `gesture-button` (by eye) |
| 09 | Guide values only | `token-colours`, `no-yellow`, `emoji-face`, `one-main-key`, `picks-and-icons`, `plain-chat` (the last three by eye) |
| 10 | Readable | `text-size`, `contrast`, `colour-not-alone` (by eye) |
| 11 | Steady | `steady-hover`, `less-motion` |
| 12 | No network words | `network-words` |
| 13 | No flash | proposed in the guide, not checked yet |
| 14 | Works for everyone | `spoken-names`, `keyboard-reach`, `focus-ring`, `menu-keys`, `big-text` |

Rule 14 says everyone can use every screen with a screen reader, a keyboard or large text:

- Every control, dialog and menu has a spoken name that says what it does ("Mute", "Invite people"), never the icon's name.
- Everything you can click or tap can be reached with Tab, in reading order. A long list (channels, messages, people) is one stop for Tab, on the open row, and the arrow keys, Home and End move inside it.
- The focused thing shows a visible ring, 2 px `var(--focus)` with a 2 px gap, never removed without a replacement. A full-width row draws it just inside its edge, so the list can't cut it off. A style that clears an outline on a picked or open thing writes `outline: var(--ring, none)`, which keeps the focus ring.
- Menus open with Enter or Space, move with the arrow keys and close with Escape, and focus returns to what opened them.
- Text can grow to 200% (the desktop size setting, the phone's text size) with nothing cut, overlapped or lost. Rows grow, they don't clip.

The check measures all five.

Each rule in `rules.json` names its guide rule in `guide`, as `16 Rule NN`, and a unit test keeps that and this table in step.

## Run the check

```sh
cd apps/desktop/ui/layout-tests
npm ci
node style-check/run.mjs                      # every layout, about a minute and a half
node style-check/run.mjs --layout iphone,android
node style-check/run.mjs --rule tap-target,hover-only
node style-check/run.mjs --language others    # every language but English
```

Options: `--language` (codes such as `es`, or `others`; default English), `--screen` (some screens, by name from `style-check/screens.mjs`), `--jobs N` (layouts side by side, default 4), `--out DIR` (default `style-check/out`), `--no-css` (skip the stylesheet checks), `--strict` (exit 1 on anything new), `--record` (write the current findings as the known list).

The report is `style-check/out/report.md`, with `findings.json` beside it. In CI the summary goes to the job summary.

## The known list

`style-check/known.json` holds what was already broken when the check started. A finding on that list is reported but does not count as new. The list only shrinks: fix something and take its line out (the report lists which ones are now fixed); never add a line to make a new finding go away. Findings are grouped by element and layout, so a list of forty small emoji cells is one line with a count, and the count may only go down.

One group of lines is kept on purpose: white text on the default periwinkle (`--accent-strong`, Night #6273f8, about 3.9 to 1). The owner picked the Tonal 2.0 colour over a deeper default on 2026-12-28. High contrast swaps in the deeper fills (Night #5262ec, main key #5565ef to #4a59d6), which reach 4.5 to 1.

CI runs the check with `--strict` on every UI change: a finding that is not on the known list, or a screen the check could not open, fails the PR. Run it locally with `--strict` before pushing a screen change.

## Layouts

| Group | Layouts |
|---|---|
| phone | `iphone` 390 x 844, `android` 412 x 915 |
| touch | the phones plus `duo` 1108 x 720, `ipad` 834 x 1194, `androidTablet` 800 x 1280 |
| desktop | `desktop` 1440 x 900, `desktopNarrow` 940 x 700, `web` 1280 x 800 |

## Languages

Rules marked `perLanguage` in `rules.json` (`tap-target`, `fits-screen` and `whole-words`) also run in every other language, at night, on the layouts in `languageLayouts`. The rest do not depend on the words.

- Interface text goes in `scripts/locales/en.js` and in every other file beside it, in the same change. `node apps/desktop/tools/language-gaps.mjs` lists what each language still lacks; a missing line shows in English.
- Use `tn` for anything counted, and `numberText`, `durationText`, `agoText` and `listText` for numbers, times and lists. Never build a sentence by joining pieces: word order changes between languages.
- A new language is one file in `scripts/locales/` and one line in `LANGUAGES` in `scripts/i18n.js`. The picker, the web build and the checks find it from there.

## Rules the check measures

### `tap-target` Touch targets are 44 px or more

On every touch layout the area that answers a finger is at least 44 by 44 px. A part may look smaller; give it an invisible hit area. The check probes outward from the middle of each control and measures what really answers a tap, so a neighbour drawn on top counts against it. Inline links inside a sentence are exempt, and so is the name over a message, because the face beside it opens the same card.

### `hover-only` Nothing is hidden behind hover on touch

There is no hover on a phone or tablet. A control that is hidden at rest and only shown by a `:hover` rule can never be reached. Show it, or move the action into the hold sheet or a More menu.

### `hover-needs-focus` Hover reveals also reveal on keyboard focus

On desktop, a control revealed on hover is also revealed by `:focus-within` or `:focus-visible`, so it works from the keyboard.

### `phone-sheets` Phone menus and dialogs are sheets

On a phone a menu or dialog rises from the bottom edge, full width, or is a full screen page. Never a small box floating next to what was tapped.

### `desktop-words` Touch layouts speak touch

On a touch layout no text, label, title or placeholder says click, right-click, double-click, hover or press Enter, and no keyboard shortcut hint shows. Say tap, hold or swipe, or just say what happens.

### `four-keys` At most four keys in a tight row

A tight row of keys holds four at most; the rest go behind a More key. The phone tab bar holds four or five. Grids of picks (emoji, colours, avatars) are not rows of keys.

### `keyboard-cover` The keyboard never covers the field

With the keyboard up, the field being typed in is fully visible above it and nothing sits on it. The check raises a keyboard the size of each device's own: iOS layouts shrink the visible height, Android layouts shrink the window.

### `fits-screen` Nothing runs off the screen

The page never scrolls sideways and no control sits past the screen edge unless a list scrolls to it.

### `whole-words` Interface words are never cut

Commy's own words show in full: no key, title or label ends in dots, loses its last line or spills out of its key. Names people type may shorten. Most languages run longer than English, so give a label room to wrap onto a second line before you give it a fixed width.

### `network-words` No network words in the interface

No text, label or hint names how Commy connects: no iroh, P2P, QUIC, hostname, IP address or port. Say what happens for the person instead ("Connecting", "Can't reach this server"). What people type in messages is exempt.

The word relay (relays, relayed) is allowed in two places only, because people need a plain word for "not direct": the connection test in Diagnostics (`.conn-test`) and the call status line with the connection details it opens (`.vp-status`, `#conn-pop`). The places are listed in `relayAllowedIn` in `rules.json`. Anywhere else, such as a notice, it is a finding.

### `text-size` No text under 12 px

Nothing you read is under 12 px. Body text is 15 / 22, and 16 / 23 on phones.

### `emoji-face` Every font list starts with the emoji font

Every `font-family`, `font` and `--font*` value puts `"Commy Emoji"` first, and `"Commy Keycaps"` after a font that has digits, so every emoji is the same Twemoji drawing on every device. The check reads the stylesheets and also looks at the fonts the page really draws with, which catches fonts set from scripts.

### `contrast` Text reaches 4.5 to 1 in both themes

Text reaches 4.5 to 1 against what is drawn behind it, 3 to 1 for text 24 px and up or bold 19 px and up, in Night and Day. Text over pictures, video, avatars, server tiles and colours people pick themselves is skipped.

### `no-yellow` No yellow or amber

Amber is retired. Counts are periwinkle, a mention of you is orchid. Colours people choose themselves (roles, server tags, avatars) are exempt.

### `less-motion` Less motion stops every loop

When the device or the Reduced motion switch in Settings > Accessibility asks for less motion, nothing loops and every move cuts to its finished state. In a script, ask `lessMotion()` before moving something, and pass `behavior: scrollPace()` to a scroll. Never read the device setting on its own: that misses the switch. GIFs, animated emoji, avatars and server icons that people post hold their first frame and play only while hovered, focused or tapped: `still-pictures.js` does this for every `<img>`, so show such a picture in an `<img>`, never as a CSS background. Held pictures in messages and the GIF picker carry a small GIF tag. The Day pass of the check runs with the device setting on, the double-size pass with the switch on.

### `steady-hover` Hover and press never move the layout

A `:hover` or `:active` rule changes colour, fill or transform only, never size, margin, padding, border width or font. Keys squash with a transform and move nothing else.

### `spoken-names` Every control says its name

Every key, field, slider, picker, dialog, menu and picture that a screen reader stops at has a name in words. An icon key takes it from its `title` or `aria-label`. A slider or picker takes it from the words beside it with `aria-labelledby`. A dialog takes it from its heading. A picture that only decorates has `aria-hidden="true"`. The check reads the same accessibility tree a screen reader gets.

### `keyboard-reach` The keyboard reaches everything

Anything with a click handler is a `button`, a link, or takes focus itself. In a list of rows, call `holdReach(list)` before drawing it and `syncReach(list)` after, put `data-reach-list` on the list, and give small extras inside a row `data-reach-inner`. That makes the list one stop for Tab, adds the arrow keys, says each row's name and state, and keeps focus on the same row when the list is drawn again. The check looks for click handlers the keyboard never lands on.

### `focus-ring` The focused thing shows it

On desktop, the check puts focus on every control and compares it with how it looked before: outline, shadow, border and fill, on the control and the three boxes around it. A field may show the ring on the box around it. A picked or open thing keeps the ring too.

### `menu-keys` Menus and pop-ups work with the keyboard

Put `aria-haspopup` on whatever opens a menu, a sheet or a pop-up. `placeMenuAt`, `placeMenuBelow` and `placePopup` do the rest; anything that places itself calls `enterFloat(node)` once it shows and `leaveFloat()` once it is hidden. That puts the keyboard inside, gives menu items their roles, moves between them with the arrow keys, Home, End and the first letter, and hands focus back on Escape. Shift+F10 and the menu key open the same menu as a right click. The check presses Enter and then Escape on everything with `aria-haspopup` and follows the focus.

### `big-text` Text can double in size

On phones and tablets the app follows the device's text size, from 100% to 200%. On desktop, Settings > Accessibility has a size from 100% to 200%, and Ctrl or Cmd with +, - and 0 change it. From 125% on a touch screen `html` has `data-text="big"`, and the rules in `styles/big-text.css` let rows grow. Give a row `min-height`, not `height`. Titles and tab names stop at 125%, set with `--title-size`. The check opens each screen again at double size and reports text that is cut off, covers other text, spills out of its key or runs off the screen, when it did not at normal size.

### `token-colours` Colours come from tokens

Component CSS uses the variables in `styles/tokens.css` and `styles/studio-tonal.css`. A literal colour belongs in a token definition. The check counts literal colours per stylesheet; the count may only go down.

## Rules a person checks

Every UI pull request shows the phone layout first in its pictures, in Night and Day, and the reviewer checks these by eye.

### `gesture-button` Every gesture has a button

A swipe or hold is a shortcut. The same action has a button you can see. No swipe deletes or leaves without asking in words. Desktop has no gesture without a click.

### `one-main-key` One periwinkle main key per view, never red

One main key per view, in periwinkle. Red is only hang up (solid), stop and delete (soft red). Cancel next to a red action is a plain key.

### `phone-edges` Phone controls live where a thumb reaches

On a phone, controls sit where a thumb reaches: along the bottom and in the top right corner. Main controls are 48 to 56 px, list rows 56 px. The voice room has four keys: More, Speaker (or Deafen), Mic, Leave.

### `plain-chat` Chat stays plain

An ordinary message has no card, outline, shadow or tilt. On a phone the chat has no card at all: messages run edge to edge.

### `picks-and-icons` Picks are solid, icons are filled on keys

The chosen tile, card or row in a set is solid periwinkle with a white check; the current place keeps a soft fill, never a ring. Icons are Fluent UI System Icons, filled on keys, bars and tabs and on the thing you are on, regular in lists and menus.

### `colour-not-alone` Colour is never the only signal

LIVE has its word, idle is a crescent, offline is hollow, muted is grey with a slash, a count is a number.

## Adding a rule

Add it to the guide's section 16 first. Then add it to `rules.json` with an `id`, the group it applies to (`on`), the guide rule it comes from (`guide`, starting `16 Rule NN`), and `check` (`page`, `css` or `review`). Give it a section on this page with the id in backticks and add it to the table above: unit tests keep the two in step. A `page` rule gets its measurement in `style-check/page.mjs` and a case in the synthetic page in `style-check.test.mjs` that proves it fires.
