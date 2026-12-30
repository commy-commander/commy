import test, { after, before } from "node:test";
import assert from "node:assert/strict";
import { launchBrowser } from "./browser.mjs";
import { serveUi } from "./serve.mjs";

const SIZES = { desktop: { width: 1280, height: 900 }, iphone: { width: 390, height: 844 } };

let ui;
let browser;

before(async () => {
  ui = await serveUi();
  browser = await launchBrowser();
});

after(async () => {
  await browser?.close();
  await ui?.close();
});

async function openChat(viewport) {
  const page = await browser.newPage({ viewport, hasTouch: viewport.width < 700, isMobile: viewport.width < 700 });
  await page.route("https://**", route => route.abort());
  await page.goto(`${ui.url}/index.html`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(() => {
    const drawn = (width, height, hue) => {
      const canvas = document.createElement("canvas");
      canvas.width = width;
      canvas.height = height;
      const paint = canvas.getContext("2d");
      paint.fillStyle = `hsl(${hue}, 60%, 50%)`;
      paint.fillRect(0, 0, width, height);
      return canvas.toDataURL("image/png");
    };
    const original = window.loadImagePreview;
    window.arrive = {};
    window.loadImagePreview = (att, clicked) => {
      if (att.blob === "gone") return Promise.reject(new Error("nobody who has it is online"));
      if (!att.blob.startsWith("sent-")) return original(att, clicked);
      return new Promise(resolve => { window.arrive[att.blob] = () => resolve(drawn(320, 180, 200)); });
    };
    window.picture = (url, blob, extra = {}) => ({ url, site: "", title: "", description: "", image: { blob, provider: null, mime: "image/jpeg", size_bytes: 900, width: 1600, height: 900, first_frame_only: false, ...extra } });
    window.show = (content, previews) => {
      const list = document.createElement("div");
      list.id = "sent-list";
      list.style.cssText = "position: fixed; inset: 0; overflow: auto; z-index: 99999; background: var(--bg-primary)";
      const message = { id: "m1", author_id: state.user.id, author_name: "Juno", content, created_at: new Date().toISOString(), reactions: [], attachments: [], embeds: true, previews };
      const row = buildMessageRow(message, false);
      list.appendChild(row);
      document.body.appendChild(list);
    };
  });
  return page;
}

const boxOf = (page, selector) => page.locator(selector).first().boundingBox();

for (const [name, size] of Object.entries(SIZES)) {
  test(`a picture the sender attached opens on its own and holds its place while it loads (${name})`, async () => {
    const page = await openChat(size);
    await page.evaluate(() => show("https://i.example.org/cat.jpg", [picture("https://i.example.org/cat.jpg", "sent-1")]));
    assert.equal(await page.locator("#sent-list .image-gate").count(), 0);
    const waiting = await boxOf(page, "#sent-list .chat-image");
    await page.evaluate(() => arrive["sent-1"]());
    await page.waitForFunction(() => document.querySelector("#sent-list .chat-image").naturalWidth > 0);
    const loaded = await boxOf(page, "#sent-list .chat-image");
    assert.ok(loaded.x + loaded.width <= size.width, `the picture runs off the screen: ${JSON.stringify(loaded)}`);
    assert.ok(loaded.width > 200 && Math.abs(loaded.width / loaded.height - 16 / 9) < 0.03, JSON.stringify(loaded));
    assert.deepEqual([Math.round(loaded.width), Math.round(loaded.height)], [Math.round(waiting.width), Math.round(waiting.height)]);
    await page.close();
  });
}

test("a link with no attached picture, or one nobody can hand over, keeps its Load key", async () => {
  const page = await openChat(SIZES.desktop);
  await page.evaluate(() => show("https://i.example.org/a.jpg https://i.example.org/b.jpg", [picture("https://i.example.org/b.jpg", "gone")]));
  await page.waitForFunction(() => document.querySelectorAll("#sent-list .image-gate").length === 2);
  await page.close();
});

test("a moving picture sent as a still gets a play key in its middle, alone or in a grid", async () => {
  const page = await openChat(SIZES.desktop);
  await page.evaluate(() => show("https://i.example.org/a.gif", [picture("https://i.example.org/a.gif", "sent-1", { first_frame_only: true })]));
  await page.evaluate(() => arrive["sent-1"]());
  await page.waitForFunction(() => document.querySelector("#sent-list .chat-image").naturalWidth > 0);
  const image = await boxOf(page, "#sent-list .chat-image");
  const key = await boxOf(page, "#sent-list .chat-video-play");
  const middle = box => [box.x + box.width / 2, box.y + box.height / 2];
  assert.ok(middle(image).every((at, i) => Math.abs(at - middle(key)[i]) < 6), JSON.stringify({ image, key }));
  const still = await page.locator("#sent-list .chat-image").getAttribute("src");
  await page.locator("#sent-list .chat-video-play").click();
  await page.waitForFunction(src => document.querySelector("#sent-list .chat-image").src === src, still);
  await page.waitForFunction(() => !document.querySelector("#sent-list .chat-video-play").disabled);
  await page.evaluate(() => {
    document.getElementById("sent-list").remove();
    show("https://i.example.org/a.gif https://i.example.org/b.jpg", [picture("https://i.example.org/a.gif", "sent-1", { first_frame_only: true }), picture("https://i.example.org/b.jpg", "sent-2")]);
  });
  const [first, second] = await page.locator("#sent-list .image-grid .chat-image").all();
  const [a, b] = [await first.boundingBox(), await second.boundingBox()];
  assert.ok(Math.abs(a.width - b.width) < 1 && Math.abs(a.height - b.height) < 1, "grid cells stay even");
  await page.close();
});

test("sending prepares only the picture links our server does not already load", async () => {
  const page = await openChat(SIZES.desktop);
  const links = await page.evaluate(async () => {
    const asked = [];
    window.mockLinkPreview = url => {
      asked.push(url);
      if (url.includes("broken")) throw "the site answered 404";
      return { url };
    };
    state.view = "server";
    const text = "https://i.example.org/a.jpg https://i.example.org/broken.png";
    const ready = await pictureUrlsFor(text);
    await pictureUrlsFor(text);
    return { asked, ready };
  });
  assert.deepEqual(links.ready, ["https://i.example.org/a.jpg"]);
  assert.deepEqual(links.asked, ["https://i.example.org/a.jpg", "https://i.example.org/broken.png"], "each link is asked for once");
  await page.close();
});
