const STARTUP_STEPS = ["connection", "update", "sync"];
const STARTUP_STATES = ["waiting", "working", "done", "skipped", "failed"];

function readStartupStep(step) {
  const s = step && typeof step === "object" ? step : {};
  const progress = Number.isFinite(s.progress) ? Math.max(0, Math.min(100, Math.round(s.progress))) : null;
  return {
    state: STARTUP_STATES.includes(s.state) ? s.state : "waiting",
    detail: typeof s.detail === "string" ? s.detail : "",
    progress,
  };
}

function readStartup(view) {
  if (!view || typeof view !== "object") return null;
  return {
    connection: readStartupStep(view.connection),
    update: readStartupStep(view.update),
    sync: readStartupStep(view.sync),
    offline: view.offline === true,
    restarting: view.restarting === true,
    ready: view.ready === true,
    canSkip: view.can_skip === true,
    firstLoad: view.first_load === true,
  };
}

function startupTitle(view) {
  if (!view) return t("ui.starting-commy");
  if (view.restarting) return t("ui.restarting-to-finish-the-update");
  if (view.ready) return view.offline ? t("ui.opening-commy-offline") : t("ui.opening-commy");
  if (view.firstLoad) return t("ui.setting-up-this-device");
  return t("ui.starting-commy");
}

function startupShownSteps({ phone = false, browser = false } = {}) {
  return phone || browser ? STARTUP_STEPS.filter(key => key !== "update") : STARTUP_STEPS.slice();
}

function startupLead(view, keys) {
  if (view.offline) return view.connection.detail;
  if (view.restarting) return view.update.detail;
  const working = keys.map(key => view[key]).filter(step => step.state === "working");
  const counted = working.find(step => step.progress != null);
  if (counted) return counted.detail;
  if (working.length) return working[0].detail;
  return view[keys[keys.length - 1]].detail;
}

const STARTUP_BUSY_SHARE = 0.3;

function startupStepShare(step) {
  if (step.state === "waiting") return 0;
  if (step.state === "working") return step.progress == null ? STARTUP_BUSY_SHARE : step.progress / 100;
  return 1;
}

function startupShare(view, keys) {
  return keys.reduce((sum, key) => sum + startupStepShare(view[key]), 0) / keys.length;
}

function startupBar(view, keys) {
  const settled = keys.every(key => startupStepSettled(view[key]));
  const busy = !settled && keys.some(key => view[key].state === "working" && view[key].progress == null);
  return { percent: settled ? 100 : Math.round(startupShare(view, keys) * 100), busy };
}

function startupStarLook(view, keys) {
  const settled = keys.every(key => startupStepSettled(view[key]));
  const share = startupShare(view, keys);
  return {
    hue: view.offline ? 0.1 : share,
    energy: view.restarting ? 1.4 : settled ? 0.55 : 0.9,
    dim: view.offline ? 1 : 0,
  };
}

const STARTUP_MIN_SHOWN_MS = 4000;
const STARTUP_STEP_GAP_MS = 1000;

function emptyStartupPace() {
  return { revealedAt: {}, working: {} };
}

function startupStepSettled(step) {
  return step.state !== "working" && step.state !== "waiting";
}

function earliestReveal(index, previousRevealedAt, shownAt) {
  const own = shownAt + (index + 1) * STARTUP_STEP_GAP_MS;
  if (index === 0) return own;
  if (previousRevealedAt == null) return Infinity;
  return Math.max(own, previousRevealedAt + STARTUP_STEP_GAP_MS);
}

function heldAsWorking(step, lastWorking) {
  if (!lastWorking) return { state: "working", detail: step.detail, progress: null };
  return { state: "working", detail: lastWorking.detail, progress: lastWorking.progress };
}

function pacedStartup(view, pace, shownAt, now) {
  if (view.restarting) return { view, pace, canClose: false };
  const revealedAt = { ...pace.revealedAt };
  const working = { ...pace.working };
  const paced = { ...view };
  STARTUP_STEPS.forEach((key, index) => {
    const step = view[key];
    const settled = startupStepSettled(step);
    if (!settled) working[key] = step;
    const due = now >= earliestReveal(index, revealedAt[STARTUP_STEPS[index - 1]], shownAt);
    if (revealedAt[key] == null && settled && due) revealedAt[key] = now;
    paced[key] = revealedAt[key] == null ? heldAsWorking(step, working[key]) : step;
  });
  const allShownSettled = STARTUP_STEPS.every(key => revealedAt[key] != null && startupStepSettled(view[key]));
  const canClose = view.ready && allShownSettled && now >= shownAt + STARTUP_MIN_SHOWN_MS;
  paced.ready = canClose;
  return { view: paced, pace: { revealedAt, working }, canClose };
}

function startupPreviewStep(state, detail, progress = null) {
  return { state, detail, progress };
}

function startupPreview(scene, ms) {
  const after = (at, before, then) => (ms < at ? before : then);
  if (scene === "offline") {
    const settled = ms >= 900;
    return {
      connection: after(900, startupPreviewStep("working", t("ui.checking-your-connection")), startupPreviewStep("failed", t("ui.offline-opening-what-is-saved-on-this"))),
      update: after(900, startupPreviewStep("working", t("ui.looking-for-a-new-version-2")), startupPreviewStep("skipped", t("ui.checks-again-once-you-are-online"))),
      sync: after(900, startupPreviewStep("working", t("ui.connecting-to-the-sync-service")), startupPreviewStep("skipped", t("ui.your-servers-catch-up-once-you-are"))),
      offline: settled, restarting: false, ready: settled, can_skip: false,
    };
  }
  if (scene === "fresh") {
    const here = Math.max(0, Math.min(7, Math.floor((ms - 2000) / 450)));
    const counting = here >= 7
      ? startupPreviewStep("done", "Everything is up to date")
      : startupPreviewStep("working", `Bringing your servers here, ${here} of 7`, Math.round((here / 7) * 100));
    return {
      connection: after(400, startupPreviewStep("working", "Checking your connection"), startupPreviewStep("done", "You are online")),
      update: after(1000, startupPreviewStep("working", "Looking for a new version"), startupPreviewStep("done", "You have the latest version")),
      sync: ms < 1200 ? startupPreviewStep("working", "Connecting to the sync service") : after(2000, startupPreviewStep("working", "Loading your account"), counting),
      offline: false, restarting: false, ready: here >= 7, can_skip: ms >= 4000 && here < 7, first_load: true,
    };
  }
  if (scene === "update") {
    const progress = Math.max(0, Math.min(100, Math.round((ms - 1000) / 30)));
    const restarting = ms >= 4000;
    const update = restarting
      ? startupPreviewStep("working", "Restarting into Commy 0.2.0")
      : after(1000, startupPreviewStep("working", "Looking for a new version"), startupPreviewStep("working", "Downloading Commy 0.2.0", progress));
    return {
      connection: after(500, startupPreviewStep("working", "Checking your connection"), startupPreviewStep("done", "You are online")),
      update,
      sync: after(2200, startupPreviewStep("working", "Catching up 2 servers"), startupPreviewStep("done", "Everything is up to date")),
      offline: false, restarting, ready: false, can_skip: !restarting && ms >= 2500,
    };
  }
  return {
    connection: after(500, startupPreviewStep("working", "Checking your connection"), startupPreviewStep("done", "You are online")),
    update: after(1300, startupPreviewStep("working", "Looking for a new version"), startupPreviewStep("done", "You have the latest version")),
    sync: after(2200, startupPreviewStep("working", "Catching up 2 servers"), startupPreviewStep("done", "Everything is up to date")),
    offline: false, restarting: false, ready: ms >= 2200, can_skip: false,
  };
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    STARTUP_STEPS, STARTUP_STATES, STARTUP_MIN_SHOWN_MS, STARTUP_STEP_GAP_MS,
    readStartupStep, readStartup, startupTitle, startupPreview, emptyStartupPace, pacedStartup,
    startupShownSteps, startupLead, startupBar, startupStarLook, STARTUP_BUSY_SHARE,
  };
}
