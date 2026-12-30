# Commy emoji font

Commy draws every emoji with [Twemoji](https://github.com/jdecked/twemoji), so an emoji looks the same on every device. `build.py` turns the Twemoji SVG files into one colour font.

```sh
git clone --depth 1 --branch v17.0.3 https://github.com/jdecked/twemoji
python3 -m venv venv && venv/bin/pip install -r requirements.txt
venv/bin/python build.py twemoji 17.0.3 out
cp out/commy-emoji.woff2 ../../ui/fonts/
```

Emoji that are mostly black (a black heart, a game controller) get a thin pale rim, so they still show in the Night theme. Flags get a grey hairline that only shows in the Day theme, so a white flag does not vanish on a light page: it is see-through in the font's first palette and grey in its second, and `font-palette` in `emoji-font.css` picks between them. People stay exactly as Twemoji draws them. It takes about a minute. The result is the same every time for the same Twemoji version.

When a new Twemoji version adds emoji:

1. Build the font and copy it over.
2. Raise `EMOJI_DRAWN_UP_TO` in `ui/scripts/app.js` to the newest emoji version Twemoji draws. The picker hides anything newer.
3. Add any new code points to `unicode-range` in `ui/styles/emoji-font.css`.
4. Change the version in `ui/fonts/commy-emoji-LICENSE.txt`.

`layout-tests/emoji-font.test.mjs` fails if the picker lists an emoji the font does not draw.

The artwork is licensed under CC-BY 4.0, so the credit in Settings and the README has to stay.

Font lists must not name `system-ui`, `ui-monospace` or `-apple-system`. When one of them appears anywhere in the list, WebKit draws every emoji that carries a variation selector, such as the red heart, from Apple's own set.
