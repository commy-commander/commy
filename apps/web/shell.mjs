export function relayOrigins(relay) {
  const url = new URL(relay);
  const socket = url.protocol === "https:" ? "wss:" : "ws:";
  return [`${url.protocol}//${url.host}`, `${socket}//${url.host}`];
}

export const FILE_STORAGE_ORIGINS = ["https://*.workers.dev"];
export const GIF_SEARCH_ORIGINS = ["https://api.klipy.com", "https://api.giphy.com"];
export const SPEECH_VOICE_ORIGINS = ["https://cdn.jsdelivr.net", "https://huggingface.co", "https://*.hf.co"];
export const SYNC_HOST_ORIGINS = ["wss:"];
export const SYNC_HOST_READS = ["https://*/sync/"];
export const INVITE_READS = ["https://*/api/auth/commy/invites/"];
export const RELAY_PROBES = ["https://*/ping"];
export const PLEX_ACCOUNT_ORIGINS = ["https://plex.tv", "https://clients.plex.tv"];
export const PLEX_SERVER_ORIGINS = ["https://*.plex.direct:*"];

export function contentSecurityPolicy(relays) {
  return [
    "default-src 'self'",
    "script-src 'self' 'wasm-unsafe-eval'",
    `connect-src 'self' blob: data: ${[...relays, ...FILE_STORAGE_ORIGINS, ...GIF_SEARCH_ORIGINS, ...SPEECH_VOICE_ORIGINS, ...SYNC_HOST_ORIGINS, ...SYNC_HOST_READS, ...INVITE_READS, ...RELAY_PROBES, ...PLEX_ACCOUNT_ORIGINS, ...PLEX_SERVER_ORIGINS].join(" ")}`,
    `img-src 'self' data: blob: ${PLEX_SERVER_ORIGINS.join(" ")}`,
    `media-src 'self' data: blob: ${PLEX_SERVER_ORIGINS.join(" ")}`,
    "style-src 'self' 'unsafe-inline'",
    "font-src 'self'",
    "frame-src https://www.youtube-nocookie.com",
    "object-src 'none'",
    "base-uri 'self'",
    "form-action 'self'",
  ].join("; ");
}

export function webRelayList(raw, fallback) {
  const relays = (raw || "")
    .split(",")
    .map(relay => relay.trim().replace(/\/+$/, ""))
    .filter(Boolean);
  return relays.length ? relays : [fallback];
}

export function injectWebShell(html, { relays, base }) {
  const origins = relays.flatMap(relayOrigins);
  const head = [
    '<meta name="robots" content="noindex" />',
    `<meta http-equiv="Content-Security-Policy" content="${contentSecurityPolicy(origins)}" />`,
    `<meta name="commy-relays" content="${relays[0]}" />`,
  ].join("\n  ");
  const based = base ? html.replace("<head>", `<head>\n  <base href="${base}" />`) : html;
  const withHead = based.replace(
    '<link rel="stylesheet" href="styles/styles.css" />',
    `${head}\n  <link rel="stylesheet" href="styles/styles.css" />\n  <link rel="stylesheet" href="styles/web.css" />`,
  );
  const firstScript = withHead.indexOf('<script src="scripts/');
  if (firstScript < 0 || withHead === based || (base && based === html)) throw new Error("index.html no longer has the expected stylesheet and script tags");
  const bridge = '<script src="scripts/web-commands.js"></script>\n  <script src="scripts/web-voice.js"></script>\n  <script src="scripts/web-speech.js"></script>\n  <script src="scripts/web-bridge.js"></script>\n  ';
  return withHead.slice(0, firstScript) + bridge + withHead.slice(firstScript);
}
