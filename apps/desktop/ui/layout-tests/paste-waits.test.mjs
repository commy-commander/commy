import test from "node:test";
import assert from "node:assert/strict";
import { launchBrowser } from "./browser.mjs";
import { serveUi } from "./serve.mjs";
import { LAYOUTS, openLayout, openRustHangout, settle } from "./sweep.mjs";

const EACH_TEST = { timeout: 90_000 };

async function withBrowser(run) {
  const ui = await serveUi();
  const browser = await launchBrowser();
  try {
    await run(browser, ui.url);
  } finally {
    await browser.close();
    await ui.close();
  }
}

async function openWelcome(browser, url, layout) {
  const page = await openLayout(browser, url, layout);
  page.setDefaultTimeout(20_000);
  await openRustHangout(page);
  if (layout.phone) {
    await page.evaluate(() => phoneShowChat());
    await settle(page, 400);
  }
  return page;
}

async function pasteInto(page, { text = null, picture = false }) {
  await page.focus("#message-input");
  const typed = await page.evaluate(({ text, picture }) => {
    const clip = new DataTransfer();
    if (text !== null) clip.setData("text/plain", text);
    if (picture) clip.items.add(new File([new Uint8Array([137, 80, 78, 71])], "image.png", { type: "image/png" }));
    const paste = new ClipboardEvent("paste", { clipboardData: clip, bubbles: true, cancelable: true });
    return document.getElementById("message-input").dispatchEvent(paste);
  }, { text, picture });
  await settle(page, 400);
  return typed;
}

function sentCount(page) {
  return page.evaluate(() => (mock.messages[state.currentChannel.id] || []).filter(m => m.author_id === "me").length);
}

function composer(page) {
  return page.evaluate(() => ({
    text: document.getElementById("message-input").value,
    waiting: [...document.querySelectorAll("#waiting-files .waiting-file")].filter(node => node.getClientRects().length > 0).length,
    sendLit: document.querySelector(".main > .composer, .composer").classList.contains("has-text"),
  }));
}

for (const name of ["desktop", "iphone"]) {
  test(`on ${name} a pasted picture waits above the box until Send`, EACH_TEST, async () => {
    await withBrowser(async (browser, url) => {
      const page = await openWelcome(browser, url, LAYOUTS[name]);
      const before = await sentCount(page);
      assert.equal(await pasteInto(page, { picture: true }), false, "the picture went into the box as text");
      assert.equal(await sentCount(page), before, "the pasted picture was sent without pressing Send");
      assert.deepEqual(await composer(page), { text: "", waiting: 1, sendLit: true });
      await page.keyboard.type("look at this");
      await page.keyboard.press("Enter");
      await settle(page, 600);
      const sent = await page.evaluate(n => (mock.messages[state.currentChannel.id] || []).filter(m => m.author_id === "me").slice(n), before);
      assert.deepEqual(sent.map(m => [m.content, m.attachments.length]), [["look at this", 0], ["", 1]]);
      assert.deepEqual(await composer(page), { text: "", waiting: 0, sendLit: false });
      assert.deepEqual(page.uiErrors, []);
    });
  });
}

test("text copied together with a picture of itself is left to the box as text and sends nothing", EACH_TEST, async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWelcome(browser, url, LAYOUTS.desktop);
    const before = await sentCount(page);
    assert.equal(await pasteInto(page, { text: "cell A1\tcell B1", picture: true }), true, "the paste was stopped, so the text never reached the box");
    assert.equal(await sentCount(page), before);
    assert.equal((await composer(page)).waiting, 0);
  });
});

test("pasted text is left to the box and sends nothing", EACH_TEST, async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWelcome(browser, url, LAYOUTS.desktop);
    const before = await sentCount(page);
    assert.equal(await pasteInto(page, { text: "hello\nworld" }), true, "the paste was stopped, so the text never reached the box");
    assert.equal(await sentCount(page), before);
    assert.equal((await composer(page)).waiting, 0);
  });
});

test("a dropped file waits too, can be taken out, and stays with its own channel", EACH_TEST, async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWelcome(browser, url, LAYOUTS.desktop);
    const before = await sentCount(page);
    await page.evaluate(() => {
      const drop = new DataTransfer();
      drop.items.add(new File(["notes"], "notes.txt", { type: "text/plain" }));
      document.getElementById("messages").dispatchEvent(new DragEvent("drop", { dataTransfer: drop, bubbles: true, cancelable: true }));
    });
    await settle(page);
    assert.equal(await sentCount(page), before, "the dropped file was sent without pressing Send");
    assert.equal((await composer(page)).waiting, 1);
    const welcome = await page.evaluate(() => state.currentChannel.id);
    await page.evaluate(async () => selectChannel(state.currentServer.channels.find(c => c.kind === "text" && c.name !== "welcome")));
    await settle(page);
    assert.equal((await composer(page)).waiting, 0, "a file waiting in one channel showed in another");
    await page.evaluate(async id => selectChannel(state.currentServer.channels.find(c => c.id === id)), welcome);
    await settle(page);
    assert.equal((await composer(page)).waiting, 1);
    await page.click("#waiting-files .waiting-file-remove");
    await settle(page);
    assert.deepEqual(await composer(page), { text: "", waiting: 0, sendLit: false });
    await page.click("#send-btn");
    await settle(page, 400);
    assert.equal(await sentCount(page), before);
  });
});

test("in a direct message a pasted picture waits and Send alone sends it", EACH_TEST, async () => {
  await withBrowser(async (browser, url) => {
    const page = await openWelcome(browser, url, LAYOUTS.desktop);
    const partner = await page.evaluate(async () => {
      const member = state.currentServer.members.find(m => m.id !== "me");
      await invoke("open_dm", { userId: member.id });
      await selectDm(member.id, member.name);
      return member.id;
    });
    const count = () => page.evaluate(id => mock.dms[id].messages.length, partner);
    const before = await count();
    await pasteInto(page, { picture: true });
    assert.equal(await count(), before);
    assert.equal((await composer(page)).waiting, 1);
    await page.click("#send-btn");
    await settle(page, 600);
    assert.equal(await count(), before + 1);
    assert.equal((await composer(page)).waiting, 0);
  });
});
