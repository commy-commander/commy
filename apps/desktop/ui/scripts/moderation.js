const BAN_LENGTHS = [
  { id: "1h", get label() { return durationText(1, "hour"); }, hours: 1 },
  { id: "5h", get label() { return durationText(5, "hour"); }, hours: 5 },
  { id: "1d", get label() { return durationText(1, "day"); }, hours: 24 },
  { id: "3d", get label() { return durationText(3, "day"); }, hours: 72 },
  { id: "1w", get label() { return durationText(1, "week"); }, hours: 168 },
  { id: "2w", get label() { return durationText(2, "week"); }, hours: 336 },
  { id: "1mo", get label() { return durationText(1, "month"); }, hours: 720 },
  { id: "3mo", get label() { return durationText(3, "month"); }, hours: 2160 },
  { id: "forever", get label() { return t("ui.until-unbanned"); }, hours: null },
];

const UPLOAD_LIMITS_MB = [8, 25, 50, 100, 250, 500, 1024, 2048];
const BYTES_PER_MB = 1024 * 1024;

function uploadLimitLabel(mb) {
  if (!mb) return t("ui.no-limit");
  return mb >= 1024 && mb % 1024 === 0 ? t("ui.gb", { value: mb / 1024 }) : t("ui.mb-2", { mb });
}

function uploadRefusal(server, sizeBytes) {
  const mb = server && Number(server.upload_limit_mb);
  if (!mb || Number(sizeBytes) <= mb * BYTES_PER_MB) return null;
  return t("ui.this-server-allows-files-up-to", { value: uploadLimitLabel(mb) });
}

function wholeSpan(ms, up = false) {
  const minutes = Math.max(1, (up ? Math.ceil : Math.round)(Number(ms) / 60000));
  const units = [["week", 7 * 1440], ["day", 1440], ["hour", 60], ["minute", 1]];
  let at = units.findIndex(([, size]) => minutes >= size);
  let n = (up ? Math.ceil : Math.floor)(minutes / units[at][1]);
  if (up && at > 0 && n * units[at][1] >= units[at - 1][1]) {
    at -= 1;
    n = Math.ceil(minutes / units[at][1]);
  }
  return [n, units[at][0]];
}

function spanWords(ms, up = false) {
  return durationText(...wholeSpan(ms, up));
}

function sinceWords(at, now) {
  if (!at) return null;
  const ms = Number(now) - Number(at);
  return ms < 60000 ? t("ui.just-now") : agoText(...wholeSpan(ms));
}

function banLine(ban, now = Date.now()) {
  const who = ban.by_name ? t("ui.banned-by", { by_name: ban.by_name }) : t("ui.banned");
  const when = sinceWords(ban.at, now);
  const end = ban.until ? t("ui.ends-in", { value: spanWords(Math.max(0, ban.until - now), true) }) : t("ui.until-unbanned-2");
  return `${who}${when ? ` ${when}` : ""}, ${end}`;
}

function kickLine(kick, now = Date.now()) {
  const when = sinceWords(kick.at, now);
  return t("ui.kicked-by", { by_name: kick.by_name, value: when ? ` ${when}` : "" });
}

function banChoiceText(member, serverName, hours) {
  const length = BAN_LENGTHS.find(b => b.hours === hours);
  if (!hours || !length) return t("ui.is-removed-from-and-cannot-rejoin-until", { member, serverName });
  return t("ui.is-removed-from-and-can-rejoin-with-an", { member, serverName, label: length.label });
}

function canSeeRemoved(server) {
  return Boolean(server && (server.can_ban || server.can_kick));
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    BAN_LENGTHS, UPLOAD_LIMITS_MB, BYTES_PER_MB, uploadLimitLabel, uploadRefusal, spanWords, sinceWords, banLine, kickLine, banChoiceText, canSeeRemoved,
  };
}
