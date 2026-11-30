export const DEVELOPER_PAGE = "/bots/developer";
export const BOT_REVIEW_PAGE = "/bots/review";
export const BOT_GUIDE = "https://github.com/commy-commander/commy/blob/main/crates/commy-bot/README.md#list-it-in-the-bot-store";

export const BOT_CHECK_NAMES = {
  address: "Install address",
  health: "Health",
  roster: "Bot",
  support: "Support contact",
  privacy: "Privacy page",
  picture: "Picture",
};

export const CATEGORY_NAMES = {
  moderation: "Moderation",
  welcome: "Welcome",
  fun: "Fun",
  music: "Music",
  utilities: "Utilities",
};

export const MAX_PICTURE_BYTES = 256 * 1024;

export function statusLine(bot) {
  if (bot.status === "review") return "Waiting for review";
  if (bot.status === "approved") return "Listed in the store";
  if (bot.status === "rejected") return bot.live ? "Listed. Your latest changes were not approved." : "Not approved";
  if (bot.status === "delisted") return "Taken out of the store";
  return bot.live ? "Listed. Your changes are not sent for review yet." : "Not sent for review yet";
}

export function commandList(text) {
  return String(text ?? "")
    .split(/[\s,]+/)
    .map((name) => name.trim().replace(/^\//, "").toLowerCase())
    .filter(Boolean);
}
