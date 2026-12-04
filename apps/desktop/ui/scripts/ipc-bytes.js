const BYTES_TEXT_CHUNK = 0x8000;

function bytesTravelAsText(inApp, userAgent) {
  return Boolean(inApp) && /\bAndroid\b/.test(String(userAgent || ""));
}

function bytesAsText(bytes) {
  let letters = "";
  for (let at = 0; at < bytes.length; at += BYTES_TEXT_CHUNK) {
    letters += String.fromCharCode(...bytes.subarray(at, at + BYTES_TEXT_CHUNK));
  }
  return btoa(letters);
}

function bytesForInvoke(bytes, inApp, userAgent) {
  return bytesTravelAsText(inApp, userAgent) ? bytesAsText(bytes) : bytes;
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { bytesTravelAsText, bytesAsText, bytesForInvoke };
}
