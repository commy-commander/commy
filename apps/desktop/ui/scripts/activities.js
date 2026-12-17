const ACTIVITY_KINDS = [
  { key: "watch", get name() { return t("ui.watch-together"); }, get blurb() { return t("ui.play-a-youtube-link-a-video-link-or-an"); }, icon: "movie", get pill() { return t("ui.watch"); }, get webBlurb() { return t("ui.play-a-youtube-link-or-an-attached-video"); } },
  { key: "listen", get name() { return t("ui.listen-together"); }, get blurb() { return t("ui.play-songs-from-youtube-a-link-or-an"); }, icon: "music", get pill() { return t("ui.listen"); }, get webBlurb() { return t("ui.play-songs-from-youtube-or-an-attached"); } },
  { key: "trivia", get name() { return t("ui.trivia-night"); }, get blurb() { return t("ui.everyone-answers-on-a-timer-and-the"); }, icon: "trophy", get pill() { return t("ui.trivia"); } },
  { key: "tictactoe", get name() { return t("ui.tic-tac-toe"); }, get blurb() { return t("ui.two-play-everyone-else-in-the-channel"); }, icon: "gamepad", get pill() { return t("ui.game"); }, retired: true },
];
const PICKER_KINDS = ACTIVITY_KINDS.filter(kind => !kind.retired);
const MEDIA_KINDS = ["watch", "listen"];
const AUDIO_LINK_EXTENSIONS = ["mp3", "m4a", "aac", "ogg", "oga", "opus", "flac", "wav"];

const BOARD_CELLS = 9;
const BOARD_LINES = [[0, 1, 2], [3, 4, 5], [6, 7, 8], [0, 3, 6], [1, 4, 7], [2, 5, 8], [0, 4, 8], [2, 4, 6]];
const MARK_NONE = 0;
const MARK_X = 1;
const MARK_O = 2;
const MARK_GLYPHS = { [MARK_X]: "X", [MARK_O]: "O" };
const WATCH_SYNC_TOLERANCE_SECS = 1;
const WATCH_CATCH_UP_REST_MS = 8000;
const WATCH_BUFFER_EDGE_SECS = 0.5;
const WATCH_JUMP_SECS = 5;
const WATCH_STALL_HOLD_MS = 1500;
const WATCH_HOLD_MAX_MS = 10000;
const WATCH_HOLD_REST_MS = 30000;
const WATCH_STUCK_JUMP_MS = 10000;
const WATCH_SILENT_STALL_MS = 2000;
const WATCH_PROGRESS_SECS = 0.25;
const WATCH_HOLE_WAIT_MS = 800;
const WATCH_HOLE_SECS = 2;
const WATCH_HOLE_LANDING_SECS = 0.05;
const WATCH_NUDGE_WAIT_MS = 2500;
const WATCH_NUDGE_SECS = 0.1;
const WATCH_NUDGE_TRIES = 3;
const WATCH_CLOCK_REFRESH_MS = 30000;
const WATCH_CLOCK_MOST_OFF_MS = 10 * 60 * 1000;
const ACTIVITY_MAX_AVATARS = 8;
const MAX_CHANNEL_VIDEOS = 6;
const MAX_SHARED_VIDEOS = 24;
const MAX_RECENT_VIDEOS = 12;
const SHARED_LINK = /https?:\/\/[^\s<>"']+/gi;
const STREAM_LINK_EXTENSIONS = ["m3u8"];
const VIDEO_LINK_EXTENSIONS = ["mp4", "webm", "ogg", ...STREAM_LINK_EXTENSIONS];
const MAX_WATCH_URL_CHARS = 2048;
const YOUTUBE_ORIGIN = "https://www.youtube-nocookie.com";
const YOUTUBE_RELAY_PATH = "/embed/youtube.html";
const YOUTUBE_RELAY_HOMES = ["commy.chat", "staging.commy.chat", "dev.commy.chat"];
const YOUTUBE_RELAY_DEFAULT = "https://commy.chat";
const YOUTUBE_ID = /^[A-Za-z0-9_-]{11}$/;
const YOUTUBE_HOSTS = ["youtube.com", "www.youtube.com", "m.youtube.com", "music.youtube.com", "youtube-nocookie.com", "www.youtube-nocookie.com"];
const YOUTUBE_PATH_PREFIXES = ["shorts", "live", "embed", "v"];
const YOUTUBE_STATE = { ENDED: 0, PLAYING: 1, PAUSED: 2, BUFFERING: 3, CUED: 5 };
const YOUTUBE_SYNC_TOLERANCE_SECS = 2;
const YOUTUBE_SEEK_JUMP_SECS = 2;
const PLEX_PROVIDER = "plex";
const MEDIA_TITLE_MAX_CHARS = 120;
const MEDIA_KEY = /^[A-Za-z0-9_-]{1,64}$/;
const SPOTIFY_PROVIDER = "spotify";
const SPOTIFY_ADDON = "spotify";
const SPOTIFY_KINDS = ["track", "album", "playlist", "episode", "show"];
const SPOTIFY_ID = /^[A-Za-z0-9]{22}$/;
const SPOTIFY_OPEN_HOST = "open.spotify.com";
const SPOTIFY_SHORT_HOST = "spotify.link";
const SPOTIFY_JAM_CODE = /^[A-Za-z0-9_-]{1,64}$/;
const SPOTIFY_JAM_MAX_CHARS = 200;
const MEDIA_SUBTITLE_MAX_CHARS = 120;

function activityKindKey(activity) {
  const kind = activity && activity.kind;
  const more = activity && activity.more;
  if (more && typeof more === "object" && more.trivia) return "trivia";
  if (more === "listen" && kind && typeof kind === "object" && kind.watch) return "listen";
  if (more) return null;
  if (kind === "tic_tac_toe") return "tictactoe";
  if (kind && typeof kind === "object" && kind.watch) return "watch";
  return null;
}

function playsMedia(kindKey) {
  return MEDIA_KINDS.includes(kindKey);
}

function runPlaysMedia(run) {
  return Boolean(run) && playsMedia(run.kind);
}

function activityKindInfo(activity) {
  const key = activityKindKey(activity);
  return ACTIVITY_KINDS.find(k => k.key === key) || null;
}

function activityName(activity) {
  const info = activityKindInfo(activity);
  return info ? info.name : t("ui.activity");
}

function activityPillLabel(activity) {
  const info = activityKindInfo(activity);
  return info ? info.pill : null;
}

function isVideoLink(url) {
  return isDirectLink(url, VIDEO_LINK_EXTENSIONS);
}

function isStreamLink(url) {
  return isDirectLink(url, STREAM_LINK_EXTENSIONS);
}

function isAudioLink(url) {
  return isDirectLink(url, AUDIO_LINK_EXTENSIONS);
}

function isListenLink(url) {
  return isAudioLink(url) || isVideoLink(url);
}

function isDirectLink(url, extensions) {
  const text = String(url || "");
  if (!text || text.length > MAX_WATCH_URL_CHARS || /\s/.test(text) || !text.startsWith("https://")) return false;
  const path = text.slice("https://".length).split(/[?#]/)[0];
  const slash = path.indexOf("/");
  if (slash <= 0) return false;
  const file = path.slice(path.lastIndexOf("/") + 1);
  const dot = file.lastIndexOf(".");
  if (dot <= 0) return false;
  return extensions.includes(file.slice(dot + 1).toLowerCase());
}

function youtubeVideoId(url) {
  const text = String(url || "").trim();
  if (!text || text.length > MAX_WATCH_URL_CHARS || /\s/.test(text)) return null;
  let parsed;
  try {
    parsed = new URL(/^[a-z]+:\/\//i.test(text) ? text : `https://${text}`);
  } catch {
    return null;
  }
  if (parsed.protocol !== "https:" && parsed.protocol !== "http:") return null;
  const host = parsed.hostname.toLowerCase();
  const parts = parsed.pathname.split("/").filter(Boolean);
  let id = null;
  if (host === "youtu.be" || host === "www.youtu.be") id = parts[0] || null;
  else if (YOUTUBE_HOSTS.includes(host)) {
    if (parts[0] === "watch") id = parsed.searchParams.get("v");
    else if (YOUTUBE_PATH_PREFIXES.includes(parts[0])) id = parts[1] || null;
  }
  return id && YOUTUBE_ID.test(id) ? id : null;
}

function isVideoAttachment(att) {
  return Boolean(att && att.blob && typeof att.mime === "string" && att.mime.startsWith("video/"));
}

function isAudioAttachment(att) {
  return Boolean(att && att.blob && typeof att.mime === "string" && att.mime.startsWith("audio/"));
}

function channelVideoAttachments(messages, limit = MAX_CHANNEL_VIDEOS, fits = isVideoAttachment) {
  const seen = new Set();
  const out = [];
  for (const message of [...(messages || [])].reverse()) {
    for (const att of message.attachments || []) {
      if (!fits(att) || seen.has(att.blob)) continue;
      seen.add(att.blob);
      out.push(att);
      if (out.length >= limit) return out;
    }
  }
  return out;
}

function channelSongAttachments(messages, limit = MAX_CHANNEL_VIDEOS) {
  return channelVideoAttachments(messages, limit, att => isAudioAttachment(att) || isVideoAttachment(att));
}

function sharedLinkTitle(message, matches) {
  const preview = (message.previews || []).find(p => p && p.title && matches(p.url));
  return preview ? plainMediaTitle(preview.title) : "";
}

function channelSharedVideos(messages, limit = MAX_SHARED_VIDEOS) {
  const seen = new Map();
  const out = [];
  for (const message of [...(messages || [])].reverse()) {
    const from = { by: message.author_name || "", at: message.created_at || null };
    const found = [];
    for (const [raw] of String(message.content || "").matchAll(SHARED_LINK)) {
      const url = raw.replace(/[.,!?;:'")\]}]+$/, "");
      const video = youtubeVideoId(url);
      if (video) found.push({ kind: "youtube", key: `yt:${video}`, video, url, title: sharedLinkTitle(message, u => youtubeVideoId(u) === video), ...from });
      else if (isVideoLink(url)) found.push({ kind: "link", key: `link:${url}`, url, title: sharedLinkTitle(message, u => u === url), ...from });
    }
    for (const att of message.attachments || []) {
      if (isVideoAttachment(att)) found.push({ kind: "attachment", key: `file:${att.blob}`, att, title: att.filename || "", ...from });
    }
    for (const item of found) {
      const earlier = seen.get(item.key);
      if (earlier) {
        if (!earlier.title) earlier.title = item.title;
        continue;
      }
      if (out.length >= limit) continue;
      seen.set(item.key, item);
      out.push(item);
    }
  }
  return out;
}

function rememberRecentVideo(list, entry, limit = MAX_RECENT_VIDEOS) {
  if (!entry || !YOUTUBE_ID.test(entry.video || "")) return Array.isArray(list) ? list : [];
  const kept = (Array.isArray(list) ? list : []).filter(v => v && v.video !== entry.video);
  return [{ video: entry.video, title: plainMediaTitle(entry.title), at: entry.at }, ...kept].slice(0, limit);
}

const QUIZ_STAND_IN = { watch: { source: { link: { url: "" } } } };

function makeActivity(kindKey, starter, now, id, source) {
  if (kindKey === "tictactoe") return { id, kind: "tic_tac_toe", starter, started_at: now };
  if (kindKey === "trivia") return { id, kind: QUIZ_STAND_IN, starter, started_at: now, more: { trivia: source } };
  const activity = { id, kind: { watch: { source } }, starter, started_at: now };
  return kindKey === "listen" ? { ...activity, more: "listen" } : activity;
}

function watchLinkSource(url) {
  return { link: { url: String(url || "").trim() } };
}

function watchAttachmentSource(att) {
  return {
    attachment: {
      attachment: { blob: att.blob, filename: att.filename, size_bytes: att.size_bytes || 0, mime_type: att.mime, provider: att.provider ?? null },
    },
  };
}

function watchYouTubeSource(video) {
  return { youtube: { video } };
}

function plainMediaTitle(title) {
  return Array.from(String(title || "").replace(/[\u0000-\u001f\u007f-\u009f]/g, " ").trim()).slice(0, MEDIA_TITLE_MAX_CHARS).join("");
}

function watchPlexSource(library, item, title) {
  return { plex: { library: String(library), item: String(item), title: plainMediaTitle(title) } };
}

function spotifyParts(url) {
  const text = String(url || "").trim();
  if (!text || /\s/.test(text)) return null;
  let parsed;
  try {
    parsed = new URL(text);
  } catch {
    return null;
  }
  if (parsed.protocol !== "https:" || parsed.username || parsed.password || parsed.port) return null;
  const parts = parsed.pathname.split("/").filter(Boolean);
  const plain = parts[0] && parts[0].startsWith("intl-") ? parts.slice(1) : parts;
  return { host: parsed.hostname.toLowerCase(), parts: plain };
}

function spotifyShareOf(url) {
  const found = spotifyParts(url);
  if (!found || found.host !== SPOTIFY_OPEN_HOST || found.parts.length !== 2) return null;
  const [kind, id] = found.parts;
  return SPOTIFY_KINDS.includes(kind) && SPOTIFY_ID.test(id) ? { kind, id } : null;
}

function spotifyShareLink(kind, id) {
  return SPOTIFY_KINDS.includes(kind) && SPOTIFY_ID.test(id) ? `https://${SPOTIFY_OPEN_HOST}/${kind}/${id}` : null;
}

function isSpotifyJamLink(url) {
  if (String(url || "").length > SPOTIFY_JAM_MAX_CHARS) return false;
  const found = spotifyParts(url);
  if (!found) return false;
  if (found.host === SPOTIFY_SHORT_HOST) return found.parts.length === 1 && SPOTIFY_JAM_CODE.test(found.parts[0]);
  return found.host === SPOTIFY_OPEN_HOST && found.parts.length === 2 && found.parts[0] === "socialsession" && SPOTIFY_JAM_CODE.test(found.parts[1]);
}

function plainMediaSubtitle(text) {
  return Array.from(String(text || "").replace(/[\u0000-\u001f\u007f-\u009f]/g, " ").trim()).slice(0, MEDIA_SUBTITLE_MAX_CHARS).join("");
}

function watchSpotifySource(kind, id, title, subtitle = "", join = null) {
  return { spotify: { kind, id, title: plainMediaTitle(title), subtitle: plainMediaSubtitle(subtitle), join: isSpotifyJamLink(join) ? String(join).trim() : null } };
}

function mediaActivity(watch) {
  const media = watch && watch.media;
  if (!media) return null;
  if (media.provider === SPOTIFY_PROVIDER) {
    const note = watch.note || {};
    return makeActivity("listen", watch.starter, watch.started_at, watch.id, watchSpotifySource(media.library, media.item, media.title, note.subtitle, note.join));
  }
  if (media.provider !== PLEX_PROVIDER) return null;
  return makeActivity(watch.listen ? "listen" : "watch", watch.starter, watch.started_at, watch.id, watchPlexSource(media.library, media.item, media.title));
}

function watchSpotify(activity) {
  const source = watchSource(activity);
  const spotify = source && source.spotify;
  return spotify && SPOTIFY_KINDS.includes(spotify.kind) && SPOTIFY_ID.test(spotify.id) ? spotify : null;
}

function spotifyMediaWatch(activity, spotify) {
  const media = { provider: SPOTIFY_PROVIDER, library: spotify.kind, item: spotify.id, title: spotify.title };
  const note = { subtitle: spotify.subtitle || "", join: spotify.join || null };
  return { id: activity.id, media, starter: activity.starter, started_at: activity.started_at, listen: true, note };
}

function watchPlex(activity) {
  const source = watchSource(activity);
  const plex = source && source.plex;
  return plex && MEDIA_KEY.test(plex.library) && MEDIA_KEY.test(plex.item) ? plex : null;
}

function mediaWatchOf(activity) {
  const spotify = watchSpotify(activity);
  if (spotify) return spotifyMediaWatch(activity, spotify);
  const plex = watchPlex(activity);
  if (!plex) return null;
  const media = { provider: PLEX_PROVIDER, library: plex.library, item: plex.item, title: plex.title };
  const watch = { id: activity.id, media, starter: activity.starter, started_at: activity.started_at };
  return activityKindKey(activity) === "listen" ? { ...watch, listen: true } : watch;
}

function watchSource(activity) {
  const kind = activity && activity.kind;
  if (!kind || typeof kind !== "object" || !playsMedia(activityKindKey(activity))) return null;
  return kind.watch ? kind.watch.source : null;
}

function watchLinkUrl(activity) {
  const source = watchSource(activity);
  return source && source.link ? source.link.url : null;
}

function watchAttachment(activity) {
  const source = watchSource(activity);
  if (!source || !source.attachment) return null;
  const att = source.attachment.attachment;
  return { blob: att.blob, filename: att.filename, size_bytes: att.size_bytes, mime: att.mime_type, provider: att.provider ?? null };
}

function watchYouTubeId(activity) {
  const source = watchSource(activity);
  return source && source.youtube && YOUTUBE_ID.test(source.youtube.video) ? source.youtube.video : null;
}

function watchSourceKind(activity) {
  const source = watchSource(activity);
  if (!source) return null;
  if (source.link) return "link";
  if (source.attachment) return "attachment";
  if (source.youtube) return "youtube";
  if (source.plex) return "plex";
  if (source.spotify) return "spotify";
  return null;
}

function watchTitle(activity) {
  const spotify = watchSpotify(activity);
  if (spotify) return spotify.title || t("ui.song");
  const plex = watchPlex(activity);
  if (plex) return plex.title || t("ui.video-2");
  if (watchYouTubeId(activity)) return t("ui.youtube-video");
  const url = watchLinkUrl(activity);
  if (url) {
    const file = url.split(/[?#]/)[0].split("/").pop();
    return decodeURIComponent(file || url);
  }
  const att = watchAttachment(activity);
  if (att) return att.filename;
  return activityKindKey(activity) === "listen" ? t("ui.song") : t("ui.video-2");
}

function youtubeEmbedUrl(video, origin) {
  const params = new URLSearchParams({ enablejsapi: "1", playsinline: "1", rel: "0", modestbranding: "1" });
  if (/^https?:\/\//.test(String(origin || ""))) {
    params.set("origin", origin);
    params.set("widget_referrer", origin);
  }
  return `${YOUTUBE_ORIGIN}/embed/${encodeURIComponent(video)}?${params}`;
}

function youtubeRelayOrigin(homeHost) {
  const host = String(homeHost || "").trim().toLowerCase();
  return YOUTUBE_RELAY_HOMES.includes(host) ? `https://${host}` : YOUTUBE_RELAY_DEFAULT;
}

function youtubePlayer(video, origin, homeHost) {
  if (/^https:\/\//.test(String(origin || ""))) return { url: youtubeEmbedUrl(video, origin), origin: YOUTUBE_ORIGIN };
  const relay = youtubeRelayOrigin(homeHost);
  return { url: `${relay}${YOUTUBE_RELAY_PATH}?v=${encodeURIComponent(video)}`, origin: relay };
}

function youtubeWatchUrl(video) {
  return `https://www.youtube.com/watch?v=${encodeURIComponent(video)}`;
}

function youtubeCommand(func, args = []) {
  return JSON.stringify({ event: "command", func, args, id: 1, channel: "widget" });
}

function youtubeListening() {
  return JSON.stringify({ event: "listening", id: 1, channel: "widget" });
}

function readYouTubeMessage(data) {
  let message = data;
  if (typeof data === "string") {
    try {
      message = JSON.parse(data);
    } catch {
      return null;
    }
  }
  if (!message || typeof message !== "object" || typeof message.event !== "string") return null;
  const info = message.info;
  switch (message.event) {
    case "onReady":
      return { kind: "ready" };
    case "onError":
      return { kind: "error", code: Number(info) };
    case "onStateChange":
      return Number.isInteger(info) ? { kind: "info", state: info } : null;
    case "initialDelivery":
    case "infoDelivery": {
      if (!info || typeof info !== "object") return null;
      const out = { kind: "info" };
      if (Number.isInteger(info.playerState)) out.state = info.playerState;
      if (Number.isFinite(info.currentTime) && info.currentTime >= 0) out.time = info.currentTime;
      if (info.videoData && typeof info.videoData.title === "string" && info.videoData.title.trim()) out.title = info.videoData.title.trim();
      if (Number.isFinite(info.volume) && info.volume >= 0 && info.volume <= 100) out.volume = info.volume;
      return out.state === undefined && out.time === undefined && out.title === undefined && out.volume === undefined ? null : out;
    }
    default:
      return null;
  }
}

function youtubePlaying(state) {
  return state === YOUTUBE_STATE.PLAYING || state === YOUTUBE_STATE.BUFFERING;
}

function youtubeExpectedTime(seen, now) {
  if (!seen || !Number.isFinite(seen.time)) return null;
  return seen.state === YOUTUBE_STATE.PLAYING ? seen.time + Math.max(0, now - seen.at) / 1000 : seen.time;
}

function youtubeUserSeeked(seen, time, now) {
  const expected = youtubeExpectedTime(seen, now);
  return expected !== null && Number.isFinite(time) && Math.abs(time - expected) > YOUTUBE_SEEK_JUMP_SECS;
}

function youtubeNeedsSeek(current, target) {
  return Math.abs(Number(current) - Number(target)) > YOUTUBE_SYNC_TOLERANCE_SECS;
}

function youtubeErrorText(code) {
  if (code === 100) return t("ui.this-youtube-video-was-removed-or-made");
  return t("ui.youtube-won-t-play-this-video-here-open");
}

function emptyBoard() {
  return Array(BOARD_CELLS).fill(MARK_NONE);
}

function newActivityRun(activity) {
  const kind = activityKindKey(activity);
  return {
    id: activity.id,
    activity,
    kind,
    starter: activity.starter,
    participants: [activity.starter],
    players: kind === "tictactoe" ? [activity.starter] : [],
    board: emptyBoard(),
    playback: { playing: false, position: 0, at: null },
    trivia: kind === "trivia" ? freshTrivia(activity.more.trivia) : null,
    seqs: {},
  };
}

function handRunTo(run, activity) {
  if (!run || !activity || run.id !== activity.id || run.starter === activity.starter) return null;
  const left = run.starter;
  run.starter = activity.starter;
  run.activity = activity;
  run.participants = [activity.starter, ...run.participants.filter(id => id !== activity.starter && id !== left)];
  return left;
}

function ticTacToeWinner(board) {
  for (const line of BOARD_LINES) {
    const [a, b, c] = line;
    if (board[a] !== MARK_NONE && board[a] === board[b] && board[a] === board[c]) return { mark: board[a], line };
  }
  return null;
}

function boardFull(board) {
  return board.every(cell => cell !== MARK_NONE);
}

function gameOver(board) {
  return Boolean(ticTacToeWinner(board)) || boardFull(board);
}

function turnMark(board) {
  const xs = board.filter(c => c === MARK_X).length;
  const os = board.filter(c => c === MARK_O).length;
  return xs > os ? MARK_O : MARK_X;
}

function markOf(run, userId) {
  const at = run.players.indexOf(userId);
  return at === 0 ? MARK_X : at === 1 ? MARK_O : MARK_NONE;
}

function playerWithMark(run, mark) {
  return run.players[mark - 1] || null;
}

function isParticipant(run, userId) {
  return Boolean(run) && run.participants.includes(userId);
}

function isPlayer(run, userId) {
  return Boolean(run) && run.players.includes(userId);
}

function addParticipant(run, userId) {
  if (run.participants.includes(userId)) return false;
  run.participants.push(userId);
  return true;
}

function seatPlayer(run, userId) {
  if (run.kind !== "tictactoe" || run.players.includes(userId) || run.players.length >= 2) return false;
  run.players.push(userId);
  return true;
}

function removeParticipant(run, userId) {
  const before = run.participants.length + run.players.length;
  run.participants = run.participants.filter(id => id !== userId);
  run.players = run.players.filter(id => id !== userId);
  return run.participants.length + run.players.length !== before;
}

function stale(run, by, seq) {
  if (seq === null || seq === undefined) return false;
  const last = run.seqs[by];
  if (last !== undefined && seq <= last) return true;
  run.seqs[by] = seq;
  return false;
}

function inputKind(input) {
  if (typeof input === "string") return input;
  if (input && typeof input === "object") return Object.keys(input)[0] || null;
  return null;
}

function applyActivityInput(run, input, by, seq) {
  if (!run) return { ok: false, reason: "no activity" };
  if (stale(run, by, seq)) return { ok: false, reason: "stale" };
  const kind = inputKind(input);
  const body = typeof input === "object" && input ? input[kind] : null;
  switch (kind) {
    case "join": {
      const joined = addParticipant(run, by);
      const seated = seatPlayer(run, by);
      return { ok: joined || seated, reason: joined || seated ? null : "already in", seated };
    }
    case "leave":
      if (by === run.starter) return { ok: false, reason: "the starter ends it instead" };
      return { ok: removeParticipant(run, by), reason: null };
    case "playback": {
      if (!runPlaysMedia(run)) return { ok: false, reason: "not watching" };
      const position = Number(body.position);
      if (!Number.isFinite(position) || position < 0) return { ok: false, reason: "bad position" };
      const missedJoin = addParticipant(run, by);
      run.playback = { playing: Boolean(body.playing), position, at: Number(body.at) || null };
      return { ok: true, reason: null, missedJoin };
    }
    case "move": {
      if (run.kind !== "tictactoe") return { ok: false, reason: "not a game" };
      if (run.players.length < 2) return { ok: false, reason: "waiting for a second player" };
      const cell = Number(body.cell);
      if (!Number.isInteger(cell) || cell < 0 || cell >= BOARD_CELLS) return { ok: false, reason: "no such cell" };
      if (gameOver(run.board)) return { ok: false, reason: "the round is over" };
      const mark = markOf(run, by);
      if (mark === MARK_NONE || mark !== turnMark(run.board)) return { ok: false, reason: "not your turn" };
      if (run.board[cell] !== MARK_NONE) return { ok: false, reason: "taken" };
      run.board[cell] = mark;
      return { ok: true, reason: null };
    }
    case "rematch": {
      if (run.kind !== "tictactoe" || !isPlayer(run, by)) return { ok: false, reason: "only a player asks for a rematch" };
      if (!gameOver(run.board)) return { ok: false, reason: "the round is still going" };
      run.board = emptyBoard();
      run.players = [...run.players].reverse();
      return { ok: true, reason: null };
    }
    case "sync": {
      if (by !== run.starter) return { ok: false, reason: "only the starter syncs" };
      const board = Array.isArray(body.board) && body.board.length === BOARD_CELLS ? body.board.map(Number) : emptyBoard();
      run.participants = [run.starter, ...(body.participants || []).filter(id => id !== run.starter)];
      run.players = run.kind === "tictactoe" ? (body.players || []).slice(0, 2) : [];
      run.board = board;
      const position = Number(body.position);
      run.playback = { playing: Boolean(body.playing), position: Number.isFinite(position) && position >= 0 ? position : 0, at: Number(body.at) || null };
      return { ok: true, reason: null };
    }
    case "ask":
    case "answer":
    case "reveal":
      return applyTriviaInput(run, kind, body, by);
    default:
      return { ok: false, reason: "unknown input" };
  }
}

function syncInput(run, now) {
  return {
    sync: {
      participants: run.participants.filter(id => id !== run.starter),
      players: run.players,
      board: run.board,
      playing: Boolean(run.playback.playing),
      position: run.playback.position || 0,
      at: run.playback.at || now,
    },
  };
}

let watchClockOffsetMs = 0;

function watchNow(local = Date.now()) {
  return local + watchClockOffsetMs;
}

function setWatchClockOffset(offset) {
  watchClockOffsetMs = Number.isFinite(offset) && Math.abs(offset) <= WATCH_CLOCK_MOST_OFF_MS ? offset : 0;
  return watchClockOffsetMs;
}

function watchTargetPosition(playback, now) {
  if (!playback) return 0;
  if (!playback.playing || !playback.at) return playback.position || 0;
  return (playback.position || 0) + Math.max(0, now - playback.at) / 1000;
}

function watchNeedsSeek(current, target) {
  return Math.abs(Number(current) - Number(target)) > WATCH_SYNC_TOLERANCE_SECS;
}

function watchCatchUp(current, target, view) {
  if (!watchNeedsSeek(current, target)) return "none";
  const ranges = view.buffered || [];
  if (ranges.some(([start, end]) => target >= start && target <= end - WATCH_BUFFER_EDGE_SECS)) return "seek";
  if (view.follow || !view.playing || target < current) return "seek";
  const stuck = view.buffering && view.stuckMs >= WATCH_STUCK_JUMP_MS;
  if ((view.buffering && !stuck) || target - current < WATCH_JUMP_SECS) return "wait";
  if (view.lastJumpAt && view.now - view.lastJumpAt < WATCH_CATCH_UP_REST_MS) return "wait";
  return "jump";
}

function watchMovedOn(stall, video) {
  return !video.paused && !video.seeking && video.time - stall.from > WATCH_PROGRESS_SECS;
}

function watchStallStep(stall, video, view) {
  if (!stall) return "none";
  if (watchMovedOn(stall, video)) return stall.heldAt ? "resume" : "clear";
  if (stall.heldAt) return view.now - stall.heldAt >= WATCH_HOLD_MAX_MS ? "release" : "none";
  if (stall.released || !view.playing || video.paused || watchHoldRests(view.letGoAt, view.now)) return "none";
  return view.now - stall.at >= WATCH_STALL_HOLD_MS ? "hold" : "none";
}

function watchHoldRests(letGoAt, now) {
  return Boolean(letGoAt) && now - letGoAt < WATCH_HOLD_REST_MS;
}

function watchPickerStep(hold, playback, now) {
  if (!hold) return "none";
  if (!watchHeld(playback)) return "over";
  return now - hold.at >= WATCH_HOLD_MAX_MS ? "release" : "none";
}

function activityWelcome({ mine, joined, pinned, arriving }) {
  const open = Boolean(mine || pinned || arriving);
  if (mine || joined) return { open, step: "none" };
  if (pinned) return { open, step: "join" };
  return { open, step: arriving ? "none" : "invite" };
}

function watchUnstick(stall, video, view) {
  if (!stall || video.paused || video.seeking) return null;
  const waited = view.now - stall.at;
  const ranges = view.buffered || [];
  const around = ranges.find(([start, end]) => video.time >= start && end - video.time > WATCH_PROGRESS_SECS);
  if (around) {
    const nudges = stall.nudges || 0;
    const due = waited >= WATCH_NUDGE_WAIT_MS * (nudges + 1);
    return due && nudges < WATCH_NUDGE_TRIES ? { how: "nudge", to: video.time + WATCH_NUDGE_SECS * (nudges + 1) } : null;
  }
  if (waited < WATCH_HOLE_WAIT_MS) return null;
  const next = ranges.map(([start]) => start).filter(start => start > video.time && start - video.time <= WATCH_HOLE_SECS).sort((a, b) => a - b)[0];
  if (next === undefined) return null;
  const to = next + WATCH_HOLE_LANDING_SECS;
  return stall.hopped === to ? null : { how: "hop", to };
}

function watchSilentStall(seen, video, view) {
  if (!view.playing || video.paused || video.seeking || video.ended) return false;
  return Boolean(seen) && seen.time === video.time && view.now - seen.at >= WATCH_SILENT_STALL_MS;
}

function watchHoldStands(stall, playback) {
  if (!stall || !stall.heldAt || !playback) return false;
  return !playback.playing && !watchNeedsSeek(playback.position || 0, stall.heldFrom);
}

function watchHoldInput(position, now) {
  return { playing: false, position, at: -now };
}

function watchHeld(playback) {
  return Boolean(playback) && !playback.playing && playback.at < 0;
}

function activityParticipants(run) {
  if (!run) return [];
  const rest = run.participants.filter(id => !run.players.includes(id));
  return [...run.players, ...rest];
}

function avatarRow(ids, max = ACTIVITY_MAX_AVATARS) {
  const shown = ids.slice(0, max);
  return { shown, more: Math.max(0, ids.length - shown.length) };
}

function gameStatus(run, meId, nameOf) {
  if (!run || run.kind !== "tictactoe") return { text: "", over: false, canRematch: false };
  const who = id => (id === meId ? t("settings.group.you") : nameOf(id));
  if (run.players.length < 2) {
    return { text: isPlayer(run, meId) ? t("ui.waiting-for-someone-to-join") : t("ui.press-join-to-play"), over: false, canRematch: false };
  }
  const winner = ticTacToeWinner(run.board);
  if (winner) {
    const user = playerWithMark(run, winner.mark);
    const text = user === meId ? t("ui.you-win") : `${nameOf(user)} wins`;
    return { text, over: true, canRematch: isPlayer(run, meId), line: winner.line };
  }
  if (boardFull(run.board)) return { text: t("ui.draw"), over: true, canRematch: isPlayer(run, meId) };
  const mark = turnMark(run.board);
  const user = playerWithMark(run, mark);
  const text = user === meId ? t("ui.your-turn", { value: MARK_GLYPHS[mark] }) : t("ui.s-turn", { value: who(user), value2: MARK_GLYPHS[mark] });
  return { text, over: false, canRematch: false, turn: user };
}

function canMoveAt(run, meId, cell) {
  if (!run || run.kind !== "tictactoe" || run.players.length < 2 || gameOver(run.board)) return false;
  return run.board[cell] === MARK_NONE && markOf(run, meId) === turnMark(run.board);
}

function canEndActivity(run, meId, server) {
  if (!run) return false;
  return run.starter === meId || runPlaysMedia(run) || Boolean(server && (server.can_move || server.can_mute));
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    ACTIVITY_KINDS, PICKER_KINDS, MEDIA_KINDS, playsMedia, runPlaysMedia, isAudioLink, isListenLink, isAudioAttachment, channelSongAttachments, BOARD_CELLS, MARK_NONE, MARK_X, MARK_O, MARK_GLYPHS, WATCH_SYNC_TOLERANCE_SECS, ACTIVITY_MAX_AVATARS,
    activityKindKey, activityKindInfo, activityName, activityPillLabel, isVideoLink, isStreamLink, isVideoAttachment, channelVideoAttachments,
    channelSharedVideos, rememberRecentVideo, MAX_SHARED_VIDEOS, MAX_RECENT_VIDEOS,
    makeActivity, watchSource, watchLinkSource, watchAttachmentSource, watchLinkUrl, watchAttachment, watchTitle,
    PLEX_PROVIDER, MEDIA_TITLE_MAX_CHARS, watchPlexSource, mediaActivity, watchPlex, mediaWatchOf,
    SPOTIFY_PROVIDER, SPOTIFY_ADDON, spotifyShareOf, spotifyShareLink, isSpotifyJamLink, watchSpotifySource, watchSpotify,
    YOUTUBE_ORIGIN, YOUTUBE_STATE, youtubeVideoId, watchYouTubeSource, watchYouTubeId, watchSourceKind, youtubeEmbedUrl, youtubeWatchUrl,
    YOUTUBE_RELAY_PATH, youtubeRelayOrigin, youtubePlayer,
    youtubeCommand, youtubeListening, readYouTubeMessage, youtubePlaying, youtubeExpectedTime, youtubeUserSeeked, youtubeNeedsSeek, youtubeErrorText,
    newActivityRun, handRunTo, ticTacToeWinner, boardFull, gameOver, turnMark, markOf, isParticipant, isPlayer, applyActivityInput, syncInput,
    WATCH_CLOCK_REFRESH_MS, watchNow, setWatchClockOffset, watchTargetPosition, watchNeedsSeek, watchCatchUp, WATCH_CATCH_UP_REST_MS, WATCH_JUMP_SECS,
    WATCH_STALL_HOLD_MS, WATCH_HOLD_MAX_MS, WATCH_STUCK_JUMP_MS, WATCH_SILENT_STALL_MS, WATCH_HOLE_WAIT_MS, WATCH_HOLE_SECS, WATCH_NUDGE_WAIT_MS, WATCH_NUDGE_TRIES, watchStallStep, watchUnstick, watchSilentStall, watchHoldStands, watchHoldInput, watchHeld, WATCH_HOLD_REST_MS, watchHoldRests, watchPickerStep, activityWelcome, activityParticipants, avatarRow, gameStatus, canMoveAt, canEndActivity,
  };
}
