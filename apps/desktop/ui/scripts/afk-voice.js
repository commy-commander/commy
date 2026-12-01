function parkedInAfk({ voiceChannelId, voiceServer, afkSignal }) {
  if (!voiceChannelId || !voiceServer || voiceServer.call) return false;
  if (afkSignal && afkSignal.channel === voiceChannelId) return Boolean(afkSignal.afk);
  return Boolean(voiceServer.afkChannel) && voiceServer.afkChannel === voiceChannelId;
}

function ownVoiceFlags(voice, afk) {
  const parked = Boolean(afk);
  return {
    afk: parked,
    muted: parked || Boolean(voice && voice.muted),
    deafened: parked || Boolean(voice && voice.deafened),
  };
}

function voiceKeyTitles(flags, talkTitle) {
  if (flags.afk) return { mute: t("ui.muted-while-afk"), deafen: t("ui.deafened-while-afk") };
  return {
    mute: flags.muted ? t("ui.unmute") : talkTitle || t("ui.mute"),
    deafen: flags.deafened ? t("ui.undeafen") : t("ui.deafen"),
  };
}

function joinedVoiceWords(channelName, afkRoom) {
  return afkRoom ? t("ui.joined-afk-muted-and-deafened", { value: channelName }) : t("ui.joined-voice", { value: channelName });
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { parkedInAfk, ownVoiceFlags, voiceKeyTitles, joinedVoiceWords };
}
