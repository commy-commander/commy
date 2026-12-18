const watchUi = { pointer: "", toolsTimer: 0, scrub: null, sheet: null, sheetAnchor: null, adding: false, turned: false, wasFull: false, sheetRun: null, side: false, sideTab: "chat", heard: null, awayTimer: 0, awayNoted: 0, tvCheck: null };
const WATCH_AWAY_TICK_MS = 1000;
const WATCH_AWAY_ACTIVE_MS = 60e3;
const WATCH_AWAY_ASKS = 3;
const WATCH_AWAY_ASK_MS = 3000;
const WATCH_AWAY_CHECK_MS = 20e3;

StudioIcons.paint(document.getElementById("activity-watch"));

function watchVideo() {
  return $("activity-video");
}

function watchOnPhone() {
  return document.documentElement.dataset.fit === "slim";
}

function watchDrawn(run = activityUi.run) {
  return Boolean(run) && watchPlayerDraws(run.kind, watchSourceKind(run.activity)) && isParticipant(run, activityMe()) && !watchElsewhere(run);
}

function screenElsewhere() {
  return Boolean(state.voiceChannelId && state.voiceServer && !state.voiceServer.call && voiceRoomFacts().screen);
}

function watchElsewhere(run = activityUi.run) {
  return Boolean(run) && watchScreenPlays(run.kind, watchSourceKind(run.activity)) && screenElsewhere();
}

function releaseWatchHere() {
  if (activityVideoLoaded(watchVideo()) || activityUi.yt.frame || activityUi.plex.key) releaseActivityVideo();
  showActivityScreenNote("", false);
}

function askWhereTheTvIs(run) {
  if (activityUi.knows === run.id) return;
  const now = Date.now();
  const asked = watchUi.askedWhere;
  if (asked && asked.run === run.id && (asked.times >= WATCH_AWAY_ASKS || now - asked.at < WATCH_AWAY_ASK_MS)) return;
  watchUi.askedWhere = { run: run.id, at: now, times: asked && asked.run === run.id ? asked.times + 1 : 1 };
  sendActivityInput("join", false);
}

function paintWatchAway() {
  const run = activityUi.run;
  if (!watchElsewhere(run)) return stopWatchAway();
  askWhereTheTvIs(run);
  checkTvPlex(run);
  paintWatchEchoHush(run);
  const playing = Boolean(run.playback.playing);
  const word = watchPlayWord(playing);
  const key = $("watch-away-play");
  setWatchIcon(key, playing ? "pause" : "play");
  key.setAttribute("aria-label", word);
  setWatchWords($("watch-away-play-word"), playing ? t("ui.pause") : t("ui.play"));
  setWatchWords($("watch-away-sub"), `${$("activity-watch-title").textContent} · ${watchClock(watchTargetPosition(run.playback, watchNow()))}`);
  const count = activityUi.queue.items.length;
  setWatchWords($("watch-away-next-count"), count ? String(count) : "");
  const now = Date.now();
  if (playing && now - watchUi.awayNoted >= WATCH_AWAY_ACTIVE_MS) {
    watchUi.awayNoted = now;
    invoke("note_user_activity").catch(() => {});
  }
  if (watchUi.awayTimer) syncWatchEcho(run);
  else watchUi.awayTimer = setInterval(paintWatchAway, WATCH_AWAY_TICK_MS);
}

function tvPlexKey(run) {
  if (inBrowserApp() || watchSourceKind(run.activity) !== "plex" || !isParticipant(run, activityMe())) return null;
  const plex = watchPlex(run.activity);
  return plex ? `${run.id}:${plex.library}:${plex.item}` : null;
}

function checkTvPlex(run) {
  const key = tvPlexKey(run);
  const check = watchUi.tvCheck;
  if (!key) return check && dropTvPlexCheck();
  if (check && check.key === key && (check.busy || !check.problem || Date.now() - check.at < WATCH_AWAY_CHECK_MS)) return;
  const plex = watchPlex(run.activity);
  const next = { key, at: Date.now(), busy: true, problem: check && check.key === key ? check.problem : null };
  watchUi.tvCheck = next;
  invoke("plex_check", { server: plex.library, item: plex.item })
    .then(() => null, e => (e && e.message) || String(e))
    .then(problem => {
      if (watchUi.tvCheck !== next) return;
      Object.assign(next, { busy: false, problem, at: Date.now() });
      paintTvPlexProblem();
    });
}

function dropTvPlexCheck() {
  watchUi.tvCheck = null;
  paintTvPlexProblem();
}

function paintTvPlexProblem() {
  const words = (watchUi.tvCheck && watchUi.tvCheck.problem) || "";
  const line = $("watch-away-problem");
  if (line.textContent === words) return;
  line.textContent = words;
  line.removeAttribute("aria-expanded");
  line.classList.toggle("hidden", !words);
  if (words && line.scrollHeight > line.clientHeight + 1) line.setAttribute("aria-expanded", "false");
}

function toggleTvPlexProblem(event) {
  event.stopPropagation();
  const line = event.currentTarget;
  if (!line.hasAttribute("aria-expanded")) return;
  line.setAttribute("aria-expanded", String(line.getAttribute("aria-expanded") !== "true"));
}

function stopWatchAway() {
  clearInterval(watchUi.awayTimer);
  watchUi.awayTimer = 0;
  dropTvPlexCheck();
  dropWatchEcho("left the tv screen");
}

function toggleWatchAwayPlay() {
  const run = activityUi.run;
  if (!watchElsewhere(run)) return;
  const now = watchNow();
  sendActivityInput({ playback: { playing: !run.playback.playing, position: watchTargetPosition(run.playback, now), at: now } });
  paintWatchAway();
}

function showWatchAwayQueue() {
  $("activity-queue").scrollIntoView({ block: "nearest", behavior: "smooth" });
}

async function watchHereAgain() {
  if (!state.voiceServer) return;
  try {
    await invoke("take_picture_back", { serverId: state.voiceServer.id });
  } catch (e) {
    toast(String(e));
  }
}

function watchPictured(run = activityUi.run) {
  return Boolean(run) && watchShowsPicture(run.kind, watchSourceKind(run.activity));
}

function watchIcon(name, size) {
  return studioIconNode(name, size, true);
}

function setWatchIcon(key, name) {
  if (key.dataset.shown === name) return;
  key.dataset.shown = name;
  const old = key.querySelector(".i");
  const fresh = watchIcon(name, 24);
  fresh.removeAttribute("width");
  fresh.removeAttribute("height");
  fresh.removeAttribute("style");
  if (old) old.replaceWith(fresh);
  else key.prepend(fresh);
}

function watchPipOffered() {
  const video = watchVideo();
  if (!video || !watchPictured() || !activityVideoLoaded(video) || !video.videoWidth) return false;
  if (typeof video.webkitSupportsPresentationMode === "function") return video.webkitSupportsPresentationMode("picture-in-picture");
  return Boolean(document.pictureInPictureEnabled) && typeof video.requestPictureInPicture === "function";
}

function toggleWatchPip() {
  const video = watchVideo();
  if (!watchPipOffered()) return;
  if (typeof video.webkitSetPresentationMode === "function" && typeof video.requestPictureInPicture !== "function") {
    video.webkitSetPresentationMode(video.webkitPresentationMode === "picture-in-picture" ? "inline" : "picture-in-picture");
    return;
  }
  const leaving = document.pictureInPictureElement === video;
  (leaving ? document.exitPictureInPicture() : video.requestPictureInPicture()).catch(e => toast(String(e.message || e)));
}

function watchFullOn() {
  return watchOnPhone() ? watchUi.turned : activityFullOn();
}

function toggleWatchFull() {
  if (!watchOnPhone()) return activityFullOn() ? leaveActivityFull() : enterActivityFull();
  watchUi.turned = !watchUi.turned;
  closeWatchSheet();
  paintWatchFull();
  syncPhoneWatching();
}

function dropWatchTurn() {
  if (!watchUi.turned) return;
  watchUi.turned = false;
  paintWatchFull();
}

function paintWatchFull() {
  const on = watchFullOn();
  const key = $("activity-full");
  const word = on ? t("ui.leave-full-screen") : t("ui.full-screen");
  setWatchIcon(key, on ? "minimize-2" : "maximize-2");
  key.title = word;
  key.setAttribute("aria-label", word);
  key.setAttribute("aria-pressed", String(on));
}

function shrinkWatch() {
  if (watchOnPhone() && watchUi.turned) return toggleWatchFull();
  closeWatchSheet();
  toggleActivityPanel(false);
}

function watchStartFull() {
  try {
    return watchStartsFull(localStorage.getItem(WATCH_START_FULL_KEY));
  } catch {
    return false;
  }
}

function setWatchStartFull(on) {
  try {
    localStorage.setItem(WATCH_START_FULL_KEY, on ? "on" : "off");
  } catch {
    return;
  }
}

function setWatchPlayback(playing, position) {
  const run = activityUi.run;
  if (!watchDrawn(run) || !activityVideoLoaded(watchVideo())) return;
  sendActivityInput({ playback: { playing, position, at: watchNow() } });
  syncActivityVideo(true);
  if (watchSourceKind(run.activity) === "plex") reportPlexProgress(true);
  paintWatchPlayback();
  showWatchTools();
}

function toggleWatchPlay() {
  const run = activityUi.run;
  const video = watchVideo();
  if (!run || !video) return;
  const restart = video.ended && !run.playback.playing;
  setWatchPlayback(!run.playback.playing, restart ? 0 : video.currentTime);
}

function skipWatch(step) {
  const run = activityUi.run;
  const video = watchVideo();
  if (!run || !video) return;
  setWatchPlayback(Boolean(run.playback.playing), watchSkipTarget(video.currentTime, step, video.duration));
}

function watchScrubPoint(event) {
  const bar = $("watch-scrub");
  return watchScrubShare({ x: event.clientX, y: event.clientY }, bar.getBoundingClientRect(), $("activity-panel").classList.contains("pt-watch-turned"));
}

function startWatchScrub(event) {
  const video = watchVideo();
  if (!watchDrawn() || !watchLength(video.duration)) return;
  $("watch-scrub").setPointerCapture(event.pointerId);
  watchUi.scrub = { pointer: event.pointerId, share: watchScrubPoint(event) };
  $("activity-screen").classList.add("scrubbing");
  paintWatchPlayback();
  showWatchTools();
}

function moveWatchScrub(event) {
  if (!watchUi.scrub || watchUi.scrub.pointer !== event.pointerId) return;
  watchUi.scrub.share = watchScrubPoint(event);
  paintWatchPlayback();
}

function endWatchScrub(event, commit) {
  const scrub = watchUi.scrub;
  if (!scrub || scrub.pointer !== event.pointerId) return;
  watchUi.scrub = null;
  $("activity-screen").classList.remove("scrubbing");
  const run = activityUi.run;
  const video = watchVideo();
  if (commit && run && video) setWatchPlayback(Boolean(run.playback.playing), watchScrubTarget(scrub.share, video.duration));
  else paintWatchPlayback();
}

function paintWatchPlayback() {
  const run = activityUi.run;
  const video = watchVideo();
  if (!run || !video || !runPlaysMedia(run)) return;
  const playing = Boolean(run.playback.playing);
  const length = watchLength(video.duration);
  const position = watchUi.scrub ? watchScrubTarget(watchUi.scrub.share, length) : video.currentTime || 0;
  const share = watchUi.scrub ? watchUi.scrub.share : watchShare(position, length);
  const word = watchPlayWord(playing);
  for (const key of [$("watch-play"), $("watch-mini-play")]) {
    setWatchIcon(key, playing ? "pause" : "play");
    if (key.getAttribute("aria-label") !== word) key.setAttribute("aria-label", word);
  }
  const line = watchTimeLine(position, length);
  if ($("watch-time").textContent !== line) $("watch-time").textContent = line;
  const bar = $("watch-scrub");
  const buffered = `${Math.round(watchBufferedShare(bufferedRanges(video), video.currentTime || 0, length) * 1000) / 10}%`;
  const played = `${Math.round(share * 1000) / 10}%`;
  bar.querySelector("u").style.width = buffered;
  bar.querySelector("i").style.width = played;
  bar.querySelector("b").style.left = played;
  $("watch-thin").firstElementChild.style.width = played;
  bar.setAttribute("aria-valuemax", String(Math.round(length)));
  bar.setAttribute("aria-valuenow", String(Math.round(position)));
  bar.setAttribute("aria-valuetext", line);
}

function watchCarriesOnWord(left) {
  return left === 1 ? t("ui.watch.carries-on.one") : t("ui.watch.carries-on.many", { count: left });
}

function watchStatusWord(status) {
  const name = activityMemberName(status.by);
  return status.kind === "waiting" ? t("ui.watch.waiting-for-to-catch-up", { value: name }) : t("ui.paused-by", { value: name });
}

function setWatchWords(node, words) {
  if (node.textContent !== words) node.textContent = words;
}

function paintWatchWaitNote(status) {
  const holding = Boolean(status) && status.kind === "holding";
  const words = holding ? `${t("ui.watch.the-others-are-waiting-for-your-video")}\n${watchCarriesOnWord(status.left)}` : $("activity-watch-title").textContent;
  setWatchWords($("activity-video-wait-sub"), words);
  if (holding) $("activity-video-wait").classList.remove("hidden");
}

function paintWatchStatus(status = watchStatusNow()) {
  paintWatchWaitNote(status);
  const box = $("watch-status");
  const shown = status && status.kind !== "holding" && watchDrawn() ? status : null;
  const waiting = Boolean(shown) && shown.kind === "waiting";
  box.classList.toggle("hidden", !shown);
  box.classList.toggle("waiting", waiting);
  if (!shown) return;
  if (box.dataset.by !== shown.by) {
    box.dataset.by = shown.by;
    $("watch-status-face").replaceChildren(makeAvatar(shown.by, activityMemberName(shown.by), "avatar watch-status-avatar"));
  }
  setWatchWords($("watch-status-text"), watchStatusWord(shown));
  setWatchWords($("watch-status-sub"), waiting ? watchCarriesOnWord(shown.left) : "");
}

function showWatchTools(on = true) {
  const screen = $("activity-screen");
  clearTimeout(watchUi.toolsTimer);
  screen.classList.toggle("tools", on);
  if (on) watchUi.toolsTimer = setTimeout(restWatchTools, WATCH_TOOLS_REST_MS);
}

function restWatchTools() {
  const run = activityUi.run;
  const stay = watchToolsStay({ playing: Boolean(run && run.playback.playing), scrubbing: watchUi.scrub, sheet: watchUi.sheet });
  if (stay) watchUi.toolsTimer = setTimeout(restWatchTools, WATCH_TOOLS_REST_MS);
  else $("activity-screen").classList.remove("tools");
}

function onWatchScreenTap(event) {
  if (!watchDrawn()) return;
  if ($("activity-panel").classList.contains("mini")) return toggleActivityPanel(true);
  const onControl = event.composedPath().some(node => node instanceof Element && node.matches("button, .wt-bar, .activity-screen-note, .activity-next"));
  if (onControl) return showWatchTools();
  if (watchUi.pointer === "mouse") return toggleWatchPlay();
  showWatchTools(!$("activity-screen").classList.contains("tools"));
}

function watchFaces(run) {
  const box = $("watch-faces");
  const { shown, more } = avatarRow(activityParticipants(run), 3);
  const faces = shown.map(id => {
    const face = makeAvatar(id, activityMemberName(id), "avatar watch-face");
    face.dataset.user = id;
    face.title = activityMemberName(id);
    face.classList.toggle("speaking", state.speaking.has(id));
    return face;
  });
  if (more) faces.push(el("span", "watch-face-more", `+${more}`));
  box.replaceChildren(...faces);
}

function renderWatchRoom(run, me) {
  const kind = watchSourceKind(run.activity);
  const joined = isParticipant(run, me);
  const drawn = watchDrawn(run);
  const listening = run.kind === "listen";
  const pictured = watchPictured(run);
  const panel = $("activity-panel");
  const full = !panel.classList.contains("mini") && !panel.classList.contains("hidden");
  if (full && !watchUi.wasFull && drawn && pictured && watchOnPhone() && watchStartFull()) watchUi.turned = true;
  if (!full || !drawn || !pictured) watchUi.turned = false;
  watchUi.wasFull = full && drawn;
  $("activity-watch").classList.toggle("audio-only", !pictured);
  const video = watchVideo();
  if (kind !== "youtube") video.controls = !drawn && joined;
  $("activity-screen").classList.toggle("drawn", drawn);
  $("watch-tools").classList.toggle("hidden", !drawn);
  $("watch-strip").classList.toggle("hidden", drawn);
  if (!drawn) $("activity-screen").classList.remove("tools");
  else if (!run.playback.playing) showWatchTools();
  const title = $("activity-watch-title").textContent;
  $("watch-tools-title").textContent = title;
  $("watch-mini-title").textContent = title;
  const people = activityParticipants(run).length;
  $("watch-mini-sub").textContent = watchersLine(people, listening);
  $("watch-count").textContent = watchersLine(people, listening);
  $("watch-sub").textContent = t("ui.started-by", { value: activityMemberName(run.starter) });
  const source = watchSourceWord(kind);
  $("watch-source").textContent = source;
  $("watch-source").classList.toggle("hidden", !source);
  watchFaces(run);
  $("watch-join").classList.toggle("hidden", joined);
  $("watch-add").classList.toggle("hidden", !joined || kind === "spotify");
  if (!joined) watchUi.adding = false;
  $("watch-adder").classList.toggle("open", watchUi.adding);
  $("watch-add").setAttribute("aria-expanded", String(watchUi.adding));
  const subtitles = kind === "plex" ? activityUi.plex.subtitles : [];
  $("watch-captions").classList.toggle("hidden", !subtitles.length);
  $("watch-captions").setAttribute("aria-pressed", String(Boolean(watchPickedTrack(subtitles))));
  $("watch-pip").classList.toggle("hidden", !watchPipOffered());
  $("watch-mini-play").classList.toggle("hidden", !drawn);
  paintWatchFull();
  paintWatchPlayback();
  if (watchUi.sheet && watchUi.sheetRun !== run.id) closeWatchSheet();
  else if (watchUi.sheet) renderWatchSheet();
  paintWatchChat();
}

function watchChatPlace() {
  if (state.view === "dm") {
    const dm = state.currentDm;
    return dm ? { label: dm.name, unread: unread.dms.get(dm.user) || 0 } : null;
  }
  const channel = state.currentChannel;
  if (state.view !== "server" || !holdsMessages(channel) || isForumChannel(channel) || isDriveChannel(channel) || ageGated(channel)) return null;
  return { label: `#${channelPlainName(channel)}`, unread: unread.channels.get(channel.id) || 0, channel: channel.id };
}

function hearWatchChat(event) {
  if (!activityUi.run) return;
  watchUi.heard = watchHeardMessage(event);
  paintWatchChat();
}

function watchChatSaid(message) {
  return watchChatWords(message, plainText, t("ui.sent-an-attachment-2"));
}

function watchChatRow(message) {
  const row = el("li", "watch-side-row");
  const who = el("div", "watch-side-who");
  who.append(el("span", "watch-side-name", messageAuthorName(message)), el("span", "watch-side-time", formatTime(message.created_at)));
  const said = el("div", "watch-side-said");
  said.append(who, el("div", "watch-side-words", watchChatSaid(message)));
  row.append(messageAvatar(message, "avatar watch-side-face"), said);
  return row;
}

function paintWatchChat() {
  const place = activityUi.run ? watchChatPlace() : null;
  const rows = place ? watchChatWithHeard(watchChatRows(state.renderedMessages, isBlocked), watchUi.heard, place.channel) : [];
  const last = rows[rows.length - 1] || null;
  const fresh = watchNewWord(place ? place.unread : 0);
  $("watch-chat").classList.toggle("hidden", !place);
  $("watch-chat-room").textContent = place ? place.label : "";
  $("watch-chat-new").textContent = fresh;
  $("watch-chat-new").classList.toggle("hidden", !fresh);
  $("watch-chat-line").textContent = last ? `${messageAuthorName(last)}: ${watchChatSaid(last)}` : t("ui.watch.no-messages-yet");
  $("watch-chat-face").replaceChildren(last ? messageAvatar(last, "avatar watch-chat-avatar") : watchIcon("message-circle", 20));
  $("watch-side-key").classList.toggle("fresh", Boolean(fresh));
  paintWatchSide(place, rows);
}

function paintWatchSide(place, rows) {
  const tab = watchSideTab(watchUi.sideTab, watchSideTabs(Boolean(place)));
  const home = $("activity-watch");
  home.classList.toggle("side-open", watchUi.side);
  home.dataset.side = watchUi.side ? tab : "";
  $("watch-side").classList.toggle("hidden", !watchUi.side);
  $("watch-side-key").setAttribute("aria-pressed", String(watchUi.side));
  $("watch-side-chat").classList.toggle("hidden", !place);
  for (const id of WATCH_SIDE_TABS) $(`watch-side-${id}`).setAttribute("aria-selected", String(id === tab));
  $("watch-side-count").textContent = activityUi.queue.items.length ? String(activityUi.queue.items.length) : "";
  $("watch-side-talk").classList.toggle("hidden", tab !== "chat");
  if (!watchUi.side || tab !== "chat") return;
  const log = $("watch-side-log");
  const atEnd = log.scrollHeight - log.scrollTop - log.clientHeight < 40;
  log.replaceChildren(...rows.map(watchChatRow));
  $("watch-side-quiet").classList.toggle("hidden", rows.length > 0);
  if (atEnd) log.scrollTop = log.scrollHeight;
}

function toggleWatchSide(open = !watchUi.side) {
  watchUi.side = open;
  closeWatchSheet();
  paintWatchChat();
  if (open) $("watch-side-log").scrollTop = $("watch-side-log").scrollHeight;
}

function pickWatchSideTab(tab) {
  watchUi.sideTab = tab;
  paintWatchChat();
}

function openWatchChat() {
  closeWatchSheet();
  watchUi.side = false;
  dropWatchTurn();
  toggleActivityPanel(false);
  if (watchOnPhone()) phoneShowChat();
}

function toggleWatchAdder() {
  watchUi.adding = !watchUi.adding;
  $("watch-adder").classList.toggle("open", watchUi.adding);
  $("watch-add").setAttribute("aria-expanded", String(watchUi.adding));
  if (watchUi.adding) $("activity-queue-input").focus();
}

function watchSheetRow({ icon, label, value, onClick, checked, toggled }) {
  const row = el("button", "watch-row");
  row.type = "button";
  if (icon) row.appendChild(watchIcon(icon, 22));
  row.appendChild(el("span", "watch-row-label", label));
  if (toggled !== undefined) {
    row.setAttribute("role", "switch");
    row.setAttribute("aria-checked", String(Boolean(toggled)));
    row.appendChild(el("i", "watch-tog"));
  } else if (checked !== undefined) {
    row.setAttribute("role", "menuitemradio");
    row.setAttribute("aria-checked", String(Boolean(checked)));
    if (checked) row.appendChild(watchIcon("check", 20));
  } else if (value !== undefined) {
    const side = el("span", "watch-row-value", value);
    side.appendChild(watchIcon("chevron-right", 16));
    row.appendChild(side);
  }
  row.onclick = onClick;
  return row;
}

function watchVolumeRow() {
  const row = el("label", "watch-row watch-row-volume");
  const range = el("input");
  range.type = "range";
  range.min = "0";
  range.max = String(FULL_VOLUME);
  range.value = String(Math.round(activityUi.duck.base));
  range.setAttribute("aria-label", t("ui.watch.volume"));
  range.oninput = () => {
    activityUi.duck.base = Number(range.value);
    setActivityVolume(activityUi.duck.base);
    applyActivityDuck();
    syncRangeFill(range);
  };
  row.append(watchIcon("volume-2", 22), el("span", "watch-row-label", t("ui.watch.volume")), range);
  syncRangeFill(range);
  return row;
}

function pickWatchStream(picks, quality) {
  closeWatchSheet();
  holdForPicker();
  if (quality) choosePlexQuality(quality);
  else reloadPlexVideo(picks);
}

function watchSheetMain(run) {
  const kind = watchSourceKind(run.activity);
  const view = activityUi.plex;
  const facts = voiceRoomFacts();
  const plex = kind === "plex" && Boolean(view.key) && !view.needsSignIn;
  const rows = watchSheetRows({
    plex,
    joined: isParticipant(run, activityMe()),
    pinned: Boolean(facts.pinned),
    canPip: watchPipOffered(),
    phone: watchOnPhone(),
    drawn: watchDrawn(run),
    away: watchElsewhere(run),
    youtube: kind === "youtube",
    pictured: watchPictured(run),
    subtitles: view.subtitles.length,
    audioTracks: view.audio.length,
  });
  const build = {
    quality: () => watchSheetRow({ icon: "gauge", label: t("ui.quality"), value: plexQualityLabel(plexQuality()), onClick: () => openWatchSheet("quality") }),
    captions: () => watchSheetRow({ icon: "captions", label: t("ui.watch.captions"), value: (watchPickedTrack(view.subtitles) || { label: t("ui.off") }).label, onClick: () => openWatchSheet("captions") }),
    audio: () => watchSheetRow({ icon: "audio-lines", label: t("ui.audio-track"), value: (watchPickedTrack(view.audio) || view.audio[0]).label, onClick: () => openWatchSheet("audio") }),
    volume: watchVolumeRow,
    duck: () => watchSheetRow({ icon: "volume-1", label: t(run.kind === "listen" ? "ui.watch.quieter-music-when-people-talk" : "ui.watch.quieter-video-when-people-talk"), toggled: activityUi.duck.on, onClick: toggleActivityDuck }),
    "start-full": () => watchSheetRow({ icon: "maximize-2", label: t("ui.watch.start-in-full-screen"), toggled: watchStartFull(), onClick: toggleWatchStartFull }),
    pip: () => watchSheetRow({ icon: "picture-in-picture-2", label: t("ui.watch.picture-in-picture"), onClick: pipFromWatchSheet }),
    report: () => watchSheetRow({ icon: "copy", label: t("ui.watch.copy-playback-report"), onClick: copyWatchReport }),
    autoplay: () => watchSheetRow({ icon: "skip-forward", label: t("ui.watch.auto-play-the-next-episode"), toggled: facts.autoplay, onClick: () => setVoiceAutoplay(!voiceRoomFacts().autoplay) }),
  };
  const parts = [el("div", "watch-rows-title", t("ui.watch.just-for-you")), ...rows.mine.map(id => build[id]())];
  if (rows.shared.length) parts.push(el("div", "watch-rows-title", t("ui.watch.for-everyone-here")), ...rows.shared.map(id => build[id]()));
  const notes = [];
  if (plex && view.video) notes.push(t("ui.source-video", { video: view.video }));
  if (plex && view.codecs) notes.push(t("ui.player-got", { codecs: view.codecs }));
  if (plex && view.problem) notes.push(t("ui.last-player-problem", { problem: view.problem }));
  if (plex && view.hls) notes.push(t("ui.player-state", plexPlayerState($("activity-video"), view)));
  if (notes.length) parts.push(el("div", "watch-rows-note", notes.join("\n")));
  return parts;
}

function toggleWatchStartFull() {
  setWatchStartFull(!watchStartFull());
  renderWatchSheet();
}

function pipFromWatchSheet() {
  closeWatchSheet();
  toggleWatchPip();
}

function watchSheetPicks(page) {
  const view = activityUi.plex;
  if (page === "quality") {
    const picked = plexQuality().id;
    return PLEX_QUALITIES.map(quality => watchSheetRow({ label: plexQualityLabel(quality), checked: quality.id === picked, onClick: () => (quality.id === picked ? closeWatchSheet() : pickWatchStream(null, quality.id)) }));
  }
  if (page === "audio") return view.audio.map(track => watchSheetRow({ label: track.label, checked: Boolean(track.picked), onClick: () => (track.picked ? closeWatchSheet() : pickWatchStream({ audio: track.id })) }));
  const none = !watchPickedTrack(view.subtitles);
  return [
    watchSheetRow({ label: t("ui.off"), checked: none, onClick: () => (none ? closeWatchSheet() : pickWatchStream({ subtitle: 0 })) }),
    ...view.subtitles.map(track => watchSheetRow({ label: track.label, checked: Boolean(track.picked), onClick: () => (track.picked ? closeWatchSheet() : pickWatchStream({ subtitle: track.id })) })),
  ];
}

function watchSheetTitle(page) {
  if (page === "quality") return t("ui.quality");
  if (page === "audio") return t("ui.audio-track");
  if (page === "captions") return t("ui.watch.captions");
  return t("ui.watch.playback");
}

function renderWatchSheet() {
  const run = activityUi.run;
  const page = watchUi.sheet;
  if (!run || !page) return;
  $("watch-sheet-title").textContent = watchSheetTitle(page);
  $("watch-sheet-back").classList.toggle("hidden", page === "main" || watchUi.sheetAnchor === "watch-captions");
  $("watch-sheet-rows").replaceChildren(...(page === "main" ? watchSheetMain(run) : watchSheetPicks(page)));
}

function placeWatchSheet() {
  const card = $("watch-sheet-card");
  card.style.right = "";
  card.style.bottom = "";
  card.style.top = "";
  const anchor = watchUi.sheetAnchor && $(watchUi.sheetAnchor);
  if (watchOnPhone() || !anchor || !anchor.getClientRects().length) return;
  const home = $("watch-sheet").getBoundingClientRect();
  const spot = anchor.getBoundingClientRect();
  const below = spot.top - home.top < 280;
  card.style.right = `${Math.max(8, home.right - spot.right)}px`;
  card.style.bottom = below ? "" : `${Math.max(8, home.bottom - spot.top + 8)}px`;
  card.style.top = below ? `${Math.max(8, spot.bottom - home.top + 8)}px` : "";
}

function openWatchSheet(page = "main", anchor = watchUi.sheetAnchor) {
  const run = activityUi.run;
  if (!run || !WATCH_SHEET_PAGES.includes(page)) return;
  closeFloating();
  watchUi.sheet = page;
  watchUi.sheetRun = run.id;
  watchUi.sheetAnchor = anchor;
  $("watch-sheet").classList.remove("hidden");
  renderWatchSheet();
  placeWatchSheet();
  showWatchTools();
}

function closeWatchSheet() {
  if (!watchUi.sheet) return;
  watchUi.sheet = null;
  watchUi.sheetAnchor = null;
  $("watch-sheet").classList.add("hidden");
}

function closeWatchSheetFromOutside(event) {
  if (!watchUi.sheet || watchOnPhone()) return;
  const inside = event.composedPath().some(node => node instanceof Element && node.matches("#watch-sheet-card, #watch-settings, #watch-strip-settings, #watch-captions, #watch-menu"));
  if (!inside) closeWatchSheet();
}

function toggleWatchSheet(page, anchor) {
  if (watchUi.sheet === page && watchUi.sheetAnchor === anchor) closeWatchSheet();
  else openWatchSheet(page, anchor);
}

function openWatchMore() {
  const run = activityUi.run;
  const menu = $("watch-menu");
  if (!menu.classList.contains("hidden")) return closeFloating();
  if (!run) return;
  closeFloating();
  closeWatchSheet();
  const me = activityMe();
  const kind = watchSourceKind(run.activity);
  const rows = watchMoreRows({
    joined: isParticipant(run, me),
    starter: run.starter === me,
    pinned: Boolean(voicePinned()),
    mayEnd: inDmCall() || canEndActivity(run, me, state.currentServer),
    youtube: kind === "youtube",
    drawn: watchDrawn(run),
    canPip: watchPipOffered(),
    canFull: activityFullFits(),
    headShown: document.querySelector("#activity-panel > .activity-head").getClientRects().length > 0,
  });
  if (!rows.length) return;
  menu.replaceChildren();
  const { item, sep } = contextMenuBuilder(menu);
  const act = {
    settings: () => item(t("ui.watch.playback-settings"), () => openWatchSheet("main", "watch-more")),
    full: () => item(activityFullOn() ? t("ui.leave-full-screen") : t("ui.full-screen"), toggleWatchFull),
    "open-youtube": () => item(t("ui.open-on-youtube"), openWatchOnYouTube),
    pip: () => item(t("ui.watch.picture-in-picture"), toggleWatchPip),
    sep,
    leave: () => item(t("ui.watch.leave-watch-together"), leaveWatch),
    end: () => item(t("ui.watch.end-for-everyone"), endActivity, "danger"),
  };
  for (const id of rows) act[id]();
  const spot = $("watch-more").getBoundingClientRect();
  placeMenuAt(menu, spot.right, spot.bottom + 6, spot.top - 6);
}

function openWatchOnYouTube() {
  const video = activityUi.run && watchYouTubeId(activityUi.run.activity);
  if (video) invoke("open_url", { url: youtubeWatchUrl(video) }).catch(err => toast(String(err)));
}

function leaveWatch() {
  sendActivityInput("leave");
  toggleActivityPanel(false);
}

function onWatchKey(event) {
  if (event.target !== $("watch-scrub")) return;
  const step = watchKeyStep(event.key);
  if (!step) return;
  event.preventDefault();
  skipWatch(step);
}

function wireWatchVideo(video) {
  for (const name of ["timeupdate", "durationchange", "progress", "loadedmetadata", "seeked", "play", "pause", "emptied"]) video.addEventListener(name, paintWatchPlayback);
  for (const name of ["loadedmetadata", "enterpictureinpicture", "leavepictureinpicture"]) video.addEventListener(name, () => $("watch-pip").classList.toggle("hidden", !watchPipOffered()));
}

function wireWatchRoom() {
  const screen = $("activity-screen");
  screen.addEventListener("pointerdown", event => {
    watchUi.pointer = event.pointerType;
  }, { passive: true });
  screen.addEventListener("click", onWatchScreenTap);
  screen.addEventListener("pointermove", event => {
    if (event.pointerType === "mouse" && watchDrawn()) showWatchTools();
  }, { passive: true });
  screen.addEventListener("pointerleave", event => {
    if (event.pointerType === "mouse") restWatchTools();
  });
  screen.addEventListener("keydown", onWatchKey);
  $("watch-play").onclick = toggleWatchPlay;
  $("watch-mini-play").onclick = toggleWatchPlay;
  $("watch-back").onclick = () => skipWatch(-WATCH_SKIP_SECS);
  $("watch-forward").onclick = () => skipWatch(WATCH_SKIP_SECS);
  $("watch-shrink").onclick = shrinkWatch;
  $("watch-strip-shrink").onclick = shrinkWatch;
  $("watch-settings").onclick = () => toggleWatchSheet("main", "watch-settings");
  $("watch-strip-settings").onclick = () => toggleWatchSheet("main", "watch-strip-settings");
  $("watch-captions").onclick = () => toggleWatchSheet("captions", "watch-captions");
  $("watch-pip").onclick = toggleWatchPip;
  $("watch-mic").onclick = () => (typeof pressRoomKey === "function" ? pressRoomKey("mic") : $("mute-btn").click());
  $("activity-full").onclick = toggleWatchFull;
  $("watch-join").onclick = () => sendActivityInput("join");
  $("watch-add").onclick = toggleWatchAdder;
  $("watch-more").onclick = openWatchMore;
  $("watch-chat").onclick = openWatchChat;
  $("watch-away-play").onclick = toggleWatchAwayPlay;
  $("watch-away-next").onclick = showWatchAwayQueue;
  $("watch-away-here").onclick = watchHereAgain;
  $("watch-away-problem").onclick = toggleTvPlexProblem;
  $("watch-side-key").onclick = () => toggleWatchSide();
  $("watch-side-close").onclick = () => toggleWatchSide(false);
  $("watch-side-chat").onclick = () => pickWatchSideTab("chat");
  $("watch-side-queue").onclick = () => pickWatchSideTab("queue");
  $("watch-side-reply").onclick = openWatchChat;
  new MutationObserver(() => {
    if (activityUi.run) paintWatchChat();
  }).observe($("messages"), { childList: true });
  $("watch-sheet-close").onclick = closeWatchSheet;
  $("watch-sheet-back").onclick = () => openWatchSheet("main");
  $("watch-sheet").addEventListener("click", event => {
    if (event.target === $("watch-sheet")) closeWatchSheet();
  });
  const bar = $("watch-scrub");
  bar.addEventListener("pointerdown", startWatchScrub);
  bar.addEventListener("pointermove", moveWatchScrub);
  bar.addEventListener("pointerup", event => endWatchScrub(event, true));
  bar.addEventListener("pointercancel", event => endWatchScrub(event, false));
  window.addEventListener("resize", placeWatchSheet);
  document.addEventListener("pointerdown", closeWatchSheetFromOutside, { passive: true });
}

function paintWatchStream() {
  const subtitles = activityUi.plex.subtitles;
  $("watch-captions").classList.toggle("hidden", !subtitles.length);
  $("watch-captions").setAttribute("aria-pressed", String(Boolean(watchPickedTrack(subtitles))));
  if (watchUi.sheet) renderWatchSheet();
}
