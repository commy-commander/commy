const CALL_POP_WIDTH = 640;
const CALL_POP_HEIGHT = 400;
const CALL_POP_FPS = 15;
const CALL_POP_MARGIN = 12;
const CALL_POP_SELF_SHARE = 0.28;
const CALL_POP_KEYS = ["togglemicrophone", "togglecamera", "hangup"];

function containRect(sourceWidth, sourceHeight, width, height) {
  if (!sourceWidth || !sourceHeight || !width || !height) return null;
  const scale = Math.min(width / sourceWidth, height / sourceHeight);
  const w = sourceWidth * scale;
  const h = sourceHeight * scale;
  return { x: (width - w) / 2, y: (height - h) / 2, w, h };
}

function popSelfRect(width, height, corner) {
  const w = Math.round(width * CALL_POP_SELF_SHARE);
  const h = Math.round((w * 10) / 16);
  const left = corner === "tl" || corner === "bl";
  const top = corner === "tl" || corner === "tr";
  return {
    x: left ? CALL_POP_MARGIN : width - w - CALL_POP_MARGIN,
    y: top ? CALL_POP_MARGIN : height - h - CALL_POP_MARGIN,
    w,
    h,
  };
}

function callPopOffered({ pipEnabled, inCall }) {
  return Boolean(pipEnabled) && Boolean(inCall);
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { CALL_POP_WIDTH, CALL_POP_HEIGHT, CALL_POP_FPS, CALL_POP_KEYS, containRect, popSelfRect, callPopOffered };
}
