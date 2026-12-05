const WATCH_ECHO_AHEAD_SECS = 1;
const WATCH_ECHO_DRIFT_SECS = 0.3;
const WATCH_ECHO_RETRY_MS = 10000;
const WATCH_ECHO_LEAD_MS = 80;
const watchEcho = { key: null, load: null, triedAt: 0, video: null, hls: null, server: null, session: null, context: null, copy: null, anchor: null, followed: 0, heardPlayer: false, sent: 0, loud: 0, arrived: null };

function watchEchoWanted(run = activityUi.run) {
  return Boolean(run && !inBrowserApp() && state.voiceServer && watchElsewhere(run)
    && watchSourceKind(run.activity) === "plex" && isParticipant(run, activityMe()) && typeof AudioWorkletNode === "function");
}

function watchEchoKey(run) {
  const plex = watchPlex(run.activity);
  return plex ? `${run.id}:${plex.library}:${plex.item}` : null;
}

function watchEchoTarget(playback, now = Date.now()) {
  return Math.max(0, watchTargetPosition(playback, now) + WATCH_ECHO_AHEAD_SECS);
}

function syncWatchEcho(run = activityUi.run) {
  if (!watchEchoWanted(run)) return dropWatchEcho();
  const key = watchEchoKey(run);
  if (watchEcho.key !== key) {
    dropWatchEcho();
    if (Date.now() - watchEcho.triedAt < WATCH_ECHO_RETRY_MS) return;
    watchEcho.triedAt = Date.now();
    startWatchEcho(run, key);
    return;
  }
  followWatchEcho(run);
}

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

async function startWatchEcho(run, key) {
  const plex = watchPlex(run.activity);
  const load = {};
  Object.assign(watchEcho, { key, load, server: plex.library });
  const current = () => watchEcho.load === load;
  try {
    const stream = await invoke("plex_play", { server: plex.library, item: plex.item, choice: plexChoice({}) });
    if (!current()) return stopPlexSession(plex.library, stream && stream.session);
    watchEcho.session = stream.session || null;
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
    video.addEventListener("error", () => current() && dropWatchEcho(), { once: true });
    video.addEventListener("loadedmetadata", () => current() && activityUi.run && followWatchEcho(activityUi.run), { once: true });
    const url = plexMediaUrl(stream.path);
    if (stream.hls) {
      const Hls = await loadHlsLibrary();
      if (!current()) return;
      if (!Hls || !Hls.isSupported()) return dropWatchEcho();
      const hls = new Hls({ enableWorker: true, maxBufferLength: PLEX_BUFFER_AHEAD_SECS, backBufferLength: PLEX_BUFFER_BEHIND_SECS });
      watchEcho.hls = hls;
      if (fromStream) {
        const copy = watchStreamCopy();
        watchEcho.copy = copy;
        hls.on(Hls.Events.BUFFER_APPENDING, (_, piece) => {
          if (watchEcho.hls === hls && piece && piece.data) watchStreamAppend(copy, piece.type, piece.data, video.currentTime);
        });
      }
      hls.on(Hls.Events.ERROR, (_, data) => {
        if (data && data.fatal && watchEcho.hls === hls) dropWatchEcho();
      });
      hls.loadSource(url);
      hls.attachMedia(video);
    } else {
      video.src = url;
    }
    await tapWatchEcho(video, current);
  } catch (e) {
    noteWatch("echo-failed", e && (e.name || e.message || String(e)));
    if (current()) dropWatchEcho();
  }
}

async function tapWatchEcho(video, current) {
  const context = new AudioContext({ sampleRate: WATCH_SOUND_RATE });
  watchEcho.context = context;
  await context.audioWorklet.addModule(WATCH_SOUND_WORKLET);
  await Promise.race([context.resume(), waitMs(WATCH_SOUND_RESUME_MS)]);
  if (!current()) return;
  if (context.state !== "running") return dropWatchEcho();
  const source = context.createMediaElementSource(video);
  const tap = new AudioWorkletNode(context, "watch-sound-tap", { numberOfInputs: 1, numberOfOutputs: 1, outputChannelCount: [2] });
  const silent = context.createGain();
  silent.gain.value = 0;
  tap.port.onmessage = event => sendWatchEcho(event.data, context.sampleRate);
  source.connect(tap).connect(silent).connect(context.destination);
  watchEcho.anchor = watchAnchor();
  watchEcho.triedAt = 0;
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
  if (watchSoundIsLoud(samples)) watchEcho.loud += 1;
  invokeWithBytes("watch_sound", new Uint8Array(samples.buffer, samples.byteOffset, samples.byteLength), {
    headers: { "x-commy-rate": String(rate), "x-commy-at": String(at), "x-commy-lead": String(piece.leadMs), "x-commy-room": "1" },
  }).then(arrived => {
    watchEcho.arrived = arrived;
  }).catch(() => {});
}

function dropWatchEcho() {
  const had = watchEcho.key !== null;
  const { video, hls, context, copy, server, session } = watchEcho;
  Object.assign(watchEcho, { key: null, load: null, video: null, hls: null, server: null, session: null, context: null, copy: null, anchor: null, followed: 0, heardPlayer: false, sent: 0, loud: 0, arrived: null });
  if (hls) hls.destroy();
  if (copy) watchStreamClose(copy);
  if (video) {
    video.pause();
    video.removeAttribute("src");
    video.load();
    video.remove();
  }
  if (context) context.close().catch(() => {});
  if (session) stopPlexSession(server, session);
  if (had) invoke("watch_sound_stop").catch(() => {});
}

function watchEchoWords() {
  if (!watchEcho.key) return [];
  const arrived = watchEcho.arrived;
  const found = arrived && arrived.room ? ` tv ${arrived.foundMs} ms moved ${arrived.movedMs} ms` : "";
  return [`tv echo sent ${watchEcho.sent} with sound ${watchEcho.loud} from ${watchEcho.heardPlayer ? "player" : watchEcho.copy ? "stream" : "nothing yet"}${found}`];
}
