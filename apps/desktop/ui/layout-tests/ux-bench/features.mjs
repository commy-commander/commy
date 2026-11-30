import { execFileSync } from "node:child_process";

export const STARTS = {
  "new-server": {
    about: "a brand-new server made with Start fresh, so every setting is the default a real owner gets",
    phone: [{ tap: "{current}" }, { tap: "Add a server" }, { tap: "Create a Server" }, { see: "Start fresh" }, { tap: "Server Name" }, { type: "{server}" }, { tap: "Create Server" }, { see: "{server}" }],
    wide: [{ tap: "Add a Server" }, { tap: "Create a Server" }, { see: "Start fresh" }, { tap: "Server Name" }, { type: "{server}" }, { tap: "Create Server" }, { see: "{server}" }],
  },
  "open-server": {
    about: "the server this run made, opened again",
    phone: [{ tap: "{current}" }, { tap: "{server}" }],
    wide: [{ tap: "{server}" }],
  },
  "dm-call": {
    about: "a one-on-one call with a friend who answers",
    phone: [{ tap: "Messages" }, { tap: "{friend}" }, { tap: "Channel options" }, { tap: "Start Voice Call" }, { answer: true }, { tap: "Call with {friend}" }],
    wide: [{ tap: "Direct Messages" }, { tap: "{friend}" }, { tap: "Start Voice Call" }, { answer: true }],
    after: { phone: [{ tap: "Leave" }], wide: [{ tap: "Hang up" }] },
  },
};

export const FEATURES = [
  {
    id: "activity-channel",
    prs: [607, 615],
    about: "Make an Activity channel with Watch together and open its room",
    start: "new-server",
    phone: [{ tap: "{server}" }, { tap: "{server} options" }, { tap: "Create Channel" }, { tap: "Activity" }, { see: "Plex" }, { tap: "Watch together" }, { tap: "Channel Name" }, { type: "movie-night" }, { tap: "Create Channel" }, { tap: "movie-night" }, { see: "Pick a video" }],
    wide: [{ tap: "Create Channel" }, { tap: "Activity" }, { see: "Plex" }, { tap: "Watch together" }, { tap: "Channel Name" }, { type: "movie-night" }, { tap: "Create Channel" }, { tap: "movie-night" }, { see: "Pick a video" }],
  },
  {
    id: "voice-activities",
    prs: [583],
    about: "Start Watch together or a game from a voice channel",
    start: "new-server",
    phone: [{ tap: "General" }, { tap: "More" }, { tap: "Activities" }, { see: "Watch together" }, { see: "Tic-tac-toe" }],
    wide: [{ tap: "General" }, { tap: "Open the room" }, { tap: "Activities" }, { see: "Watch together" }, { see: "Tic-tac-toe" }],
  },
  {
    id: "dm-call-video",
    prs: [596],
    about: "Turn the camera on in a one-on-one call",
    start: "dm-call",
    phone: [{ tap: "More" }, { see: "Camera" }],
    wide: [{ see: "Turn On Camera" }],
  },
  {
    id: "dm-call-activities",
    prs: [608],
    about: "Start Watch together or Tic-tac-toe in a one-on-one call",
    start: "dm-call",
    phone: [{ tap: "More" }, { tap: "Activities" }, { see: "Watch together" }, { see: "Tic-tac-toe" }],
    wide: [{ tap: "Activities" }, { see: "Watch together" }, { see: "Tic-tac-toe" }],
  },
  {
    id: "dm-call-pop-out",
    prs: [597],
    about: "Pop a call out into its own window",
    start: "dm-call",
    only: ["desktop"],
    wide: [{ see: "Pop out the call" }],
  },
  {
    id: "tall-layout",
    prs: [605],
    about: "Pick the phone or midsize layout for tall screens",
    only: ["wide"],
    wide: [{ tap: "Settings" }, { tap: "Appearance" }, { see: "Tall Screen Layout" }],
  },
  {
    id: "phone-invite",
    prs: [628],
    about: "Invite people from the channel list on a phone",
    start: "new-server",
    only: ["phone"],
    phone: [{ tap: "Invite" }, { see: "Copy Link" }],
  },
  { id: "ios-call-pip", prs: [606], about: "A video call keeps playing in a floating window after leaving the app", manual: "iOS only, needs the real app: start a video call on the iOS sim and swipe home" },
  { id: "plex-picks", prs: [604, 610], about: "Plex quality, audio and subtitles, and seasons in the bigger browser", manual: "needs a Plex account on the bench server" },
  { id: "stream-deck-titles", prs: [569], about: "Stream Deck keys with one short title line", manual: "needs a Stream Deck" },
  { id: "web-icon", prs: [568], about: "Browser tab icon in the new look", manual: "look at the tab icon on staging web" },
];

export function stepsFor(feature, layout) {
  return layout.phone ? feature.phone : feature.wide;
}

export function runsOn(feature, layoutName, layout) {
  if (feature.manual) return false;
  if (!stepsFor(feature, layout)) return false;
  if (!feature.only) return true;
  return feature.only.some(where => where === layoutName || (where === "phone" && layout.phone) || (where === "wide" && !layout.phone) || (where === "desktop" && !layout.phone && !layout.web && !layout.touch));
}

export function fill(text, names) {
  return text.replace(/\{(\w+)\}/g, (all, key) => names[key] ?? all);
}

export function uncovered(featurePrs) {
  const known = new Set(FEATURES.flatMap(feature => feature.prs));
  return featurePrs.filter(pr => !known.has(pr));
}

export function featurePrsSince(tag, head = "HEAD") {
  const log = execFileSync("git", ["log", "--format=%s", `${tag}..${head}`], { encoding: "utf8" });
  return [...new Set(log.split("\n").filter(line => /^feat(\(|:)/.test(line)).map(line => Number((/\(#(\d+)\)\s*$/.exec(line) || [])[1])).filter(Boolean))];
}
