const STAGE_SIZE = { key: "commy.stage.height", min: 220, chatRoom: 160, step: 5 };

function stageSizeRange(mainPx, size = STAGE_SIZE) {
  if (!(mainPx > 0)) return { min: 0, max: 100 };
  const max = Math.max(size.min, mainPx - size.chatRoom);
  return { min: Math.min(100, Math.round((size.min / mainPx) * 100)), max: Math.min(100, Math.floor((max / mainPx) * 100)) };
}

function stageSizePercent(want, mainPx, size = STAGE_SIZE) {
  const percent = Number(want);
  if (!Number.isFinite(percent) || percent <= 0) return null;
  const range = stageSizeRange(mainPx, size);
  return Math.round(Math.min(range.max, Math.max(range.min, percent)));
}

function stageSizeFromPointer(pointerY, mainTop, mainPx, size = STAGE_SIZE) {
  if (!(mainPx > 0)) return null;
  return stageSizePercent(((pointerY - mainTop) / mainPx) * 100, mainPx, size);
}

function stageSizeKeyStep(key, percent, mainPx, size = STAGE_SIZE) {
  const range = stageSizeRange(mainPx, size);
  if (key === "ArrowUp") return stageSizePercent(percent - size.step, mainPx, size);
  if (key === "ArrowDown") return stageSizePercent(percent + size.step, mainPx, size);
  if (key === "Home") return range.min;
  if (key === "End") return range.max;
  return null;
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { STAGE_SIZE, stageSizeRange, stageSizePercent, stageSizeFromPointer, stageSizeKeyStep };
}
