import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { createRequire } from "node:module";
import { FILE_STORAGE_ORIGINS, GIF_SEARCH_ORIGINS, INVITE_READS, PLEX_ACCOUNT_ORIGINS, PLEX_SERVER_ORIGINS, RELAY_PROBES, SPEECH_VOICE_ORIGINS, SYNC_HOST_ORIGINS, SYNC_HOST_READS, contentSecurityPolicy, injectWebShell, relayOrigins, webRelayList } from "../shell.mjs";

const require = createRequire(import.meta.url);
const { WEB_BYTE_COMMANDS, WEB_PICKED_COMMANDS, WEB_VIDEO_ACCEPT, webPickFile, webSaveFile, webSavedImageName, WEB_DEFAULTS, webDefault, webFileSrc, webSignInUrl, webUnlockText, webReplyLine, webRelays, webNotice, webNoticeTarget, webInviteFromHash, webMovedHome, WEB_IMAGE_ACCEPT, webReadDataUrl, WEB_SOUND_ACCEPT, webSoundName, webCatalogPath, webCatalogRefusal, webShareQuality, webFrameSize, webShareError, WEB_SHARE_REFUSED, WEB_SESSION_CHECK_MS, WEB_SESSION_CHECK_SOONEST_MS, webSessionCheckDue } = require("../ui/web-commands.js");
const webVoiceScripts = require("../ui/web-voice.js");
const worklet = require("../ui/web-voice-worklet.js");

const repo = join(import.meta.dirname, "..", "..", "..");
const read = (...path) => readFileSync(join(repo, ...path), "utf8").replace(/\r\n/g, "\n");
const rustCommands = new Set([...read("apps", "web", "src", "session.rs").matchAll(/^\s+"([a-z_]+)" =>/gm)].map(m => m[1]));

test("every command the app calls while starting up has an answer in the browser", () => {
  const boot = /async function boot\(\) \{([\s\S]*?)\n\}/.exec(read("apps", "desktop", "ui", "scripts", "app.js"))[1];
  const loaders = [...boot.matchAll(/await (load[A-Za-z]+)\(\)/g)].map(m => m[1]);
  const app = read("apps", "desktop", "ui", "scripts", "app.js");
  const called = new Set(["get_voice_settings", "get_user", "list_servers", "get_server", "get_messages", "send_message"]);
  for (const loader of loaders) {
    const body = new RegExp(`function ${loader}\\(\\) \\{([\\s\\S]*?)\\n\\}`).exec(app)[1];
    for (const [, cmd] of body.matchAll(/invoke\("([a-z_]+)"/g)) called.add(cmd);
  }
  const missing = [...called].filter(cmd => !webDefault(cmd).known && !rustCommands.has(cmd));
  assert.deepEqual(missing, []);
});

test("the browser answers each command once, either from defaults or from the backend", () => {
  const both = Object.keys(WEB_DEFAULTS).filter(cmd => rustCommands.has(cmd));
  assert.deepEqual(both, []);
});

test("a notice is clipped like the desktop's and opens only a channel or DM", () => {
  const id = "0f3c2a9e-1b2c-4d5e-8f90-123456789abc";
  const notice = webNotice({ title: "é".repeat(100), body: "x".repeat(300), target: `channel:${id}:${id}` });
  assert.equal(Array.from(notice.title).length, 80);
  assert.equal(notice.options.body.length, 240);
  assert.equal(notice.options.tag, `channel:${id}:${id}`);
  assert.equal(notice.target, `channel:${id}:${id}`);
  assert.equal(webNoticeTarget(`dm:${id}`), `dm:${id}`);
  assert.equal(webNoticeTarget("https://example.com"), null);
  assert.equal(webNoticeTarget(`dm:${id}:extra`), null);
  const plain = webNotice({ title: "", body: "hi" });
  assert.equal(plain.title, "Commy");
  assert.equal(plain.options.tag, undefined);
  assert.equal(plain.target, null);
});

test("a sign-out from another device reaches an open tab within a minute", () => {
  assert.ok(WEB_SESSION_CHECK_MS < 60_000);
  assert.ok(rustCommands.has("web_check_session"));
  assert.match(read("apps", "web", "ui", "web-bridge.js"), /setInterval\(checkSession, WEB_SESSION_CHECK_MS\)/);
});

test("coming back to the tab checks the sign-in at most every few seconds", () => {
  assert.equal(webSessionCheckDue(0, 2_000), false);
  assert.equal(webSessionCheckDue(0, WEB_SESSION_CHECK_SOONEST_MS), true);
  assert.equal(webSessionCheckDue(1_000, 50_000), true);
});

test("notices go to the browser rather than being dropped", () => {
  assert.equal(webDefault("notify").known, false);
  assert.match(read("apps", "web", "ui", "web-bridge.js"), /cmd === "notify"/);
});

test("picking an image offers pictures and hands the app a data URL, like the desktop picker", async () => {
  const clicks = [];
  const input = { addEventListener() {}, click() { clicks.push(this.accept); } };
  webPickFile({ createElement: () => input }, "image");
  assert.deepEqual(clicks, [WEB_IMAGE_ACCEPT]);
  class Reader {
    readAsDataURL(file) {
      this.result = `data:${file.type};base64,AAAA`;
      this.onload();
    }
  }
  assert.equal(await webReadDataUrl({ type: "image/png" }, Reader), "data:image/png;base64,AAAA");
  assert.match(read("apps", "web", "ui", "web-bridge.js"), /cmd === "pick_image"/);
});

test("picking a sound offers audio and hands back its name and a data URL, like the desktop picker", () => {
  const clicks = [];
  const input = { addEventListener() {}, click() { clicks.push(this.accept); } };
  webPickFile({ createElement: () => input }, "sound");
  assert.deepEqual(clicks, [WEB_SOUND_ACCEPT]);
  assert.equal(webSoundName("Air Horn.mp3"), "Air Horn");
  assert.equal(webSoundName("clip.final.ogg"), "clip.final");
  assert.equal(webSoundName("noextension"), "");
  const bridge = read("apps", "web", "ui", "web-bridge.js");
  assert.match(bridge, /cmd === "pick_sound"/);
  assert.match(bridge, /cmd === "fetch_catalog_image"/);
});

test("catalog images come through the account server's media route and must be small images", () => {
  assert.equal(webCatalogPath("https://cdn3.emoji.gg/emojis/1-cat.png"), "/api/auth/commy/media?u=https%3A%2F%2Fcdn3.emoji.gg%2Femojis%2F1-cat.png");
  const res = (status, type, length) => ({ ok: status === 200, status, headers: new Map([["content-type", type], ["content-length", String(length)]]) });
  assert.equal(webCatalogRefusal("emoji.gg", res(200, "image/png", 10), 100), null);
  assert.equal(webCatalogRefusal("emoji.gg", res(502, "image/png", 10), 100), "emoji.gg could not be reached right now (502)");
  assert.equal(webCatalogRefusal("KLIPY", res(429, "application/json", 10), 100), "Too many images at once, try again in a minute");
  assert.equal(webCatalogRefusal("KLIPY", res(200, "text/html", 10), 100), "KLIPY sent something that is not an image");
  assert.equal(webCatalogRefusal("KLIPY", res(200, "image/gif", 101), 100), "that image is too large");
});

test("shared emojis, stickers and sounds come from the servers rather than empty defaults", () => {
  assert.equal(webDefault("list_shareable_expressions").known, false);
  assert.equal(webDefault("list_shareable_sounds").known, false);
});

test("defaults are fresh copies, so the app cannot change them for the next caller", () => {
  const first = webDefault("get_stream_deck").value;
  first.decks.push({ id: "x" });
  assert.deepEqual(webDefault("get_stream_deck").value.decks, []);
  assert.equal(webDefault("create_server").known, false);
});

test("sign-in goes to the same site's account page", () => {
  assert.equal(webSignInUrl("https://commy.chat"), "https://commy.chat/account");
});

test("sign-in brings the visitor back to the web app's own path", () => {
  assert.equal(webSignInUrl("https://commy.chat", "/web/"), "https://commy.chat/account?next=%2Fweb%2F");
});

test("pictures from GIF and emoji search load through this site's account server", () => {
  assert.equal(webFileSrc("", "commy-media"), "/api/auth/commy/media");
  assert.equal(webFileSrc("blob:x", "asset"), "blob:x");
});

test("the browser's sign-in text is not replaced by the desktop's translations", () => {
  assert.match(read("apps", "web", "ui", "web-bridge.js"), /removeAttribute\("data-i18n"\)/);
});

test("the unlock text prefers the backend's detail", () => {
  assert.equal(webUnlockText({ state: "locked", detail: "Try again" }), "Try again");
  assert.match(webUnlockText({ state: "asking", detail: "" }), /Opening your servers/);
  assert.match(webUnlockText(null), /recovery code/);
});

test("signing in is all the browser asks for, never an Allow on another device", () => {
  for (const state of ["signed_out", "locked", "asking", "opening"]) {
    assert.doesNotMatch(webUnlockText({ state, detail: "" }), /allow|approve|on your computer/i);
  }
  const bridge = read("apps", "web", "ui", "web-bridge.js");
  assert.doesNotMatch(bridge, /choose Allow|web_ask_devices/);
  assert.doesNotMatch(read("apps", "web", "src", "session.rs"), /choose Allow|Approve this browser/);
});

test("replies cross into the backend as a status line and body", () => {
  assert.equal(webReplyLine(200, '{"a":1}'), '200\n{"a":1}');
});

test("the page may only talk to its own site, the relay, server file storage, GIF search, the voice downloads and secure sync servers, and frames nothing but the YouTube player", () => {
  const csp = contentSecurityPolicy(relayOrigins("https://relay.commy.chat:8443"));
  assert.match(csp, /default-src 'self'/);
  assert.match(csp, /connect-src 'self' blob: data: https:\/\/relay\.commy\.chat:8443 wss:\/\/relay\.commy\.chat:8443 https:\/\/\*\.workers\.dev https:\/\/api\.klipy\.com https:\/\/api\.giphy\.com https:\/\/cdn\.jsdelivr\.net https:\/\/huggingface\.co https:\/\/\*\.hf\.co wss: https:\/\/\*\/sync\/ https:\/\/\*\/api\/auth\/commy\/invites\/ https:\/\/\*\/ping https:\/\/plex\.tv https:\/\/clients\.plex\.tv https:\/\/\*\.plex\.direct:\*;/);
  assert.match(csp, /img-src 'self' data: blob: https:\/\/\*\.plex\.direct:\*;/);
  assert.match(csp, /media-src 'self' data: blob: https:\/\/\*\.plex\.direct:\*;/);
  assert.deepEqual(PLEX_ACCOUNT_ORIGINS, ["https://plex.tv", "https://clients.plex.tv"], "Plex sign-in and server lists come only from Plex's own account hosts");
  assert.deepEqual(PLEX_SERVER_ORIGINS, ["https://*.plex.direct:*"], "Plex servers are reached only at their secure plex.direct addresses");
  assert.deepEqual(SYNC_HOST_ORIGINS, ["wss:"], "community sync servers are reached over secure websockets only");
  assert.deepEqual(SYNC_HOST_READS, ["https://*/sync/"], "other sync servers are read over https only under their /sync/ path");
  assert.deepEqual(INVITE_READS, ["https://*/api/auth/commy/invites/"], "other account servers are read only for invites");
  assert.deepEqual(RELAY_PROBES, ["https://*/ping"], "any relay, public or a community's own, may be timed at its /ping so the browser can make it home");
  assert.match(csp, /frame-src https:\/\/www\.youtube-nocookie\.com;/);
  assert.deepEqual(FILE_STORAGE_ORIGINS, ["https://*.workers.dev"]);
  assert.deepEqual(GIF_SEARCH_ORIGINS, ["https://api.klipy.com", "https://api.giphy.com"]);
  assert.deepEqual(SPEECH_VOICE_ORIGINS, ["https://cdn.jsdelivr.net", "https://huggingface.co", "https://*.hf.co"]);
  const pathBound = [...SYNC_HOST_READS, ...INVITE_READS, ...RELAY_PROBES].reduce((rest, read) => rest.replace(` ${read}`, ""), csp);
  assert.doesNotMatch(pathBound.replace(" https://*.workers.dev ", " ").replace(" https://*.hf.co ", " ").replaceAll(" https://*.plex.direct:*", ""), /\*/, "file storage on workers.dev, the voice download mirror, Plex servers and the path-bound sync, invite and relay probe reads are the only wildcards");
});

test("the bridge loads before the app and the policy lands in the head", () => {
  const html = injectWebShell(read("apps", "desktop", "ui", "index.html"), { relays: ["https://relay.commy.chat:8443"] });
  const bridge = html.indexOf("scripts/web-bridge.js");
  const commands = html.indexOf("scripts/web-commands.js");
  assert.ok(commands > 0 && commands < bridge && bridge < html.indexOf('src="scripts/app.js"'));
  assert.ok(html.indexOf("Content-Security-Policy") < html.indexOf("</head>"));
  assert.ok(html.includes('href="styles/web.css"'));
});

test("the bridge keeps its helpers private, so it cannot replace a function the app declares", () => {
  const source = read("apps", "web", "ui", "web-bridge.js");
  assert.match(source, /^\(\(\) => \{/m);
  assert.doesNotMatch(source, /^(?:async\s+)?function\s/m);
});

test("search engines are asked to leave the web app out, while the desktop page stays as it is", () => {
  const desktop = read("apps", "desktop", "ui", "index.html");
  const html = injectWebShell(desktop, { relays: ["https://relay.commy.chat:8443"], base: "/web/" });
  const robots = html.indexOf('<meta name="robots" content="noindex" />');
  assert.ok(robots > html.indexOf("<head>") && robots < html.indexOf("</head>"));
  assert.doesNotMatch(desktop, /name="robots"/);
});

test("a local test relay is reached over plain http and ws", () => {
  assert.deepEqual(relayOrigins("http://localhost:3340"), ["http://localhost:3340", "ws://localhost:3340"]);
});

test("a page served under a path gets a base, so its relative scripts and styles still load", () => {
  const index = read("apps", "desktop", "ui", "index.html");
  const html = injectWebShell(index, { relays: ["https://relay.commy.chat:8443"], base: "/web/" });
  const baseAt = html.indexOf('<base href="/web/" />');
  assert.ok(baseAt > html.indexOf("<head>"));
  assert.ok(baseAt < html.indexOf('rel="icon"') && baseAt < html.indexOf('href="styles/styles.css"'));
  assert.doesNotMatch(injectWebShell(index, { relays: ["https://relay.commy.chat:8443"] }), /<base /);
});

test("the page allows every relay it may be pointed at and names the first as its relay", () => {
  const relays = webRelayList(" https://relay.commy.chat:8443/, https://relay-staging.commy.chat:8443 ", "https://fallback.example");
  assert.deepEqual(relays, ["https://relay.commy.chat:8443", "https://relay-staging.commy.chat:8443"]);
  const html = injectWebShell(read("apps", "desktop", "ui", "index.html"), { relays });
  assert.match(html, /connect-src 'self' blob: data: https:\/\/relay\.commy\.chat:8443 wss:\/\/relay\.commy\.chat:8443 https:\/\/relay-staging\.commy\.chat:8443 wss:\/\/relay-staging\.commy\.chat:8443 https:\/\/\*\.workers\.dev /);
  assert.match(html, /<meta name="commy-relays" content="https:\/\/relay\.commy\.chat:8443" \/>/);
  assert.deepEqual(webRelayList("", "https://fallback.example"), ["https://fallback.example"]);
});

test("the backend gets the relay the page names, or its built-in one when the page names none", () => {
  const page = content => ({ querySelector: () => (content === null ? null : { getAttribute: () => content }) });
  assert.equal(webRelays(page("https://relay-staging.commy.chat:8443")), "https://relay-staging.commy.chat:8443");
  assert.equal(webRelays(page(" ")), undefined);
  assert.equal(webRelays(page(null)), undefined);
});

test("every image the bridge shows ships with the app", () => {
  const images = [...read("apps", "web", "ui", "web-bridge.js").matchAll(/src="(images\/[^"]+)"/g)].map(m => m[1]);
  assert.ok(images.length > 0);
  for (const image of images) assert.ok(existsSync(join(repo, "apps", "desktop", "ui", image)), image);
});

test("the voice engine loads before the bridge that hands it to the backend", () => {
  const html = injectWebShell(read("apps", "desktop", "ui", "index.html"), { relays: ["https://relay.commy.chat:8443"] });
  const voice = html.indexOf("scripts/web-voice.js");
  assert.ok(html.indexOf("scripts/web-commands.js") < voice && voice < html.indexOf("scripts/web-bridge.js"));
  assert.match(read("apps", "web", "build.mjs"), /"web-voice-worklet\.js", "scripts\/web-voice-worklet\.js"/);
  assert.equal(webVoiceScripts.WEB_VOICE_WORKLET, "scripts/web-voice-worklet.js");
});

test("the microphone is asked for with the browser's echo, noise and level handling on", () => {
  assert.deepEqual(webVoiceScripts.webMicConstraints().audio, { echoCancellation: true, noiseSuppression: true, autoGainControl: true, channelCount: 1 });
});

function fakeVoiceWindow() {
  const node = () => ({ port: {}, connect(next) { return next; }, disconnect() {} });
  const win = {
    asked: 0,
    tracks: [],
    timers: [],
    setTimeout(callback) { win.timers.push(callback); },
    AudioContext: class { constructor() { this.state = "running"; this.audioWorklet = { addModule: async () => {} }; this.destination = node(); } createMediaStreamSource() { return node(); } createGain() { return { ...node(), gain: {} }; } },
    AudioWorkletNode: class { constructor() { Object.assign(this, node()); } },
    navigator: {
      mediaDevices: {
        async getUserMedia() {
          win.asked += 1;
          const track = { stopped: false, stop() { this.stopped = true; } };
          win.tracks.push(track);
          return { getTracks: () => [track], getAudioTracks: () => [track] };
        },
      },
    },
  };
  return win;
}

test("a microphone that disappears mid-call, like a headset muting itself, is opened again", async () => {
  const win = fakeVoiceWindow();
  const voice = webVoiceScripts.webVoice(win);
  assert.equal(await voice.start(() => {}), true);
  assert.equal(win.asked, 1);
  win.tracks[0].onended();
  assert.equal(win.tracks[0].stopped, true);
  await win.timers.shift()();
  assert.equal(win.asked, 2);
  voice.stop();
  assert.equal(win.tracks[1].stopped, true);
  assert.equal(win.tracks[1].onended, null);
});

test("a microphone that ends after the call is over is left alone", async () => {
  const win = fakeVoiceWindow();
  const voice = webVoiceScripts.webVoice(win);
  await voice.start(() => {});
  const ended = win.tracks[0].onended;
  voice.stop();
  ended();
  assert.equal(win.timers.length, 0);
  assert.equal(win.asked, 1);
});

test("the microphone is cut into 10 ms frames at 48 kHz whatever rate the browser records at", () => {
  for (const rate of [48000, 44100, 16000]) {
    const frames = [];
    const framer = new worklet.MicFramer(rate, frame => frames.push(frame));
    const block = new Float32Array(128).fill(0.5);
    for (let i = 0; i < rate / 128; i++) framer.push(block);
    assert.ok(Math.abs(frames.length - 100) <= 1, `${rate}: ${frames.length}`);
    assert.ok(frames.every(frame => frame.length === worklet.VOICE_FRAME));
    assert.ok(frames.every(frame => frame.every(sample => Math.abs(sample - 16384) <= 1)));
  }
});

test("loud input is clipped, not wrapped", () => {
  const frames = [];
  const framer = new worklet.MicFramer(48000, frame => frames.push(frame));
  framer.push(new Float32Array(480).fill(3));
  framer.push(new Float32Array(480).fill(-3));
  assert.equal(frames[0][0], 32767);
  assert.equal(frames[1][0], -32767);
});

test("the speaker waits for a short cushion, then plays what arrives in order", () => {
  const queue = new worklet.SpeakerQueue(48000);
  const out = new Float32Array(128);
  queue.add(Int16Array.from({ length: 480 }, (_, i) => i));
  queue.fill(out);
  assert.ok(out.every(sample => sample === 0));
  for (let n = 1; n * 480 < worklet.SPEAKER_START; n++) queue.add(Int16Array.from({ length: 480 }, (_, i) => n * 480 + i));
  queue.fill(out);
  for (let i = 1; i < out.length; i++) assert.ok(Math.abs(out[i] * 32768 - (i - 1)) < 1e-6, `${i}: ${out[i] * 32768}`);
});

test("the speaker drops the oldest sound when it falls far behind, and goes quiet when it runs dry", () => {
  const queue = new worklet.SpeakerQueue(48000);
  for (let n = 0; n < 100; n++) queue.add(new Int16Array(480).fill(n));
  assert.ok(queue.queued <= worklet.SPEAKER_MOST);
  const out = new Float32Array(128);
  queue.fill(out);
  assert.ok(out[127] * 32768 > 60);
  for (let i = 0; i < 200; i++) queue.fill(out);
  assert.ok(out.every(sample => sample === 0));
  assert.equal(queue.playing, false);
});

function fakeDocument() {
  const made = [];
  const body = { children: [], appendChild(node) { this.children.push(node); } };
  const doc = {
    body,
    made,
    createElement(tag) {
      const listeners = {};
      const node = {
        tag,
        clicks: 0,
        addEventListener(event, callback) { listeners[event] = callback; },
        fire(event) { listeners[event](); },
        click() { this.clicks += 1; },
        remove() { body.children = body.children.filter(child => child !== node); },
      };
      made.push(node);
      return node;
    },
  };
  return doc;
}

test("file commands the browser answers with bytes are handled by the backend", () => {
  for (const cmd of [...WEB_BYTE_COMMANDS, "attach_dm_bytes", "get_attachment_preview"]) {
    assert.equal(webDefault(cmd).known, false, cmd);
  }
  for (const cmd of ["attach_dm_bytes", "get_attachment_preview"]) assert.ok(rustCommands.has(cmd), cmd);
});

test("picked files and the media the browser fetches itself are never answered by a default", () => {
  for (const cmd of [...WEB_PICKED_COMMANDS, "attach_bytes", "get_profile_image", "fetch_server_image", "fetch_expression", "start_voice_recording", "cancel_voice_recording", "send_voice_message", "send_dm_voice_message"]) {
    assert.equal(webDefault(cmd).known, false, cmd);
  }
  for (const cmd of ["attach_bytes", "get_profile_image", "fetch_server_image", "fetch_expression", "start_voice_recording", "cancel_voice_recording", "send_voice_message", "send_dm_voice_message"]) {
    assert.ok(rustCommands.has(cmd), cmd);
  }
  assert.ok(WEB_PICKED_COMMANDS.includes("attach_file") && WEB_PICKED_COMMANDS.includes("attach_dm_file"));
});

test("picking a file opens the browser's own picker and gives back the chosen file", async () => {
  const doc = fakeDocument();
  const picking = webPickFile(doc, "video");
  const [input] = doc.made;
  assert.equal(input.type, "file");
  assert.equal(input.accept, WEB_VIDEO_ACCEPT);
  assert.equal(input.clicks, 1);
  input.files = [{ name: "clip.mp4" }];
  input.fire("change");
  assert.deepEqual(await picking, { name: "clip.mp4" });
});

test("closing the picker sends nothing", async () => {
  const doc = fakeDocument();
  const picking = webPickFile(doc);
  assert.equal(doc.made[0].accept, undefined);
  doc.made[0].fire("cancel");
  assert.equal(await picking, null);
});

test("a downloaded file is saved under its own name and leaves nothing behind on the page", t => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const doc = fakeDocument();
  const revoked = [];
  const urls = { createObjectURL: () => "blob:one", revokeObjectURL: url => revoked.push(url) };
  const saved = webSaveFile(doc, urls, new Uint8Array([1, 2, 3]), "report.pdf");
  const [link] = doc.made;
  assert.equal(saved, "report.pdf");
  assert.equal(link.href, "blob:one");
  assert.equal(link.clicks, 1);
  assert.deepEqual(doc.body.children, []);
  assert.equal(webSaveFile(fakeDocument(), urls, new Uint8Array([1]), ""), "file");
  assert.deepEqual(revoked, []);
  t.mock.timers.runAll();
  assert.deepEqual(revoked, ["blob:one", "blob:one"]);
});

test("a saved chat image keeps the name the chat gave it", () => {
  assert.equal(webSavedImageName({ headers: { "x-commy-name": encodeURIComponent("cat photo.png") } }), "cat photo.png");
  assert.equal(webSavedImageName({ headers: { "x-commy-name": "%E0%A4%A" } }), "image");
  assert.equal(webSavedImageName({ headers: {} }), "image");
  assert.equal(webSavedImageName(undefined), "image");
  const bridge = readFileSync(new URL("../ui/web-bridge.js", import.meta.url), "utf8");
  assert.match(bridge, /if \(cmd === "save_image"\) return webSaveFile\(document, URL, args, webSavedImageName\(options\)\);/);
});

test("link checks are answered by the backend in the browser too", () => {
  assert.ok(rustCommands.has("check_link"));
  assert.equal(webDefault("check_link").known, false);
});

test("controls for things only the desktop app does are hidden in the browser", () => {
  const index = read("apps", "desktop", "ui", "index.html");
  const opener = attr => {
    const found = new RegExp(`<[a-z0-9]+ [^>]*${attr}[^>]*>`).exec(index);
    assert.ok(found, `index.html has ${attr}`);
    return found[0];
  };
  for (const attr of ['id="vp-game-share"', 'id="entry-sync"', 'id="stream-deck-card"', 'id="tab-game-database"', 'data-tab="integrations"', 'data-search="game status playing activity"', 'data-tab="storage"', 'data-tab="overlay"', 'data-tab="updates"', 'data-i18n="appearance.appIcon"', 'data-i18n="appearance.trayIcon"']) {
    assert.match(opener(attr), /class="[^"]*\bnative-only\b/, attr);
  }
  assert.match(read("apps", "web", "ui", "web.css"), /\.web-app \.native-only \{ display: none !important; \}/);
});

test("the browser offers push to talk, input sensitivity and the mute and deafen keys like the desktop", () => {
  const index = read("apps", "desktop", "ui", "index.html");
  assert.ok(index.includes('<h2 class="settings-subhead" data-search="push to talk ptt voice activity open mic" data-i18n="ui.input-mode">Input Mode</h2>\n          <div class="settings-card">'));
  assert.ok(index.includes('<h2 class="settings-subhead desktop-only" data-i18n="settings.tab.voice">Voice</h2>\n          <div class="settings-card desktop-only">\n            <div class="setting-row" data-search="hotkey keybind mic">'));
  const bridge = read("apps", "web", "ui", "web-bridge.js");
  assert.ok(bridge.includes('backend("press_talk"'));
  assert.ok(rustCommands.has("press_talk"));
  for (const cmd of ["set_input_mode", "set_sensitivity", "set_voice_hotkeys"]) assert.ok(webVoiceScripts.WEB_VOICE_COMMANDS.includes(cmd), cmd);
  const calls = read("apps", "web", "src", "session", "calls.rs");
  assert.ok(calls.includes("self.mic.borrow_mut().process(&mut pcm)"));
  assert.ok(calls.includes('self.emit("talk-key"'));
});

test("server drives open in the browser: browse, make folders, rename, remove, upload and download", () => {
  const app = read("apps", "desktop", "ui", "scripts", "app.js");
  const works = /function driveWorksHere\(\) \{([\s\S]*?)\n\}/.exec(app)[1];
  assert.ok(!works.includes("inBrowserApp()"));
  for (const cmd of ["drive_view", "drive_new_folder", "drive_rename", "drive_remove", "drive_stop_keeping"]) assert.ok(rustCommands.has(cmd), cmd);
  assert.ok(WEB_PICKED_COMMANDS.includes("drive_upload"));
  assert.ok(WEB_BYTE_COMMANDS.includes("drive_download"));
  assert.ok(read("apps", "web", "src", "session", "files.rs").includes('if cmd == "drive_download"'));
  assert.ok(read("apps", "web", "src", "lib.rs").includes("pub fn drive_upload("));
  assert.match(app, /invoke\("drive_download", \{ serverId: server\.id, itemId: item\.id, name: item\.name \}\)/);
});

test("the browser can ask to join a server that needs a moderator's yes, then wait, add a note or withdraw", () => {
  for (const cmd of ["list_join_waits", "cancel_join_request", "send_join_note"]) {
    assert.ok(rustCommands.has(cmd), cmd);
    assert.equal(webDefault(cmd).known, false, cmd);
  }
  const invites = read("apps", "web", "src", "session", "invites.rs");
  assert.ok(!invites.includes("Ask to join from the Commy app"));
  assert.match(invites, /Some\(KnockReply::Waiting\(lobby\)\) => \{/);
  assert.ok(read("apps", "web", "src", "session.rs").includes("spawn_local(self.clone().watch_knocks());"));
});

test("the browser searches direct messages and reaches channel history older than the first load", () => {
  for (const cmd of ["search_dms", "search_messages", "get_messages"]) {
    assert.ok(rustCommands.has(cmd), cmd);
    assert.equal(webDefault(cmd).known, false, cmd);
  }
  const session = read("apps", "web", "src", "session.rs");
  assert.match(session, /self\.deepen_history\(server, Some\(channel\), FIND_OLDER_WAIT, shown\)\.await;/);
  assert.match(session, /self\.deepen_history\(server, channel, SEARCH_OLDER_WAIT, \|\| false\)\.await;/);
  const sync = read("apps", "web", "src", "session", "sync.rs");
  assert.match(sync, /follow_together_tail_at\(&url, keys\.into_iter\(\)\.map\(\|k\| \(k, 0\)\)\.collect\(\), None\)/);
});

test("the browser shares its screen and camera with the voice channel like the desktop", () => {
  const index = read("apps", "desktop", "ui", "index.html");
  for (const attr of ['id="share-btn"', 'id="vp-camera"', 'id="vp-camera-split"', 'data-tab="camera"']) {
    const tag = new RegExp(`<[a-z0-9]+ [^>]*${attr}[^>]*>`).exec(index)[0];
    assert.doesNotMatch(tag, /\bnative-only\b/, attr);
  }
  const session = read("apps", "web", "src", "session.rs");
  for (const cmd of ["start_screen_share", "stop_screen_share", "own_share_frame", "start_camera", "stop_camera", "push_camera_frame"]) {
    assert.ok(session.includes(`"${cmd}"`), cmd);
    assert.equal(webDefault(cmd).known, false, cmd);
  }
  assert.equal(webDefault("share_audio_supported").value, false);
  const bridge = read("apps", "web", "ui", "web-bridge.js");
  assert.ok(bridge.includes('if (cmd === "start_screen_share") return startScreenShare(args);'));
  assert.ok(bridge.includes('emit("screen-share-ended");'));
  assert.match(read("apps", "desktop", "ui", "scripts", "app.js"), /if \(inBrowserApp\(\)\) return startShareWith\(\{ kind: "monitor", id: 0, name: t\("ui\.your-screen-inline"\) \}, shareQuality\(\), false\);/);
  assert.doesNotMatch(read("apps", "web", "build.mjs"), /vendor\/mediapipe|vendor\/three/);
  assert.ok(read("apps", "web", "src", "session", "calls.rs").includes("self.end_shares();"));
});

test("a shared screen is scaled to the picked quality and a refused pick says what to do", () => {
  assert.deepEqual(webShareQuality("sharp"), { fps: 8, width: 1920, quality: 0.8 });
  assert.equal(webShareQuality("bogus"), webShareQuality("balanced"));
  assert.deepEqual(webFrameSize(3840, 2160, 1600), { width: 1600, height: 900 });
  assert.deepEqual(webFrameSize(1001, 601, 1600), { width: 1002, height: 602 });
  assert.equal(webFrameSize(0, 720, 1600), null);
  assert.equal(webShareError({ name: "NotAllowedError" }), WEB_SHARE_REFUSED);
  assert.match(webShareError(new Error("no screens")), /no screens/);
});

test("the browser shows its server list recovery code like the desktop", () => {
  const index = read("apps", "desktop", "ui", "index.html");
  assert.ok(index.includes('<div class="entry-recovery">\n              <button class="btn-link" id="entry-show-code" data-i18n="ui.show-recovery-code">'));
  for (const cmd of ["entry_list_status", "entry_list_recovery_code"]) {
    assert.ok(rustCommands.has(cmd), cmd);
    assert.equal(webDefault(cmd).known, false, cmd);
  }
  assert.equal(webDefault("list_shareable_emojis").known, false);
});

test("voice filters are offered in the browser and follow the server's switch like the desktop", () => {
  const index = read("apps", "desktop", "ui", "index.html");
  assert.ok(index.includes('<h2 class="settings-subhead" data-i18n="ui.voice-filter">Voice Filter</h2>\n          <div class="settings-card" id="voice-filter-card"'));
  const calls = read("apps", "web", "src", "session", "calls.rs");
  assert.ok(calls.includes('self.emit("voice-filter-held"'));
  assert.ok(calls.includes("can_use_voice_filters()"));
  assert.ok(read("apps", "web", "ui", "web-bridge.js").includes("started.filter_test_frame(frame)"));
});

test("the app looks for the browser on the html element, where the bridge marks it", () => {
  assert.ok(read("apps", "web", "ui", "web-bridge.js").includes('document.documentElement.classList.add("web-app")'));
  for (const file of ["app.js", "updates.js"]) {
    assert.doesNotMatch(read("apps", "desktop", "ui", "scripts", file), /body\.classList\.contains\("web-app"\)/, file);
  }
});

test("the browser watches streams and cameras, draws on them and sets stream volume like the desktop", () => {
  const app = read("apps", "desktop", "ui", "scripts", "app.js");
  const watch = /async function watchScreen\([^)]*\) \{([\s\S]*?)\n\}/.exec(app)[1];
  assert.ok(!watch.includes("inBrowserApp()"));
  const cameras = /function syncCameraWatches\([^)]*\) \{([\s\S]*?)\n\}/.exec(app)[1];
  assert.ok(!cameras.includes("inBrowserApp()"));
  const session = read("apps", "web", "src", "session.rs");
  for (const cmd of ["watch_screen", "watch_camera", "stop_watching", "stop_watching_camera", "send_stream_ink"]) assert.ok(session.includes(`"${cmd}"`), cmd);
  const backend = read("apps", "web", "src", "session", "watch.rs");
  for (const event of ["video-frame", "camera-frame", "stream-ink", "stream-ink-allowed"]) {
    assert.ok(read("apps", "web", "src", "watching.rs").includes(`"${event}"`) || backend.includes(`"${event}"`), event);
    assert.ok(app.includes(`listen("${event}"`), event);
  }
  assert.ok(createRequire(import.meta.url)("../ui/web-voice.js").WEB_VOICE_COMMANDS.includes("set_stream_volume"));
});

test("the browser waits for a current server before joining voice, like the desktop", () => {
  assert.equal(webDefault("voice_gate").known, false);
  assert.ok(rustCommands.has("voice_gate"));
  const calls = read("apps", "web", "src", "session", "calls.rs");
  const join = calls.indexOf('"set_voice_channel" =>');
  assert.ok(join > 0 && calls.indexOf("self.voice_wait(server)", join) > join);
  assert.match(read("apps", "web", "src", "session", "voice_gate.rs"), /use commy_net::voice_gate::\{[^}]*\bwait_for\b/);
});

test("the browser keeps its own sign-in words each time the dialog shows", () => {
  const app = read("apps", "desktop", "ui", "scripts", "app.js");
  const render = /function renderInAppSignIn\(view\) \{([\s\S]*?)\n\}/.exec(app)[1];
  assert.ok(render.indexOf("if (inBrowserApp()) return showSignInCheck(view.captchaUrl);") < render.indexOf('browser.dataset.i18n ='));
  assert.ok(app.includes('if (id === "signin-intro" && inBrowserApp() && !account.signed_in) continue;'));
  const bridge = read("apps", "web", "ui", "web-bridge.js");
  assert.ok(bridge.includes('setWebText(document.getElementById("signin-go"), "web.signin.go", { host: window.location.host });'));
  assert.ok(bridge.includes('setWebText(document.getElementById("signin-intro"), "web.signin.intro");'));
  const english = require("../../desktop/ui/scripts/locales/en.js");
  const spanish = require("../../desktop/ui/scripts/locales/es.js");
  assert.equal(english["web.signin.go"], "Sign in on {host}");
  assert.equal(spanish["web.signin.go"], "Inicia sesión en {host}");
});

test("the browser promises nothing it hides or cannot do", () => {
  const bridge = read("apps", "web", "ui", "web-bridge.js");
  const words = require("../../desktop/ui/scripts/locales/en.js");
  const keys = [...bridge.matchAll(/setWebText\([^\n]*?, "(web\.[\w.]+)"(?:, [^\n]*)?\);/g)].map(m => m[1]);
  assert.equal(keys.length, 11);
  for (const key of keys) assert.ok(words[key], key);
  const said = keys.map(key => words[key]).join(" ");
  assert.match(said, /Theme, language and chat text\./);
  assert.match(said, /Check your connection when something goes wrong\./);
  assert.doesNotMatch(said, /straight|directly|relay|logs|icon/i);
  const app = read("apps", "desktop", "ui", "scripts", "app.js");
  const english = words;
  assert.ok(app.includes('t(inBrowserApp() ? "ui.group-start-browser" : "ui.group-start-desktop", { who })'));
  assert.equal(english["ui.group-start-browser"], "This is the start of your group with {who}. Messages and calls stay between the people in it.");
  assert.ok(app.includes('inBrowserApp() ? t("ui.private-chats-stay-between-you-and-the") : '));
  assert.equal(english["ui.private-chats-stay-between-you-and-the"], "Private chats stay between you and the other person.");
  assert.ok(app.includes('inBrowserApp() ? t("ui.servers-are-where-your-friends-gather") : '));
  assert.equal(english["ui.servers-are-where-your-friends-gather"], "Servers are where your friends gather: text channels, voice and screen sharing. Start one, or join a friend's with an invite.");
  assert.ok(app.includes('t(account.server_from_env && !inBrowserApp() ? "ui.account-server-from-env" : "ui.account-server-host", { host })'));
  const index = read("apps", "desktop", "ui", "index.html");
  assert.ok(index.includes('<span class="native-only" data-i18n="ui.to-use-a-different-account-server-sign"> To use a different account server, sign out and choose it on the sign-in screen.</span>'));
});

test("Switch while sharing is hidden in the browser, like the room's Switch", () => {
  const index = read("apps", "desktop", "ui", "index.html");
  assert.match(/<button [^>]*id="vp-change-source"[^>]*>/.exec(index)[0], /\bnative-only\b/);
  assert.ok(read("apps", "desktop", "ui", "scripts", "app.js").includes('tile.querySelector(".vr-switch").classList.toggle("hidden", inBrowserApp());'));
});

test("an invite handed to the web app in its address opens once it is a real invite link", () => {
  const link = "https://dev.commy.chat/i/ABCD2345#k3y-part";
  assert.equal(webInviteFromHash(`#join=${encodeURIComponent(link)}`), link);
  assert.equal(webInviteFromHash(`#join=${encodeURIComponent("https://commy.chat/i/bench-outside")}`), "https://commy.chat/i/bench-outside");
  assert.equal(webInviteFromHash(`#join=${encodeURIComponent("http://localhost:3100/i/ABCD2345")}`), "http://localhost:3100/i/ABCD2345");
  for (const bad of ["", "#k3y", "#join=", "#join=%E0%A4%A", `#join=${encodeURIComponent("javascript:alert(1)")}`, `#join=${encodeURIComponent("http://dev.commy.chat/i/ABCD2345")}`, `#join=${encodeURIComponent("https://dev.commy.chat/account")}`, `#join=${encodeURIComponent("https://me:pw@dev.commy.chat/i/ABCD2345")}`, `#join=${encodeURIComponent("https://dev.commy.chat/i/ABCD2345?next=x")}`, `#join=${encodeURIComponent(`https://dev.commy.chat/i/ABCD2345#${"k".repeat(3000)}`)}`]) {
    assert.equal(webInviteFromHash(bad), null, bad);
  }
  assert.equal(webDefault("take_pending_invite_link").known, false, "the bridge answers it from the address, not a fixed default");
});

test("a moved account sends the browser only to the new home's own web app", () => {
  assert.deepEqual(webMovedHome("https://dev.commy.chat"), { name: "dev.commy.chat", web: "https://dev.commy.chat/web/" });
  for (const bad of [null, "", "dev.commy.chat", "http://dev.commy.chat", "https://dev.commy.chat:8443", "https://me@dev.commy.chat", "https://dev.commy.chat/web/", "https://dev.commy.chat/?x=1", "javascript:alert(1)"]) {
    assert.equal(webMovedHome(bad), null, String(bad));
  }
  assert.ok(rustCommands.has("account_moved_to"), "the settings page can ask where the account went");
  const bridge = read("apps", "web", "ui", "web-bridge.js");
  assert.match(bridge, /listeners\.set\("web-account-moved"/);
  assert.match(read("apps", "web", "src", "session", "moved.rs"), /"web-account-moved"/);
});

test("Not now on the moved box goes back to the card it covered instead of closing everything", () => {
  const bridge = read("apps", "web", "ui", "web-bridge.js");
  assert.match(bridge, /movedCovered = openModalId\(\);\s*if \(typeof showModal === "function"\) showModal\("modal-web-moved"\)/);
  assert.match(bridge, /if \(covered && document\.getElementById\(covered\) && typeof showModal === "function"\) showModal\(covered\);\s*else if \(typeof hideModals === "function"\) hideModals\(\);/);
});

test("code the browser runs never reads the clock through std::time, which panics in wasm", () => {
  const { readdirSync, statSync } = require("node:fs");
  const files = dir => readdirSync(dir).flatMap(name => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? files(path) : name.endsWith(".rs") ? [path] : [];
  });
  const roots = [["apps", "web", "src"], ...["commy-core", "commy-net", "commy-view", "commy-sync", "commy-audio"].map(c => ["crates", c, "src"])];
  const stdClock = /std::time::(Instant|SystemTime)|use std::time::\{[^}]*\b(Instant|SystemTime)\b/;
  const found = [];
  for (const root of roots) {
    for (const file of files(join(repo, ...root))) {
      if (/[\\/]tests?\.rs$/.test(file)) continue;
      const text = readFileSync(file, "utf8");
      const shipped = text.split(/^#\[cfg\(test\)\]\s*\n\s*mod tests/m)[0];
      shipped.split("\n").forEach((line, i) => { if (stdClock.test(line)) found.push(`${file.slice(repo.length + 1)}:${i + 1}`); });
    }
  }
  assert.deepEqual(found, []);
});
