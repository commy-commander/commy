const YOUR_VOICE_SHORTEST_SECS = 25;
const YOUR_VOICE_LONGEST_SECS = 75;
const YOUR_VOICE_WALL_SECS = 88;

function offersYourVoice(voice) {
  return Boolean(voice) && typeof voice.your_voice_only === "boolean";
}

function yourVoiceStateText(status, phase, secs) {
  if (phase === "recording") {
    return secs < YOUR_VOICE_SHORTEST_SECS
      ? t("ui.your-voice-keep-reading", { left: YOUR_VOICE_SHORTEST_SECS - secs })
      : t("ui.your-voice-press-done");
  }
  if (phase === "learning") return t("ui.your-voice-learning");
  if (phase === "confirm-delete") return t("ui.your-voice-delete-ask");
  if (!status || !status.learned) return t("ui.your-voice-not-learned");
  return status.on ? t("ui.your-voice-on") : t("ui.your-voice-learned-off");
}

function yourVoiceButtons(status, phase, secs) {
  const recording = phase === "recording";
  const busy = phase === "learning";
  const asking = phase === "confirm-delete";
  const learned = Boolean(status && status.learned);
  return {
    learn: !recording && !busy && !asking,
    learnLabel: learned ? t("ui.your-voice-learn-again") : t("ui.your-voice-learn"),
    done: recording,
    doneEnabled: recording && secs >= YOUR_VOICE_SHORTEST_SECS,
    cancel: recording,
    remove: learned && phase === "idle",
    confirmRemove: learned && asking,
    script: recording,
    progress: recording ? Math.min(1, secs / YOUR_VOICE_SHORTEST_SECS) : 0,
    toggleEnabled: learned && phase === "idle",
  };
}

const YourVoice = (() => {
  let status = null;
  let phase = "idle";
  let secs = 0;
  let wall = 0;
  let timer = null;
  let invokeFn = null;
  let toastFn = () => {};

  const byId = id => document.getElementById(id);

  function render() {
    const card = byId("your-voice-card");
    if (!card) return;
    const shown = status !== null;
    card.classList.toggle("hidden", !shown);
    if (!shown) return;
    const b = yourVoiceButtons(status, phase, secs);
    byId("your-voice-state").textContent = yourVoiceStateText(status, phase, secs);
    byId("your-voice-learn").classList.toggle("hidden", !b.learn);
    byId("your-voice-learn").textContent = b.learnLabel;
    byId("your-voice-done").classList.toggle("hidden", !b.done);
    byId("your-voice-done").disabled = !b.doneEnabled;
    byId("your-voice-cancel").classList.toggle("hidden", !b.cancel);
    byId("your-voice-delete").classList.toggle("hidden", !b.remove);
    byId("your-voice-yes-delete").classList.toggle("hidden", !b.confirmRemove);
    byId("your-voice-keep").classList.toggle("hidden", !b.confirmRemove);
    byId("your-voice-reading").classList.toggle("hidden", !b.script);
    byId("your-voice-progress").style.width = `${Math.round(b.progress * 100)}%`;
    byId("your-voice-toggle").disabled = !b.toggleEnabled;
    byId("your-voice-toggle").checked = Boolean(status && status.on);
  }

  function stopTimer() {
    if (timer) clearInterval(timer);
    timer = null;
  }

  async function refresh() {
    try {
      status = await invokeFn("your_voice_status");
    } catch {
      status = null;
    }
    render();
  }

  async function learn() {
    try {
      await invokeFn("start_voice_print");
    } catch (e) {
      toastFn(String(e));
      return;
    }
    phase = "recording";
    secs = 0;
    wall = 0;
    stopTimer();
    timer = setInterval(tick, 1000);
    render();
  }

  async function tick() {
    wall += 1;
    try {
      secs = Math.floor(await invokeFn("voice_print_speech_seconds"));
    } catch {
      secs = wall;
    }
    if (phase !== "recording") return;
    if (secs >= YOUR_VOICE_LONGEST_SECS || wall >= YOUR_VOICE_WALL_SECS) done();
    else render();
  }

  async function done() {
    stopTimer();
    phase = "learning";
    render();
    try {
      status = await invokeFn("finish_voice_print");
      toastFn(t("ui.your-voice-learned-toast"));
    } catch (e) {
      toastFn(t("ui.your-voice-try-again", { why: String(e) }));
    }
    phase = "idle";
    render();
  }

  async function cancel() {
    stopTimer();
    phase = "idle";
    render();
    try {
      await invokeFn("cancel_voice_print");
    } catch {}
  }

  function askToRemove() {
    phase = "confirm-delete";
    render();
  }

  function keep() {
    phase = "idle";
    render();
  }

  async function remove() {
    phase = "idle";
    try {
      status = await invokeFn("delete_voice_print");
      toastFn(t("ui.your-voice-deleted-toast"));
    } catch (e) {
      toastFn(String(e));
    }
    render();
  }

  async function toggle(event) {
    try {
      status = await invokeFn("set_your_voice_only", { enabled: event.target.checked });
      toastFn(t("ui.only-my-voice-toast", { value: status.on ? "on" : "off" }));
    } catch (e) {
      toastFn(String(e));
    }
    render();
  }

  function wire(invoke, toast) {
    invokeFn = invoke;
    toastFn = toast || toastFn;
    byId("your-voice-learn").onclick = learn;
    byId("your-voice-done").onclick = done;
    byId("your-voice-cancel").onclick = cancel;
    byId("your-voice-delete").onclick = askToRemove;
    byId("your-voice-yes-delete").onclick = remove;
    byId("your-voice-keep").onclick = keep;
    byId("your-voice-toggle").onchange = toggle;
  }

  function show(voice) {
    if (!offersYourVoice(voice)) {
      status = null;
      render();
      return;
    }
    refresh();
  }

  function leave() {
    if (phase === "recording") cancel();
    else if (phase === "confirm-delete") keep();
  }

  return { wire, show, leave };
})();

if (typeof module !== "undefined" && module.exports) {
  module.exports = { YOUR_VOICE_SHORTEST_SECS, YOUR_VOICE_LONGEST_SECS, YOUR_VOICE_WALL_SECS, offersYourVoice, yourVoiceStateText, yourVoiceButtons };
}
