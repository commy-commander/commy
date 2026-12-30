import test from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { chromium, webkit } from "playwright";
import { serveUi } from "./serve.mjs";
import { PAGE_LOAD } from "./sweep.mjs";

const ENGINES = [
  ["Chromium", chromium, false],
  ["WebKit", webkit, existsSync(webkit.executablePath()) ? false : "WebKit is not installed here (npx playwright install webkit)"],
];
const MIXED_TEXT = "Race 12 \u{1F389} at 7 \u2764\uFE0F";

async function withApp(engine, check) {
  const ui = await serveUi();
  const browser = await engine.launch();
  try {
    const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
    await page.goto(`${ui.url}/index.html`, PAGE_LOAD);
    await page.waitForFunction(() => typeof state !== "undefined" && state.user && document.getElementById("startup").classList.contains("hidden"), null, PAGE_LOAD);
    await page.evaluate(async () => {
      await loadEmojiFont();
      const whole = new FontFace("Whole Twemoji", "url(fonts/commy-emoji.woff2)");
      document.fonts.add(await whole.load());
      const SIDE = 40;
      window.drawnWith = (text, family) => {
        const canvas = Object.assign(document.createElement("canvas"), { width: SIDE * 6, height: SIDE });
        const pen = canvas.getContext("2d", { willReadFrequently: true });
        pen.font = `24px ${family}`;
        pen.fillText(text, 4, 30);
        return { picture: canvas.toDataURL(), width: Math.round(pen.measureText(text).width) };
      };
      window.appFonts = () => getComputedStyle(document.body).fontFamily;
    });
    await check(page);
  } finally {
    await browser.close();
    await ui.close();
  }
}

for (const [name, engine, skip] of ENGINES) {
  test(`every emoji in the picker, in every skin tone, draws as one Twemoji picture in ${name}`, { skip }, async () => {
    await withApp(engine, async page => {
      const { count, wrong } = await page.evaluate(() => {
        const list = usableEmojiRows().flatMap(row => [row[0], ...(row[6] ? EMOJI_TONES.map((_, tone) => withSkinTone(row[0], row[6], tone + 1, EMOJI_TONES)) : [])]);
        const blank = drawnWith("", '"Whole Twemoji"').picture;
        const one = drawnWith("\u{1F600}", '"Whole Twemoji"').width;
        const inText = new Set(["\u00A9\uFE0F", "\u00AE\uFE0F", "\u2122\uFE0F"]);
        const wrong = list.filter(emoji => {
          if (inText.has(emoji)) return false;
          const twemoji = drawnWith(emoji, '"Whole Twemoji"');
          const app = drawnWith(emoji, appFonts());
          return twemoji.picture === blank || twemoji.width !== one || app.picture !== twemoji.picture;
        });
        return { count: list.length, wrong };
      });
      assert.ok(count > 3000, `only ${count} emoji checked`);
      assert.deepEqual(wrong, []);
    });
  });

  test(`digits and letters beside emoji keep the app's own font in ${name}`, { skip }, async () => {
    await withApp(engine, async page => {
      const { words, plain } = await page.evaluate(() => ({ words: drawnWith("Race 12 at #7 *", appFonts()), plain: drawnWith("Race 12 at #7 *", "Geist") }));
      assert.deepEqual(words, plain);
    });
  });
}

test("chat, channel names and the picker draw emoji from the bundled font", async () => {
  await withApp(chromium, async page => {
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("DOM.enable");
    await cdp.send("CSS.enable");
    await page.evaluate(text => {
      const body = renderMarkdown(text);
      body.id = "emoji-message";
      document.getElementById("messages").appendChild(body);
      const label = document.querySelector("#channel-list .channel-label");
      label.id = "emoji-channel";
      label.textContent = text;
      openEmojiPop(document.getElementById("channel-list"), () => {});
      const cell = [...document.querySelectorAll("#emoji-pop button")].find(button => button.textContent.trim() === "\u{1F1EE}\u{1F1F9}");
      cell.id = "emoji-pick";
    }, MIXED_TEXT);
    await page.evaluate(() => document.fonts.ready.then(() => new Promise(requestAnimationFrame)));
    const { root } = await cdp.send("DOM.getDocument");
    for (const selector of ["#emoji-message", "#emoji-channel", "#emoji-pick"]) {
      const { nodeId } = await cdp.send("DOM.querySelector", { nodeId: root.nodeId, selector });
      const { fonts } = await cdp.send("CSS.getPlatformFontsForNode", { nodeId });
      assert.ok(fonts.some(font => font.familyName === "Commy Emoji" && font.isCustomFont), `${selector}: ${JSON.stringify(fonts)}`);
      assert.ok(fonts.every(font => font.isCustomFont), `${selector}: ${JSON.stringify(fonts)}`);
    }
  });
});

for (const [name, engine, skip] of ENGINES) {
  test(`flags get a hairline in Day and none at Night in ${name}`, { skip }, async () => {
    await withApp(engine, async page => {
      await page.evaluate(() => {
        const flag = Object.assign(document.createElement("div"), { id: "flag-edge", textContent: "\u{1F1EF}\u{1F1F5}" });
        flag.style.cssText = "position:fixed;z-index:99999;inset:0 auto auto 0;width:120px;height:120px;background:#fff;font-size:72px;line-height:120px";
        document.body.append(flag);
      });
      const drawn = async theme => {
        await page.evaluate(value => { document.documentElement.dataset.theme = value; }, theme);
        await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
        const shot = (await page.locator("#flag-edge").screenshot({ animations: "disabled" })).toString("base64");
        return page.evaluate(async source => {
          const image = new Image();
          image.src = `data:image/png;base64,${source}`;
          await image.decode();
          const pen = Object.assign(document.createElement("canvas"), { width: image.width, height: image.height }).getContext("2d");
          pen.drawImage(image, 0, 0);
          const { data } = pen.getImageData(0, 0, image.width, image.height);
          let hairline = 0;
          for (let at = 0; at < data.length; at += 4) if (Math.abs(data[at] - 201) < 12 && Math.abs(data[at + 1] - 204) < 12 && Math.abs(data[at + 2] - 216) < 12) hairline += 1;
          return hairline;
        }, shot);
      };
      assert.ok(await drawn("light") > 60, "the Day flag has an edge");
      assert.ok(await drawn("dark") < 10, "the Night flag has none");
    });
  });
}
