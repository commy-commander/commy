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
const SONG_LINK = "https://www.soundhelix.com/examples/mp3/SoundHelix-Song-1.mp3";
const OWN_QUIZ = "Is the Sun a star?\n* Yes\nNo\n\nDo spiders have eight legs?\n* Yes\nNo\nOnly some";
const PHONE_MENU = [{ tap: "{server}" }, { tap: "{server} options" }];
const PHONE_SETTINGS = [...PHONE_MENU, { tap: "Server Settings" }];
const LISTEN = link => [{ tap: "Listen together" }, { tap: "Song link" }, { type: link }, { tap: "Start listening" }, { see: "End" }];
const SEND_SONG = file => [{ tap: "Attach" }, { tap: file, file: "song" }, { tap: "Send", optional: true }, { see: "reach-song.wav", within: 15000 }];
const OWN_TRIVIA = [{ tap: "Trivia night" }, { choose: "Write your own" }, { tap: "Your questions" }, { type: OWN_QUIZ }, { tap: "Start the quiz" }, { see: "Question 1 of 2", within: 20000 }, { see: "Question 2 of 2", within: 90000 }, { see: "Final scores", within: 90000 }];
const PET_ADDED = [{ tap: "View Cosmo" }, { see: "Add to Server" }, { choose: "{server}", from: "Server" }, { tap: "Moon" }, { tap: "Name" }, { type: "Luna" }, { tap: "Add to Server" }, { see: ["Luna moved into {server}. Find it at the top of the people list. To let it answer messages, open Pet Settings.", "Luna moved into {server}. Find it at the top of the people list."], within: 20000 }];
const PET_TALKS = [...PET_ADDED, { tap: "Pet Settings" }, { see: "What it sends" }, { tap: "Connect OpenRouter" }, { see: ["Finish on OpenRouter", "Spending limit"], within: 60000 }];
const WATCH_LINK = [{ tap: "Watch together" }, { tap: "YouTube", optional: true }, { tap: "Video link" }, { type: LINK }, { tap: "Start watching" }, { see: "End" }];
const WATCH_LINK_PHONE = [{ tap: "Watch together" }, { tap: "YouTube", optional: true }, { tap: "Video link" }, { type: LINK }, { tap: "Start watching" }, { see: "Playback settings" }];
const IOS_OPEN_ROOM = { tap: "Open General", optional: true, device: "ios", scrolls: 0 };
const OPEN_ROOM = [IOS_OPEN_ROOM, { tap: "Open the voice room", optional: true, device: "android", scrolls: 0 }];
const ACTIVITIES_OFF = "Activities are off in this server's voice channels. Tap to turn them on.";
const TURN_ON_FIRST = [{ tap: ACTIVITIES_OFF, or: "Activities are off" }, { see: "Watch together" }];
const TURN_ON = [{ tap: ACTIVITIES_OFF, or: "Activities are off", optional: true }, { see: "Watch together" }];
const PHONE_VOICE = [{ tap: "General" }, { wait: 3500 }, ...OPEN_ROOM, { tap: "More" }, { tap: "Activities" }, ...TURN_ON];
const WIDE_VOICE = [{ tap: "General" }, { tap: "Open the room", or: "General" }, { tap: "Activities" }, ...TURN_ON];
const PHONE_PROFILE = [{ tap: "You" }, { tap: "All settings" }, { tap: "Profile" }];
const WIDE_PROFILE = [{ tap: "Settings" }, { tap: "Profile" }];
const TWIN_PROFILE = [{ on: "twin", tap: "Settings" }, { on: "twin", tap: "Profile" }];
const TWIN_CLOSE = [{ on: "twin", press: "Escape" }];
const SYNC = 60000;
const ABOUT_ME = [{ tap: "About Me" }, { type: "Reach {stamp}" }, { press: "Tab" }, { see: "About Me saved" }];
const COMES_BACK_IN = (go, main) => [{ wait: 1500 }, { see: [go, main], within: 90000 }, { tap: go, optional: true, within: 6000 }];
const SWITCH_LANGUAGE = (name, words, settings, main) => [{ tap: "Appearance" }, { choose: name, from: "Language" }, ...COMES_BACK_IN(words.continue, settings[0]), ...settings.map(tap => ({ tap })), { tap: words.appearance }, { choose: "English", from: words.language }, ...COMES_BACK_IN("Continue", main)];
const LANGUAGE_JOURNEY = (name, words) => ({
  phone: [{ tap: "You" }, { tap: "All settings" }, ...SWITCH_LANGUAGE(name, words, [words.you, words.allSettings], "You")],
  wide: [{ tap: "Settings" }, ...SWITCH_LANGUAGE(name, words, [words.settings], "Settings")],
});
const SPANISH = { you: "Tú", allSettings: "Todos los ajustes", settings: "Ajustes", appearance: "Apariencia", language: "Idioma", continue: "Continuar" };
const PORTUGUESE = { you: "Você", allSettings: "Todas as configurações", settings: "Configurações", appearance: "Aparência", language: "Idioma", continue: "Continuar" };
const GERMAN = { you: "Du", allSettings: "Alle Einstellungen", settings: "Einstellungen", appearance: "Darstellung", language: "Sprache", continue: "Weiter" };
const FRENCH = { you: "Toi", allSettings: "Tous les paramètres", settings: "Paramètres", appearance: "Apparence", language: "Langue", continue: "Continuer" };
const CHINESE = { you: "我", allSettings: "所有设置", settings: "设置", appearance: "外观", language: "语言", continue: "继续" };
const PHONE_ABOUT_ME = [{ tap: "About me" }, { type: "Reach {stamp}" }, { tap: "Save" }, { see: "About Me saved" }];
const WEAR_TAG = [{ tap: "Letters" }, { type: "RCH" }, { tap: "Save Tag" }, { wait: 800 }];
const SHARE_START = [{ on: "friend", tap: "{shared}" }, { on: "friend", tap: "{sharedVoice}" }, { on: "friend", tap: "Share Your Screen", within: 8000 }, { on: "friend", wait: 3000 }];
const RENAME = [{ on: "friend", tap: "Settings" }, { on: "friend", tap: "Profile" }, { on: "friend", tap: "Display Name" }, { on: "friend", press: "Control+A" }, { on: "friend", type: "{friend} {stamp}" }, { on: "friend", tap: "Save Changes" }, { on: "friend", wait: 1500 }];
const RENAME_BACK = [{ on: "friend", tap: "Display Name" }, { on: "friend", press: "Control+A" }, { on: "friend", type: "{friend}" }, { on: "friend", tap: "Save Changes" }, { on: "friend", wait: 1500 }, { on: "friend", press: "Escape" }];

const PLEX_ROOM = room => [{ tap: "Create Channel" }, { tap: "Activity" }, { tap: "Watch together" }, { tap: "Plex" }, { tap: "Channel Name" }, { type: room }, { tap: "Create Channel" }, { tap: room }];
const PLEX_SIGN_IN = [{ tap: "Sign in with Plex", optional: true }, { plexSignIn: true, optional: true }, { see: "Search movies and shows", within: 60000 }];
const PLEX_SHOW = [...PLEX_SIGN_IN, { tap: "Search movies and shows" }, { type: "harbor" }, { wait: 1500 }, { tap: "Harbor Lights" }, { see: "Season 1" }, { tap: "Season 2" }, { see: "2. Dry Dock" }, { tap: "2. Dry Dock" }, { see: "Play S2 E2 together" }];
const PLEX_ROWS = (search, show, unwatched = true) => [...PLEX_SIGN_IN, { see: "See all", within: 30000 }, { tap: "See all" }, { tap: "Home" }, { see: "See all", within: 30000 }, { tap: "Search movies and shows" }, { type: search }, { tap: "Shows", within: 15000 }, { choose: "Title" }, ...(unwatched ? [{ tap: "Unwatched" }] : []), { tap: show, within: 15000 }, { see: "Season 1", within: 15000 }];
const STICKER = "#emoji-pop-sticker-grid .catalog-sticker:not([disabled])";
const AFK_ROOM = "AFK room: join and you're muted and deafened";
const AFK_LOCKED = "You're AFK. Join another voice room to talk and listen again.";
const STORE_BOT = "Orbit FM";
const STORE_ADD = [{ see: STORE_BOT }, { tap: `View ${STORE_BOT}` }, { see: "Add to Server" }, { choose: "{server}", from: "Server" }, { see: "Where it works" }, { tap: "Only channels I pick" }, { tap: "Add to Server" }, { see: "Pick at least one channel for it.", inside: "#store-result" }, { tap: "#general" }, { gone: "Pick at least one channel for it." }, { tap: "General" }, { tap: "Add to Server" }, { see: [`${STORE_BOT} is joining {server}`, `${STORE_BOT} joined {server}`], within: 20000 }, { see: "Request sent" }, { see: `${STORE_BOT} joined {server}`, within: 120000 }, { tap: "Go to server" }, { gone: "Add to Server" }];
const STORE_ASK = [{ tap: "Message #general" }, { type: "/queue" }, { press: "Enter" }, { press: "Enter" }, { see: "Nothing is playing. Start something with /play or /radio.", within: 60000 }];
const STORE_CHANNEL_ROW = [{ see: "#general", inside: ".bot-card-where", within: 60000 }, { see: "#General", inside: ".bot-card-where" }, { gone: "Every channel that everyone can see" }];
const STORE_REMOVE = [{ tap: "Bots" }, { see: STORE_BOT, within: 120000 }, ...STORE_CHANNEL_ROW, { tap: "Remove" }, { see: `Remove ${STORE_BOT} from {server}?` }, { tap: "Remove" }, { see: `Removed ${STORE_BOT}`, within: 20000 }];
const STORE_EVERY_BOT = [
  ["Altitude", "/rank", ["taken off yet", "is at altitude"]],
  ["Airlock", "/modlog", ["Logging is off."]],
  ["Hatch", "/welcome-test", ["Set a welcome first with /welcome."]],
  ["Patches", "/patches", ["This server has no patches yet."]],
  ["Supply Drop", "/giveaways", ["No giveaways are running."]],
  ["Moonrock", "/balance", ["moonrocks"]],
  ["Telemetry", "/stats", ["Online now:"]],
  ["Mission Control", "/tickets", ["No tickets are open.", "Only the support team can list tickets."]],
  ["Holo", "/characters", ["You have no characters yet."]],
  ["Orbit FM", "/queue", ["Nothing is playing."]],
];
const STORE_JOIN = (bot, within = 180000) => [{ tap: `View ${bot}` }, { see: "Add to Server" }, { choose: "{server}", from: "Server" }, { tap: "Every channel", optional: true }, { tap: "Add to Server" }, { see: `${bot} joined {server}`, within }, { tap: "Go to server" }, { gone: "Add to Server" }];
const RIGHT_AWAY = 30000;
const FAST_ASK_ADD = [{ tap: "View Hatch" }, { choose: "{server}", from: "Server" }, { tap: "Add to Server" }, { see: "Hatch joined {server}", within: RIGHT_AWAY }, { tap: "Go to server" }];
const KICK_BOT = [{ tap: "Members" }, { tap: `Actions for ${STORE_BOT}` }, { tap: "Kick..." }, { see: `Kick ${STORE_BOT}` }, { tap: "Kick" }, { see: `Kicked ${STORE_BOT}`, within: 20000 }];
const BOT_ASKS = (bot, command, replies) => [{ tap: "Message #general" }, { type: command }, { wait: 1500 }, { press: "Enter" }, { press: "Enter" }, { see: [...replies, `${bot} heard ${command}`], inside: "#messages", within: 60000 }];
const ALL_BOT_ASKS = STORE_EVERY_BOT.flatMap(([bot, command, replies]) => BOT_ASKS(bot, command, replies));
const SPOTIFY_ON = [{ tap: "View Spotify" }, { see: "How to use it" }, { see: "Turn it on for a server" }, { choose: "{server}" }, { tap: "Turn on" }, { see: "Spotify is on in {server}.", within: 20000 }, { tap: "Close" }];
const SPOTIFY_TAB = [{ tap: "Listen together" }, { tap: "Spotify" }, { see: "Spotify link" }, { see: "Your Jam link (optional)" }];
const ASK_TO_JOIN_ON = [{ tap: "Join Requests" }, { tap: "Ask to join" }, { tap: "Turn On" }, { wait: 1500 }];
const ASK_BOT = "Telemetry";
const ASK_BOT_ADD = [{ tap: `View ${ASK_BOT}` }, { choose: "{server}", from: "Server" }, { see: `This server has Ask to join on. Adding ${ASK_BOT} lets it in.` }, { tap: "Add to Server" }, { see: `${ASK_BOT} joined {server}`, within: 180000 }, { tap: "Go to server" }];
const AWAY_BOT = "Moonrock";
const PLEX_PILOT = [{ tap: "Search movies and shows" }, { type: "arrested" }, { tap: "Arrested Development", within: 15000 }, { see: "Season 1", within: 15000 }, { tap: "Season 1" }, { tap: "1. Pilot", within: 15000 }, { tap: "Start watching" }, { plays: true, within: 60000 }];
const PLEX_QUALITY = [{ tap: "Stream settings" }, { see: "Quality" }, { tap: "720p, 4 Mbps" }, { plays: true, within: 60000 }];
const PLEX_ON_TWIN = room => [{ on: "twin", tap: "{server}", within: SYNC }, { on: "twin", tap: room, within: SYNC }, { on: "twin", tap: "Browse Plex" }];
const PLEX_DISCONNECT = [{ tap: "Settings" }, { tap: "Privacy & Safety" }, { tap: "Disconnect" }, { see: "Plex is disconnected from this device" }, { press: "Escape" }];
const FRIEND_JOINS = room => [{ on: "friend", tap: "{shared}", within: SYNC }, { on: "friend", tap: room, within: SYNC }, { on: "friend", tap: "Join", within: 15000 }, { on: "friend", tap: "Sign in with Plex", within: 15000 }, { on: "friend", plexSignIn: true }, { on: "friend", plays: true, within: 90000 }];

const SETTLE = 120000;
const PHONE_SHARED = [{ tap: "{current}" }, { tap: "{shared}", within: SYNC }];
const PHONE_SIGN_IN_AGAIN = [{ tap: "You" }, { tap: "Sign out", accept: true }, { signIn: true }];
const FRESH_SIGN_IN = [{ on: "fresh", offline: true }, { on: "fresh", online: true }, { on: "fresh", signIn: true }];
const STILL_FRIENDS = where => [{ on: where, tap: "Direct Messages" }, { on: where, tap: "{friend}", within: SYNC }, { on: where, gone: "Accept friend request" }];
const NO_REQUEST_ALERTS = [{ on: "twin", listen: true }, ...PHONE_SIGN_IN_AGAIN, ...FRESH_SIGN_IN, { quiet: SETTLE }, { on: "fresh", quiet: 1000 }, { on: "twin", quiet: 1000 }, { on: "friend", quiet: 1000, of: "now friends" }, { tap: "Messages" }, { tap: "{friend}", within: SYNC }, { gone: "Accept friend request" }, ...STILL_FRIENDS("twin"), ...STILL_FRIENDS("fresh")];
const FRIEND_POSTS = text => [{ on: "friend", tap: "Message #general" }, { on: "friend", type: text }, { on: "friend", press: "Enter" }, { on: "friend", see: text, within: 15000 }];

const FILE_BACKUP_TOUR = [{ tap: "File Backup" }, { tap: "See how it works" }, { see: "Pictures can go blank in small servers" }, { tap: "Next" }, { see: "File Backup keeps them loading" }, { tap: "Back" }, { see: "Pictures can go blank in small servers" }, { tap: "Next" }, { tap: "Next" }, { see: "Turn it on in Server Settings" }, { tap: "Set it up" }, { gone: "Turn it on in Server Settings" }, { see: "Back up this server's files" }];
const WIDE_SERVER_MENU = [{ tapAny: "#server-list .server-icon.active", hold: true, about: "press and hold the open server in the server list" }];
const LANDING_ON = menu => [...menu, { tap: "Open When Commy Starts" }, { see: "Commy now opens {server} when it starts" }];
const LANDING_OFF = menu => [...menu, { tap: "Open When Commy Starts" }, { see: "Commy now opens the server at the top of your list" }];
const YOUTUBE_OK = { tap: "Load YouTube player", optional: true };
const PHONE_WATCH = [{ tap: "General" }, { wait: 3500 }, ...OPEN_ROOM, { tap: "More" }, { tap: "Activities" }, ...TURN_ON, ...WATCH_LINK_PHONE, YOUTUBE_OK];
const WIDE_WATCH = [...WIDE_VOICE, ...WATCH_LINK, YOUTUBE_OK];
const FRIEND_PAUSES = [{ on: "friend", tap: "{shared}", within: SYNC }, { on: "friend", tap: "{sharedVoice}" }, { on: "friend", tap: "Open the room", optional: true }, { on: "friend", tap: "Join", within: 20000 }, { on: "friend", ...YOUTUBE_OK }, { on: "friend", tap: "Pause for everyone", within: 20000 }];

const NEW_USERNAME = "reach{stamp}";
const RENAME_TO = (name, save) => [{ tap: "Username" }, { press: "Control+A" }, { type: name }, { tap: save }, { see: "Profile updated", within: 20000 }];
const TIKTOK_LINK = "https://www.tiktok.com/@scout2015/video/6718335390845095173";
const SEND = n => [{ tap: "Message #general" }, { type: `Reach {stamp} ${n}` }, { press: "Enter" }, { see: `Reach {stamp} ${n}`, inside: "#messages", within: 15000 }];
const SEND_THREE = [...SEND(1), ...SEND(2), ...SEND(3)];
const POST_TIKTOK = [{ tap: "Message #general" }, { type: TIKTOK_LINK }, { press: "Enter" }, { see: "TikTok", inside: ".link-card", within: 45000 }, { see: "scout2015", inside: ".link-card", within: 45000 }, { gone: "TikTok - Make Your Day" }];

export const FEATURES = [
  {
    id: "activity-channel",
    prs: [607, 615, 630, 632],
    about: "Make a Watch together activity channel from Create Channel, open it and start a video in it",
    start: "new-server",
    phone: [...PHONE_MENU, { tap: "Create Channel" }, { tap: "Activity" }, { see: "Plex" }, { tap: "Watch together" }, { tap: "Channel Name" }, { type: "movie-night" }, { tap: "Create Channel" }, { tap: "movie-night" }, { wait: 3500 }, { tap: "Pick a video" }, { tap: "YouTube" }, { tap: "Video link" }, { type: LINK }, { tap: "Start watching" }, { see: "Playback settings" }],
    wide: [{ tap: "Create Channel" }, { tap: "Activity" }, { see: "Plex" }, { tap: "Watch together" }, { tap: "Channel Name" }, { type: "movie-night" }, { tap: "Create Channel" }, { tap: "movie-night" }, { tap: "Pick a video" }, { tap: "YouTube" }, { tap: "Video link" }, { type: LINK }, { tap: "Start watching" }, { see: "End" }],
  },
  {
    id: "activity-channel-plex",
    prs: [615, 610],
    about: "Make a Plex activity channel, open it, sign in to Plex, search for a show and pick an episode from a season",
    start: "new-server",
    phone: [...PHONE_MENU, { tap: "Create Channel" }, { tap: "Activity" }, { tap: "Watch together" }, { tap: "Plex" }, { tap: "Channel Name" }, { type: "Plex Browse {stamp}" }, { tap: "Create Channel" }, { tap: "Plex Browse {stamp}" }, { wait: 3500 }, { tap: "Browse Plex" }, ...PLEX_SHOW],
    wide: [{ tap: "Create Channel" }, { tap: "Activity" }, { tap: "Watch together" }, { tap: "Plex" }, { tap: "Channel Name" }, { type: "Plex Browse {stamp}" }, { tap: "Create Channel" }, { tap: "Plex Browse {stamp}" }, { tap: "Browse Plex" }, ...PLEX_SHOW],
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
    phone: [{ tap: "General" }, { wait: 3500 }, ...OPEN_ROOM, { tap: "More" }, { tap: "Activities" }, ...TURN_ON_FIRST, ...WATCH_LINK_PHONE],
    wide: [{ tap: "General" }, { tap: "Open the room", or: "General" }, { tap: "Activities" }, ...TURN_ON_FIRST, ...WATCH_LINK],
  },
  {
    id: "voice-activities-key",
    prs: [669],
    about: "While in a voice room, open Activities from the key next to the Store and start Watch together with a link",
    start: "new-server",
    phone: [{ tap: "General" }, { wait: 3500 }, { tap: "Back, and stay in the room", optional: true }, { tap: "{server}" }, { see: "Store" }, { tap: "Activities" }, ...TURN_ON, ...WATCH_LINK_PHONE],
    wide: [{ tap: "General" }, { wait: 2500 }, { see: "Store" }, { tap: "Activities" }, ...TURN_ON, ...WATCH_LINK],
  },
  {
    id: "listen-youtube",
    prs: [676],
    about: "From a voice room, start Listen together with a YouTube link",
    start: "new-server",
    phone: [...PHONE_VOICE, ...LISTEN(LINK)],
    wide: [...WIDE_VOICE, ...LISTEN(LINK)],
  },
  {
    id: "listen-mp3",
    prs: [676],
    about: "From a voice room, start Listen together with a direct link to an mp3 (the web app sends people to the desktop app for direct links)",
    start: "new-server",
    appOnly: true,
    phone: [...PHONE_VOICE, ...LISTEN(SONG_LINK)],
    wide: [...WIDE_VOICE, ...LISTEN(SONG_LINK)],
  },
  {
    id: "listen-attached-song",
    prs: [676],
    about: "Send a song in the text channel, then pick it in Listen together from a voice room",
    start: "new-server",
    needs: ["web"],
    phone: [{ tap: "general" }, ...SEND_SONG("File"), { press: "Escape" }, { tap: "Back", optional: true }, ...PHONE_VOICE, { tap: "Listen together" }, { tap: "reach-song.wav" }, { tap: "Start listening" }, { see: "End" }],
    wide: [{ tap: "general" }, ...SEND_SONG("Upload a File"), ...WIDE_VOICE, { tap: "Listen together" }, { tap: "reach-song.wav" }, { tap: "Start listening" }, { see: "End" }],
  },
  {
    id: "listen-channel",
    prs: [676],
    about: "Make a Listen together activity channel from Create Channel, open it and start a song from a YouTube link",
    start: "new-server",
    phone: [...PHONE_MENU, { tap: "Create Channel" }, { tap: "Activity" }, { tap: "Listen together" }, { tap: "Channel Name" }, { type: "music-room" }, { tap: "Create Channel" }, { tap: "music-room" }, { wait: 3500 }, { tap: "Pick a song" }, { tap: "Song link" }, { type: LINK }, { tap: "Start listening" }, { see: "End" }],
    wide: [{ tap: "Create Channel" }, { tap: "Activity" }, { tap: "Listen together" }, { tap: "Channel Name" }, { type: "music-room" }, { tap: "Create Channel" }, { tap: "music-room" }, { tap: "Pick a song" }, { tap: "Song link" }, { type: LINK }, { tap: "Start listening" }, { see: "End" }],
  },
  {
    id: "trivia-own",
    prs: [676],
    about: "From a voice room, write your own two-question quiz in Trivia night and host it to the final scores",
    start: "new-server",
    phone: [...PHONE_VOICE, ...OWN_TRIVIA],
    wide: [...WIDE_VOICE, ...OWN_TRIVIA],
  },
  {
    id: "trivia-with-friend",
    prs: [676],
    about: "Host a Write your own quiz in a voice room you share with a friend; the friend joins, answers both questions right and both see the final scores",
    needs: ["friend", "shared"],
    only: ["wide"],
    wide: [{ tap: "{shared}" }, { tap: "{sharedVoice}" }, { tap: "Open the room", or: "General" }, { tap: "Activities" }, { tap: "Trivia night" }, { choose: "Write your own" }, { tap: "Your questions" }, { type: OWN_QUIZ }, { tap: "Start the quiz" }, { on: "friend", tap: "{shared}", within: SYNC }, { on: "friend", tap: "{sharedVoice}" }, { on: "friend", tap: "Join", within: 15000 }, { on: "friend", see: "Question 1 of 2", within: 30000 }, { on: "friend", tap: "Yes" }, { on: "friend", see: "Right!", within: 40000 }, { on: "friend", see: "Question 2 of 2", within: 60000 }, { on: "friend", tap: "Yes" }, { on: "friend", see: "Right!", within: 40000 }, { see: "Final scores", within: 90000 }, { on: "friend", see: "Final scores", within: 30000 }],
  },
  {
    id: "youtube-rows",
    prs: [684],
    about: "Share a YouTube link in chat, then pick it from the Shared row on the YouTube tab of Watch together and start it",
    start: "new-server",
    phone: [{ tap: "general" }, { tap: "Message #general" }, { type: LINK }, { press: "Enter" }, { wait: 1500 }, { tap: "Back" }, { tap: "General" }, { wait: 3500 }, ...OPEN_ROOM, { tap: "More" }, { tap: "Activities" }, ...TURN_ON, { tap: "Watch together" }, { tap: "YouTube" }, { see: "Shared in #general" }, { tap: "YouTube Big Buck Bunny", or: "YouTube video" }, { tap: "Start watching" }, { see: "Playback settings" }],
    wide: [{ tap: "general" }, { tap: "Message #general" }, { type: LINK }, { press: "Enter" }, { wait: 1500 }, { tap: "General" }, { tap: "Open the room", or: "General" }, { tap: "Activities" }, ...TURN_ON, { tap: "Watch together" }, { tap: "YouTube" }, { see: "Shared in #general" }, { tap: "YouTube video" }, { tap: "Start watching" }, { see: "End" }],
  },
  {
    id: "watch-sideways",
    prs: [611],
    about: "Watch together full screen with the phone turned sideways",
    start: "new-server",
    only: ["phone"],
    phone: [{ tap: "General" }, { wait: 3500 }, ...OPEN_ROOM, { tap: "More" }, { tap: "Activities" }, ...TURN_ON, ...WATCH_LINK_PHONE, { turn: "sideways" }, { see: "Playback settings" }, { turn: "upright" }, { see: "Playback settings" }],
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
    phone: [{ tap: "More" }, { tap: "Activities" }, { see: "Watch together" }, ...WATCH_LINK_PHONE],
    wide: [{ tap: "Activities" }, { see: "Watch together" }, ...WATCH_LINK],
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
    id: "language-picker",
    prs: [1089],
    about: "Pick another language in Appearance, the whole app comes back in it, and pick English again",
    ...LANGUAGE_JOURNEY("Español", SPANISH),
  },
  {
    id: "language-portuguese",
    prs: [1100],
    about: "Read the app in Brazilian Portuguese and go back to English",
    ...LANGUAGE_JOURNEY("Português (Brasil)", PORTUGUESE),
  },
  {
    id: "language-german",
    prs: [1103],
    about: "Read the app in German and go back to English",
    ...LANGUAGE_JOURNEY("Deutsch", GERMAN),
  },
  {
    id: "language-french",
    prs: [1104],
    about: "Read the app in French and go back to English",
    ...LANGUAGE_JOURNEY("Français", FRENCH),
  },
  {
    id: "language-chinese",
    prs: [1105],
    about: "Read the app in Simplified Chinese and go back to English",
    ...LANGUAGE_JOURNEY("简体中文", CHINESE),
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
    needs: ["mock"],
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
    id: "join-sound-controls",
    prs: [1043],
    about: "In voice, open the soundboard and find your join sound, Hear clips and When someone joins above the clips, then pick No sound",
    start: "new-server",
    phone: [{ tap: "General" }, { wait: 3500 }, ...OPEN_ROOM, { tap: "More" }, { tap: "Sounds" }, { see: "Your join sound" }, { see: "Hear clips" }, { tap: "No sound" }, { see: "When someone joins" }],
    wide: [{ tap: "General" }, { tap: "Soundboard" }, { see: "Your join sound" }, { see: "Hear clips" }, { tap: "No sound" }, { see: "When someone joins" }],
  },
  {
    id: "join-sound-settings",
    prs: [1043],
    about: "Find your join sound, Hear clips and When someone joins first in Settings > Sounds, and pick the usual chime",
    phone: [{ tap: "You" }, { tap: "All settings" }, { tap: "Sounds" }, { see: "Your join sound" }, { see: "Hear clips" }, { tap: "Usual chime" }, { see: "When someone joins" }],
    wide: [{ tap: "Settings" }, { tap: "Sounds" }, { see: "Your join sound" }, { see: "Hear clips" }, { tap: "Usual chime" }, { see: "When someone joins" }],
  },
  {
    id: "sounds-expressions",
    prs: [1046],
    about: "Turn join sounds and other servers' stickers off for a server, and share its sounds, in Server Settings > Sounds and expressions",
    start: "new-server",
    phone: [...PHONE_SETTINGS, { tap: "Sounds and expressions" }, { see: "When off, nobody can play clips in this server's voice channels." }, { tap: "Join sounds" }, { see: "Use theirs here" }, { tap: "Use other servers' stickers here" }, { tap: "Share this server's sounds" }],
    wide: [{ tap: "Server Settings" }, { tap: "Sounds and expressions" }, { see: "When off, nobody can play clips in this server's voice channels." }, { tap: "Join sounds" }, { see: "Use theirs here" }, { tap: "Use other servers' stickers here" }, { tap: "Share this server's sounds" }],
  },
  {
    id: "share-sounds",
    prs: [602],
    about: "Find the sounds for someone in your voice channel starting and stopping a share",
    phone: [{ tap: "You" }, { tap: "All settings" }, { tap: "Sounds" }, { see: "Someone in your voice channel starts sharing" }, { see: "Someone in your voice channel stops sharing" }],
    wide: [{ tap: "Settings" }, { tap: "Sounds" }, { see: "Someone in your voice channel starts sharing" }, { see: "Someone in your voice channel stops sharing" }],
  },
  {
    id: "relay-reasons",
    prs: [1029],
    about: "Run the connection test, see the list of calls that went through the relay, and copy the report to send to whoever is helping",
    phone: [{ tap: "You" }, { tap: "All settings" }, { tap: "Diagnostics" }, { tap: "Run Test" }, { see: "Direct connections" }, { see: "Calls on the relay" }, { tap: "Copy Report" }, { see: "Report copied" }],
    wide: [{ tap: "Settings" }, { tap: "Diagnostics" }, { tap: "Run Test" }, { see: "Direct connections" }, { see: "Calls on the relay" }, { tap: "Copy Report" }, { see: "Report copied" }],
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
    id: "handled-friend-request",
    prs: [725],
    about: "After the friend accepts on the other device, signing in again on the phone and in a fresh web session (twice) brings back no friend request toast, notification or sound, the friend stays a friend everywhere after 2 minutes, and the friend gets no second \"now friends\" toast",
    needs: ["twin", "friend", "shared", "fresh"],
    only: ["phone"],
    phone: [{ on: "friend", tap: "{shared}" }, { on: "friend", tap: "Show Members" }, { on: "friend", tap: "{me}", within: SYNC }, { on: "friend", tap: "Friends", accept: true, optional: true }, { on: "friend", tap: "Add Friend", within: SYNC }, { on: "friend", tap: "Send Request" }, { on: "friend", press: "Escape" }, ...STILL_FRIENDS("twin").slice(0, 2), { on: "twin", tap: "Accept friend request", within: SYNC }, { on: "twin", gone: "Accept friend request", within: SYNC }, { on: "friend", wait: 20000 }, { on: "friend", listen: true }, ...NO_REQUEST_ALERTS, ...NO_REQUEST_ALERTS],
  },
  {
    id: "handled-unread",
    prs: [725],
    about: "With the other device closed, the friend posts 3 messages and they are read on the phone; the other device and a fresh web session then show no unread mark on the channel or server and no caught-up notification after 2 minutes, while a 4th message does show as unread",
    needs: ["twin", "friend", "shared", "fresh"],
    only: ["phone"],
    phone: [{ on: "twin", offline: true }, { on: "friend", tap: "{shared}" }, { on: "friend", tap: "general" }, ...FRIEND_POSTS("Read on the phone {stamp} 1"), ...FRIEND_POSTS("Read on the phone {stamp} 2"), ...FRIEND_POSTS("Read on the phone {stamp} 3"), ...PHONE_SHARED, { tap: "general" }, { see: "Read on the phone {stamp} 3", within: SYNC }, { wait: 5000 }, { on: "twin", online: true }, ...FRESH_SIGN_IN, { on: "twin", quiet: SETTLE, of: "notification" }, { on: "fresh", quiet: 1000, of: "notification" }, { on: "twin", noUnread: "{shared}" }, { on: "twin", noUnread: "general" }, { on: "fresh", noUnread: "{shared}" }, { on: "fresh", noUnread: "general" }, { tap: "Back", optional: true }, { tap: "Home", optional: true }, { on: "twin", tap: "Direct Messages" }, { on: "fresh", tap: "Direct Messages" }, ...FRIEND_POSTS("Not read yet {stamp} 4"), { on: "twin", unread: "{shared}", within: SYNC }, { on: "fresh", unread: "{shared}", within: SYNC }],
  },
  {
    id: "handled-scroll-back",
    prs: [725],
    about: "Scrolling far back in a channel's history on the other device shows no unread mark for that channel or server",
    needs: ["twin", "shared"],
    only: ["phone"],
    phone: [{ on: "twin", tap: "{shared}" }, { on: "twin", tap: "general" }, { on: "twin", wait: 3000 }, { on: "twin", scrollBack: 15 }, { on: "twin", noUnread: "general" }, { on: "twin", noUnread: "{shared}" }],
  },
  {
    id: "plex-sort-filter",
    prs: [638],
    about: "Sort a Plex library, show only unwatched titles, and filter search results by kind",
    start: "new-server",
    phone: [...PHONE_MENU, { tap: "Create Channel" }, { tap: "Activity" }, { tap: "Watch together" }, { tap: "Plex" }, { tap: "Channel Name" }, { type: "Plex Sort {stamp}" }, { tap: "Create Channel" }, { tap: "Plex Sort {stamp}" }, { wait: 3500 }, { tap: "Browse Plex" }, ...PLEX_SIGN_IN, { tap: "TV Shows" }, { choose: "Recently added" }, { tap: "Unwatched" }, { see: "Harbor Lights" }],
    wide: [{ tap: "Create Channel" }, { tap: "Activity" }, { tap: "Watch together" }, { tap: "Plex" }, { tap: "Channel Name" }, { type: "Plex Sort {stamp}" }, { tap: "Create Channel" }, { tap: "Plex Sort {stamp}" }, { tap: "Browse Plex" }, ...PLEX_SIGN_IN, { tap: "TV Shows" }, { choose: "Recently added" }, { tap: "Unwatched" }, { see: "Harbor Lights" }],
  },
  {
    id: "server-avatar-crop",
    prs: [627],
    about: "Pick a new server avatar, move and zoom it, and save it",
    start: "new-server",
    phone: [...PHONE_SETTINGS, { tap: "Overview" }, { tap: "Change server avatar" }, { tap: "Upload Image", file: true }, { see: "Adjust your server avatar" }, { tap: "Save" }],
    wide: [{ tap: "Server Settings" }, { tap: "Change server avatar" }, { tap: "Upload Image", file: true }, { see: "Adjust your server avatar" }, { tap: "Save" }],
  },
  {
    id: "server-avatar-gif",
    prs: [674],
    about: "Pick a moving GIF as the server avatar; it skips the crop step and keeps moving in settings and the server bar",
    start: "new-server",
    phone: [...PHONE_SETTINGS, { tap: "Overview" }, { tap: "Change server avatar" }, { tap: "Upload Image", file: "gif" }, { gone: "Adjust your server avatar" }, { gif: "#overview-icon", within: 15000 }],
    wide: [{ tap: "Server Settings" }, { tap: "Change server avatar" }, { tap: "Upload Image", file: "gif" }, { gone: "Adjust your server avatar" }, { gif: "#overview-icon", within: 15000 }, { press: "Escape" }, { gif: ".server-icon.active", within: 15000 }],
  },
  {
    id: "server-avatar-sticker",
    prs: [679],
    about: "Use a sticker as the server avatar from Use an Emoji, GIF or Sticker",
    start: "new-server",
    phone: [...PHONE_SETTINGS, { tap: "Overview" }, { tap: "Change server avatar" }, { tap: "Use an Emoji, GIF or Sticker" }, { tap: "Stickers" }, { tapAny: STICKER, about: "the first sticker", within: 15000 }, { picture: "#overview-icon", within: 15000 }],
    wide: [{ tap: "Server Settings" }, { tap: "Change server avatar" }, { tap: "Use an Emoji, GIF or Sticker" }, { tap: "Stickers" }, { tapAny: STICKER, about: "the first sticker", within: 15000 }, { picture: "#overview-icon", within: 15000 }],
  },
  {
    id: "channel-emoji-sticker",
    prs: [679],
    about: "Lead a new channel's name with a sticker picked from the channel emoji key",
    start: "new-server",
    phone: [...PHONE_MENU, { tap: "Create Channel" }, { tapAny: "#create-channel-emoji", about: "the Channel emoji key inside the Channel Name field" }, { tap: "Stickers" }, { tapAny: STICKER, about: "the first sticker", within: 15000 }, { picture: "#create-channel-emoji", within: 15000 }],
    wide: [{ tap: "Create Channel" }, { tapAny: "#create-channel-emoji", about: "the Channel emoji key inside the Channel Name field" }, { tap: "Stickers" }, { tapAny: STICKER, about: "the first sticker", within: 15000 }, { picture: "#create-channel-emoji", within: 15000 }],
  },
  {
    id: "plex-rows",
    prs: [675],
    about: "Open the wide Plex browser, see rows of posters, open a row, then search, filter to shows, sort, show only unwatched and open a series",
    start: "new-server",
    needs: ["mock"],
    phone: [...PHONE_MENU, ...PLEX_ROOM("Plex Rows {stamp}").slice(0, -1), { wait: 3500 }, { tap: "Plex Rows {stamp}", optional: true }, { tap: "Browse Plex" }, ...PLEX_ROWS("harbor", "Harbor Lights")],
    wide: [...PLEX_ROOM("Plex Rows {stamp}"), { tap: "Browse Plex" }, ...PLEX_ROWS("harbor", "Harbor Lights")],
  },
  {
    id: "plex-rows-real",
    prs: [675],
    about: "On a real Plex server, see rows of posters, search for a series, filter to shows, sort by title and open it",
    start: "new-server",
    needs: ["plex"],
    phone: [...PHONE_MENU, ...PLEX_ROOM("Plex Rows {stamp}").slice(0, -1), { wait: 3500 }, { tap: "Plex Rows {stamp}", optional: true }, { tap: "Browse Plex" }, ...PLEX_ROWS("arrested", "Arrested Development", false)],
    wide: [...PLEX_ROOM("Plex Rows {stamp}"), { tap: "Browse Plex" }, ...PLEX_ROWS("arrested", "Arrested Development", false)],
  },
  {
    id: "bot-store-add",
    prs: [561, 595, 601, 612, 616, 620, 639, 643, 695],
    about: "Add Orbit FM from the Store to a new server with only #general and the General voice channel picked, watch the join card until it joined, ask it /queue and get its answer, remove it in Server Settings through the app dialog, see the store offer that server again, and close the store with its Close key (and by swiping on phones)",
    start: "new-server",
    phone: [{ tap: "{server}" }, { tap: "Store" }, ...STORE_ADD, ...STORE_ASK, { tap: "Back" }, ...PHONE_SETTINGS, ...STORE_REMOVE, { press: "Escape" }, { tap: "{server}" }, { tap: "Store" }, { tap: `View ${STORE_BOT}` }, { choose: "{server}", from: "Server" }, { tap: "Close" }, { gone: "Add to Server" }, { see: STORE_BOT }, { tap: "Back" }, { gone: STORE_BOT }],
    wide: [{ tap: "Store" }, ...STORE_ADD, ...STORE_ASK, { tap: "Server Settings" }, ...STORE_REMOVE, { press: "Escape" }, { tap: "Store" }, { tap: `View ${STORE_BOT}` }, { choose: "{server}", from: "Server" }, { tap: "Close" }, { gone: "Add to Server" }],
  },
  {
    id: "store-every-bot",
    prs: [773],
    about: "Add every one of the ten Store bots to a new server, each for every channel, then ask each one a command in #general and get its answer",
    start: "new-server",
    phone: [...STORE_EVERY_BOT.flatMap(([bot]) => [{ tap: "{server}" }, { tap: "Store" }, ...STORE_JOIN(bot), { tap: "Back" }]), { tap: "general" }, ...ALL_BOT_ASKS],
    wide: [...STORE_EVERY_BOT.flatMap(([bot]) => [{ tap: "Store" }, ...STORE_JOIN(bot)]), ...ALL_BOT_ASKS],
  },
  {
    id: "store-spotify-addon",
    prs: [773],
    about: "Turn on the Spotify add-on for a new server from the Store, find the Spotify tab in Listen together, and turn it off again",
    start: "new-server",
    phone: [{ tap: "{server}" }, { tap: "Store" }, ...SPOTIFY_ON, { tap: "Back" }, ...PHONE_VOICE, ...SPOTIFY_TAB],
    wide: [{ tap: "Store" }, ...SPOTIFY_ON, ...WIDE_VOICE, ...SPOTIFY_TAB, { press: "Escape" }, { tap: "Store" }, { tap: "View Spotify" }, { choose: "{server} (on)" }, { tap: "Turn off" }, { see: "Spotify is off in {server}.", within: 20000 }, { tap: "Close" }],
  },
  {
    id: "store-ask-add-fast",
    prs: [773],
    about: "Make a server, turn on Ask to join and add a Store bot a few seconds later: the bot joins right away",
    start: "new-server",
    ownServer: true,
    phone: [...PHONE_SETTINGS, ...ASK_TO_JOIN_ON, { press: "Escape" }, { tap: "{server}" }, { tap: "Store" }, ...FAST_ASK_ADD],
    wide: [{ tap: "Server Settings" }, ...ASK_TO_JOIN_ON, { press: "Escape" }, { tap: "Store" }, ...FAST_ASK_ADD],
  },
  {
    id: "store-kick-then-add",
    prs: [773],
    about: "Add a Store bot, kick it from Members so the server's key changes, then add another bot: it joins right away",
    start: "new-server",
    ownServer: true,
    phone: [{ tap: "{server}" }, { tap: "Store" }, ...STORE_JOIN(STORE_BOT), { tap: "Back" }, ...PHONE_SETTINGS, ...KICK_BOT, { press: "Escape" }, { tap: "{server}" }, { tap: "Store" }, ...STORE_JOIN("Hatch", RIGHT_AWAY)],
    wide: [{ tap: "Store" }, ...STORE_JOIN(STORE_BOT), { tap: "Server Settings" }, ...KICK_BOT, { press: "Escape" }, { tap: "Store" }, ...STORE_JOIN("Hatch", RIGHT_AWAY)],
  },
  {
    id: "store-ask-to-join",
    prs: [773],
    about: "Turn on Ask to join in a new server, add a Store bot, see the Store say adding it lets it in, and the bot joins and answers",
    start: "new-server",
    phone: [...PHONE_SETTINGS, ...ASK_TO_JOIN_ON, { press: "Escape" }, { tap: "{server}" }, { tap: "Store" }, ...ASK_BOT_ADD, ...BOT_ASKS(ASK_BOT, "/stats", ["Online now:"])],
    wide: [{ tap: "Server Settings" }, ...ASK_TO_JOIN_ON, { press: "Escape" }, { tap: "Store" }, ...ASK_BOT_ADD, ...BOT_ASKS(ASK_BOT, "/stats", ["Online now:"])],
  },
  {
    id: "store-add-all-away",
    prs: [773],
    about: "Ask to add a Store bot, then close Commy on every device in the server; when the devices open again the bot has joined and both of them show it",
    start: "new-server",
    needs: ["twin", "web"],
    only: ["wide"],
    wide: [{ on: "twin", see: "{server}", within: SYNC }, { tap: "Store" }, { tap: `View ${AWAY_BOT}` }, { choose: "{server}", from: "Server" }, { tap: "Add to Server" }, { see: "Request sent", within: 20000 }, { on: "twin", offline: true }, { away: 90000 }, { on: "twin", online: true }, { tap: "{server}", within: 20000 }, { tap: "Server Settings" }, { tap: "Bots" }, { see: AWAY_BOT, inside: ".bot-card", within: 300000 }, { press: "Escape" }, { on: "twin", tap: "{server}", within: SYNC }, { on: "twin", tap: "Server Settings" }, { on: "twin", tap: "Bots" }, { on: "twin", see: AWAY_BOT, inside: ".bot-card", within: SYNC }, { on: "twin", press: "Escape" }],
  },
  { id: "tv-second-seat", prs: [774], about: "Apple TV joins voice as the screen while the phone keeps the voice, and the phone shows the remote", manual: "needs the Apple TV app: run on the Mac mini with the tvOS and iPhone simulators on one account (the bench pass does this each rc)" },
  { id: "tv-echo", prs: [775], about: "The TV's movie sound is taken out of the phone's mic while the TV is the screen", manual: "needs a real room with a TV playing and a phone mic; only she can check it" },
  { id: "tv-app", prs: [625, 761, 769], about: "Apple TV app: voice, Plex, iPhone as microphone, pictures, people and DMs", manual: "tvOS app; walked on the Mac mini simulator by the Apple TV thread, and on her real TV through TestFlight" },
  { id: "stream-deck", prs: [735, 736], about: "Stream Deck plays shared sounds in any server and Commy keeps the plugin up to date", manual: "needs a real Stream Deck; she tests it herself" },
  {
    id: "bot-store",
    prs: [561, 595, 601, 612, 616, 620, 639],
    about: "Open the Store and pick a bot to add to a server",
    phone: [{ tap: "{current}" }, { tap: "Store" }, { see: "Airlock" }, { tap: "View Orbit FM" }, { see: "Add to Server" }],
    wide: [{ tap: "Store" }, { see: "Airlock" }, { tap: "View Orbit FM" }, { see: "Add to Server" }],
  },
  {
    id: "store-page",
    prs: [1050],
    about: "Open the Store page, show only add-ons, open Spotify's page from its View key, come back to the Store page, show every bot again, then leave the page",
    phone: [{ tap: "{current}" }, { tap: "Store" }, { see: "Airlock" }, { tap: "Add-ons" }, { gone: "Airlock" }, { tap: "View Spotify" }, { see: "How to use it" }, { tap: "Back to the Store" }, { gone: "How to use it" }, { see: "Make your own bot" }, { tap: "All" }, { see: "Airlock" }, { tap: "Back" }, { gone: "Make your own bot" }],
    wide: [{ tap: "Store" }, { see: "Airlock" }, { tap: "Add-ons" }, { gone: "Airlock" }, { tap: "View Spotify" }, { see: "How to use it" }, { tap: "Back to the Store" }, { gone: "How to use it" }, { see: "Make your own bot" }, { tap: "All" }, { see: "Airlock" }, { tap: "Discover" }, { gone: "Make your own bot" }, { see: "Gaming" }],
  },
  {
    id: "twin-about-me",
    prs: [591],
    about: "Change About Me, and your other device shows the new About Me",
    needs: ["twin"],
    phone: [...PHONE_PROFILE, ...PHONE_ABOUT_ME, ...TWIN_PROFILE, { on: "twin", see: "Reach {stamp}", within: SYNC }, ...TWIN_CLOSE],
    wide: [...WIDE_PROFILE, ...ABOUT_ME, { press: "Escape" }, ...TWIN_PROFILE, { on: "twin", see: "Reach {stamp}", within: SYNC }, ...TWIN_CLOSE],
  },
  {
    id: "twin-server-tag",
    prs: [614],
    about: "Give the new server a tag, wear it, and your other device shows it beside your name",
    start: "new-server",
    needs: ["twin"],
    phone: [...PHONE_SETTINGS, { tap: "Overview" }, ...WEAR_TAG, { press: "Escape" }, ...PHONE_PROFILE, { tap: "None" }, { tap: "{server}" }, { see: "You are wearing that tag" }, { on: "twin", tap: "{server}", within: SYNC }, { on: "twin", see: "RCH", within: SYNC }],
    wide: [{ tap: "Server Settings" }, ...WEAR_TAG, { press: "Escape" }, ...WIDE_PROFILE, { choose: "{server} (RCH)" }, { see: "You are wearing that tag" }, { press: "Escape" }, { on: "twin", tap: "{server}", within: SYNC }, { on: "twin", see: "RCH", within: SYNC }],
  },
  {
    id: "twin-voice",
    prs: [599],
    about: "Join a voice channel, and your other device shows you in it",
    start: "new-server",
    needs: ["twin"],
    phone: [{ tap: "General" }, { wait: 3500 }, { on: "twin", tap: "{server}", within: SYNC }, { on: "twin", see: "{me}", inside: ".voice-user", within: SYNC }],
    wide: [{ tap: "General" }, { wait: 2500 }, { on: "twin", tap: "{server}", within: SYNC }, { on: "twin", see: "{me}", inside: ".voice-user", within: SYNC }],
  },
  {
    id: "afk-mutes-and-deafens",
    prs: [685],
    about: "Join the AFK room: you are muted and deafened and the mute and deafen keys say so and stay put, then join General and your own mic and headset come back",
    start: "new-server",
    phone: [{ tap: "AFK" }, { wait: 3500 }, { see: "Muted while AFK" }, { see: "Deafened while AFK" }, { tap: "Back, and stay in the room" }, { tap: "General" }, { wait: 3500 }, { gone: "Muted while AFK" }, { gone: "Deafened while AFK" }],
    wide: [{ tap: AFK_ROOM, or: "AFK" }, { wait: 2500 }, { see: "Muted while AFK" }, { see: "Deafened while AFK" }, { tap: "Muted while AFK" }, { see: AFK_LOCKED }, { see: "Muted while AFK" }, { tap: "General" }, { wait: 2500 }, { gone: "Muted while AFK" }, { gone: "Deafened while AFK" }],
  },
  {
    id: "afk-camera-off",
    prs: [694],
    about: "Turn the camera on in General, join the AFK room and the camera turns itself off and can't be turned back on there",
    start: "new-server",
    phone: [{ tap: "General" }, { wait: 3500 }, ...OPEN_ROOM, { tap: "More" }, { tap: "Camera" }, { wait: 1500 }, { tap: "Back, and stay in the room" }, { tap: "AFK" }, { see: "Your camera turned off because you're AFK.", within: 8000, brief: true }, { wait: 2500 }, { tap: "More" }, { tap: "Camera", quick: true }, { see: "You're AFK. Join another voice room to turn your camera on." }],
    wide: [{ tap: "General" }, { wait: 2500 }, { tap: "Turn On Camera" }, { see: "Turn Off Camera" }, { tap: AFK_ROOM, or: "AFK" }, { see: "Your camera turned off because you're AFK.", within: 8000 }, { see: "Camera is off while AFK" }, { tap: "Camera is off while AFK" }, { see: "You're AFK. Join another voice room to turn your camera on." }, { see: "Camera is off while AFK" }],
  },
  {
    id: "friend-rename",
    prs: [621],
    about: "A friend changes their name, and the new name shows in your messages",
    needs: ["friend"],
    phone: [...RENAME, { tap: "Messages" }, { see: "{friend} {stamp}", within: SYNC }, ...RENAME_BACK],
    wide: [...RENAME, { tap: "Direct Messages" }, { see: "{friend} {stamp}", within: SYNC }, ...RENAME_BACK],
  },
  {
    id: "stream-full-screen",
    prs: [603, 593],
    about: "A friend shares their screen in voice, and you watch it full screen",
    needs: ["friend", "shared"],
    phone: [...SHARE_START, { tap: "{current}" }, { tap: "{shared}" }, { tap: "{sharedVoice}" }, { wait: 3500 }, { tap: "Full screen", within: 10000 }, { see: "Leave full screen" }],
    wide: [...SHARE_START, { tap: "{shared}" }, { tap: "{sharedVoice}" }, { tap: "Open the room", or: "General" }, { tap: "Full screen", within: 10000 }, { see: "Leave full screen" }],
  },
  {
    id: "stream-sideways",
    prs: [609],
    about: "Watch a friend's screen full screen with the phone turned sideways",
    needs: ["friend", "shared"],
    only: ["phone"],
    phone: [...SHARE_START, { tap: "{current}" }, { tap: "{shared}" }, { tap: "{sharedVoice}" }, { wait: 3500 }, { tap: "Full screen", within: 10000 }, { turn: "sideways" }, { see: "Leave full screen" }, { turn: "upright" }],
  },
  {
    id: "web-one-tab",
    prs: [584],
    about: "Reload the web app, including while Account is open, and it opens each time",
    needs: ["web"],
    only: ["web"],
    wide: [{ reload: true }, { see: "Direct Messages", within: 20000 }, { tap: "Settings" }, { tap: "Commy Account" }, { reload: true }, { see: "Direct Messages", within: 20000 }],
  },
  {
    id: "file-backup-tour",
    prs: [723],
    about: "Open See how it works on the File Backup page, step through the three cards, and Set it up lands back on File Backup",
    start: "new-server",
    phone: [...PHONE_SETTINGS, ...FILE_BACKUP_TOUR],
    wide: [{ tap: "Server Settings" }, ...FILE_BACKUP_TOUR],
  },
  {
    id: "server-landing-pick",
    prs: [726],
    about: "Pick Open When Commy Starts on a server, then turn it off again",
    start: "new-server",
    phone: [...LANDING_ON(PHONE_MENU), ...LANDING_OFF(PHONE_MENU)],
    wide: [...LANDING_ON(WIDE_SERVER_MENU), ...LANDING_OFF(WIDE_SERVER_MENU)],
  },
  {
    id: "server-landing-reload",
    prs: [726],
    about: "Pick Open When Commy Starts on a server, open another server, reload, and Commy opens the picked one",
    start: "new-server",
    needs: ["web"],
    phone: [...LANDING_ON(PHONE_MENU), { tap: "{server}" }, { tap: "{current}" }, { wait: 1500 }, { reload: true }, { see: "{server}", inside: "#server-name", within: 60000 }, ...LANDING_OFF(PHONE_MENU)],
    wide: [...LANDING_ON(WIDE_SERVER_MENU), { tap: "{current}" }, { wait: 1500 }, { reload: true }, { see: "{server}", inside: "#server-name", within: 60000 }, ...LANDING_OFF(WIDE_SERVER_MENU)],
  },
  {
    id: "phone-server-drag",
    prs: [726],
    about: "On a phone, hold a server in the server switcher and drag it to a new place, then drag it back",
    start: "new-server",
    only: ["phone"],
    phone: [{ tap: "{server}" }, { drag: "{server}", onto: "{current}" }, { order: ["{server}", "{current}"] }, { drag: "{current}", onto: "{server}" }, { order: ["{current}", "{server}"] }],
  },
  {
    id: "dm-call-key",
    prs: [709],
    about: "Start a call from the call key in a phone conversation's header",
    only: ["phone"],
    phone: [{ tap: "Messages" }, { tap: "{friend}" }, { tapAny: "#pt-call-key", about: "the call key in the conversation's header" }, { answer: true }, { see: "Call with {friend}" }, { tap: "Call with {friend}" }, { tap: "Leave" }],
  },
  {
    id: "watch-chat-card",
    prs: [703],
    about: "Start Watch together on a phone and open the room's chat from the Chat card under the player",
    start: "new-server",
    only: ["phone"],
    phone: [...PHONE_WATCH, { see: "Chat", inside: "#watch-chat" }, { tapAny: "#watch-chat", about: "the Chat card under the player" }, { see: "Show the full player" }],
  },
  {
    id: "watch-play-for-everyone",
    prs: [702],
    about: "Start Watch together and pause and play it for everyone from the keys on the video",
    start: "new-server",
    needs: ["web"],
    phone: [...PHONE_WATCH, { tap: "Pause for everyone", within: 20000 }, { see: "Play for everyone" }, { tap: "Play for everyone" }, { see: "Pause for everyone" }, { tap: "Shrink the player" }, { see: "Show the full player" }, { tap: "Show the full player" }, { see: "Playback settings" }],
    wide: [...WIDE_WATCH, { tap: "Pause for everyone", within: 20000 }, { see: "Play for everyone" }, { tap: "Play for everyone" }, { see: "Pause for everyone" }, { tap: "Chat and Up next" }, { see: "Up next" }],
  },
  {
    id: "watch-paused-by",
    prs: [705],
    about: "A friend pauses Watch together in a server you share, and the video says who paused",
    needs: ["friend", "shared"],
    only: ["wide"],
    wide: [{ tap: "{shared}" }, { tap: "{sharedVoice}" }, { tap: "Open the room", or: "General" }, { tap: "Activities" }, { tap: "Activities are off", optional: true }, ...WATCH_LINK, YOUTUBE_OK, ...FRIEND_PAUSES, { see: "Paused by {friend}", within: 20000 }, { tap: "Play for everyone" }, { gone: "Paused by {friend}", within: 15000 }],
  },
  { id: "plex-up-next", prs: [700], about: "Queue Plex movies and episodes in Up next", manual: "needs a bench Plex sign-in, and frigate has no plex.env yet; check by hand on the rc: Add > From Plex, pick an episode, it shows in Up next and plays when the current one ends" },
  { id: "store-bots-deploy", prs: [643], about: "The store's bots and listing pages run on a server", manual: "deploy only, no app screen; the bot-store journey covers the store once it reaches main" },
  {
    id: "username-change",
    prs: [784],
    about: "Change your username in your profile, see it saved, then change it back",
    phone: [...PHONE_PROFILE, ...RENAME_TO(NEW_USERNAME, "Save"), { see: NEW_USERNAME }, ...RENAME_TO("{username}", "Save")],
    wide: [...WIDE_PROFILE, ...RENAME_TO(NEW_USERNAME, "Save Changes"), { press: "Escape" }, ...WIDE_PROFILE, { see: NEW_USERNAME, inside: "#account-username" }, ...RENAME_TO("{username}", "Save Changes"), { press: "Escape" }],
  },
  {
    id: "username-change-twin",
    prs: [784],
    about: "Change your username, and your other device shows the new one; then change it back",
    needs: ["twin"],
    only: ["wide"],
    wide: [...WIDE_PROFILE, ...RENAME_TO(NEW_USERNAME, "Save Changes"), { press: "Escape" }, ...TWIN_PROFILE, { on: "twin", see: NEW_USERNAME, inside: "#account-username", within: SYNC }, ...TWIN_CLOSE, ...WIDE_PROFILE, ...RENAME_TO("{username}", "Save Changes"), { press: "Escape" }],
  },
  {
    id: "phone-slash-list",
    prs: [783],
    about: "On a phone with the keyboard up, type / in #general and pick a command from the list above the composer",
    start: "new-server",
    only: ["phone"],
    phone: [{ tap: "general" }, { tap: "Message #general" }, { type: "/" }, { see: "gif", inside: "#mention-pop", within: 5000 }, { tapAny: "#mention-pop .mention-row", about: "the first command in the list" }, { press: "Escape" }],
  },
  {
    id: "send-steady",
    prs: [785],
    about: "Send three messages in a row in #general; each one settles in place with the screen checked after every send",
    start: "new-server",
    phone: [{ tap: "general" }, ...SEND_THREE],
    wide: SEND_THREE,
  },
  {
    id: "tiktok-preview",
    prs: [788],
    about: "Post a TikTok link and its card shows the creator and caption, not just TikTok's slogan",
    start: "new-server",
    appOnly: true,
    realOnly: true,
    phone: [{ tap: "general" }, ...POST_TIKTOK],
    wide: POST_TIKTOK,
  },
  {
    id: "pet-talks",
    prs: [1087, 1092, 1108],
    about: "Add Cosmo from the Store as a moon named Luna, open its settings, then start connecting OpenRouter so it can talk",
    start: "new-server",
    phone: [{ tap: "{server}" }, { tap: "Store" }, ...PET_TALKS],
    wide: [{ tap: "Store" }, ...PET_TALKS],
  },
  { id: "pet-voice", prs: [1107], about: "Pick a voice for the pet and talk to it in a voice channel; it hears only the person who pressed Talk", manual: "needs a server connected to a real OpenRouter account and a microphone; checked by pet-voice.test.mjs on every UI change. By hand: Server Settings > Overview > Change next to Voice, pick GPT Realtime Mini; join a voice channel with a second person, press Talk, agree, see the pet arrive and say it is listening, ask it something and both people hear the answer; the second person speaks and it does not answer them; mute and see Your mic is off; press Stop and it answers nobody" },
  { id: "pet-shape", prs: [1102], about: "Pick the AI model by price and write how the pet acts", manual: "needs a server connected to a real OpenRouter account; checked by pet-talk.test.mjs on every UI change. By hand: Server Settings > Overview > Change next to Model, see the seven models with prices, pick another, press Done and see it named; Change next to How {pet} Acts, tap Space pirate, save, then ask the pet something in a channel and read a pirate's answer" },
  {
    id: "text-and-less-motion",
    prs: [1112],
    about: "Open Accessibility from the settings, read how to make text bigger here, and turn on Reduced motion",
    phone: [{ tap: "You" }, { tap: "All settings" }, { tap: "Accessibility" }, { see: "Text and app size" }, { see: "Following your system" }, { tap: "Reduced motion" }, { gone: "Following your system" }],
    wide: [{ tap: "Settings" }, { tap: "Accessibility" }, { see: "Text and app size" }, { see: "Following your system" }, { tap: "Reduced motion" }, { gone: "Following your system" }],
  },
  { id: "desktop-app-size", prs: [1112], about: "Make everything in the desktop app up to twice as big, from Settings > Accessibility or with Ctrl or Cmd and + or -", manual: "installed desktop apps only (a browser has its own zoom): Settings > Accessibility > Text and app size, pick 200%, see every screen stay whole, restart and see the same size, then Ctrl or Cmd and 0 goes back to 100%; the sizes themselves are checked by text-size.test.mjs and the big-text style rule" },
  { id: "still-pictures", prs: [1112], about: "With Reduced motion on, posted GIFs hold still under a GIF tag and play while hovered, focused or tapped", manual: "checked by still-pictures.test.mjs on every UI change with a real two-frame GIF; on a phone, turn on Reduced motion, post a GIF, see it hold still, tap it and see it play full size" },
  { id: "signin-forgot-and-backup", prs: [787], about: "Reset a forgotten password and use a backup code inside the app", manual: "the in-app sign-in only shows in the apps, and only when signed out: on the iOS simulator use Switch Account > Add account, enter the bench email, tap Forgot password?, see Reset your password, tap Email me a reset link and see the sent note, Back to sign in; on a two-step account's code step tap Lost your authenticator? Use a backup code and see the Backup code field (do not spend a code)" },
  { id: "phone-gif-key", prs: [782], about: "The composer GIF key keeps its icon after a light or dark switch", manual: "checked by phone-gif-key.test.mjs on every UI change; on a device, switch Day and Night in Appearance and look at the GIF key" },
  { id: "carplay-sound", prs: [781], about: "Watch and Listen together sound plays through the car on CarPlay", manual: "needs a car or the CarPlay simulator with a real iPhone; only she can check it" },
  { id: "dm-call-screen-share", prs: [1038], about: "Share your screen in a one-on-one call, and the friend sees a screen tile with Watch", manual: "needs two desktops in a real call and a screen to capture: start a call from a conversation, press Share Screen on one side, see the sharer's screen tile with Watch on the other, press Watch and see the stage open on their screen; stop sharing and the tile goes away; hang up while sharing and the share ends on both sides" },
  { id: "update-picker-rollback", prs: [967, 1005], about: "Pick Nightly, Latest release, LTS or one of the last three versions in Settings > Startup & Updates, and an older pick rolls back", manual: "installed desktop apps only (the web client, dev and rc builds hide the picker, and a rollback needs a real signed install): on a nightly install open Update channel, pick Commy 1.2.5, see Downloading then Restart Now, restart and see 1.2.5 with the same servers, messages and settings, and Update automatically turned off; on a Commy Beta install the picker shows Newest Beta and the last three Betas only, and picking an earlier Beta goes back to it" },
  { id: "only-my-voice", prs: [1018], about: "Turn on Only My Voice in Settings > Voice, learn your voice from half a minute of reading, and Commy sends only your voice while a TV or people nearby talk", manual: "native apps only and needs a real microphone and a person reading aloud: Settings > Voice > Only My Voice, see it off by default, press Learn my voice, read the text until Done shows, press Done and see the learned toast with the switch on; with a TV playing, a friend in the call hears your voice and not the TV; Delete my voice asks first, then the print is gone and the switch turns off. The voice check itself is the commy-audio your_voice tests and the recorded room replay" },
  { id: "noise-filter-choice", prs: [932], about: "Pick Classic or New (beta) as the noise filter in Settings > Voice, and it switches during a call", manual: "native apps only (the web client uses the browser's own filter, so the card is hidden there): Settings > Voice > Noise Filter, tap New (beta), see it selected, and the app log shows microphone noise engine neural chosen; the voice check itself is the commy-audio whole-chain test" },
  { id: "watch-echo-fixes", prs: [738, 740, 750, 759], about: "Video sound copy for echo removal on phones, Plex AAC sound, and Android pictures and read-aloud as bytes", manual: "echo removal needs a phone on speaker in a real room (her check); Android pictures are covered by the picture journeys on the Bench Tab" },
  { id: "compressed-screen-share", prs: [889, 894, 896, 952, 1012], about: "Pick Ultra to share up to 4K at 60 fps; viewers that can decode it get compressed H.264 video", manual: "needs a Windows sharer with a hardware H.264 encoder and a second desktop watching over a direct link; the bench has no Windows device, so the Windows bench pass (board #63 step 5) covers it" },
  { id: "stream-viewer-size", prs: [1027], about: "Drag the bar under a watched stream to resize it on desktop and tablets; on phones the Fullscreen key turns the stream sideways", manual: "checked by stream-viewer-size.test.mjs on every UI change; a live check needs someone sharing: watch it, drag the bar under the stream, and on a phone tap the stream, then Fullscreen" },
  { id: "people-panel-size", prs: [1041], about: "Drag the people list's left edge to make it wider or narrower, and offline names stay readable", manual: "desktop only, needs a pointer: open a server with the people list showing, drag its left edge left and right (200 to 360 px, the chat keeps at least 480 px), restart and see the same width, double-click the edge to reset; Tab to the edge and use Left, Right, Home and End; offline names keep their role colour and read clearly in Night and Day" },
  { id: "ios-call-pip", prs: [606], about: "A video call keeps playing in a floating window after leaving the app", manual: "iOS only, needs the real app: start a video call on the iOS sim and swipe home" },
  {
    id: "plex-play",
    prs: [604, 634],
    about: "Sign in to Plex, find Arrested Development, play its first episode and change the quality",
    start: "new-server",
    needs: ["plex"],
    phone: [...PHONE_MENU, ...PLEX_ROOM("Plex Play {stamp}").slice(0, -1), { wait: 3500 }, { tap: "Plex Play {stamp}", optional: true }, { tap: "Browse Plex" }, ...PLEX_SIGN_IN, ...PLEX_PILOT, ...PLEX_QUALITY],
    wide: [...PLEX_ROOM("Plex Play {stamp}"), { tap: "Browse Plex" }, ...PLEX_SIGN_IN, ...PLEX_PILOT, ...PLEX_QUALITY],
  },
  {
    id: "plex-join-midway",
    prs: [600],
    about: "Start a Plex episode in a server you share with a friend, and the friend joins mid-way and it plays for them",
    needs: ["plex", "friend", "shared"],
    only: ["wide"],
    wide: [{ tap: "{shared}" }, ...PLEX_ROOM("Plex Midway {stamp}"), { tap: "Browse Plex" }, ...PLEX_SIGN_IN, ...PLEX_PILOT, { wait: 15000 }, ...FRIEND_JOINS("Plex Midway {stamp}")],
  },
  {
    id: "plex-sign-in-sync",
    prs: [637],
    about: "Sign in to Plex here and your other device is signed in without asking; Disconnect here and it is signed out",
    start: "new-server",
    needs: ["plex", "twin"],
    only: ["wide"],
    wide: [...PLEX_ROOM("Plex Sync {stamp}"), { tap: "Browse Plex" }, ...PLEX_SIGN_IN, ...PLEX_ON_TWIN("Plex Sync {stamp}"), { on: "twin", see: "Search movies and shows", within: SYNC }, ...PLEX_DISCONNECT, { on: "twin", tap: "Plex Sync {stamp}" }, { on: "twin", tap: "Browse Plex" }, { on: "twin", see: "Sign in with Plex", within: SYNC }],
  },
  {
    id: "share-sheet",
    prs: [588, 617],
    about: "The native share menu opens from Share Invite Link and stays on screen",
    start: "new-server",
    only: ["ios"],
    phone: [{ tap: "Invite" }, { tap: "Share Invite Link" }, { see: "Copy" }, { wait: 3000 }, { see: "Copy" }],
  },
  { id: "one-emoji-set", prs: [585], about: "The same emoji on every device", manual: "emoji-font.test.mjs draws every emoji from the bundled font in Chromium and Mac WebKit on every UI change; a look at chat, reactions and the picker on a real Windows PC, iPhone, iPad and Android device still needs a person" },
  { id: "linux-camera", prs: [629], about: "Camera preview in an unpacked Linux package", manual: "each release checks that the app run from the unpacked .deb loads the camera fix (check-deb-camera-fix.sh); a real camera picture still needs a person" },
  { id: "focus-ring", prs: [581], about: "Focus ring on a dialog opened from the keyboard", manual: "checked in Chromium and WebKit by focus-ring.test.mjs and the Mac WebKit focus ring job; the Mac app itself still needs a person" },
  { id: "stream-deck-titles", prs: [569], about: "Stream Deck keys with one short title line", manual: "the Stream Deck plugin workflow keeps a sheet of every key and its title (npm run key-sheet); a real Stream Deck still needs a person" },
  { id: "official-discover", prs: [883], about: "Commy's own servers lead Discover with the Official seal", manual: "shows only where DIRECTORY_OFFICIAL_ACCOUNTS names the Commy account on the auth server; checked by studio-discover.test.mjs on every UI change, and by hand on staging once set: open Discover and see the Commy servers first with the Official seal" },
  { id: "discover-pictures", prs: [917], about: "Discover cards show each listed server's picture", manual: "needs a server listed with a picture on an account server running this change; checked by studio-discover.test.mjs on every UI change, and by hand on staging: as the owner of a listed server with a picture, open Discover and see the picture at the top of its card" },
  { id: "web-icon", prs: [568], about: "Browser tab and Home Screen icons in the new look load and draw", only: ["web"], wide: [{ icons: true }] },
];

export function stepsFor(feature, layout) {
  return layout.phone ? feature.phone : feature.wide;
}

export function runsOn(feature, layoutName, layout, have = []) {
  if (feature.manual) return false;
  if (!stepsFor(feature, layout)) return false;
  if ((feature.needs || []).some(need => !have.includes(need))) return false;
  if (feature.appOnly && (layout.web || have.includes("web"))) return false;
  if (feature.realOnly && have.includes("mock")) return false;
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

export function prsSince(tag, head = "HEAD") {
  const log = execFileSync("git", ["log", "--format=%s", `${tag}..${head}`], { encoding: "utf8" });
  return [...new Set(log.split("\n").map(line => Number((/\(#(\d+)\)\s*$/.exec(line) || [])[1])).filter(Boolean))];
}
