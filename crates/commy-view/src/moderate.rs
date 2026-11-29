use chrono::{DateTime, Duration, Utc};
use commy_core::server::{
    clean_game_tag_meta, clean_game_tags, clean_nickname, valid_hex_color, valid_rules, GameTagMeta, MAX_ACCESS_ROLES, MAX_GAME_TAGS,
    MAX_GAME_TAG_CHARS, MAX_NICKNAME_CHARS, MAX_SLOW_MODE, MAX_TIMEOUT_SECS, MAX_USER_LIMIT, MAX_VOICE_STATUS_CHARS, SERVER_AFK_MINUTES,
    UPLOAD_LIMITS_MB,
};
use commy_core::removals;
use commy_core::{AutoMod, ChannelId, ChannelKind, Onboarding, Permissions, RoleId, ServerEvent, ServerState, UserId};

use crate::act::{can_view, voice_full, Act};
use crate::manage::need;

pub fn kick(state: &ServerState, perms: Permissions, user: UserId) -> Act<ServerEvent> {
    need(perms, Permissions::KICK_MEMBERS, "kick members")?;
    if user == state.server.owner {
        return Err("the owner cannot be kicked".into());
    }
    Ok(ServerEvent::MemberLeave { server: state.server.id, user })
}

pub fn move_voice(state: &ServerState, perms: Permissions, me: UserId, user: UserId, channel: Option<ChannelId>) -> Act<ServerEvent> {
    need(perms, Permissions::MOVE_MEMBERS, "move members between voice channels")?;
    if user == state.server.owner || user == me {
        return Err("you cannot move that member".into());
    }
    let Some(current) = state.voice_states.get(&user).copied() else {
        return Err("that member is not in voice here".into());
    };
    if let Some(target) = channel {
        if !state.server.channel(target).is_some_and(|c| c.kind.is_voice()) {
            return Err("that is not a voice channel".into());
        }
        if target == current {
            return Err("they are already in that channel".into());
        }
        if !state.server.can_view(target, me) {
            return Err("you do not have a role that can see that channel".into());
        }
        if !state.server.can_view(target, user) {
            return Err("they do not have a role that can see that channel".into());
        }
        if voice_full(state, state.server.permissions_for(user), user, target) {
            return Err("that voice channel is full".into());
        }
    }
    Ok(ServerEvent::VoiceMove { server: state.server.id, user, channel })
}

pub fn ban(state: &ServerState, perms: Permissions, me: UserId, user: UserId, hours: Option<u32>, now: DateTime<Utc>) -> Act<ServerEvent> {
    need(perms, Permissions::BAN_MEMBERS, "ban members")?;
    if user == state.server.owner || user == me {
        return Err("you cannot ban that member".into());
    }
    let at = now.timestamp_millis();
    let until = match hours {
        Some(hours) => Some(at + removals::term_ms(hours).ok_or("pick how long the ban lasts from the list")?),
        None => None,
    };
    let banned = state.server.banned_at(user, at);
    if until.is_none() && !(banned && state.server.ban_until(user).is_some()) {
        return Ok(ServerEvent::MemberBan { server: state.server.id, user });
    }
    Ok(ServerEvent::MemberBanUntil { server: state.server.id, user, at, until })
}

pub fn unban(state: &ServerState, perms: Permissions, user: UserId) -> Act<ServerEvent> {
    need(perms, Permissions::BAN_MEMBERS, "unban members")?;
    Ok(ServerEvent::MemberUnban { server: state.server.id, user })
}

pub fn timeout(state: &ServerState, perms: Permissions, me: UserId, user: UserId, seconds: Option<u32>, at: DateTime<Utc>) -> Act<ServerEvent> {
    need(perms, Permissions::TIME_OUT_MEMBERS, "time out members")?;
    if user == state.server.owner || user == me {
        return Err("you cannot time out that member".into());
    }
    if !state.server.is_member(user) {
        return Err("that member is no longer in the server".into());
    }
    let until = match seconds {
        Some(secs) if i64::from(secs) > MAX_TIMEOUT_SECS => return Err("a timeout can last four weeks at most".into()),
        Some(0) => return Err("choose how long the timeout lasts".into()),
        Some(secs) => Some(at + Duration::seconds(i64::from(secs))),
        None => None,
    };
    Ok(ServerEvent::MemberTimeout { server: state.server.id, user, by: me, at, until })
}

pub fn nickname(state: &ServerState, perms: Permissions, me: UserId, user: UserId, nickname: Option<&str>) -> Act<ServerEvent> {
    let nickname = match nickname.map(str::trim).filter(|n| !n.is_empty()) {
        None => None,
        Some(text) => Some(clean_nickname(text).ok_or_else(|| format!("nicknames can be up to {MAX_NICKNAME_CHARS} characters"))?),
    };
    if !state.server.is_member(user) {
        return Err("that person is not a member of this server".into());
    }
    let own = user == me && perms.allows(Permissions::CHANGE_NICKNAME);
    if !own {
        need(perms, Permissions::MANAGE_NICKNAMES, "change nicknames")?;
        if user == state.server.owner {
            return Err("only the server owner can change their own nickname".into());
        }
    }
    Ok(ServerEvent::MemberNickname { server: state.server.id, user, nickname })
}

fn named_as_shown(state: &ServerState, confirm_name: &str, action: &str) -> Act<()> {
    if confirm_name.trim() == state.server.name.trim() {
        Ok(())
    } else {
        Err(format!("type the server name exactly as it is shown to {action}"))
    }
}

pub fn transfer(state: &ServerState, me: UserId, user: UserId, confirm_name: &str) -> Act<ServerEvent> {
    if state.server.owner != me {
        return Err("only the owner can hand over this server".into());
    }
    if user == me || !state.server.is_member(user) {
        return Err("pick another member of this server".into());
    }
    named_as_shown(state, confirm_name, "hand it over")?;
    Ok(ServerEvent::OwnerTransfer { server: state.server.id, user })
}

pub fn delete(state: &ServerState, me: UserId, confirm_name: &str) -> Act<ServerEvent> {
    if state.server.owner != me {
        return Err("only the owner can delete this server".into());
    }
    named_as_shown(state, confirm_name, "delete it")?;
    Ok(ServerEvent::ServerDelete { server: state.server.id })
}

pub fn rules(state: &ServerState, perms: Permissions, rules: Option<&str>) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_SERVER, "change the rules")?;
    let rules = rules.map(str::trim).filter(|r| !r.is_empty()).map(str::to_string);
    if rules.as_deref().is_some_and(|r| !valid_rules(r)) {
        return Err("rules are too long; keep them under about 3000 characters".into());
    }
    Ok(ServerEvent::RulesSet { server: state.server.id, rules })
}

pub fn game_tags(state: &ServerState, perms: Permissions, tags: &[String], meta: &[GameTagMeta]) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_SERVER, "change game tags")?;
    let tags = clean_game_tags(tags).ok_or_else(|| game_tags_problem(tags))?;
    let meta = clean_game_tag_meta(&tags, meta);
    Ok(ServerEvent::GameTagsSet { server: state.server.id, tags, meta })
}

fn game_tags_problem(tags: &[String]) -> String {
    let too_long = tags.iter().any(|tag| tag.split_whitespace().collect::<Vec<_>>().join(" ").chars().count() > MAX_GAME_TAG_CHARS);
    if too_long {
        format!("keep each game name to {MAX_GAME_TAG_CHARS} characters")
    } else {
        format!("pick at most {MAX_GAME_TAGS} games")
    }
}

pub fn accept_rules(state: &ServerState, me: UserId) -> Act<ServerEvent> {
    Ok(ServerEvent::RulesAccept { server: state.server.id, user: me })
}

pub fn afk_channel(state: &ServerState, perms: Permissions, channel: Option<ChannelId>) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_SERVER, "change the AFK channel")?;
    Ok(ServerEvent::AfkChannelSet { server: state.server.id, channel })
}

pub fn afk_timeout(state: &ServerState, perms: Permissions, minutes: Option<u32>) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_SERVER, "change the AFK timeout")?;
    let minutes = minutes.filter(|m| *m > 0);
    if minutes.is_some_and(|m| !SERVER_AFK_MINUTES.contains(&m)) {
        return Err("pick 1, 5, 15, 30 or 60 minutes".into());
    }
    Ok(ServerEvent::AfkTimeoutSet { server: state.server.id, minutes })
}

pub fn public(state: &ServerState, perms: Permissions, public: bool) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_SERVER, "make this server public")?;
    Ok(ServerEvent::PublicSet { server: state.server.id, public })
}

pub fn channel_limit(state: &ServerState, perms: Permissions, channel: ChannelId, limit: u32) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_CHANNELS, "change user limits")?;
    if limit > MAX_USER_LIMIT {
        return Err(format!("the limit can be at most {MAX_USER_LIMIT}"));
    }
    Ok(ServerEvent::ChannelLimit { server: state.server.id, channel, user_limit: limit })
}

pub fn slow_mode(state: &ServerState, perms: Permissions, channel: ChannelId, seconds: u32) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_CHANNELS, "change slow mode")?;
    if seconds > MAX_SLOW_MODE {
        return Err("slow mode can be at most six hours".into());
    }
    Ok(ServerEvent::ChannelSlowMode { server: state.server.id, channel, seconds })
}

pub fn channel_color(state: &ServerState, perms: Permissions, channel: ChannelId, color: Option<&str>) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_CHANNELS, "edit channels")?;
    state.server.channel(channel).ok_or("unknown channel")?;
    let color = color.map(|c| c.trim().trim_start_matches('#').to_ascii_lowercase());
    if color.as_deref().is_some_and(|c| !valid_hex_color(c)) {
        return Err("channel colour must be six hex digits".into());
    }
    Ok(ServerEvent::ChannelColor { server: state.server.id, channel, color })
}

pub fn sensitive(state: &ServerState, perms: Permissions, channel: ChannelId, sensitive: bool) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_CHANNELS, "edit channels")?;
    if !state.server.channel(channel).ok_or("unknown channel")?.kind.holds_messages() {
        return Err("only text and forum channels can be age-restricted".into());
    }
    Ok(ServerEvent::ChannelSensitiveSet { server: state.server.id, channel, sensitive })
}

pub fn channel_access(state: &ServerState, perms: Permissions, channel: ChannelId, view: Vec<RoleId>, send: Vec<RoleId>) -> Act<ServerEvent> {
    if view.len() > MAX_ACCESS_ROLES || send.len() > MAX_ACCESS_ROLES {
        return Err(format!("pick at most {MAX_ACCESS_ROLES} roles"));
    }
    need(perms, Permissions::MANAGE_CHANNELS, "edit channels")?;
    if state.server.channel(channel).ok_or("unknown channel")?.kind == ChannelKind::Category {
        return Err("categories do not hold messages to lock".into());
    }
    if [&view, &send].into_iter().flatten().any(|r| !state.server.roles.iter().any(|known| known.id == *r && !known.is_everyone())) {
        return Err("that role no longer exists".into());
    }
    Ok(ServerEvent::ChannelAccessSet { server: state.server.id, channel, view, send })
}

pub fn voice_moderate(state: &ServerState, perms: Permissions, user: UserId, muted: bool, deafened: bool) -> Act<ServerEvent> {
    need(perms, Permissions::MUTE_MEMBERS, "server mute or deafen")?;
    if user == state.server.owner {
        return Err("the server owner cannot be muted or deafened".into());
    }
    Ok(ServerEvent::VoiceModerate { server: state.server.id, user, muted, deafened })
}

pub fn stage_speaker(state: &ServerState, perms: Permissions, me: UserId, channel: ChannelId, user: UserId, speaker: bool) -> Act<ServerEvent> {
    if !perms.can_manage_stage() {
        return Err("you need to manage channels or voice to choose stage speakers".into());
    }
    can_view(state, me, channel)?;
    if !state.server.channel(channel).is_some_and(|c| c.is_stage()) {
        return Err("that is not a stage channel".into());
    }
    if !state.server.is_member(user) {
        return Err("that person is not a member of this server".into());
    }
    Ok(ServerEvent::StageSet { server: state.server.id, channel, user, speaker, by: me })
}

pub fn raise_hand(state: &ServerState, me: UserId, channel: ChannelId, raised: bool) -> Act<ServerEvent> {
    if !state.server.channel(channel).is_some_and(|c| c.is_stage()) {
        return Err("hands go up in stage channels".into());
    }
    if raised && !state.server.in_audience(channel, me) {
        return Err("you already have the floor".into());
    }
    Ok(ServerEvent::HandRaise { server: state.server.id, channel, user: me, raised })
}

pub fn voice_status(state: &ServerState, perms: Permissions, me: UserId, channel: ChannelId, text: String) -> Act<ServerEvent> {
    if text.trim().chars().count() > MAX_VOICE_STATUS_CHARS {
        return Err(format!("keep the status to {MAX_VOICE_STATUS_CHARS} characters"));
    }
    if state.server.channel(channel).ok_or("unknown channel")?.kind != ChannelKind::Voice {
        return Err("only voice channels have a status".into());
    }
    let in_channel = state.voice_states.get(&me) == Some(&channel);
    if !perms.can_set_voice_status(in_channel) {
        return Err("join the channel to set its status".into());
    }
    Ok(ServerEvent::VoiceStatusSet { server: state.server.id, channel, text, by: me })
}

pub fn onboarding(state: &ServerState, perms: Permissions, onboarding: Option<Onboarding>) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_SERVER, "change the onboarding questions")?;
    let roles = &state.server.roles;
    let onboarding = onboarding
        .map(|o| o.tidied(|r| commy_core::onboarding::grantable(roles, r)))
        .filter(|o| !o.questions.is_empty());
    if onboarding.as_ref().is_some_and(|o| !o.fits()) {
        use commy_core::onboarding::{MAX_ROLE_REFS, MAX_TEXT_BYTES};
        return Err(format!(
            "keep the questions and answers under {MAX_TEXT_BYTES} characters in all, with at most {MAX_ROLE_REFS} roles across every answer"
        ));
    }
    Ok(ServerEvent::OnboardingSet { server: state.server.id, onboarding })
}

pub fn answer_onboarding(state: &ServerState, me: UserId, grant: Vec<RoleId>, revoke: Vec<RoleId>) -> Act<Vec<ServerEvent>> {
    if !grant.iter().chain(&revoke).all(|r| commy_core::onboarding::may_self_assign(&state.server, me, *r)) {
        return Err("this server's questions do not hand out that role".into());
    }
    let server = state.server.id;
    let revoked = revoke.into_iter().map(|role| ServerEvent::RoleUnassign { server, user: me, role });
    let granted = grant.into_iter().map(|role| ServerEvent::RoleAssign { server, user: me, role });
    Ok(revoked.chain(granted).collect())
}

pub fn automod(state: &ServerState, perms: Permissions, rules: AutoMod) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_SERVER, "change auto moderation")?;
    let rules = rules.tidied();
    if !rules.valid() {
        use commy_core::automod::{MAX_BLOCKED_TERMS, MAX_TERMS_BYTES, MAX_TERM_BYTES};
        return Err(format!(
            "keep it to {MAX_BLOCKED_TERMS} blocked words of up to {MAX_TERM_BYTES} characters each, {MAX_TERMS_BYTES} characters in all"
        ));
    }
    Ok(ServerEvent::AutoModSet { server: state.server.id, rules })
}

pub fn upload_limit(state: &ServerState, perms: Permissions, megabytes: Option<u32>, now: DateTime<Utc>) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_SERVER, "change the file size limit")?;
    if megabytes.is_some_and(|mb| !UPLOAD_LIMITS_MB.contains(&mb)) {
        return Err("pick a file size limit from the list".into());
    }
    Ok(ServerEvent::UploadLimitSet { server: state.server.id, megabytes, at: now.timestamp_millis() })
}

pub fn upload_fits(state: &ServerState, size: u64) -> Act<()> {
    match state.server.upload_limit_mb.filter(|_| !state.server.upload_fits(size)) {
        Some(mb) => Err(format!("this server allows files up to {}", commy_core::audit::size_words(mb))),
        None => Ok(()),
    }
}

pub fn tts_allowed(state: &ServerState, perms: Permissions, allowed: bool) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_SERVER, "turn text-to-speech on or off")?;
    Ok(ServerEvent::TtsAllowed { server: state.server.id, allowed })
}

pub fn activities(state: &ServerState, perms: Permissions, enabled: bool) -> Act<ServerEvent> {
    need(perms, Permissions::MANAGE_SERVER, "turn Activities on or off")?;
    Ok(ServerEvent::ActivitiesSet { server: state.server.id, enabled })
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_core::{Server, UserProfile};

    fn hangout() -> (ServerState, UserId, UserId) {
        let owner = UserId::new();
        let mut state = ServerState::new(Server::new("Hangout", owner));
        let member = UserProfile::new("friend");
        let id = member.id;
        state.apply(ServerEvent::MemberJoin { server: state.server.id, profile: member }).unwrap();
        (state, owner, id)
    }

    #[test]
    fn bans_last_a_listed_time_or_until_lifted() {
        let (mut state, owner, member) = hangout();
        let mine = state.server.permissions_for(owner);
        let now = Utc::now();
        let at = now.timestamp_millis();
        let day = ban(&state, mine, owner, member, Some(24), now).unwrap();
        assert_eq!(day, ServerEvent::MemberBanUntil { server: state.server.id, user: member, at, until: Some(at + 86_400_000) });
        assert!(ban(&state, mine, owner, member, Some(2), now).is_err());
        state.apply(day).unwrap();
        assert!(state.server.is_banned(member));
        let forever = ban(&state, mine, owner, member, None, now).unwrap();
        assert_eq!(forever, ServerEvent::MemberBanUntil { server: state.server.id, user: member, at, until: None }, "turning a timed ban into an open one");
        state.apply(forever).unwrap();
        assert!(matches!(ban(&state, mine, owner, member, None, now), Ok(ServerEvent::MemberBan { .. })));
    }

    #[test]
    fn managers_cap_file_sizes_and_switch_text_to_speech() {
        let (mut state, owner, member) = hangout();
        let (mine, theirs) = (state.server.permissions_for(owner), state.server.permissions_for(member));
        assert!(upload_limit(&state, theirs, Some(25), Utc::now()).is_err());
        assert!(upload_limit(&state, mine, Some(30), Utc::now()).is_err());
        state.apply(upload_limit(&state, mine, Some(25), Utc::now()).unwrap()).unwrap();
        assert!(upload_fits(&state, 25 * 1024 * 1024).is_ok());
        assert_eq!(upload_fits(&state, 25 * 1024 * 1024 + 1).unwrap_err(), "this server allows files up to 25 MB");
        assert!(tts_allowed(&state, theirs, false).is_err());
        assert!(state.server.speaks_aloud(state.server.permissions_for(member)));
        state.apply(tts_allowed(&state, mine, false).unwrap()).unwrap();
        assert!(!state.server.speaks_aloud(state.server.permissions_for(member)));
        assert!(!state.server.speaks_aloud(state.server.permissions_for(owner)));
    }

    #[test]
    fn nobody_removes_the_owner_or_themselves() {
        let (state, owner, member) = hangout();
        let mine = state.server.permissions_for(owner);
        let theirs = state.server.permissions_for(member);
        assert_eq!(kick(&state, mine, owner).unwrap_err(), "the owner cannot be kicked");
        assert!(matches!(kick(&state, mine, member), Ok(ServerEvent::MemberLeave { user, .. }) if user == member));
        assert!(kick(&state, theirs, owner).is_err());
        assert!(ban(&state, mine, owner, owner, None, Utc::now()).is_err());
        assert!(ban(&state, theirs, member, owner, None, Utc::now()).is_err());
        assert!(matches!(ban(&state, mine, owner, member, None, Utc::now()), Ok(ServerEvent::MemberBan { .. })));
        assert!(unban(&state, theirs, member).is_err());
    }

    #[test]
    fn managers_tag_the_games_a_server_features() {
        let (state, owner, member) = hangout();
        let (mine, theirs) = (state.server.permissions_for(owner), state.server.permissions_for(member));
        let tags = vec!["  Portal   2 ".to_string(), "Celeste".to_string()];
        let meta = vec![
            GameTagMeta { name: "Portal 2".into(), igdb_id: 72, cover: Some("co1rs4".into()) },
            GameTagMeta { name: "Gone".into(), igdb_id: 9, cover: None },
        ];
        assert!(game_tags(&state, theirs, &tags, &meta).is_err());
        let Ok(ServerEvent::GameTagsSet { tags, meta, .. }) = game_tags(&state, mine, &tags, &meta) else { panic!("expected game tags") };
        assert_eq!(tags, ["Portal 2", "Celeste"]);
        assert_eq!(meta.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Portal 2"]);
        let too_many: Vec<String> = (0..=MAX_GAME_TAGS).map(|i| format!("Game {i}")).collect();
        assert_eq!(game_tags(&state, mine, &too_many, &[]).unwrap_err(), format!("pick at most {MAX_GAME_TAGS} games"));
        let too_long = vec!["x".repeat(MAX_GAME_TAG_CHARS + 1)];
        assert_eq!(game_tags(&state, mine, &too_long, &[]).unwrap_err(), format!("keep each game name to {MAX_GAME_TAG_CHARS} characters"));
        let searched = vec!["Final Fantasy XII: The Zodiac Age".to_string()];
        assert!(game_tags(&state, mine, &searched, &[]).is_ok());
    }

    #[test]
    fn moves_take_someone_in_voice_to_a_room_they_can_join() {
        let (mut state, owner, member) = hangout();
        let sid = state.server.id;
        let room = |name: &str| state.server.channels.iter().find(|c| c.name == name).unwrap().id;
        let (general, afk, text) = (room("General"), room("AFK"), room("general"));
        let mine = state.server.permissions_for(owner);
        assert_eq!(move_voice(&state, mine, owner, member, Some(afk)).unwrap_err(), "that member is not in voice here");
        state.apply(ServerEvent::VoiceState { user: member, channel: Some(general), muted: false, deafened: false, since: None }).unwrap();
        assert!(matches!(
            move_voice(&state, mine, owner, member, Some(afk)),
            Ok(ServerEvent::VoiceMove { user, channel: Some(to), .. }) if user == member && to == afk
        ));
        assert!(matches!(move_voice(&state, mine, owner, member, None), Ok(ServerEvent::VoiceMove { channel: None, .. })));
        assert_eq!(move_voice(&state, mine, owner, member, Some(general)).unwrap_err(), "they are already in that channel");
        assert_eq!(move_voice(&state, mine, owner, member, Some(text)).unwrap_err(), "that is not a voice channel");
        assert!(move_voice(&state, state.server.permissions_for(member), member, owner, Some(afk)).is_err());
        assert!(move_voice(&state, Permissions::MOVE_MEMBERS, member, member, Some(afk)).is_err(), "nobody moves themselves");
        assert!(move_voice(&state, Permissions::default_member(), UserId::new(), member, Some(afk)).is_err());
        state.apply(ServerEvent::ChannelLimit { server: sid, channel: afk, user_limit: 1 }).unwrap();
        state.apply(ServerEvent::VoiceState { user: owner, channel: Some(afk), muted: false, deafened: false, since: None }).unwrap();
        assert_eq!(move_voice(&state, mine, owner, member, Some(afk)).unwrap_err(), "that voice channel is full");
    }

    #[test]
    fn timeouts_last_up_to_four_weeks() {
        let (state, owner, member) = hangout();
        let perms = state.server.permissions_for(owner);
        let now = Utc::now();
        let Ok(ServerEvent::MemberTimeout { until, by, .. }) = timeout(&state, perms, owner, member, Some(60), now) else { panic!() };
        assert_eq!((until, by), (Some(now + Duration::seconds(60)), owner));
        assert!(timeout(&state, perms, owner, member, Some(0), now).is_err());
        assert!(timeout(&state, perms, owner, member, Some(MAX_TIMEOUT_SECS as u32 + 1), now).is_err());
        assert!(matches!(timeout(&state, perms, owner, member, None, now), Ok(ServerEvent::MemberTimeout { until: None, .. })));
        assert!(timeout(&state, perms, owner, UserId::new(), Some(60), now).is_err());
        assert!(timeout(&state, state.server.permissions_for(member), member, owner, Some(60), now).is_err());
    }

    #[test]
    fn people_rename_themselves_and_managers_rename_others() {
        let (state, owner, member) = hangout();
        let theirs = state.server.permissions_for(member);
        assert!(matches!(nickname(&state, theirs, member, member, Some(" Pal ")), Ok(ServerEvent::MemberNickname { nickname: Some(n), .. }) if n == "Pal"));
        assert!(nickname(&state, theirs, member, owner, Some("Boss")).is_err());
        assert!(nickname(&state, state.server.permissions_for(owner), owner, member, None).is_ok());
        assert!(nickname(&state, theirs, member, member, Some(&"x".repeat(MAX_NICKNAME_CHARS + 1))).is_err());
    }

    #[test]
    fn deleting_or_handing_over_needs_the_owner_and_the_exact_name() {
        let (state, owner, member) = hangout();
        assert!(delete(&state, member, "Hangout").is_err());
        assert!(delete(&state, owner, "hangout").is_err());
        assert!(matches!(delete(&state, owner, " Hangout "), Ok(ServerEvent::ServerDelete { .. })));
        assert!(transfer(&state, owner, owner, "Hangout").is_err());
        assert!(transfer(&state, owner, UserId::new(), "Hangout").is_err());
        assert!(transfer(&state, owner, member, "Hang").is_err());
        assert!(matches!(transfer(&state, owner, member, "Hangout"), Ok(ServerEvent::OwnerTransfer { user, .. }) if user == member));
    }

    #[test]
    fn server_settings_check_their_bounds() {
        let (state, owner, member) = hangout();
        let perms = state.server.permissions_for(owner);
        assert!(matches!(rules(&state, perms, Some("  ")), Ok(ServerEvent::RulesSet { rules: None, .. })));
        assert!(rules(&state, state.server.permissions_for(member), Some("Be kind")).is_err());
        assert!(afk_timeout(&state, perms, Some(7)).is_err());
        assert!(matches!(afk_timeout(&state, perms, Some(0)), Ok(ServerEvent::AfkTimeoutSet { minutes: None, .. })));
        let text = state.server.channels.iter().find(|c| c.kind == ChannelKind::Text).unwrap().id;
        let voice = state.server.channels.iter().find(|c| c.kind == ChannelKind::Voice).unwrap().id;
        assert!(channel_limit(&state, perms, voice, MAX_USER_LIMIT + 1).is_err());
        assert!(slow_mode(&state, perms, text, MAX_SLOW_MODE + 1).is_err());
        assert!(matches!(channel_color(&state, perms, text, Some("#FF4D4D")), Ok(ServerEvent::ChannelColor { color: Some(c), .. }) if c == "ff4d4d"));
        assert!(channel_color(&state, perms, text, Some("red")).is_err());
        assert!(sensitive(&state, perms, voice, true).is_err());
        assert!(sensitive(&state, perms, text, true).is_ok());
        assert!(channel_access(&state, perms, text, vec![RoleId::new()], vec![]).is_err());
        assert!(channel_access(&state, perms, text, vec![], vec![]).is_ok());
    }

    #[test]
    fn voice_moderation_spares_the_owner_and_stage_rules_hold() {
        let (mut state, owner, member) = hangout();
        let sid = state.server.id;
        let mine = state.server.permissions_for(owner);
        let theirs = state.server.permissions_for(member);
        assert!(matches!(voice_moderate(&state, mine, member, true, false), Ok(ServerEvent::VoiceModerate { muted: true, .. })));
        assert_eq!(voice_moderate(&state, mine, owner, true, true).unwrap_err(), "the server owner cannot be muted or deafened");
        assert!(voice_moderate(&state, theirs, member, true, false).is_err());
        let stage = commy_core::Channel::new("Town hall", ChannelKind::Stage, 20);
        let (stage_id, general) = (stage.id, state.server.channels.iter().find(|c| c.name == "General").unwrap().id);
        state.server.channels.push(stage);
        assert!(matches!(stage_speaker(&state, mine, owner, stage_id, member, true), Ok(ServerEvent::StageSet { speaker: true, .. })));
        assert_eq!(stage_speaker(&state, mine, owner, general, member, true).unwrap_err(), "that is not a stage channel");
        assert!(stage_speaker(&state, theirs, member, stage_id, member, true).is_err());
        assert_eq!(stage_speaker(&state, mine, owner, stage_id, UserId::new(), true).unwrap_err(), "that person is not a member of this server");
        assert!(raise_hand(&state, member, stage_id, true).is_ok());
        assert_eq!(raise_hand(&state, owner, stage_id, true).unwrap_err(), "you already have the floor");
        assert_eq!(raise_hand(&state, member, general, true).unwrap_err(), "hands go up in stage channels");
        assert_eq!(voice_status(&state, theirs, member, general, "hi".into()).unwrap_err(), "join the channel to set its status");
        state.apply(ServerEvent::VoiceState { user: member, channel: Some(general), muted: false, deafened: false, since: None }).unwrap();
        assert!(matches!(voice_status(&state, theirs, member, general, "hi".into()), Ok(ServerEvent::VoiceStatusSet { server, .. }) if server == sid));
        assert!(voice_status(&state, theirs, member, general, "x".repeat(MAX_VOICE_STATUS_CHARS + 1)).is_err());
        assert_eq!(voice_status(&state, mine, owner, stage_id, "hi".into()).unwrap_err(), "only voice channels have a status");
    }

    #[test]
    fn server_managers_set_onboarding_automod_and_activities() {
        let (state, owner, member) = hangout();
        let (mine, theirs) = (state.server.permissions_for(owner), state.server.permissions_for(member));
        assert!(matches!(onboarding(&state, mine, None), Ok(ServerEvent::OnboardingSet { onboarding: None, .. })));
        assert!(onboarding(&state, theirs, None).is_err());
        assert!(matches!(automod(&state, mine, AutoMod::default()), Ok(ServerEvent::AutoModSet { .. })));
        assert!(automod(&state, theirs, AutoMod::default()).is_err());
        assert!(matches!(activities(&state, mine, false), Ok(ServerEvent::ActivitiesSet { enabled: false, .. })));
        assert_eq!(activities(&state, theirs, true).unwrap_err(), "you do not have permission to turn Activities on or off");
        assert_eq!(answer_onboarding(&state, member, vec![RoleId::new()], vec![]).unwrap_err(), "this server's questions do not hand out that role");
        assert_eq!(answer_onboarding(&state, member, vec![], vec![]).unwrap(), vec![]);
    }
}
