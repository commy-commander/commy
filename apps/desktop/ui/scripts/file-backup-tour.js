const FILE_BACKUP_TOUR = {
  smallServerMembers: 10,
  snoozeMs: 7 * 24 * 60 * 60 * 1000,
  newAccountMs: 24 * 60 * 60 * 1000,
  newServerMs: 24 * 60 * 60 * 1000,
  storageKey: "commy.fileBackupTour",
  prefKey: "tips.fileBackupTour",
  guidePage: "fileBackup",
};

const FILE_BACKUP_TOUR_STEPS = [
  { picture: "images/file-backup/blank-picture.gif", title: "ui.file-backup-tour-blank-title", body: "ui.file-backup-tour-blank-body", alt: "ui.file-backup-tour-blank-alt" },
  { picture: "images/file-backup/backed-up-picture.gif", title: "ui.file-backup-tour-backed-up-title", body: "ui.file-backup-tour-backed-up-body", alt: "ui.file-backup-tour-backed-up-alt" },
  { picture: "images/file-backup/turn-it-on.gif", title: "ui.file-backup-tour-turn-on-title", body: "ui.file-backup-tour-turn-on-body", alt: "ui.file-backup-tour-turn-on-alt" },
];

function humanMemberCount(server) {
  if (Array.isArray(server.members)) return server.members.filter(member => member && !member.bot).length;
  return Number(server.member_count) || 0;
}

function isSmallServer(server) {
  return humanMemberCount(server) < FILE_BACKUP_TOUR.smallServerMembers;
}

function emptyTourMemory() {
  return { never: false, snoozed: {} };
}

function fileBackupTourMemory(storage) {
  try {
    const saved = JSON.parse(storage.getItem(FILE_BACKUP_TOUR.storageKey) || "null");
    if (!saved || typeof saved !== "object") return emptyTourMemory();
    const snoozed = saved.snoozed && typeof saved.snoozed === "object" ? saved.snoozed : {};
    return { never: saved.never === true, snoozed: { ...snoozed } };
  } catch {
    return emptyTourMemory();
  }
}

function saveFileBackupTourMemory(storage, memory) {
  try {
    storage.setItem(FILE_BACKUP_TOUR.storageKey, JSON.stringify(memory));
  } catch {}
}

function brandNewAccount(user, now) {
  const created = Date.parse((user && user.created_at) || "");
  return !isNaN(created) && now - created < FILE_BACKUP_TOUR.newAccountMs;
}

function fileBackupTourDue(server, memory, now) {
  if (!server || server.group || !server.can_manage_file_storage || server.file_store) return false;
  if (!isSmallServer(server) || memory.never) return false;
  return !(Number(memory.snoozed[server.id]) > now);
}

function stillSnoozed(snoozed, now) {
  return Object.fromEntries(Object.entries(snoozed).filter(([, until]) => Number(until) > now));
}

function snoozeFileBackupTour(memory, serverId, until, now) {
  const snoozed = stillSnoozed(memory.snoozed, now);
  if (serverId) snoozed[serverId] = Math.max(Number(snoozed[serverId]) || 0, until);
  return { never: memory.never, snoozed };
}

function fileBackupTourShown(memory, serverId, now) {
  return snoozeFileBackupTour(memory, serverId, now + FILE_BACKUP_TOUR.snoozeMs, now);
}

function fileBackupTourNewServer(memory, serverId, now) {
  return snoozeFileBackupTour(memory, serverId, now + FILE_BACKUP_TOUR.newServerMs, now);
}

function afterFileBackupTour(memory, serverId, { neverAgain, now, reopened }) {
  const snoozed = stillSnoozed(memory.snoozed, now);
  if (!reopened && serverId) snoozed[serverId] = now + FILE_BACKUP_TOUR.snoozeMs;
  return { never: Boolean(neverAgain), snoozed };
}

function fileBackupTourPrefChange(before, after) {
  if (before.never === after.never) return null;
  return { [FILE_BACKUP_TOUR.prefKey]: after.never ? "off" : null };
}

function fileBackupTourFromPrefs(memory, values) {
  if (!values || !(FILE_BACKUP_TOUR.prefKey in values)) return null;
  const never = values[FILE_BACKUP_TOUR.prefKey] === "off";
  return never === memory.never ? null : { ...memory, never };
}

function fileBackupTourStep(index) {
  const at = Math.max(0, Math.min(FILE_BACKUP_TOUR_STEPS.length - 1, index));
  return { ...FILE_BACKUP_TOUR_STEPS[at], index: at, first: at === 0, last: at === FILE_BACKUP_TOUR_STEPS.length - 1, count: FILE_BACKUP_TOUR_STEPS.length };
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    FILE_BACKUP_TOUR,
    FILE_BACKUP_TOUR_STEPS,
    humanMemberCount,
    isSmallServer,
    brandNewAccount,
    fileBackupTourMemory,
    saveFileBackupTourMemory,
    fileBackupTourDue,
    fileBackupTourShown,
    fileBackupTourNewServer,
    afterFileBackupTour,
    fileBackupTourPrefChange,
    fileBackupTourFromPrefs,
    fileBackupTourStep,
  };
}
