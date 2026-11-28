const PRIVATE_DM_STATES = ["plain", "private", "waiting_for_them", "waiting_for_us", "older_app"];
const PRIVACY_HIDDEN = "hidden";
const NO_PRIVACY_VIEW = { mark: false, title: "", notice: null, open: "" };

function privateDmView(stateName, name) {
  if (stateName === PRIVACY_HIDDEN) return { ...NO_PRIVACY_VIEW };
  const known = PRIVATE_DM_STATES.includes(stateName) ? stateName : "plain";
  if (known === "private") return { mark: true, title: t("ui.private-conversation-mark"), notice: null, open: "" };
  if (known === "waiting_for_them") {
    return { mark: false, title: "", notice: { title: t("ui.private-waiting-for-them-title"), text: t("ui.private-waiting-for-them", { name }) }, open: "" };
  }
  if (known === "waiting_for_us") {
    return { mark: false, title: "", notice: { title: t("ui.private-waiting-for-us-title"), text: t("ui.private-waiting-for-us") }, open: "" };
  }
  if (known === "older_app") return { mark: false, title: "", notice: null, open: t("ui.not-private-older", { name }) };
  return { mark: false, title: "", notice: null, open: t("ui.not-private-dm") };
}

function privateGroupView(stateName) {
  if (stateName === PRIVACY_HIDDEN) return { ...NO_PRIVACY_VIEW };
  const known = PRIVATE_DM_STATES.includes(stateName) ? stateName : "plain";
  if (known === "private") return { mark: true, title: t("ui.private-group-mark"), notice: null, open: "" };
  if (known === "waiting_for_them") return { mark: false, title: "", notice: { title: t("ui.private-group-waiting-title"), text: t("ui.private-group-waiting") }, open: "" };
  if (known === "waiting_for_us") return { mark: false, title: "", notice: { title: t("ui.private-waiting-for-us-title"), text: t("ui.private-waiting-for-us") }, open: "" };
  if (known === "older_app") return { mark: false, title: "", notice: null, open: t("ui.not-private-group-older") };
  return { mark: false, title: "", notice: null, open: t("ui.not-private-group") };
}

function privateDmsAsksFirst(turningOn) {
  return Boolean(turningOn);
}

function privateBackupView(status, when) {
  const on = Boolean(status && status.on);
  if (!on) return { on, button: t("ui.turn-on"), sub: t("ui.private-backup-off") };
  const sub = status.last_ms ? t("ui.private-backup-on", { when: when(new Date(status.last_ms)) }) : t("ui.private-backup-on-pending");
  return { on, button: t("ui.turn-off"), sub };
}

function privateBackupRestored(count) {
  return count === 1 ? t("ui.private-backup-restored-one") : t("ui.private-backup-restored", { count });
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { PRIVATE_DM_STATES, PRIVACY_HIDDEN, privateDmView, privateGroupView, privateDmsAsksFirst, privateBackupView, privateBackupRestored };
}
