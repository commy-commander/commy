const WATCH_ECHO_AHEAD_SECS = 1;
const WATCH_ECHO_DRIFT_SECS = 0.3;
const WATCH_ECHO_RETRY_MS = 10000;
const WATCH_ECHO_LEAD_MS = 80;
const WATCH_ECHO_SETTLE_MS = 8000;
const WATCH_ECHO_TRIES = 3;
const WATCH_ECHO_SHARED_AHEAD_SECS = 20;
const watchEchoSound = { context: null, ready: null, triedByItself: false, waking: false };
const watchEcho = { tries: 0, triedKey: null, nodes: null, awaySince: 0, key: null, load: null, triedAt: 0, video: null, hls: null, server: null, session: null, shared: false, context: null, copy: null, anchor: null, followed: 0, heardPlayer: false, sent: 0, loud: 0, arrived: null };

function watchEchoWanted(run = activityUi.run) {
  return Boolean(run && !inBrowserApp() && state.voiceServer && watchElsewhere(run)
    && watchSourceKind(run.activity) === "plex" && isParticipant(run, activityMe()) && typeof AudioWorkletNode === "function");
}

function watchEchoKey(run) {
  const plex = watchPlex(run.activity);
  return plex ? `${run.id}:${plex.library}:${plex.item}` : null;
}

function watchEchoTarget(playback, now = watchNow()) {
  return Math.max(0, watchTargetPosition(playback, now) + WATCH_ECHO_AHEAD_SECS);
}

function syncWatchEcho(run = activityUi.run) {
  if (!watchEchoWanted(run)) {
    watchEcho.awaySince = 0;
    return dropWatchEcho("not wanted");
  }
  wakeWatchEchoSoundByItself();
  const key = watchEchoKey(run);
  if (watchEcho.key !== key) {
    dropWatchEcho("new item");
    if (!watchEcho.awaySince) watchEcho.awaySince = Date.now();
    if (Date.now() - watchEcho.awaySince < WATCH_ECHO_SETTLE_MS) return;
    paintWatchEchoHush(run);
    if (!watchEchoSoundOn()) return;
    if (watchEcho.triedKey !== key) Object.assign(watchEcho, { triedKey: key, tries: 0 });
    if (watchEcho.tries >= WATCH_ECHO_TRIES) return;
    if (Date.now() - watchEcho.triedAt < WATCH_ECHO_RETRY_MS) return;
    watchEcho.triedAt = Date.now();
    watchEcho.tries += 1;
    startWatchEcho(run, key);
    return;
  }
  followWatchEcho(run);
}

function watchEchoSoundOn() {
  const context = watchEchoSound.context;
  return Boolean(context && context.state === "running" && watchEchoSound.ready === true);
}

function watchEchoNeedsTap(run = activityUi.run) {
  return watchEchoWanted(run) && watchEchoSound.triedByItself && !watchEchoSound.waking && !watchEchoSoundOn();
}

function paintWatchEchoHush(run = activityUi.run) {
  const key = document.getElementById("watch-away-hush");
  if (key) key.classList.toggle("hidden", !watchEchoNeedsTap(run));
}

function wakeWatchEchoSoundByItself() {
  if (watchEchoSound.triedByItself || watchEchoSoundOn()) return;
  watchEchoSound.triedByItself = true;
  wakeWatchEchoSound();
}

async function wakeWatchEchoSound() {
  if (!watchEchoWanted()) return;
  watchEchoSound.waking = true;
  try {
    if (!watchEchoSound.context || watchEchoSound.context.state === "closed") {
      watchEchoSound.context = newWatchEchoContext();
      watchEchoSound.context.onstatechange = () => {
        paintWatchEchoHush();
        if (watchEchoSoundOn()) syncWatchEcho();
      };
      watchEchoSound.ready = watchEchoSound.context.audioWorklet.addModule(WATCH_SOUND_WORKLET).then(() => (watchEchoSound.ready = true));
    }
    const resumed = watchEchoSound.context.resume();
    await watchEchoSound.ready;
    await Promise.race([resumed, waitMs(WATCH_SOUND_RESUME_MS)]);
  } catch (e) {
    noteWatch("echo-sound", e && e.name);
  }
  watchEchoSound.waking = false;
  paintWatchEchoHush();
  if (watchEchoSoundOn()) syncWatchEcho();
}

function newWatchEchoContext() {
  try {
    return new AudioContext({ sampleRate: WATCH_SOUND_RATE });
  } catch (e) {
    noteWatch("echo-rate", e && e.name);
    return new AudioContext();
  }
}

function wireWatchEchoSound() {
  for (const kind of ["pointerdown", "touchend", "keydown"]) document.addEventListener(kind, wakeWatchEchoSound, { capture: true, passive: true });
  const key = document.getElementById("watch-away-hush");
  if (key) key.addEventListener("click", wakeWatchEchoSound);
}

wireWatchEchoSound();

function followWatchEcho(run) {
  const video = watchEcho.video;
  if (!video || !watchEcho.context || video.readyState < HTMLMediaElement.HAVE_METADATA) return;
  const target = watchEchoTarget(run.playback);
  if (Math.abs(video.currentTime - target) > WATCH_ECHO_DRIFT_SECS) {
    video.currentTime = target;
    watchEcho.anchor = watchAnchor();
  }
  if (run.playback.playing && video.paused) video.play().catch(() => {});
  if (!run.playback.playing && !video.paused) video.pause();
}

async function watchEchoStream(plex) {
  const shared = await invoke("plex_screen_stream", { server: plex.library, item: plex.item }).catch(() => null);
  if (shared) return { ...shared, session: null, shared: true };
  return invoke("plex_play", { server: plex.library, item: plex.item, choice: { ...plexChoice({}), maxKbps: 720, maxHeight: 360 } });
}

async function startWatchEcho(run, key) {
  const plex = watchPlex(run.activity);
  const load = {};
  Object.assign(watchEcho, { key, load, server: plex.library });
  const current = () => watchEcho.load === load;
  try {
    const stream = await watchEchoStream(plex);
    if (!current()) return stopPlexSession(plex.library, stream && stream.session);
    watchEcho.session = stream.session || null;
    watchEcho.shared = Boolean(stream.shared);
    noteWatch("echo-stream", watchEcho.shared ? "the tv's" : "own");
    const video = document.createElement("video");
    video.id = "watch-echo-copy";
    video.className = "hidden";
    video.playsInline = true;
    video.preload = "auto";
    video.setAttribute("aria-hidden", "true");
    video.crossOrigin = "anonymous";
    const fromStream = Boolean(stream.hls) && watchStreamCopyWanted();
    video.muted = fromStream;
    document.body.appendChild(video);
    watchEcho.video = video;
    video.addEventListener("error", () => current() && dropWatchEcho(`video error ${video.error ? video.error.code : "unknown"}`), { once: true });
    video.addEventListener("loadedmetadata", () => current() && activityUi.run && followWatchEcho(activityUi.run), { once: true });
    video.addEventListener("pause", () => current() && noteWatch("echo-paused", video.currentTime.toFixed(1)));
    const url = plexMediaUrl(stream.path);
    if (stream.hls) {
      const Hls = await loadHlsLibrary();
      if (!current()) return;
      if (!Hls || !Hls.isSupported()) return dropWatchEcho("no hls");
      const ahead = watchEcho.shared ? WATCH_ECHO_SHARED_AHEAD_SECS : PLEX_BUFFER_AHEAD_SECS;
      const hls = new Hls({ enableWorker: true, maxBufferLength: ahead, maxMaxBufferLength: ahead, backBufferLength: PLEX_BUFFER_BEHIND_SECS });
      watchEcho.hls = hls;
      if (fromStream) {
        const copy = watchStreamCopy();
        watchEcho.copy = copy;
        hls.on(Hls.Events.BUFFER_APPENDING, (_, piece) => {
          if (watchEcho.hls === hls && piece && piece.data) watchStreamAppend(copy, piece.type, piece.data, video.currentTime);
        });
      }
      hls.on(Hls.Events.ERROR, (_, data) => {
        if (data && data.fatal && watchEcho.hls === hls) dropWatchEcho(`hls ${data.details || data.type || "fatal"}`);
      });
      hls.loadSource(url);
      hls.attachMedia(video);
    } else {
      video.src = url;
    }
    await tapWatchEcho(video, current);
  } catch (e) {
    noteWatch("echo-failed", e && (e.name || e.message || String(e)));
    if (current()) dropWatchEcho("failed");
  }
}

async function tapWatchEcho(video, current) {
  const context = watchEchoSound.context;
  if (!current()) return;
  if (!watchEchoSoundOn()) return dropWatchEcho("sound off");
  watchEcho.context = context;
  const source = context.createMediaElementSource(video);
  const tap = watchSoundTapNode(context);
  const silent = context.createGain();
  silent.gain.value = 0;
  tap.port.onmessage = event => sendWatchEcho(event.data, context.sampleRate);
  source.connect(tap).connect(silent).connect(context.destination);
  watchEcho.nodes = [source, tap, silent];
  watchEcho.anchor = watchAnchor();
  noteWatch("echo-on", video.muted ? "stream" : "player");
  if (activityUi.run) followWatchEcho(activityUi.run);
}

function watchEchoPiece(at, samples, rate) {
  if (watchSoundIsLoud(samples)) watchEcho.heardPlayer = true;
  const copy = watchEcho.copy;
  if (watchEcho.heardPlayer || !copy) return { samples, leadMs: WATCH_ECHO_LEAD_MS };
  const video = watchEcho.video;
  if (video.seeking || video.readyState < HTMLMediaElement.HAVE_FUTURE_DATA) {
    watchEcho.anchor = watchAnchor();
    return null;
  }
  if (watchEcho.anchor.at === null || watchEcho.followed % WATCH_STREAM_FOLLOW_EVERY === 0) {
    watchEcho.anchor = watchAnchorAdd(watchEcho.anchor, video.currentTime - watchEcho.context.currentTime);
    watchStreamFollow(copy, video.currentTime);
  }
  watchEcho.followed += 1;
  return { samples: watchStreamPiece(copy, at, rate, watchEcho.anchor.at, samples.length), leadMs: WATCH_STREAM_LEAD_MS };
}

function sendWatchEcho({ at, samples: tapped }, rate) {
  const video = watchEcho.video;
  if (!video || video.paused || !state.voiceServer) return;
  const piece = watchEchoPiece(at, tapped, rate);
  if (!piece) return;
  const samples = piece.samples;
  watchEcho.sent += 1;
  watchEcho.tries = 0;
  if (watchSoundIsLoud(samples)) watchEcho.loud += 1;
  invokeWithBytes("watch_sound", new Uint8Array(samples.buffer, samples.byteOffset, samples.byteLength), {
    headers: { "x-commy-rate": String(rate), "x-commy-at": String(at), "x-commy-lead": String(piece.leadMs), "x-commy-room": String(WATCH_ECHO_AHEAD_SECS * 1000) },
  }).then(arrived => {
    watchEcho.arrived = arrived;
  }).catch(() => {});
}

function dropWatchEcho(reason = "stopped") {
  const had = watchEcho.key !== null;
  if (had) noteWatch("echo-drop", reason);
  const { video, hls, nodes, copy, server, session } = watchEcho;
  Object.assign(watchEcho, { nodes: null, key: null, load: null, video: null, hls: null, server: null, session: null, shared: false, context: null, copy: null, anchor: null, followed: 0, heardPlayer: false, sent: 0, loud: 0, arrived: null });
  if (hls) hls.destroy();
  if (copy) watchStreamClose(copy);
  if (video) {
    video.pause();
    video.removeAttribute("src");
    video.load();
    video.remove();
  }
  for (const node of nodes || []) {
    try {
      node.disconnect();
    } catch {
      noteWatch("echo-unhook");
    }
  }
  if (nodes) nodes[1].port.onmessage = null;
  if (session) stopPlexSession(server, session);
  if (had) invoke("watch_sound_stop").catch(() => {});
}

function watchEchoWords() {
  if (!watchEchoWanted()) return [];
  const arrived = watchEcho.arrived;
  const found = arrived && arrived.room ? ` tv ${arrived.foundMs} ms moved ${arrived.movedMs} ms` : "";
  if (!watchEchoSoundOn()) return [`tv echo waiting for a tap, sound ${watchEchoSound.context ? watchEchoSound.context.state : "none"}`];
  const video = watchEcho.video;
  const words = [
    `tv echo tries ${watchEcho.tries} sent ${watchEcho.sent} with sound ${watchEcho.loud} from ${watchEcho.heardPlayer ? "player" : watchEcho.copy ? "stream" : "nothing yet"}${found}`,
    ...(video ? [`tv copy video ${video.paused ? "paused" : "playing"} ready ${video.readyState} at ${video.currentTime.toFixed(1)}`] : []),
  ];
  if (!arrived) return words;
  return [
    ...words,
    `tv copy arrived ${arrived.pieces} with sound ${arrived.sounding} late ${arrived.late} ahead ${arrived.aheadMs} ms of ${arrived.depthMs}`,
    `tv mic ${arrived.micDb} dB sent ${arrived.sentDb} dB while the movie sounds`,
    `tv dialogue ${arrived.dialogue ?? 0} dropped ${arrived.dropped ?? 0}`,
  ];
}
