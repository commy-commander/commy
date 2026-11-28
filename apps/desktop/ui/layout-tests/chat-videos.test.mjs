import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { serveUi } from "./serve.mjs";

async function openChatWithVideos(browser, url) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  await page.goto(`${url}/index.html`);
  await page.waitForFunction(() => typeof state !== "undefined" && state.user && document.getElementById("startup").classList.contains("hidden"));
  await page.evaluate(async () => {
    const canvas = document.createElement("canvas");
    canvas.width = 320;
    canvas.height = 180;
    const paint = canvas.getContext("2d");
    const recorder = new MediaRecorder(canvas.captureStream(30), { mimeType: "video/webm" });
    const parts = [];
    recorder.ondataavailable = e => parts.push(e.data);
    recorder.start();
    for (let frame = 0; frame < 45; frame++) {
      paint.fillStyle = `hsl(${frame * 8}, 80%, 50%)`;
      paint.fillRect(0, 0, 320, 180);
      await new Promise(resolve => setTimeout(resolve, 33));
    }
    recorder.stop();
    await new Promise(resolve => (recorder.onstop = resolve));
    const file = new Blob(parts, { type: "video/webm" });
    window.fetchVideoUrl = async att => {
      const url = URL.createObjectURL(file);
      videoFiles.set(att.blob, file);
      videoUrls.set(att.blob, url);
      return url;
    };
    const list = document.createElement("div");
    list.id = "video-list";
    list.style.cssText = "position: fixed; left: 0; top: 0; width: 420px; height: 300px; overflow: auto; z-index: 99999";
    document.body.appendChild(list);
    const atts = [0, 1, 2, 3, 4].map(i => ({ blob: `video-${i}`, mime: "video/webm", size_bytes: 2000, filename: `clip-${i}.webm` }));
    window.redrawVideos = () => {
      list.innerHTML = "";
      for (const att of atts) list.appendChild(renderInlineVideo(att));
    };
    window.redrawVideos();
  });
  await page.waitForFunction(() => document.querySelectorAll("#video-list .chat-video-poster").length === 5, null, { timeout: 15000 });
  return page;
}

const players = page => page.evaluate(() => document.querySelectorAll("#video-list video").length);
const pressPlay = (page, index) => page.locator("#video-list .chat-video").nth(index).locator(".chat-video-play").click();
const playing = (page, index) => page.waitForFunction(i => {
  const video = document.querySelectorAll("#video-list .chat-video")[i].querySelector("video");
  return video && !video.paused && video.currentTime > 0;
}, index);

async function withChat(check) {
  const ui = await serveUi();
  const browser = await chromium.launch();
  try {
    await check(await openChatWithVideos(browser, ui.url));
  } finally {
    await browser.close();
    await ui.close();
  }
}

test("chat videos show a still and hold no player until someone presses play", () => withChat(async page => {
  assert.equal(await players(page), 0);
  await pressPlay(page, 0);
  await playing(page, 0);
  assert.equal(await players(page), 1);
}));

test("a playing video keeps going when the chat redraws", () => withChat(async page => {
  await pressPlay(page, 0);
  await playing(page, 0);
  const kept = await page.evaluate(async () => {
    const before = document.querySelector("#video-list video");
    window.redrawVideos();
    await new Promise(resolve => setTimeout(resolve, 50));
    const after = document.querySelector("#video-list video");
    return { same: before === after, paused: after.paused, live: chatVideos.size() };
  });
  assert.deepEqual(kept, { same: true, paused: false, live: 1 });
}));

test("playing another video gives back the paused one and remembers where it was", () => withChat(async page => {
  await pressPlay(page, 0);
  await playing(page, 0);
  await page.evaluate(() => document.querySelector("#video-list video").pause());
  await pressPlay(page, 1);
  await playing(page, 1);
  const first = await page.evaluate(() => {
    const box = document.querySelectorAll("#video-list .chat-video")[0];
    return { tile: Boolean(box.querySelector(".chat-video-play")), still: Boolean(box.querySelector(".chat-video-poster")), resumes: videoResumeAt.get("video-0") > 0 };
  });
  assert.deepEqual(first, { tile: true, still: true, resumes: true });
  assert.equal(await players(page), 1);
}));

test("a paused video scrolled out of sight or left behind gives back its player", () => withChat(async page => {
  await pressPlay(page, 0);
  await playing(page, 0);
  await page.evaluate(() => {
    document.querySelector("#video-list video").pause();
    document.querySelectorAll("#video-list .chat-video")[4].scrollIntoView();
  });
  await page.waitForFunction(() => chatVideos.size() === 0);
  assert.equal(await players(page), 0);
  await pressPlay(page, 4);
  await playing(page, 4);
  const left = await page.evaluate(async () => {
    const video = document.querySelector("#video-list video");
    document.getElementById("video-list").remove();
    renderMessages(state.renderedMessages || []);
    await new Promise(resolve => setTimeout(resolve, 50));
    return { live: chatVideos.size(), released: !video.getAttribute("src") };
  });
  assert.deepEqual(left, { live: 0, released: true });
}));
