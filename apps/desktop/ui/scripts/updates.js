function agoWords(secs, nowMs = Date.now()) {
  const mins = Math.max(0, Math.floor((nowMs / 1000 - Number(secs || 0)) / 60));
  if (mins < 1) return t("ui.just-now");
  if (mins < 60) return t(mins === 1 ? "ui.n.minutes-ago.one" : "ui.n.minutes-ago.many", { count: mins });
  const hours = Math.floor(mins / 60);
  if (hours < 24) return t(hours === 1 ? "ui.n.hours-ago.one" : "ui.n.hours-ago.many", { count: hours });
  const days = Math.floor(hours / 24);
  return t(days === 1 ? "ui.n.days-ago.one" : "ui.n.days-ago.many", { count: days });
}

function updateStatusText(status, nowMs = Date.now()) {
  const s = status || {};
  const checked = s.checked_at ? t("ui.checked", { value: agoWords(s.checked_at, nowMs) }) : "";
  switch (s.phase) {
    case "checking": return t("ui.looking-for-a-new-version");
    case "downloading": return t("ui.downloading-commy", { version: s.version, value: s.progress != null ? `, ${s.progress}%` : "" });
    case "ready":
      if (s.rollback) return t("ui.commy-is-ready-restart-to-go-back", { version: s.version });
      return t("ui.commy-is-ready-restart-to-finish", { version: s.version });
    case "available":
      if (s.rollback && s.can_install) return t("ui.commy-is-picked-switch-now", { version: s.version });
      if (s.reason === "portable") return t("ui.commy-is-out-this-copy-runs-without-the", { version: s.version });
      if (s.can_install) return t("ui.commy-is-out-automatic-updates-are-off", { version: s.version });
      return t("ui.commy-is-out-update-it-the-way-you", { version: s.version });
    case "up_to_date": return t("ui.you-have-the-latest-version", { checked });
    case "failed": return `${s.error || "The check did not finish."}${checked}`;
  }
  if (s.reason === "dev") return t("ui.development-builds-do-not-update");
  if (s.reason === "portable") return t("ui.this-copy-runs-without-the-installer-so");
  if (s.reason === "package") return t("ui.installed-from-a-package-so-updates-come");
  if (s.reason === "flatpak") return t("ui.this-flatpak-updates-when-you-install-the");
  return t("ui.commy-has-not-looked-for-updates-yet");
}

function updateAction(status) {
  const s = status || {};
  if (s.reason === "dev") return { label: t("ui.check-for-updates"), action: "check", disabled: true };
  switch (s.phase) {
    case "checking": return { label: t("ui.checking"), action: "check", disabled: true };
    case "downloading": return { label: t("ui.downloading"), action: "check", disabled: true };
    case "ready": return { label: t("ui.restart-now"), action: "restart", disabled: false };
    case "available":
      if (s.can_install) return { label: t("ui.update-now"), action: "check", disabled: false };
      return { label: t("ui.download-page"), action: "page", disabled: !s.page };
  }
  return { label: t("ui.check-for-updates"), action: "check", disabled: false };
}

const OUTDATED_SKIPS = new Set(["dev", "store"]);

function outdatedNotice(status) {
  const s = status || {};
  if (s.phase !== "available" || !s.version || s.rollback || OUTDATED_SKIPS.has(s.reason)) return null;
  return t("ui.commy-is-out-until-you-update-you-may", { version: s.version });
}

function readyNotice(status) {
  const s = status || {};
  if (s.phase !== "ready" || !s.version) return null;
  if (s.rollback) return t("ui.commy-is-ready-restart-to-go-back", { version: s.version });
  return t("ui.commy-is-ready-restart-to-update", { version: s.version });
}

const NIGHTLY_BUILD = /-nightly\./;
const PIN = "pin:";
const PIN_CHOICES = 3;

function updatePolicyValue(voice) {
  const v = voice || {};
  const hold = v.update_hold;
  if (hold && typeof hold === "object" && hold.pin) return PIN + hold.pin;
  if (hold === "lts") return "lts";
  return v.update_channel === "preview" ? "nightly" : "latest";
}

function updatePolicyFromValue(value) {
  return String(value).startsWith(PIN) ? { pin: String(value).slice(PIN.length) } : value;
}

function pinChoices(status, voice) {
  const versions = ((status && status.versions) || []).slice(0, PIN_CHOICES);
  const picked = updatePolicyValue(voice);
  const pinned = picked.startsWith(PIN) ? picked.slice(PIN.length) : null;
  const all = pinned && !versions.includes(pinned) ? [...versions, pinned] : versions;
  return all.map(version => ({ value: PIN + version, label: t("ui.update-channel-pin-option", { version }) }));
}

function installedVersionLines(status) {
  const { current, build, beta } = status || {};
  if (!current) return [];
  const version = t(beta ? "ui.installed-beta-version" : "ui.commy-2", { current });
  return build ? [version, t("ui.installed-build", { build })] : [version];
}

function channelChoices(status) {
  const beta = !!(status && status.beta);
  return {
    showNightly: !beta,
    showLts: !beta,
    latestLabel: t(beta ? "ui.update-channel-newest-beta" : "ui.update-channel-latest"),
    pinGroupLabel: t(beta ? "ui.update-channel-pin-beta-group" : "ui.update-channel-pin-group"),
  };
}

function channelNote(status, value) {
  const s = status || {};
  const pauses = s.pauses_auto_update && s.version && s.phase !== "up_to_date" ? ` ${t("ui.update-channel-pauses-auto-update", { version: s.version })}` : "";
  if (value === "nightly") return t("ui.update-channel-nightly-note");
  if (value === "lts") return t("ui.update-channel-lts-note") + pauses;
  if (String(value).startsWith(PIN)) return t("ui.update-channel-pin-note", { version: String(value).slice(PIN.length) }) + pauses;
  if (s.beta) return t("ui.update-channel-newest-beta-note");
  if (NIGHTLY_BUILD.test(s.current || "")) return t("ui.update-channel-on-nightly-build");
  return t("ui.update-channel-latest-note");
}

if (typeof module !== "undefined") module.exports = { agoWords, updateStatusText, updateAction, outdatedNotice, readyNotice, channelNote, channelChoices, updatePolicyValue, updatePolicyFromValue, pinChoices, installedVersionLines };
