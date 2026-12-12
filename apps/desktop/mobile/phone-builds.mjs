import { execFileSync } from "node:child_process";
import { pathToFileURL } from "node:url";

const NIGHTLY_HOURS = [10, 11];

export function lastFinalRelease(git = (args) => execFileSync("git", args, { encoding: "utf8" })) {
  try {
    return git(["describe", "--tags", "--abbrev=0", "--match", "v[0-9]*", "--exclude", "*-*"]).trim().replace(/^v/, "");
  } catch {
    return "";
  }
}

function day(now) {
  return now.toISOString().slice(0, 10).replaceAll("-", "");
}

function onThePhones(version, journeysSince = "") {
  return { android_mode: "play", ios_mode: "device", version, play_testing: "none", devices: "journeys", journeys_since: journeysSince };
}

export function pickPhoneBuilds(facts) {
  const { event, refType, refName, now = new Date(), lastRelease = "" } = facts;
  if (event === "push" && refType === "tag") return onThePhones(refName.replace(/^v/, ""), lastRelease ? `v${lastRelease}` : "");
  if (event === "schedule" && NIGHTLY_HOURS.includes(now.getUTCHours())) {
    return onThePhones(`${lastRelease || "0.0.0"}-nightly.${day(now)}`);
  }
  if (event === "workflow_dispatch") {
    return {
      android_mode: facts.android || "debug",
      ios_mode: facts.ios || "simulator",
      version: facts.version || "",
      play_testing: facts.playTesting || "internal",
      devices: facts.devices || "none",
      journeys_since: "",
    };
  }
  return {
    android_mode: "debug",
    ios_mode: event === "pull_request" ? "simulator" : "none",
    version: "",
    play_testing: "none",
    devices: "none",
    journeys_since: "",
  };
}

function main() {
  const env = process.env;
  const event = env.EVENT || "";
  const picked = pickPhoneBuilds({
    event,
    refType: env.REF_TYPE || "",
    refName: env.REF_NAME || "",
    android: env.ANDROID_INPUT,
    ios: env.IOS_INPUT,
    version: env.VERSION_INPUT,
    playTesting: env.PLAY_TESTING_INPUT,
    devices: env.DEVICES_INPUT,
    lastRelease: event === "schedule" || env.REF_TYPE === "tag" ? lastFinalRelease() : "",
  });
  for (const [key, value] of Object.entries(picked)) {
    console.log(`${key}=${value}`);
    console.error(`${key}: ${value || "(none)"}`);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
