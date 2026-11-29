import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const WEB_BUILD_STAGE = /^FROM rust:(\d+\.\d+(?:\.\d+)?)\S* AS web-build$/m;
const RELAYS_ARG = /^ARG COMMY_WEB_RELAYS=(\S+)$/m;
const BASE_SETTING = /\bCOMMY_WEB_BASE=(\S+)/;

function required(pattern, dockerfile, what) {
  const match = pattern.exec(dockerfile);
  if (!match) throw new Error(`the account server Dockerfile no longer names its ${what}`);
  return match[1];
}

export function webImageSettings(dockerfile) {
  const text = dockerfile.replace(/\r\n/g, "\n");
  return {
    rust: required(WEB_BUILD_STAGE, text, "web-build stage's Rust version"),
    relays: required(RELAYS_ARG, text, "web relays"),
    base: required(BASE_SETTING, text, "web base path"),
  };
}

export function asStepOutputs(settings) {
  return Object.entries(settings).map(([name, value]) => `${name}=${value}\n`).join("");
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  process.stdout.write(asStepOutputs(webImageSettings(readFileSync(process.argv[2], "utf8"))));
}
