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

const LINK = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";
const PHONE_MENU = [{ tap: "{server}" }, { tap: "{server} options" }];
const PHONE_SETTINGS = [...PHONE_MENU, { tap: "Server Settings" }];
const WATCH_LINK = [{ tap: "Watch together" }, { tap: "Video link" }, { type: LINK }, { tap: "Start watching" }, { see: "End" }];
const TURN_ON = [{ tap: "Activities are off" }, { see: "Tic-tac-toe" }];
const PLEX_SHOW = [{ tap: "Sign in with Plex" }, { wait: 3000 }, { tap: "Search this server" }, { type: "harbor" }, { wait: 1500 }, { tap: "Harbor Lights" }, { see: "Season 1" }, { tap: "Season 2" }, { see: "2. Dry Dock" }, { tap: "2. Dry Dock" }, { see: "Start watching" }];

export const FEATURES = [
  {
    id: "activity-channel",
    prs: [607, 615, 630, 632],
    about: "Make a Watch together activity channel from Create Channel, open it and start a video in it",
    start: "new-server",
    phone: [...PHONE_MENU, { tap: "Create Channel" }, { tap: "Activity" }, { see: "Plex" }, { tap: "Watch together" }, { tap: "Channel Name" }, { type: "movie-night" }, { tap: "Create Channel" }, { tap: "movie-night" }, { wait: 3500 }, { tap: "Pick a video" }, { tap: "Video link" }, { type: LINK }, { tap: "Start watching" }, { see: "End" }],
    wide: [{ tap: "Create Channel" }, { tap: "Activity" }, { see: "Plex" }, { tap: "Watch together" }, { tap: "Channel Name" }, { type: "movie-night" }, { tap: "Create Channel" }, { tap: "movie-night" }, { tap: "Pick a video" }, { tap: "Video link" }, { type: LINK }, { tap: "Start watching" }, { see: "End" }],
  },
  {
    id: "activity-channel-plex",
    prs: [615, 610],
    about: "Make a Plex activity channel, open it, sign in to Plex, search for a show and pick an episode from a season",
    start: "new-server",
    phone: [...PHONE_MENU, { tap: "Create Channel" }, { tap: "Activity" }, { tap: "Watch together" }, { tap: "Plex" }, { tap: "Channel Name" }, { type: "Movie Night" }, { tap: "Create Channel" }, { tap: "Movie Night" }, { wait: 3500 }, { tap: "Browse Plex" }, ...PLEX_SHOW],
    wide: [{ tap: "Create Channel" }, { tap: "Activity" }, { tap: "Watch together" }, { tap: "Plex" }, { tap: "Channel Name" }, { type: "Movie Night" }, { tap: "Create Channel" }, { tap: "Movie Night" }, { tap: "Browse Plex" }, ...PLEX_SHOW],
  },
  {
    id: "settings-activity-channel",
    prs: [607],
    about: "Make an activity channel from Server Settings > Channels > Create Channel",
    start: "new-server",
    phone: [...PHONE_SETTINGS, { tap: "Channels" }, { tap: "new-channel" }, { type: "watch-room" }, { choose: "Activity: Watch together" }, { tap: "Create" }, { see: "watch-room" }],
    wide: [{ tap: "Server Settings" }, { tap: "Channels" }, { tap: "new-channel" }, { type: "watch-room" }, { choose: "Activity: Watch together" }, { tap: "Create" }, { see: "watch-room" }],
  },
  {
    id: "voice-activities",
    prs: [583, 630],
    about: "As the owner of a new server, turn Activities on from a voice channel and start Watch together with a link",
    start: "new-server",
    phone: [{ tap: "General" }, { wait: 3500 }, { tap: "More" }, { tap: "Activities" }, ...TURN_ON, ...WATCH_LINK],
    wide: [{ tap: "General" }, { tap: "Open the room" }, { tap: "Activities" }, ...TURN_ON, ...WATCH_LINK],
  },
  {
    id: "watch-sideways",
    prs: [611],
    about: "Watch together full screen with the phone turned sideways",
    start: "new-server",
    only: ["phone"],
    phone: [{ tap: "General" }, { wait: 3500 }, { tap: "More" }, { tap: "Activities" }, ...TURN_ON, ...WATCH_LINK, { turn: "sideways" }, { see: "End" }, { turn: "upright" }],
  },
  {
    id: "dm-call-video",
    prs: [596],
    about: "Turn the camera on in a one-on-one call",
    start: "dm-call",
    phone: [{ tap: "More" }, { tap: "Camera" }, { wait: 800 }, { see: "Video call" }],
    wide: [{ tap: "Turn On Camera" }, { see: "Turn Off Camera" }],
  },
  {
    id: "dm-call-activities",
    prs: [608, 631],
    about: "Start Watch together with a link in a one-on-one call",
    start: "dm-call",
    phone: [{ tap: "More" }, { tap: "Activities" }, { see: "Tic-tac-toe" }, ...WATCH_LINK],
    wide: [{ tap: "Activities" }, { see: "Tic-tac-toe" }, ...WATCH_LINK],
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
    about: "Invite people from the channel list on a phone and open the invite code",
    start: "new-server",
    only: ["phone"],
    phone: [{ tap: "Invite" }, { see: "Copy Link" }, { see: "Share Invite Link" }, { tap: "Invite code" }, { see: "Copy Invite Code" }],
  },
  {
    id: "message-request",
    prs: [588, 619],
    about: "Accept a message request and the reply field shows right away",
    phone: [{ tap: "Messages" }, { tap: "nova" }, { tap: "Accept" }, { wait: 800 }, { tap: "Message @nova" }, { type: "hi" }],
    wide: [{ tap: "Direct Messages" }, { tap: "nova" }, { tap: "Accept" }, { wait: 800 }, { tap: "Message @nova" }, { type: "hi" }],
  },
  {
    id: "join-sound",
    prs: [587],
    about: "Pick your join sound in Server Settings > Soundboard",
    start: "new-server",
    phone: [...PHONE_SETTINGS, { tap: "Soundboard" }, { see: "Your join sound" }],
    wide: [{ tap: "Server Settings" }, { tap: "Soundboard" }, { see: "Your join sound" }],
  },
  {
    id: "share-sounds",
    prs: [602],
    about: "Find the sounds for someone in your voice channel starting and stopping a share",
    phone: [{ tap: "You" }, { tap: "All settings" }, { tap: "Sounds" }, { see: "Someone in your voice channel starts sharing" }, { see: "Someone in your voice channel stops sharing" }],
    wide: [{ tap: "Settings" }, { tap: "Sounds" }, { see: "Someone in your voice channel starts sharing" }, { see: "Someone in your voice channel stops sharing" }],
  },
  {
    id: "long-game-name",
    prs: [590],
    about: "Add a game with a name longer than 32 characters to a server",
    start: "new-server",
    phone: [...PHONE_SETTINGS, { tap: "Overview" }, { tap: "Add a game and press Enter" }, { type: "Final Fantasy XII: The Zodiac Age" }, { press: "Enter" }, { see: "Final Fantasy XII: The Zodiac Age" }],
    wide: [{ tap: "Server Settings" }, { tap: "Add a game and press Enter" }, { type: "Final Fantasy XII: The Zodiac Age" }, { press: "Enter" }, { see: "Final Fantasy XII: The Zodiac Age" }],
  },
  {
    id: "plex-sort-filter",
    prs: [638],
    about: "Sort a Plex library, show only unwatched titles, and filter search results by kind",
    start: "new-server",
    phone: [...PHONE_MENU, { tap: "Create Channel" }, { tap: "Activity" }, { tap: "Watch together" }, { tap: "Plex" }, { tap: "Channel Name" }, { type: "Movie Night" }, { tap: "Create Channel" }, { tap: "Movie Night" }, { wait: 3500 }, { tap: "Browse Plex" }, { tap: "Sign in with Plex" }, { wait: 3000 }, { tap: "TV Shows" }, { choose: "Recently added" }, { tap: "Unwatched" }, { see: "Harbor Lights" }],
    wide: [{ tap: "Create Channel" }, { tap: "Activity" }, { tap: "Watch together" }, { tap: "Plex" }, { tap: "Channel Name" }, { type: "Movie Night" }, { tap: "Create Channel" }, { tap: "Movie Night" }, { tap: "Browse Plex" }, { tap: "Sign in with Plex" }, { wait: 3000 }, { tap: "TV Shows" }, { choose: "Recently added" }, { tap: "Unwatched" }, { see: "Harbor Lights" }],
  },
  {
    id: "server-avatar-crop",
    prs: [627],
    about: "Pick a new server avatar, move and zoom it, and save it",
    start: "new-server",
    phone: [...PHONE_SETTINGS, { tap: "Overview" }, { tap: "Change server avatar", file: true }, { see: "Adjust your server avatar" }, { tap: "Save" }],
    wide: [{ tap: "Server Settings" }, { tap: "Change server avatar", file: true }, { see: "Adjust your server avatar" }, { tap: "Save" }],
  },
  {
    id: "bot-store",
    prs: [561, 595, 601, 612, 616, 620, 639],
    about: "Open the Bot Store and pick a bot to add to a server",
    phone: [{ tap: "{current}" }, { tap: "Bot Store" }, { see: "Airlock" }, { tap: "Orbit FM" }, { see: "Add to server" }],
    wide: [{ tap: "Bot Store" }, { see: "Airlock" }, { tap: "Orbit FM" }, { see: "Add to server" }],
  },
  { id: "ios-call-pip", prs: [606], about: "A video call keeps playing in a floating window after leaving the app", manual: "iOS only, needs the real app: start a video call on the iOS sim and swipe home" },
  { id: "plex-play", prs: [604, 600, 634], about: "Play a Plex episode, change quality, audio and subtitles, and join a watch someone else started", manual: "needs the real app and a Plex account: Activities > Watch together > From Plex, search arrested, open the show, check poster, seasons and episodes, start an episode and see it play" },
  { id: "plex-sign-in-sync", prs: [637], about: "A Plex sign-in on one device carries to your other devices, and Disconnect signs them all out", manual: "needs two signed-in devices and a Plex account: sign in on the phone, desktop From Plex is signed in without asking; Disconnect on one, the other is signed out" },
  { id: "share-sheet", prs: [588, 617], about: "The native share menu opens from the Share key and stays on screen", manual: "needs the real iOS app: Create and Share in Invite People on iPhone and iPad" },
  { id: "two-devices", prs: [591, 614, 599, 621], about: "Banner, About Me, border, effect and server tag reach your other devices, you show in voice on them, and a friend's new name shows", manual: "needs two signed-in devices on staging" },
  { id: "stream-full-screen", prs: [603, 609, 593], about: "Full screen for a stream or a watch with voice controls on hover, and sideways on a phone", manual: "needs a second person sharing a screen" },
  { id: "web-one-tab", prs: [584], about: "A web tab never waits on itself at Opening your account", manual: "needs the real web client: reload and go back from Account" },
  { id: "windows-flags", prs: [585], about: "Flag emoji on Windows", manual: "needs Windows, which the bench does not have" },
  { id: "linux-camera", prs: [629], about: "Camera preview in an unpacked Linux package", manual: "needs the Linux app unpacked from the .deb with a camera" },
  { id: "focus-ring", prs: [581], about: "Focus ring on a dialog opened from the keyboard", manual: "needs the Mac app and a keyboard" },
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
