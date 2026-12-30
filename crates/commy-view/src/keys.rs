use commy_core::bot_keys;
use commy_core::channel_key::{self, ChannelSecret, DriveField, KeyId, KeyScope, Keyring};
use commy_core::day_keys::{self, DayKeyring};
use commy_core::day_chain;
use commy_core::ids::DriveId;
use commy_core::search_keys::{GameDbKey, GifKey};
use commy_core::{Attachment, ChannelId, Identity, Message, MessageId, Permissions, ServerEvent, ServerState, UserId};
use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

pub const KEY_PENDING: &str = "this channel's key has not reached you yet; try again in a moment";

pub const SENT_PRIVATELY: &str = "this message was sent privately, so it can only be edited while the group is private";

pub type OpenedBody = (String, Vec<Attachment>);
pub type OpenPrivate = fn(&ServerState, &Message) -> Option<OpenedBody>;
pub type SealPrivate = fn(&ServerState, &Message, &str, &[Attachment]) -> Option<Result<String, String>>;

#[derive(Debug, Clone, Copy)]
pub struct PrivateGroups {
    pub open: OpenPrivate,
    pub seal: SealPrivate,
}

static PRIVATE_GROUPS: RwLock<Option<PrivateGroups>> = RwLock::new(None);

pub fn set_private_groups(hooks: Option<PrivateGroups>) {
    if let Ok(mut held) = PRIVATE_GROUPS.write() {
        *held = hooks;
    }
}

fn private_groups() -> Option<PrivateGroups> {
    *PRIVATE_GROUPS.read().ok()?
}

fn open_private(state: &ServerState, message: &Message) -> Option<Message> {
    let (content, attachments) = (private_groups()?.open)(state, message)?;
    Some(Message { content, attachments, ..message.clone() })
}

fn seal_private(state: &ServerState, message: &Message, content: &str, attachments: &[Attachment]) -> Option<Result<String, String>> {
    if !state.server.group {
        return None;
    }
    (private_groups()?.seal)(state, message, content, attachments)
}

#[derive(Debug, Default)]
pub struct KeyHolder {
    me: Option<(UserId, Identity)>,
    rings: Mutex<HashMap<ChannelId, Keyring>>,
}

impl KeyHolder {
    pub fn new(me: Option<(UserId, Identity)>) -> Self {
        Self { me, rings: Mutex::default() }
    }

    pub fn as_user(me: UserId, identity: Identity) -> Self {
        Self { me: Some((me, identity)), rings: Mutex::default() }
    }

    pub fn user(&self) -> Option<UserId> {
        self.me.as_ref().map(|(me, _)| *me)
    }

    fn with_ring<T>(&self, state: &ServerState, channel: ChannelId, use_ring: impl FnOnce(&Keyring) -> T) -> Option<T> {
        let (me, identity) = self.me.as_ref()?;
        let mut rings = self.rings.lock().unwrap();
        let ring = rings.entry(channel).or_insert_with(|| Keyring::unlock(state, channel, *me, identity));
        Some(use_ring(ring))
    }

    pub fn open(&self, state: &ServerState, message: &Message) -> Option<Message> {
        if !channel_key::is_sealed(&message.content) {
            return Some(message.clone());
        }
        let mut opened = match channel_key::is_private_body(&message.content) {
            true => open_private(state, message)?,
            false => self.with_ring(state, message.channel, |ring| channel_key::read_message(state.server.id, message, ring))??,
        };
        let perms = state.server.permissions_for(opened.author);
        if !perms.allows(Permissions::ATTACH_FILES) {
            opened.attachments.retain(|a| !a.is_plain_file());
        }
        if !perms.allows(Permissions::SEND_VOICE_MESSAGES) {
            opened.attachments.retain(|a| !a.is_voice_message());
        }
        Some(opened)
    }

    pub fn hold(&self, state: &ServerState, message: &Message) -> Option<commy_core::Hold> {
        match self.open(state, message) {
            Some(opened) => state.automod().hold(&state.server, state.messages(message.channel), &opened),
            None => state.hold(message),
        }
    }

    pub fn open_server_text(&self, state: &ServerState, purpose: &str, text: &str) -> Option<String> {
        if !channel_key::is_sealed(text) {
            return Some(text.to_string());
        }
        let (me, identity) = self.me.as_ref()?;
        let ring = Keyring::unlock_community(state, *me, identity);
        channel_key::read_server_text(state.server.id, purpose, text, &ring)
    }

    pub fn opened_search_keys(&self, state: &ServerState) -> (Option<GifKey>, Option<GameDbKey>) {
        let gifs = state.server.gif_key.clone().and_then(|g| {
            let key = self.open_server_text(state, commy_core::search_keys::GIF_KEY_PURPOSE, &g.key)?;
            Some(GifKey { key, ..g })
        });
        let games = state.server.game_db.clone().and_then(|g| {
            let client_secret = self.open_server_text(state, commy_core::search_keys::GAME_DB_SECRET_PURPOSE, &g.client_secret)?;
            Some(GameDbKey { client_secret, ..g })
        });
        (gifs, games)
    }

    pub fn open_label(&self, state: &ServerState, channel: ChannelId, root: MessageId, label: &str) -> Option<String> {
        if !channel_key::is_sealed(label) {
            return Some(label.to_string());
        }
        self.with_ring(state, channel, |ring| channel_key::read_label(state.server.id, channel, root, label, ring))?
    }

    pub fn key_ready(&self, state: &ServerState, channel: ChannelId) -> bool {
        let private = state.server.channel(channel).is_some_and(|c| c.is_private());
        !private || self.with_ring(state, channel, |ring| ring.sending_key(state, channel).is_some()).unwrap_or(false)
    }
}

fn is_private(state: &ServerState, channel: ChannelId) -> bool {
    state.server.channel(channel).is_some_and(|c| c.is_private())
}

impl KeyHolder {
    fn ring(&self, state: &ServerState, channel: ChannelId) -> Result<Keyring, String> {
        let (me, identity) = self.me.as_ref().ok_or("your identity is not ready yet")?;
        Ok(Keyring::unlock(state, channel, *me, identity))
    }

    pub fn seal_search_keys(&self, state: &ServerState, event: ServerEvent) -> ServerEvent {
        let Some((me, identity)) = self.me.as_ref() else { return event };
        let ring = Keyring::unlock_community(state, *me, identity);
        let Some((key, secret)) = ring.newest_in(state, KeyScope::Community) else { return event };
        let server = state.server.id;
        let seal = |purpose: &str, text: &str| channel_key::seal_server_text(server, purpose, text, key, secret);
        match event {
            ServerEvent::GifKeySet { server, gifs } => ServerEvent::GifKeySet {
                server,
                gifs: gifs.map(|g| GifKey { key: seal(commy_core::search_keys::GIF_KEY_PURPOSE, &g.key), ..g }),
            },
            ServerEvent::GameDbSet { server, games } => ServerEvent::GameDbSet {
                server,
                games: games.map(|g| GameDbKey { client_secret: seal(commy_core::search_keys::GAME_DB_SECRET_PURPOSE, &g.client_secret), ..g }),
            },
            other => other,
        }
    }

    pub fn open_drive_text(&self, state: &ServerState, channel: ChannelId, item: DriveId, field: DriveField, text: &str) -> Option<String> {
        if !channel_key::is_sealed(text) {
            return Some(text.to_string());
        }
        self.with_ring(state, channel, |ring| channel_key::read_drive_text(state.server.id, channel, item, field, text, ring))?
    }

    pub fn seal_drive(&self, state: &ServerState, event: ServerEvent) -> Result<ServerEvent, String> {
        let (channel, item) = match &event {
            ServerEvent::DriveAdd { item, .. } => (item.channel, item.id),
            ServerEvent::DriveEdit { item, .. } => match commy_core::drive::find(&state.server.drive, *item) {
                Some(known) => (known.channel, *item),
                None => return Ok(event),
            },
            _ => return Ok(event),
        };
        if !is_private(state, channel) {
            return Ok(event);
        }
        let ring = self.ring(state, channel)?;
        let (key, secret) = ring.sending_key(state, channel).ok_or(KEY_PENDING)?;
        let seal = |field: DriveField, text: &str| channel_key::seal_drive_text(state.server.id, channel, item, field, text, key, secret);
        Ok(match event {
            ServerEvent::DriveAdd { server, mut item } => {
                item.name = seal(DriveField::Name, &item.name);
                if let Some(file) = item.file.as_mut() {
                    file.mime = seal(DriveField::Mime, &file.mime);
                }
                ServerEvent::DriveAdd { server, item }
            }
            ServerEvent::DriveEdit { server, item, name, parent } => ServerEvent::DriveEdit { server, item, name: seal(DriveField::Name, &name), parent },
            other => other,
        })
    }

    pub fn seal_labels(&self, state: &ServerState, event: ServerEvent) -> Result<ServerEvent, String> {
        let (channel, root) = match &event {
            ServerEvent::ThreadSet { channel, root, name: Some(_), .. } => (*channel, *root),
            ServerEvent::ForumPost { channel, message, .. } => (*channel, *message),
            _ => return Ok(event),
        };
        if !is_private(state, channel) {
            return Ok(event);
        }
        let ring = self.ring(state, channel)?;
        let (key, secret) = ring.sending_key(state, channel).ok_or(KEY_PENDING)?;
        let seal = |label: &str| channel_key::seal_label(state.server.id, channel, root, label, key, secret);
        Ok(match event {
            ServerEvent::ThreadSet { server, channel, root, name, archived, locked, by } => {
                ServerEvent::ThreadSet { server, channel, root, name: name.map(|n| seal(&n)), archived, locked, by }
            }
            ServerEvent::ForumPost { server, channel, message, title, tags, by } => {
                ServerEvent::ForumPost { server, channel, message, title: seal(&title), tags, by }
            }
            other => other,
        })
    }

    pub fn seal_outgoing(&self, state: &ServerState, message: &mut Message) -> Result<(), String> {
        if let Some(sealed) = seal_private(state, message, &message.content, &message.attachments) {
            message.content = sealed?;
            message.attachments.clear();
            return Ok(());
        }
        if !is_private(state, message.channel) {
            return Ok(());
        }
        let ring = self.ring(state, message.channel)?;
        let (key, secret) = ring.sending_key(state, message.channel).ok_or(KEY_PENDING)?;
        channel_key::seal_message(state.server.id, message, key, secret);
        Ok(())
    }

    pub fn seal_edit(&self, state: &ServerState, original: &Message, content: String) -> Result<String, String> {
        if channel_key::is_private_body(&original.content) {
            let attachments = open_private(state, original).ok_or(KEY_PENDING)?.attachments;
            return seal_private(state, original, &content, &attachments).unwrap_or(Err(SENT_PRIVATELY.into()));
        }
        if let Some(sealed) = seal_private(state, original, &content, &original.attachments) {
            return sealed;
        }
        let sealed_before = channel_key::is_sealed(&original.content);
        if !sealed_before && !is_private(state, original.channel) {
            return Ok(content);
        }
        let ring = self.ring(state, original.channel)?;
        let attachments: Vec<Attachment> = if sealed_before {
            channel_key::read_message(state.server.id, original, &ring).ok_or(KEY_PENDING)?.attachments
        } else {
            original.attachments.clone()
        };
        let (key, secret) = ring.sending_key(state, original.channel).ok_or(KEY_PENDING)?;
        Ok(channel_key::seal_body(state.server.id, original, &content, &attachments, key, secret))
    }

    pub fn key_events(&self, state: &ServerState, channel: ChannelId) -> Vec<ServerEvent> {
        self.scope_events(state, KeyScope::Channel(channel))
    }

    pub fn scope_events(&self, state: &ServerState, scope: KeyScope) -> Vec<ServerEvent> {
        let Some((me, identity)) = &self.me else { return Vec::new() };
        let mut ring = Keyring::unlock_scope(state, scope, *me, identity);
        let now = chrono::Utc::now().timestamp_millis();
        let mut events = match task_for(state, scope, *me, &ring, now) {
            Some(task) => ring.task_events(state, scope, task, now),
            None => Vec::new(),
        };
        if scope == KeyScope::Community && events.is_empty() {
            events = self.day_events(state, now);
        }
        events
    }

    pub fn day_ring(&self, state: &ServerState) -> DayKeyring {
        match &self.me {
            Some((me, identity)) => DayKeyring::unlock(state, *me, identity),
            None => DayKeyring::default(),
        }
    }

    fn day_work(&self, state: &ServerState, now_ms: i64) -> Option<DayWork> {
        let (me, _) = self.me.as_ref()?;
        if let Some(ready) = day_chain::ready_event(&state.server, *me) {
            return Some(DayWork::Say(ready));
        }
        if let Some(switch) = day_chain::auto_switch_event(&state.server, *me, now_ms) {
            return Some(DayWork::Say(switch));
        }
        let ring = self.day_ring(state);
        day_keys::day_key_task(state, *me, &ring, now_ms).map(|task| DayWork::Keys(ring, task))
    }

    pub fn day_events(&self, state: &ServerState, now_ms: i64) -> Vec<ServerEvent> {
        match self.day_work(state, now_ms) {
            Some(DayWork::Say(event)) => vec![event],
            Some(DayWork::Keys(mut ring, task)) => ring.task_events(state, task, now_ms),
            None => Vec::new(),
        }
    }

    pub fn bot_keys_owed(&self, state: &ServerState, lanes: &impl bot_keys::LaneSecrets) -> bool {
        let Some((me, identity)) = &self.me else { return false };
        if !bot_keys::has_limited_bots(&state.server) {
            return false;
        }
        let ring = Keyring::unlock_community(state, *me, identity);
        !bot_keys::owed(state, *me, &ring, &self.day_ring(state), lanes, chrono::Utc::now().timestamp_millis()).is_empty()
    }

    pub fn bot_key_events(&self, state: &ServerState, lanes: &impl bot_keys::LaneSecrets) -> Vec<ServerEvent> {
        let Some((me, identity)) = &self.me else { return Vec::new() };
        if !bot_keys::has_limited_bots(&state.server) {
            return Vec::new();
        }
        let ring = Keyring::unlock_community(state, *me, identity);
        bot_keys::bot_key_events(state, *me, &ring, &self.day_ring(state), lanes, chrono::Utc::now().timestamp_millis())
    }

    pub fn arrival_keys(&self, state: &ServerState, bot: UserId, lanes: &impl bot_keys::LaneSecrets) -> Vec<bot_keys::Owed> {
        let Some((me, identity)) = &self.me else { return Vec::new() };
        let ring = Keyring::unlock_community(state, *me, identity);
        bot_keys::keys_for_arrival(state, bot, &ring, &self.day_ring(state), lanes, chrono::Utc::now().timestamp_millis())
    }

    pub fn rotation_events(&self, state: &ServerState, scope: KeyScope) -> Vec<ServerEvent> {
        let Some((me, identity)) = &self.me else { return Vec::new() };
        let mut ring = Keyring::unlock_scope(state, scope, *me, identity);
        let heads = match scope {
            KeyScope::Community => state.community_keys().heads(),
            KeyScope::Channel(channel) => state.channel_keys(channel).map(|keys| keys.heads()).unwrap_or_default(),
        };
        let links: Vec<_> = heads.into_iter().filter(|key| ring.holds(*key)).collect();
        if links.is_empty() {
            return Vec::new();
        }
        ring.task_events(state, scope, channel_key::KeyTask::Rotate { links }, chrono::Utc::now().timestamp_millis())
    }

    pub fn channels_with_work(&self, state: &ServerState) -> Vec<ChannelId> {
        self.scopes_with_work(state)
            .into_iter()
            .filter_map(|scope| match scope {
                KeyScope::Channel(channel) => Some(channel),
                KeyScope::Community => None,
            })
            .collect()
    }

    pub fn scopes_with_work(&self, state: &ServerState) -> Vec<KeyScope> {
        let Some((me, identity)) = &self.me else { return Vec::new() };
        let private = state.server.channels.iter().filter(|c| c.is_private()).map(|c| KeyScope::Channel(c.id));
        std::iter::once(KeyScope::Community)
            .chain(private)
            .filter(|scope| {
                let ring = Keyring::unlock_scope(state, *scope, *me, identity);
                let now = chrono::Utc::now().timestamp_millis();
                let days = *scope == KeyScope::Community && self.day_work(state, now).is_some();
                days || task_for(state, *scope, *me, &ring, now).is_some()
            })
            .collect()
    }

    pub fn community_ring(&self, state: &ServerState, invited: Option<(KeyId, ChannelSecret)>) -> Option<Keyring> {
        let (me, identity) = self.me.as_ref()?;
        let mut ring = Keyring::unlock_community(state, *me, identity);
        if let Some((id, secret)) = invited {
            ring.admit(state, KeyScope::Community, id, secret);
        }
        Some(ring)
    }

    pub fn invite_key(&self, state: &ServerState, given: Option<(KeyId, ChannelSecret)>) -> Option<(KeyId, ChannelSecret)> {
        let ring = self.community_ring(state, given)?;
        ring.newest_in(state, KeyScope::Community).map(|(id, secret)| (id, secret.clone()))
    }
}

pub fn key_records_missing(state: &ServerState, handed_key: bool) -> bool {
    handed_key && state.community_keys().heads().is_empty()
}

enum DayWork {
    Say(ServerEvent),
    Keys(DayKeyring, day_keys::DayTask),
}

fn task_for(state: &ServerState, scope: KeyScope, me: UserId, ring: &Keyring, now: i64) -> Option<channel_key::KeyTask> {
    match scope {
        KeyScope::Channel(channel) => channel_key::key_task(state, channel, me, ring),
        KeyScope::Community => channel_key::community_key_task_at(state, me, ring, now),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commy_core::{Identity, Server, UserProfile};

    static TEST_GROUP: std::sync::OnceLock<commy_core::ServerId> = std::sync::OnceLock::new();

    fn test_open(state: &ServerState, message: &Message) -> Option<(String, Vec<Attachment>)> {
        if Some(&state.server.id) != TEST_GROUP.get() {
            return None;
        }
        let bytes = channel_key::private_body(&message.content)?;
        Some((String::from_utf8(bytes).ok()?, Vec::new()))
    }

    fn test_seal(state: &ServerState, _message: &Message, content: &str, _attachments: &[Attachment]) -> Option<Result<String, String>> {
        (Some(&state.server.id) == TEST_GROUP.get()).then(|| Ok(channel_key::wrap_private_body(content.as_bytes())))
    }

    #[test]
    fn an_invite_carries_the_newest_key_this_person_holds_or_was_given() {
        let identity = Identity::generate();
        let mut me = UserProfile::new("owner");
        me.identity = Some(identity.public());
        let mut state = ServerState::new(Server::new("Hangout", me.id));
        let owner = me.id;
        state.profiles.insert(owner, me);
        let holder = KeyHolder::as_user(owner, identity);
        let handed = (KeyId::random(), ChannelSecret::random());
        assert!(holder.invite_key(&state, Some(handed)).is_none(), "a server whose key records are missing has nothing to hand on");
        for event in holder.scope_events(&mut state, KeyScope::Community) {
            state.apply(event).unwrap();
        }
        let (newest, secret) = holder.invite_key(&state, None).unwrap();
        assert_eq!(Some(newest), state.community_keys().newest().map(|record| record.id));
        let stranger = KeyHolder::as_user(UserId::new(), Identity::generate());
        assert!(stranger.invite_key(&state, None).is_none());
        assert_eq!(stranger.invite_key(&state, Some((newest, secret))).map(|(id, _)| id), Some(newest));
        assert!(stranger.invite_key(&state, Some((KeyId::random(), ChannelSecret::random()))).is_none(), "an old key opens nothing new");
    }

    #[test]
    fn a_private_group_seals_and_opens_through_the_app_hooks() {
        let identity = Identity::generate();
        let mut profile = UserProfile::new("owner");
        profile.identity = Some(identity.public());
        let owner = profile.id;
        let mut state = ServerState::new(Server::group(owner));
        state.profiles.insert(owner, profile);
        TEST_GROUP.set(state.server.id).unwrap();
        set_private_groups(Some(PrivateGroups { open: test_open, seal: test_seal }));
        let keys = KeyHolder::as_user(owner, identity);
        let channel = state.server.channels[0].id;
        let mut message = Message::new(channel, owner, "just us");
        keys.seal_outgoing(&state, &mut message).unwrap();
        assert!(channel_key::is_private_body(&message.content));
        assert_eq!(keys.open(&state, &message).unwrap().content, "just us");
        let edited = keys.seal_edit(&state, &message, "just us two".into()).unwrap();
        assert!(channel_key::is_private_body(&edited));

        let plain = ServerState::new(Server::new("s", owner));
        let mut elsewhere = Message::new(plain.server.channels[0].id, owner, "hello");
        keys.seal_outgoing(&plain, &mut elsewhere).unwrap();
        assert_eq!(elsewhere.content, "hello");
    }

    struct Lanes;

    impl bot_keys::LaneSecrets for Lanes {
        fn lane(&self, epoch: &ChannelSecret, lane: Option<ChannelId>) -> [u8; 32] {
            let mut out = *epoch.bytes();
            out[0] ^= u8::from(lane.is_some());
            out
        }

        fn day_lane(&self, addressing: &ChannelSecret, _: ChannelId) -> [u8; 32] {
            *addressing.bytes()
        }

        fn day_entry(&self, step: &commy_core::day_chain::DayStep, _: ChannelId) -> [u8; 32] {
            *step.key_bytes()
        }
    }

    #[test]
    fn a_member_hands_a_limited_bot_its_channel_keys_and_then_has_nothing_left_to_do() {
        let identity = Identity::generate();
        let mut profile = UserProfile::new("owner");
        profile.identity = Some(identity.public());
        let owner = profile.id;
        let mut state = ServerState::new(Server::new("s", owner));
        state.profiles.insert(owner, profile);
        let general = state.server.channels[0].id;
        let server = state.server.id;
        let holder = KeyHolder::as_user(owner, identity);
        let settle = |state: &mut ServerState| {
            for _ in 0..8 {
                for event in holder.scope_events(state, KeyScope::Community) {
                    state.apply(event).unwrap();
                }
            }
        };
        settle(&mut state);
        assert!(!holder.bot_keys_owed(&state, &Lanes) && holder.bot_key_events(&state, &Lanes).is_empty(), "no limited bot, no work");

        let bot_identity = Identity::generate();
        let mut bot = UserProfile::new("orbit");
        bot.identity = Some(bot_identity.public());
        let scope = commy_core::bot_scope::BotScope { channels: vec![general], role: None };
        state.apply(ServerEvent::BotScopeSet { server, bot: bot.id, scope: Some(scope) }).unwrap();
        let arriving = holder.arrival_keys(&state, bot.id, &Lanes);
        assert_eq!(arriving.iter().map(|owed| owed.lane).collect::<Vec<_>>(), vec![None, Some(general), Some(general)], "the settings lane, the channel, and the channel's days");
        assert!(holder.arrival_keys(&state, owner, &Lanes).is_empty());
        state.apply(ServerEvent::MemberJoin { server, profile: bot.clone() }).unwrap();
        settle(&mut state);
        assert!(state.community_keys().grant_for(bot.id).is_none() && state.day_chain().grant_for(bot.id).is_none());

        assert!(holder.bot_keys_owed(&state, &Lanes));
        let grants = holder.bot_key_events(&state, &Lanes);
        assert_eq!(grants.len(), 3);
        for event in grants {
            state.apply(event).unwrap();
        }
        assert!(!holder.bot_keys_owed(&state, &Lanes) && holder.bot_key_events(&state, &Lanes).is_empty());
        let held = state.bot_keys().get(bot.id, Some(general), false).unwrap();
        assert_eq!(held.open(server, bot.id, Some(general), &bot_identity).map(|keys| keys.stream), arriving.get(1).map(|owed| owed.keys.stream));
        assert!(!KeyHolder::new(None).bot_keys_owed(&state, &Lanes));
    }

    #[test]
    fn an_owner_can_move_the_community_to_a_fresh_key_on_demand() {
        let identity = Identity::generate();
        let mut profile = UserProfile::new("owner");
        profile.identity = Some(identity.public());
        let owner = profile.id;
        let mut state = ServerState::new(Server::new("s", owner));
        state.profiles.insert(owner, profile);
        let holder = KeyHolder::as_user(owner, identity);
        assert!(holder.rotation_events(&state, KeyScope::Community).is_empty(), "nothing to move on from yet");
        for event in holder.scope_events(&state, KeyScope::Community) {
            state.apply(event).unwrap();
        }
        let first = state.community_keys().newest().unwrap().id;
        for event in holder.rotation_events(&state, KeyScope::Community) {
            state.apply(event).unwrap();
        }
        let second = state.community_keys().newest().unwrap().id;
        assert_ne!(first, second);
        assert!(holder.community_ring(&state, None).unwrap().holds(second));
        assert!(KeyHolder::default().rotation_events(&state, KeyScope::Community).is_empty());
    }

    #[test]
    fn a_device_handed_the_server_key_waits_for_the_key_records_before_any_key_work() {
        use commy_core::test_support::{fixture, identity_for};
        let (mut state, _, owner) = fixture();
        let holder = KeyHolder::as_user(owner, identity_for(owner));
        let first: Vec<ServerEvent> = holder.scope_events(&state, KeyScope::Community);
        for event in &first {
            state.apply(event.clone()).unwrap();
        }
        let real = state.community_keys().newest().unwrap().id;

        let mut copy = ServerState::new(state.server.clone());
        copy.profiles = state.profiles.clone();
        assert!(copy.community_keys().heads().is_empty(), "the owner's copy carries no key records");
        assert_eq!(holder.scopes_with_work(&copy), vec![KeyScope::Community], "left alone, the app would start a key of its own");
        let stray = holder.scope_events(&copy, KeyScope::Community);
        assert!(stray.iter().any(|event| matches!(event, ServerEvent::CommunityKeyAdd { key, .. } if key.id != real && key.links.is_empty())));
        assert!(key_records_missing(&copy, true), "a device that was handed the key knows the records are still to come");
        assert!(!key_records_missing(&copy, false), "a server that never had a key still gets its first one");

        for event in first {
            copy.apply(event).unwrap();
        }
        assert!(!key_records_missing(&copy, true));
        assert_eq!(copy.community_keys().newest().unwrap().id, real);
    }

    #[test]
    fn an_updated_app_says_it_is_ready_and_the_owner_switches_on_once_everyone_has() {
        use commy_core::test_support::{fixture, identity_for, join};
        let (mut state, _, owner) = fixture();
        let member = join(&mut state, "member");
        let owners = KeyHolder::as_user(owner, identity_for(owner));
        let members = KeyHolder::as_user(member, identity_for(member));
        let tend = |holder: &KeyHolder, state: &mut ServerState| {
            let events = holder.scope_events(state, KeyScope::Community);
            for event in &events {
                state.apply(event.clone()).unwrap();
            }
            events
        };
        while !tend(&owners, &mut state).is_empty() {}
        assert!(!day_chain::is_on(&state.server), "the member hasn't said their app is ready");
        assert!(day_chain::reads_day_keys(&state.server, owner));
        assert_eq!(owners.scopes_with_work(&state), Vec::<KeyScope>::new());
        assert_eq!(members.scopes_with_work(&state), vec![KeyScope::Community]);
        while !tend(&members, &mut state).is_empty() {}
        assert!(day_chain::reads_day_keys(&state.server, member));
        while !tend(&owners, &mut state).is_empty() {}
        assert!(day_chain::is_on(&state.server));
        let newest = state.day_chain().newest().unwrap().id;
        assert!(members.day_ring(&state).holds(newest));
        assert!(owners.scopes_with_work(&state).is_empty() && members.scopes_with_work(&state).is_empty());
        assert!(KeyHolder::default().day_ring(&state).newest(&state).is_none());
    }
}
