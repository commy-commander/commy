const WATCH_SKIP_SECS = 10;
const WATCH_TOOLS_REST_MS = 3500;
const WATCH_START_FULL_KEY = "commy.watch.start-full";
const WATCH_SHEET_PAGES = ["main", "quality", "audio", "captions"];
const WATCH_CHAT_ROWS = 30;
const WATCH_SIDE_TABS = ["chat", "queue"];
const WATCH_TRACE_ROWS = 240;
const WATCH_INTERRUPT_CHECK_MS = 300;
const WATCH_SOUND_LOUD = 0.001;
const WATCH_SOUND_PROBLEM_CHARS = 60;
const WATCH_INTERRUPT_WINDOW_MS = 30000;
const WATCH_INTERRUPT_MAX = 3;
const WATCH_HOLD_GRACE_MS = 3000;

function watchClock(seconds) {
  const whole = Number.isFinite(seconds) && seconds > 0 ? Math.floor(seconds) : 0;
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor((whole % 3600) / 60);
  const secs = String(whole % 60).padStart(2, "0");
  return hours ? `${hours}:${String(minutes).padStart(2, "0")}:${secs}` : `${minutes}:${secs}`;
}

function watchLength(duration) {
  return Number.isFinite(duration) && duration > 0 ? duration : 0;
}

function watchTimeLine(position, duration) {
  const length = watchLength(duration);
  return length ? `${watchClock(Math.min(position, length))} / ${watchClock(length)}` : watchClock(position);
}

function watchShare(position, duration) {
  const length = watchLength(duration);
  if (!length || !Number.isFinite(position)) return 0;
  return Math.min(1, Math.max(0, position / length));
}

function watchBufferedShare(ranges, position, duration) {
  const length = watchLength(duration);
  if (!length) return 0;
  const around = (ranges || []).find(([start, end]) => position >= start - 0.5 && position <= end + 0.5);
  return around ? watchShare(Math.max(around[1], position), length) : watchShare(position, length);
}

function watchSkipTarget(position, step, duration) {
  const length = watchLength(duration);
  const next = Math.max(0, (Number.isFinite(position) ? position : 0) + step);
  return length ? Math.min(next, Math.max(0, length - 0.25)) : next;
}

function watchScrubShare(point, box, turned) {
  const along = turned ? (point.y - box.top) / (box.height || 1) : (point.x - box.left) / (box.width || 1);
  return Math.min(1, Math.max(0, along));
}

function watchScrubTarget(share, duration) {
  const length = watchLength(duration);
  return length ? Math.min(Math.max(0, length - 0.25), Math.max(0, share) * length) : 0;
}

function watchKeyStep(key) {
  if (key === "ArrowLeft") return -WATCH_SKIP_SECS;
  if (key === "ArrowRight") return WATCH_SKIP_SECS;
  return 0;
}

function watchToolsStay({ playing, scrubbing, sheet }) {
  return !playing || Boolean(scrubbing) || Boolean(sheet);
}

function watchPlayerDraws(kind, sourceKind) {
  return (kind === "watch" || kind === "listen") && Boolean(sourceKind) && sourceKind !== "youtube";
}

function watchScreenPlays(kind, sourceKind) {
  return (kind === "watch" || kind === "listen") && (sourceKind === "plex" || sourceKind === "link");
}

function watchShowsPicture(kind, sourceKind) {
  return kind === "watch" || sourceKind === "youtube";
}

function watchSourceWord(sourceKind) {
  if (sourceKind === "plex") return t("ui.plex");
  if (sourceKind === "youtube") return t("ui.youtube");
  if (sourceKind === "attachment") return t("ui.watch.file");
  if (sourceKind === "link") return t("ui.watch.link");
  return "";
}

function watchersLine(count, listening) {
  if (listening) return count === 1 ? t("ui.watch.listening.one") : t("ui.watch.listening.many", { count });
  return count === 1 ? t("ui.watch.watching.one") : t("ui.watch.watching.many", { count });
}

function watchPlayWord(playing) {
  return playing ? t("ui.watch.pause-for-everyone") : t("ui.watch.play-for-everyone");
}

function watchStartsFull(stored) {
  return stored === "on";
}

function watchRoomStep(was, now) {
  if (now.full && !was.full && !now.sheet) return "open-room";
  if (!now.full && was.full && now.mini && now.sheet) return "close-room";
  if (!now.sheet && was.sheet && now.full && was.full) return "shrink";
  if (now.sheet && !was.sheet && now.mini && was.mini) return "expand";
  return "stay";
}

function watchChatRows(messages, blocked, limit = WATCH_CHAT_ROWS) {
  return (messages || []).filter(message => !blocked(message.author_id)).slice(-limit);
}

function watchHeardMessage(event) {
  return {
    channel: event.channel,
    at: Number(event.at) || 0,
    author_id: event.author,
    author_name: event.author_name,
    content: event.content || "",
    created_at: new Date((Number(event.at) || 0) * 1000).toISOString(),
    attachments: event.has_attachments ? [{}] : [],
  };
}

function watchChatWithHeard(rows, heard, channelId) {
  if (!heard || heard.channel !== channelId) return rows;
  const caughtUp = rows.some(row => Date.parse(row.created_at) >= heard.at * 1000);
  return caughtUp ? rows : [...rows, heard];
}

function watchChatWords(message, plain, attachmentWord) {
  if (!message) return "";
  const said = String(plain(message.content || "")).replace(/\s+/g, " ").trim();
  return said || ((message.attachments || []).length ? attachmentWord : "");
}

function watchNewWord(count) {
  if (!(count > 0)) return "";
  return t("ui.watch.n-new", { count: count > 99 ? "99+" : String(count) });
}

function watchSideTabs(hasChat) {
  return hasChat ? WATCH_SIDE_TABS : ["queue"];
}

function watchSideTab(picked, tabs) {
  return tabs.includes(picked) ? picked : tabs[0];
}

function watchPickedTrack(tracks) {
  return (tracks || []).find(track => track.picked) || null;
}

function watchTraceAdd(rows, row, limit = WATCH_TRACE_ROWS) {
  return [...rows, row].slice(-limit);
}

function watchSoundInterrupted(sessionState, soundState) {
  return sessionState === "interrupted" || soundState === "interrupted";
}

function watchPlaysInCall(inVoice, playsMedia) {
  return Boolean(inVoice && playsMedia);
}

function watchSoundRouteWord(route) {
  return route ? `${route.now}${route.name ? ` ${route.name}` : ""}` : "none";
}

function watchRecentInterrupts(times, now) {
  return [...times.filter(at => now - at < WATCH_INTERRUPT_WINDOW_MS), now];
}

function watchEventNote(name, asked) {
  if (name !== "pause" && name !== "play") return "";
  return asked ? "asked" : "unasked";
}

function watchTraceRange([start, end]) {
  return `${start.toFixed(1)}-${end.toFixed(1)}`;
}

function watchTraceLine(row, since) {
  const parts = [
    `+${((row.at - since) / 1000).toFixed(1)}s`,
    row.name,
    `at ${row.time.toFixed(2)}`,
    `ready ${row.ready}`,
    row.paused ? "paused" : "playing",
    `loaded ${row.loaded.length ? row.loaded.map(watchTraceRange).join(" ") : "nothing"}`,
  ];
  if (row.more) parts.push(`(${row.more})`);
  return parts.join(" ");
}

function watchTraceText(rows, facts) {
  const since = rows.length ? rows[0].at : 0;
  const started = rows.length ? [`from ${new Date(since).toISOString()}`] : [];
  return [...facts, ...started, ...rows.map(row => watchTraceLine(row, since))].join("\n");
}

function watchSoundIsLoud(samples) {
  for (let i = 0; i < samples.length; i += 1) {
    if (Math.abs(samples[i]) > WATCH_SOUND_LOUD) return true;
  }
  return false;
}

function watchSoundSent() {
  return { pieces: 0, loud: 0, refused: 0, problem: "" };
}

function watchSoundRefused(sent, problem) {
  return { ...sent, refused: sent.refused + 1, problem: String(problem || "").slice(0, WATCH_SOUND_PROBLEM_CHARS) };
}

const PLEX_FORMAT_PROBLEMS = new Set(["manifestIncompatibleCodecsError", "bufferIncompatibleCodecsError", "bufferAddCodecError", "bufferAppendError", "fragParsingError"]);
const MEDIA_ERR_NETWORK = 2;
const MEDIA_ERR_DECODE = 3;
const MEDIA_ERR_SRC_NOT_SUPPORTED = 4;

function plexFormatProblem(format) {
  return format ? t("ui.plex-cant-play-format-named", { format }) : t("ui.plex-cant-play-format");
}

function plexAnswerProblem(code) {
  if (code === 401) return t("ui.plex-sign-in-expired");
  if (code === 403) return t("ui.plex-no-access");
  if (code === 404) return t("ui.plex-stream-ended");
  if (code >= 500) return t("ui.plex-server-error", { code });
  if (code >= 400) return t("ui.plex-server-turned-down-this-stream");
  return null;
}

function plexStreamProblem(details, code, format) {
  if (PLEX_FORMAT_PROBLEMS.has(details)) return plexFormatProblem(format);
  const answered = plexAnswerProblem(code);
  if (answered) return answered;
  if (/TimeOut$/.test(details || "")) return t("ui.plex-is-taking-too-long");
  if (/LoadError$/.test(details || "")) return t("ui.plex-lost-server");
  return null;
}

function plexPlayerProblem(error, format, playlist) {
  const code = error ? error.code : 0;
  if (code === MEDIA_ERR_DECODE || (code === MEDIA_ERR_SRC_NOT_SUPPORTED && !playlist)) return plexFormatProblem(format);
  if (code === MEDIA_ERR_NETWORK) return t("ui.plex-lost-server");
  return null;
}

function watchStreamFormats(tracks) {
  return Object.values(tracks || {}).map(track => track && (track.codec || track.container)).filter(Boolean).join(", ") || null;
}

function watchSoundCopyWords(sent, arrived) {
  if (!sent) return [];
  const problem = sent.problem ? ` (${sent.problem})` : "";
  const words = [`copy sent ${sent.pieces} with sound ${sent.loud} refused ${sent.refused}${problem}`];
  if (!arrived) return words;
  return [
    ...words,
    `copy arrived ${arrived.pieces} with sound ${arrived.sounding} late ${arrived.late} placed ${arrived.placed}`,
    `copy ${arrived.aheadMs} ms ahead of ${arrived.depthMs} read ${Math.round(arrived.readMs / 1000)} s`,
    `mic ${arrived.micDb} dB sent ${arrived.sentDb} dB while the video sounds`,
  ];
}

function watchHoldSecondsLeft(since, now, holdMs) {
  return Math.max(1, Math.ceil((holdMs - (now - since)) / 1000));
}

function watchRoomStatus({ joined, playing, held, by, me, since, now, holdMs }) {
  if (!joined || playing || !by) return null;
  const holding = held && now - since < holdMs + WATCH_HOLD_GRACE_MS;
  if (holding) return { kind: by === me ? "holding" : "waiting", by, left: watchHoldSecondsLeft(since, now, holdMs) };
  return by === me ? null : { kind: "paused", by };
}

function watchSheetRows({ plex, joined, pinned, canPip, phone, drawn, away = false, youtube, pictured = true, subtitles = 0, audioTracks = 0 }) {
  const mine = [];
  if (plex) mine.push("quality");
  if (plex && subtitles > 0) mine.push("captions");
  if (plex && audioTracks > 1) mine.push("audio");
  if (!phone && !youtube) mine.push("volume");
  mine.push("duck");
  if (phone && drawn && pictured) mine.push("start-full");
  if (canPip) mine.push("pip");
  if (drawn || away) mine.push("report");
  const shared = plex && pinned && joined ? ["autoplay"] : [];
  return { mine, shared };
}

function watchMoreRows({ joined, starter, pinned, mayEnd, youtube, drawn, canPip, canFull, headShown }) {
  const rows = [];
  if (!drawn) rows.push("settings");
  if (!drawn && canFull) rows.push("full");
  if (youtube) rows.push("open-youtube");
  if (drawn && canPip) rows.push("pip");
  const ending = [];
  if (!headShown && joined && !pinned && !starter) ending.push("leave");
  if (!headShown && mayEnd) ending.push("end");
  if (rows.length && ending.length) rows.push("sep");
  return [...rows, ...ending];
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    WATCH_SKIP_SECS, WATCH_TOOLS_REST_MS, WATCH_START_FULL_KEY, WATCH_SHEET_PAGES, WATCH_CHAT_ROWS, WATCH_SIDE_TABS,
    watchScreenPlays, watchClock, watchTimeLine, watchShare, watchBufferedShare, watchSkipTarget, watchScrubShare, watchScrubTarget, watchKeyStep,
    watchToolsStay, watchPlayerDraws, watchShowsPicture, watchSourceWord, watchersLine, watchPlayWord, watchStartsFull, watchRoomStep,
    WATCH_TRACE_ROWS, watchTraceAdd, watchTraceLine, watchTraceText, watchEventNote,
    WATCH_SOUND_LOUD, watchSoundIsLoud, watchSoundSent, watchSoundRefused, watchSoundCopyWords, watchStreamFormats,
    WATCH_INTERRUPT_CHECK_MS, WATCH_INTERRUPT_WINDOW_MS, WATCH_INTERRUPT_MAX, watchSoundInterrupted, watchPlaysInCall, watchSoundRouteWord, watchRecentInterrupts, WATCH_HOLD_GRACE_MS, watchHoldSecondsLeft, watchRoomStatus,
    plexStreamProblem, plexPlayerProblem,
    watchPickedTrack, watchSheetRows, watchMoreRows, watchChatRows, watchHeardMessage, watchChatWithHeard, watchChatWords, watchNewWord, watchSideTabs, watchSideTab,
  };
}
