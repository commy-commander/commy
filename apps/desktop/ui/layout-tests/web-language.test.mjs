import test from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { readFileSync } from "node:fs";
import { extname, join } from "node:path";
import { launchBrowser } from "./browser.mjs";
import { bundleWebPage } from "../../../web/bundle.mjs";
import { injectWebShell } from "../../../web/shell.mjs";

const REPO = join(import.meta.dirname, "..", "..", "..", "..");
const UI = join(REPO, "apps", "desktop", "ui");
const WEB_ONLY = new Set(["web-commands.js", "web-voice.js", "web-speech.js", "web-bridge.js", "web.css"]);
const PACKAGE = { js: "scripts/pkg/commy_web_client.js", wasm: "scripts/pkg/commy_web_client_bg.wasm" };
const TYPES = { ".js": "text/javascript", ".css": "text/css", ".html": "text/html; charset=utf-8" };

function sourceOf(path) {
  if (path === PACKAGE.js) return Buffer.from("export default async function init(input) { input ??= new URL('commy_web_client_bg.wasm', import.meta.url); }\n");
  if (path === PACKAGE.wasm) return Buffer.from("\0asm");
  const name = path.split("/").at(-1);
  return readFileSync(WEB_ONLY.has(name) ? join(REPO, "apps", "web", "ui", name) : join(UI, path));
}

async function serveWebClient() {
  const files = new Map();
  const asked = [];
  const page = injectWebShell(readFileSync(join(UI, "index.html"), "utf8"), { relays: ["https://relay.commy.chat:8443"], base: "/web/" });
  files.set("index.html", Buffer.from(bundleWebPage(page, {
    read: sourceOf,
    write: (path, bytes) => files.set(path, Buffer.from(bytes)),
    remove: () => {},
    wasmPackage: PACKAGE,
    localePaths: ["scripts/locales/es.js"],
  })));
  const server = createServer((req, res) => {
    const path = new URL(req.url, "http://web").pathname.replace(/^\/web\//, "") || "index.html";
    asked.push(path);
    const body = files.get(path);
    res.writeHead(body ? 200 : 404, { "content-type": TYPES[extname(path)] || "application/octet-stream" });
    res.end(body);
  });
  await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
  return { url: `http://127.0.0.1:${server.address().port}/web/`, asked, close: () => new Promise(resolve => server.close(resolve)) };
}

async function openIn(browser, web, language) {
  const page = await browser.newPage();
  if (language) await page.addInitScript(code => localStorage.setItem("commy.accessibility", JSON.stringify({ language: code })), language);
  await page.goto(web.url, { waitUntil: "domcontentloaded" });
  const shown = await page.evaluate(() => ({ language: currentLanguageCode(), lang: document.documentElement.lang, appearance: t("settings.tab.appearance") }));
  await page.close();
  return shown;
}

test("the bundled web client fetches the chosen language alone and speaks it before the app starts", async () => {
  const web = await serveWebClient();
  const browser = await launchBrowser();
  try {
    assert.deepEqual(await openIn(browser, web, null), { language: "en", lang: "en", appearance: "Appearance" });
    assert.ok(!web.asked.some(path => path.startsWith("assets/es-")), "an English page fetched Spanish");
    assert.deepEqual(await openIn(browser, web, "es"), { language: "es", lang: "es", appearance: "Apariencia" });
    assert.equal(web.asked.filter(path => path.startsWith("assets/es-")).length, 1);
    assert.deepEqual(await openIn(browser, web, "xx"), { language: "en", lang: "en", appearance: "Appearance" });
  } finally {
    await browser.close();
    await web.close();
  }
});
