"use strict";

(() => {
  const listeners = new Map();
  let nextListener = 1;

  function emit(event, payloadJson) {
    const payload = payloadJson === undefined || payloadJson === "" ? null : JSON.parse(payloadJson);
    for (const callback of (listeners.get(event) || new Map()).values()) {
      try {
        callback({ event, payload });
      } catch (e) {
        console.error(e);
      }
    }
  }

  function storage() {
    try {
      return window.localStorage;
    } catch {
      return null;
    }
  }

  function tabStorage() {
    try {
      return window.sessionStorage;
    } catch {
      return null;
    }
  }

  const browserCopy = webBrowserCopy((() => {
    try {
      return window.indexedDB || null;
    } catch {
      return null;
    }
  })());

  let pendingInvite = null;
  function holdInviteFromAddress() {
    const link = webInviteFromHash(window.location.hash);
    if (!link) return false;
    pendingInvite = link;
    tabStorage()?.setItem(WEB_PENDING_INVITE_KEY, link);
    window.history.replaceState(window.history.state, "", window.location.pathname + window.location.search);
    return true;
  }
  holdInviteFromAddress();
  window.addEventListener("hashchange", () => {
    if (holdInviteFromAddress()) emit("invite-link", "");
  });

  function takePendingInvite() {
    const link = pendingInvite || tabStorage()?.getItem(WEB_PENDING_INVITE_KEY) || null;
    pendingInvite = null;
    tabStorage()?.removeItem(WEB_PENDING_INVITE_KEY);
    return link;
  }

  const host = {
    async request(method, path, body) {
      const init = { method, credentials: "same-origin", headers: {} };
      if (body !== undefined && body !== null) {
        init.headers["content-type"] = "application/json";
        init.body = body;
      }
      const res = await fetch(path, init);
      return webReplyLine(res.status, await res.text());
    },
    async fetchBytes(url, waitMs = WEB_PICTURE_WAIT_MS) {
      const stop = new AbortController();
      const timer = setTimeout(() => stop.abort(), waitMs);
      try {
        const res = await fetch(url, { credentials: "omit", signal: stop.signal });
        return res.ok ? new Uint8Array(await res.arrayBuffer()) : null;
      } catch {
        return null;
      } finally {
        clearTimeout(timer);
      }
    },
    async storageRequest(method, url, headersJson, body, waitMs = WEB_PICTURE_WAIT_MS) {
      const stop = new AbortController();
      const timer = setTimeout(() => stop.abort(), waitMs);
      try {
        const init = { method, credentials: "omit", headers: JSON.parse(headersJson || "{}"), signal: stop.signal };
        if (body && body.length) init.body = body.slice();
        const res = await fetch(url, init);
        const bytes = method === "HEAD" ? null : new Uint8Array(await res.arrayBuffer());
        return { status: res.status, body: bytes };
      } catch {
        return { status: 0, body: null };
      } finally {
        clearTimeout(timer);
      }
    },
    async putBytes(url, body, waitMs = WEB_PICTURE_STORE_MS) {
      const stop = new AbortController();
      const timer = setTimeout(() => stop.abort(), waitMs);
      try {
        const res = await fetch(url, { method: "PUT", credentials: "omit", body: body.slice(), signal: stop.signal });
        return res.ok;
      } catch {
        return false;
      } finally {
        clearTimeout(timer);
      }
    },
    load(key) {
      const store = storage();
      return store ? store.getItem(key) : null;
    },
    save(key, value) {
      const store = storage();
      if (store) store.setItem(key, value);
    },
    remove(key) {
      const store = storage();
      if (store) store.removeItem(key);
    },
    copyLoad: () => browserCopy.load(),
    copyWrite: changes => browserCopy.write(changes),
    copyClear: () => browserCopy.clear(),
    emit,
  };

  const voice = webVoice(window, { testFrame: frame => (started ? started.filter_test_frame(frame) : null) });
  let voicePrefs = webVoicePrefs(host.load(WEB_VOICE_PREFS_KEY));
  voice.configure(voicePrefs);
  let started = null;
  host.startVoice = () => voice.start(frame => started && started.voice_frame(frame));
  host.stopVoice = () => voice.stop();
  host.holdDevices = (mic, speaker) => {
    voice.hold({ mic, speaker }).catch(() => {});
  };
  host.playVoice = (peer, pcm) => voice.play(peer, pcm.slice());
  const voicePack = webVoicePack(window, emit);

  const client = import("./pkg/commy_web_client.js").then(async module => {
    await module.default();
    started = new module.WebClient(host, window.location.origin, webRelays(document));
    return started;
  });

  async function backend(cmd, args) {
    const reply = await (await client).invoke(cmd, JSON.stringify(args || {}));
    return JSON.parse(reply);
  }

  async function fileBytes(cmd, args) {
    const bytes = await (await client).file_bytes(cmd, JSON.stringify(args || {}));
    if (cmd === "download_attachment") return webSaveFile(document, URL, bytes, args && args.filename);
    if (cmd === "drive_download") return webSaveFile(document, URL, bytes, args && args.name);
    return bytes.buffer;
  }

  async function attachPicked(cmd, args) {
    const file = await webPickFile(document, args && args.kind);
    if (!file) return cmd === "drive_upload" ? false : null;
    if (file.size > WEB_MAX_SEND_BYTES) throw WEB_SEND_TOO_LARGE;
    const data = new Uint8Array(await file.arrayBuffer());
    const web = await client;
    if (cmd === "drive_upload") return JSON.parse(await web.drive_upload(args.serverId, args.channelId, args.parentId || undefined, file.name, data));
    const poster = await webVideoPoster(file);
    const sent = cmd === "attach_file" ? web.attach(args.serverId, args.channelId, file.name, data, poster) : web.attach_dm(args.userId, file.name, data, poster);
    return JSON.parse(await sent);
  }

  async function webVideoPoster(file) {
    if (typeof window.wantsPoster !== "function" || !window.wantsPoster(file.name, file.size)) return undefined;
    return (await window.videoPosterJpeg(file)) || undefined;
  }

  const screen = { stream: null, reader: null, timer: null, video: null, busy: false, lastAt: 0, pick: null, canvas: null };

  function stopScreenCapture() {
    const stream = screen.stream;
    screen.stream = null;
    clearInterval(screen.timer);
    screen.timer = null;
    if (screen.reader) screen.reader.cancel().catch(() => {});
    screen.reader = null;
    if (screen.video) screen.video.srcObject = null;
    screen.video = null;
    if (stream) for (const track of stream.getTracks()) track.stop();
  }

  async function sendScreenFrame(source, width, height, stream) {
    const size = webFrameSize(width, height, screen.pick.width);
    if (!size) return;
    if (!screen.canvas) screen.canvas = typeof OffscreenCanvas === "function" ? new OffscreenCanvas(2, 2) : document.createElement("canvas");
    const canvas = screen.canvas;
    canvas.width = size.width;
    canvas.height = size.height;
    canvas.getContext("2d").drawImage(source, 0, 0, size.width, size.height);
    const blob = canvas.convertToBlob
      ? await canvas.convertToBlob({ type: "image/jpeg", quality: screen.pick.quality })
      : await new Promise(resolve => canvas.toBlob(resolve, "image/jpeg", screen.pick.quality));
    if (!blob || screen.stream !== stream) return;
    (await client).screen_frame(size.width, size.height, new Uint8Array(await blob.arrayBuffer()));
  }

  function due() {
    const now = performance.now();
    if (screen.busy || now - screen.lastAt < 1000 / screen.pick.fps) return false;
    screen.lastAt = now;
    return true;
  }

  async function readScreenFrames(track, stream) {
    const reader = new MediaStreamTrackProcessor({ track }).readable.getReader();
    screen.reader = reader;
    while (screen.stream === stream) {
      const { value: frame, done } = await reader.read().catch(() => ({ done: true }));
      if (done) return;
      if (due()) {
        screen.busy = true;
        try { await sendScreenFrame(frame, frame.displayWidth, frame.displayHeight, stream); } catch {}
        screen.busy = false;
      }
      frame.close();
    }
  }

  function pollScreenFrames(stream) {
    const video = document.createElement("video");
    video.muted = true;
    video.playsInline = true;
    video.srcObject = stream;
    video.play().catch(() => {});
    screen.video = video;
    screen.timer = setInterval(async () => {
      if (screen.stream !== stream || !video.videoWidth || !due()) return;
      screen.busy = true;
      try { await sendScreenFrame(video, video.videoWidth, video.videoHeight, stream); } catch {}
      screen.busy = false;
    }, Math.round(1000 / screen.pick.fps));
  }

  async function startScreenShare(args) {
    if (!navigator.mediaDevices || typeof navigator.mediaDevices.getDisplayMedia !== "function") throw WEB_SHARE_UNSUPPORTED;
    const pick = webShareQuality(args && args.quality);
    let stream;
    try {
      stream = await navigator.mediaDevices.getDisplayMedia({ video: { frameRate: { ideal: pick.fps, max: pick.fps } }, audio: false });
    } catch (e) {
      throw webShareError(e);
    }
    stopScreenCapture();
    try {
      await backend("start_screen_share", args);
    } catch (e) {
      for (const track of stream.getTracks()) track.stop();
      throw e;
    }
    Object.assign(screen, { stream, pick, busy: false, lastAt: 0 });
    const [track] = stream.getVideoTracks();
    track.addEventListener("ended", () => {
      if (screen.stream !== stream) return;
      stopScreenCapture();
      emit("screen-share-ended");
    }, { once: true });
    if (typeof MediaStreamTrackProcessor === "function") readScreenFrames(track, stream).catch(() => {});
    else pollScreenFrames(stream);
    return null;
  }

  async function stopScreenShare(args) {
    stopScreenCapture();
    return backend("stop_screen_share", args);
  }

  async function pickImage() {
    const file = await webPickFile(document, "image");
    if (!file) return null;
    if (file.size > WEB_MAX_PICKED_IMAGE_BYTES) throw WEB_IMAGE_TOO_LARGE;
    return webReadDataUrl(file, FileReader);
  }

  async function pickSound() {
    const file = await webPickFile(document, "sound");
    if (!file) return null;
    if (file.size > WEB_MAX_PICKED_SOUND_BYTES) throw WEB_SOUND_TOO_LARGE;
    return [webSoundName(file.name), await webReadDataUrl(file, FileReader)];
  }

  async function fetchCatalogImage(args) {
    const url = String((args && args.url) || "");
    const { source, max } = await backend("catalog_media_path", { url });
    let res;
    try {
      res = await fetch(webCatalogPath(url), { credentials: "same-origin" });
    } catch {
      throw `${source} could not be reached right now`;
    }
    const refusal = webCatalogRefusal(source, res, max);
    if (refusal) throw refusal;
    const image = await res.blob();
    if (image.size > max) throw "that image is too large";
    return webReadDataUrl(image, FileReader);
  }

  let unlocked = null;

  function unlockModal() {
    let modal = document.getElementById("modal-web-unlock");
    if (modal) return modal;
    modal = document.createElement("div");
    modal.className = "modal modal-signin hidden";
    modal.id = "modal-web-unlock";
    modal.innerHTML = `
      <img class="signin-logo" src="images/commy-star.svg" alt="" />
      <h2>Open your servers here</h2>
      <p>Signing in to your account opens your servers in this browser.</p>
      <div class="signin-start" id="web-unlock-ask-row">
        <button class="btn-primary signin-go" id="web-unlock-ask">Try again</button>
      </div>
      <div class="signin-status hidden" id="web-unlock-wait"><span class="signin-spinner"></span><span id="web-unlock-wait-text"></span></div>
      <div class="signin-note" id="web-unlock-detail"></div>
      <div class="web-unlock-code" id="web-unlock-code-row">
        <input id="web-unlock-code" type="text" autocomplete="off" spellcheck="false" placeholder="Recovery code" />
        <button class="btn-secondary btn-small" id="web-unlock-code-use">Use code</button>
      </div>
      <div class="signin-error hidden" id="web-unlock-error"></div>`;
    document.getElementById("modal-signin").after(modal);
    modal.querySelector("#web-unlock-ask").onclick = () => run("web_try_again");
    modal.querySelector("#web-unlock-code-use").onclick = () => {
      const input = modal.querySelector("#web-unlock-code");
      run("entry_list_use_recovery_code", { code: input.value }).then(() => { input.value = ""; });
    };
    return modal;
  }

  function paintUnlock(view) {
    const modal = unlockModal();
    const asking = view.state === "asking" || view.state === "opening";
    modal.querySelector("#web-unlock-ask-row").classList.toggle("hidden", asking);
    modal.querySelector("#web-unlock-code-row").classList.toggle("hidden", view.state === "opening");
    modal.querySelector("#web-unlock-wait").classList.toggle("hidden", !asking);
    modal.querySelector("#web-unlock-wait-text").textContent = asking ? webUnlockText(view) : "";
    modal.querySelector("#web-unlock-detail").textContent = asking ? "" : webUnlockText(view);
  }

  function showUnlockError(message) {
    const box = unlockModal().querySelector("#web-unlock-error");
    box.textContent = message;
    box.classList.toggle("hidden", !message);
  }

  async function run(cmd, args) {
    showUnlockError("");
    try {
      settle(await backend(cmd, args));
    } catch (e) {
      showUnlockError(String(e));
    }
  }

  let resolveUnlocked = null;
  let serversLoaded = false;
  let opened = false;
  const starting = { signedIn: null, unlock: null, here: 0, total: 0, at: Date.now() };

  function startupView() {
    return webStartupView({ ...starting, online: navigator.onLine, loaded: serversLoaded, waitedMs: Date.now() - starting.at });
  }

  function whenServersLoad() {
    if (serversLoaded) return Promise.resolve();
    return new Promise(resolve => {
      const done = () => { serversLoaded = true; resolve(); };
      listeners.get("web-servers-loaded").set(-1, done);
      setTimeout(done, WEB_SERVER_WAIT_MS);
    });
  }

  function unlockCardShown() {
    const modal = document.getElementById("modal-web-unlock");
    return Boolean(modal) && !modal.classList.contains("hidden");
  }

  function anotherCardShown() {
    const backdrop = document.getElementById("modal-backdrop");
    if (!backdrop || backdrop.classList.contains("hidden")) return false;
    return [...document.querySelectorAll(".modal")].some(modal => modal.id !== "modal-web-unlock" && !modal.classList.contains("hidden"));
  }

  function settle(view) {
    starting.unlock = view.state;
    const opening = view.state === "unlocked";
    if (opened) return;
    opened = opening;
    paintUnlock(opening ? { state: "opening", detail: "" } : view);
    if (opening) whenServersLoad().then(() => resolveUnlocked && resolveUnlocked());
    if (opening && anotherCardShown()) return;
    if (typeof showModal === "function") showModal("modal-web-unlock");
  }

  const closeWarning = webCloseWarning({ page: window, waiting: () => (started ? started.waiting_messages() : 0) });

  function stepAside() {
    closeWarning.off();
    window.location.reload();
  }

  const oneTab = webOneTab({ locks: navigator.locks, storage: window.sessionStorage, reload: stepAside, page: window });

  function elsewhereModal() {
    let modal = document.getElementById("modal-web-elsewhere");
    if (modal) return modal;
    modal = document.createElement("div");
    modal.className = "modal modal-signin hidden";
    modal.id = "modal-web-elsewhere";
    modal.innerHTML = `
      <img class="signin-logo" src="images/commy-star.svg" alt="" />
      <h2>Commy is open in another tab</h2>
      <p>Commy runs in one tab at a time in this browser, so your calls and messages stay in one place.</p>
      <div class="signin-start">
        <button class="btn-primary signin-go" id="web-elsewhere-here">Use Here</button>
      </div>`;
    document.getElementById("modal-signin").after(modal);
    modal.querySelector("#web-elsewhere-here").onclick = () => oneTab.takeOver();
    return modal;
  }

  function untilUnlocked() {
    if (!unlocked) {
      unlocked = new Promise(resolve => { resolveUnlocked = resolve; });
      oneTab.claim().then(where => {
        if (where === "elsewhere") {
          starting.unlock = "elsewhere";
          elsewhereModal();
          if (typeof showModal === "function") showModal("modal-web-elsewhere");
          return;
        }
        backend("web_unlock").then(settle, e => {
          settle({ state: "locked", detail: "" });
          showUnlockError(String(e));
        });
      });
    }
    return unlocked;
  }

  let movedShownFor = null;
  let movedCovered = null;

  function openModalId() {
    const backdrop = document.getElementById("modal-backdrop");
    if (!backdrop || backdrop.classList.contains("hidden")) return null;
    const open = [...document.querySelectorAll(".modal")].find(m => !m.classList.contains("hidden") && m.id !== "modal-web-moved");
    return open ? open.id : null;
  }

  function movedModal() {
    let modal = document.getElementById("modal-web-moved");
    if (modal) return modal;
    modal = document.createElement("div");
    modal.className = "modal modal-signin hidden";
    modal.id = "modal-web-moved";
    modal.innerHTML = `
      <img class="signin-logo" src="images/commy-star.svg" alt="" />
      <h2>Your account moved</h2>
      <p id="web-moved-lead"></p>
      <div class="signin-start">
        <button class="btn-primary signin-go" id="web-moved-go">Sign In There</button>
      </div>
      <div class="signin-note"><button class="btn-link" id="web-moved-later">Not now</button></div>
      <div class="signin-error hidden" id="web-moved-error"></div>`;
    document.getElementById("modal-signin").after(modal);
    modal.querySelector("#web-moved-later").onclick = () => {
      const covered = movedCovered;
      movedCovered = null;
      if (covered && document.getElementById(covered) && typeof showModal === "function") showModal(covered);
      else if (typeof hideModals === "function") hideModals();
    };
    return modal;
  }

  async function followMove(home) {
    const error = movedModal().querySelector("#web-moved-error");
    error.classList.add("hidden");
    try {
      await backend("account_sign_out");
    } catch (e) {
      error.textContent = String(e);
      error.classList.remove("hidden");
      return;
    }
    window.location.assign(home.web);
  }

  function tellMoved(view) {
    const home = webMovedHome(view && view.moved_to);
    if (!home || movedShownFor === home.web) return;
    movedShownFor = home.web;
    const modal = movedModal();
    modal.querySelector("#web-moved-lead").textContent = `Your account now lives on ${home.name}. Sign in there to keep your identity, profile and servers.`;
    modal.querySelector("#web-moved-go").onclick = () => followMove(home);
    (unlocked || Promise.resolve()).then(() => setTimeout(() => {
      movedCovered = openModalId();
      if (typeof showModal === "function") showModal("modal-web-moved");
    }, 0));
  }

  function showNotice(args) {
    const Notice = window.Notification;
    if (!Notice || Notice.permission !== "granted") return null;
    const notice = webNotice(args);
    try {
      const shown = new Notice(notice.title, notice.options);
      shown.onclick = () => {
        window.focus();
        shown.close();
        if (notice.target) emit("notification-clicked", JSON.stringify(notice.target));
      };
    } catch (e) {
      console.warn(e);
    }
    return null;
  }

  function askForNotices() {
    const Notice = window.Notification;
    const store = storage();
    if (!Notice || Notice.permission !== "default" || !store) return;
    try {
      if (store.getItem(WEB_NOTICE_ASKED_KEY)) return;
      store.setItem(WEB_NOTICE_ASKED_KEY, "1");
    } catch {
      return;
    }
    Notice.requestPermission().catch(() => {});
  }

  async function setVoice(cmd, args) {
    voicePrefs = webVoiceApply(voicePrefs, cmd, args);
    host.save(WEB_VOICE_PREFS_KEY, JSON.stringify(voicePrefs));
    await voice.configure(voicePrefs);
    return backend("get_voice_settings");
  }

  async function startMicTest() {
    if (!(await voice.startTest())) throw WEB_MIC_REFUSED;
    return null;
  }

  async function speech(cmd, args, options) {
    if (cmd === "voice_pack_status") return voicePack.status();
    if (cmd === "voice_pack_download") return voicePack.download(args);
    if (cmd === "voice_pack_file") return voicePack.file(args);
    if (cmd === "speech_stop") return voice.hush();
    const clip = webSpeechClip(args, options);
    await voice.speak(clip.samples, clip.rate, clip.append);
    return null;
  }

  async function invoke(cmd, args, options) {
    const fallback = webDefault(cmd);
    if (fallback.known) return fallback.value;
    if (cmd === "startup_status" || cmd === "startup_first_load") return startupView();
    if (cmd === "startup_continue") return null;
    if (cmd === "account_status") {
      const status = await backend(cmd, args);
      starting.signedIn = Boolean(status && status.signed_in);
      return status;
    }
    if (cmd === "take_pending_invite_link") return takePendingInvite();
    if (cmd === "open_url") return openLinkInNewTab(window, args && args.url);
    if (cmd === "account_begin_sign_in") {
      window.location.assign(webSignInUrl(window.location.origin, window.location.pathname));
      return new Promise(() => {});
    }
    if (cmd === "account_sign_out" || cmd === "account_delete_finish") {
      await backend(cmd, args);
      window.location.reload();
      return new Promise(() => {});
    }
    if (cmd === "save_image") return webSaveFile(document, URL, args, webSavedImageName(options));
    if (WEB_BYTE_COMMANDS.includes(cmd)) return fileBytes(cmd, args);
    if (WEB_PICKED_COMMANDS.includes(cmd)) return attachPicked(cmd, args);
    if (cmd === "notify") return showNotice(args);
    if (cmd === "start_screen_share") return startScreenShare(args);
    if (cmd === "stop_screen_share") return stopScreenShare(args);
    if (cmd === "pick_image") return pickImage();
    if (cmd === "pick_sound") return pickSound();
    if (cmd === "fetch_catalog_image") return fetchCatalogImage(args);
    if (WEB_VOICE_COMMANDS.includes(cmd)) return setVoice(cmd, args);
    if (WEB_SPEECH_COMMANDS.includes(cmd)) return speech(cmd, args, options);
    if (cmd === "list_audio_devices") return voice.devices();
    if (cmd === "start_mic_test") return startMicTest();
    if (cmd === "stop_mic_test") return voice.stopTest();
    if (cmd === "mic_level") return voice.level();
    if (cmd === "get_user") {
      await untilUnlocked();
      if (unlockCardShown() && typeof hideModals === "function") hideModals();
      document.addEventListener("pointerdown", askForNotices, { once: true, capture: true });
    }
    return backend(cmd, args);
  }

  let talking = false;
  function talk(down) {
    if (talking === down) return;
    talking = down;
    backend("press_talk", { pressed: down }).catch(() => {});
  }

  function onVoiceKey(e) {
    if (e.repeat || !unlocked || e.target?.classList?.contains("hotkey-input") || typeof hotkeyFromEvent !== "function") return;
    const action = webHotkeyAction(voicePrefs, hotkeyFromEvent(e));
    if (!action) return;
    e.preventDefault();
    if (action === "talk") return talk(true);
    document.getElementById(action === "mute" ? "mute-btn" : "deafen-btn")?.click();
  }

  window.addEventListener("keydown", onVoiceKey, true);
  window.addEventListener("keyup", () => talk(false), true);
  window.addEventListener("blur", () => talk(false));

  let sessionCheckedAt = Date.now();
  async function checkSession() {
    sessionCheckedAt = Date.now();
    const answer = await backend("web_check_session").catch(() => null);
    if (answer && answer.signed_out) window.location.reload();
  }
  const checkSessionSoon = () => { if (webSessionCheckDue(sessionCheckedAt, Date.now())) checkSession(); };
  setInterval(checkSession, WEB_SESSION_CHECK_MS);

  const nudge = () => {
    checkSessionSoon();
    if (unlocked) backend("web_nudge").catch(() => {});
  };
  window.addEventListener("online", nudge);
  window.addEventListener("focus", checkSessionSoon);
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") nudge();
    else if (unlocked) backend("web_keep_copy").catch(() => {});
  });
  window.addEventListener("pagehide", () => { if (unlocked) backend("web_farewell").catch(() => {}); });
  window.addEventListener("pageshow", e => { if (e.persisted) nudge(); });

  listeners.set("web-unlock-changed", new Map([[0, e => (e.payload.state === "unlocked" ? settle(e.payload) : !opened && paintUnlock(e.payload))]]));
  listeners.set("web-servers-loaded", new Map([[0, () => { serversLoaded = true; }]]));
  listeners.set("web-servers-progress", new Map([[0, e => Object.assign(starting, { here: e.payload.here, total: e.payload.total })]]));
  listeners.set("web-account-moved", new Map([[0, e => tellMoved(e.payload)]]));

  window.__TAURI__ = {
    core: {
      invoke,
      convertFileSrc: (path, protocol) => webFileSrc(path, protocol),
    },
    event: {
      listen(event, callback) {
        const id = nextListener++;
        if (!listeners.has(event)) listeners.set(event, new Map());
        listeners.get(event).set(id, callback);
        return Promise.resolve(() => listeners.get(event).delete(id));
      },
      emitTo: () => Promise.resolve(),
    },
  };
  document.documentElement.classList.add("web-app");
  function setWebText(element, key, vars) {
    if (!element) return;
    element.removeAttribute("data-i18n");
    element.textContent = t(key, vars);
  }
  const settingNote = id => document.getElementById(id)?.closest(".setting-row")?.querySelector(".setting-sub");
  function sayWebWords() {
    setWebText(document.getElementById("signin-go"), "web.signin.go", { host: window.location.host });
    setWebText(document.querySelector("#signin-start .signin-note"), "web.signin.note");
    setWebText(document.getElementById("signin-intro"), "web.signin.intro");
    setWebText(document.querySelector('[data-i18n="settings.intro.appearance"]'), "web.intro.appearance");
    setWebText(document.querySelector('[data-i18n="settings.intro.diagnostics"]'), "web.intro.diagnostics");
    setWebText(document.querySelector(".conn-test-intro .setting-sub"), "web.connTest");
    setWebText(settingNote("nc-toggle"), "web.noiseCancel");
    setWebText(settingNote("mic-test-btn"), "web.micTest");
    setWebText(document.querySelector('[data-i18n="settings.intro.keybinds"]'), "web.intro.keybinds");
    setWebText(settingNote("talk-key"), "web.talkKey");
    setWebText(settingNote("mute-key"), "web.muteKey");
  }
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", sayWebWords);
  else sayWebWords();
})();
