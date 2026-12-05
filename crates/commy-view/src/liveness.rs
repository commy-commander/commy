use std::collections::{HashMap, HashSet};
use std::time::Duration;

use commy_core::{action, devices, Action, ChannelId, Presence, ServerEvent, ServerId, ServerState, UserId};
use web_time::Instant;

pub const BEAT: Duration = Duration::from_secs(45);

pub const EXPIRE: Duration = Duration::from_secs(120);

pub const SERVICE_BEAT: Duration = Duration::from_secs(5 * 60);

pub const SERVICE_EXPIRE: Duration = Duration::from_secs(11 * 60);

pub const SERVICE_TURNS: u32 = 6;

#[derive(Debug, Clone)]
pub struct ServiceRota {
    salt: u64,
    turn: u32,
}

impl ServiceRota {
    pub fn new(salt: u64) -> Self {
        Self { salt, turn: 0 }
    }

    pub fn fresh() -> Self {
        Self::new(ServerId::new().0.as_u128() as u64)
    }

    pub fn turn_of(&self, server: ServerId) -> u32 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        self.salt.hash(&mut hasher);
        server.hash(&mut hasher);
        (hasher.finish() % u64::from(SERVICE_TURNS)) as u32
    }

    pub fn next_due(&mut self, servers: impl IntoIterator<Item = ServerId>) -> HashSet<ServerId> {
        let turn = self.turn;
        self.turn = (self.turn + 1) % SERVICE_TURNS;
        servers.into_iter().filter(|server| self.turn_of(*server) == turn).collect()
    }
}

pub const SWEEP_EVERY: Duration = Duration::from_secs(15);

pub const GOODBYE_GRACE: Duration = Duration::from_secs(10);

type DeviceSaid = HashMap<String, (Presence, Instant, i64)>;

#[derive(Debug, Default)]
pub struct Liveness {
    heard: HashMap<(ServerId, UserId), Instant>,
    lasting: HashMap<(ServerId, UserId), Instant>,
    devices: HashMap<(ServerId, UserId), DeviceSaid>,
    device_heard: HashMap<(ServerId, UserId, String), Instant>,
    seats_heard: HashMap<(ServerId, UserId), Instant>,
    goodbyes: HashMap<(ServerId, UserId), Instant>,
    last_sweep_ms: Option<i64>,
}

pub fn speaker(event: &ServerEvent, signed_by: Option<&Action>) -> Option<UserId> {
    if action::relayable(event) {
        return None;
    }
    let actor = action::actor(event)?;
    signed_by.is_none_or(|a| a.by == actor).then_some(actor)
}

pub fn seat_news(event: &ServerEvent) -> Option<(UserId, ChannelId)> {
    match event {
        ServerEvent::VoiceState { user, channel: Some(channel), .. } | ServerEvent::DeviceAnnounce { user, voice: Some(channel), .. } => {
            Some((*user, *channel))
        }
        _ => None,
    }
}

pub fn node_hex(node: &[u8; 32]) -> String {
    data_encoding::HEXLOWER.encode(node)
}

impl Liveness {
    pub fn heard(&mut self, server: ServerId, user: UserId, at: Instant) {
        self.heard.insert((server, user), at);
    }

    pub fn heard_through_service(&mut self, server: ServerId, user: UserId, now: Instant) {
        self.heard.insert((server, user), now);
        self.lasting.insert((server, user), now + SERVICE_EXPIRE);
    }

    pub fn heard_device(&mut self, server: ServerId, user: UserId, node: &str, now: Instant) {
        self.device_heard.insert((server, user, node.to_ascii_lowercase()), now);
    }

    pub fn heard_seat(&mut self, server: ServerId, user: UserId, now: Instant) {
        self.seats_heard.insert((server, user), now);
    }

    pub fn heard_seat_news(&mut self, state: &ServerState, news: Option<(UserId, ChannelId)>, now: Instant) {
        let Some((user, channel)) = news else { return };
        if state.voice_states.get(&user) == Some(&channel) {
            self.heard_seat(state.server.id, user, now);
            self.goodbyes.remove(&(state.server.id, user));
        }
    }

    pub fn settle_device_presence(
        &mut self,
        state: &mut ServerState,
        user: UserId,
        sender: &[u8; 32],
        presence: Presence,
        now: Instant,
        said_at: Option<i64>,
    ) -> bool {
        let node = node_hex(sender);
        if !state.devices_of(user).iter().any(|d| d.node == node) {
            return false;
        }
        let said = self.devices.entry((state.server.id, user)).or_default();
        let said_at = said_at.unwrap_or(i64::MIN);
        let newest = said.get(&node).is_none_or(|(_, _, before)| said_at >= *before);
        let from_voice_device = newest && state.voice_device(user) == Some(node.as_str());
        if newest {
            said.insert(node, (presence, now, said_at));
        }
        said.retain(|_, (_, at, _)| now.duration_since(*at) <= SERVICE_EXPIRE);
        let combined = (said.len() >= 2).then(|| devices::combined_presence(said.values().map(|(p, _, _)| *p)));
        if from_voice_device {
            self.note_voice_device_presence(state.server.id, user, presence, now);
        }
        let Some(shown) = combined else { return false };
        match state.profiles.get_mut(&user) {
            Some(profile) if profile.presence != shown => {
                profile.presence = shown;
                true
            }
            _ => false,
        }
    }

    fn note_voice_device_presence(&mut self, server: ServerId, user: UserId, presence: Presence, now: Instant) {
        if presence == Presence::Offline {
            self.goodbyes.entry((server, user)).or_insert(now);
        } else {
            self.goodbyes.remove(&(server, user));
        }
    }

    pub fn sweep<'a>(
        &mut self,
        servers: impl IntoIterator<Item = (&'a ServerId, &'a mut ServerState)>,
        me: UserId,
        now: Instant,
        wall_ms: i64,
        expire: Duration,
    ) -> Vec<ServerId> {
        self.sweep_watching(servers, me, |_| false, now, wall_ms, expire)
    }

    pub fn sweep_from_device<'a>(
        &mut self,
        servers: impl IntoIterator<Item = (&'a ServerId, &'a mut ServerState)>,
        me: UserId,
        voice_here: Option<ServerId>,
        now: Instant,
        wall_ms: i64,
        expire: Duration,
    ) -> Vec<ServerId> {
        self.sweep_watching(servers, me, |server| voice_here != Some(server), now, wall_ms, expire)
    }

    fn sweep_watching<'a>(
        &mut self,
        servers: impl IntoIterator<Item = (&'a ServerId, &'a mut ServerState)>,
        me: UserId,
        own_seat_held_elsewhere: impl Fn(ServerId) -> bool,
        now: Instant,
        wall_ms: i64,
        expire: Duration,
    ) -> Vec<ServerId> {
        let asleep = self.last_sweep_ms.is_some_and(|last| wall_ms.saturating_sub(last) > expire.as_millis() as i64);
        self.last_sweep_ms = Some(wall_ms);
        if asleep {
            self.heard.clear();
            self.lasting.clear();
            self.device_heard.clear();
            self.seats_heard.clear();
            self.goodbyes.clear();
        }
        self.lasting.retain(|_, until| now < *until);
        let mut changed = Vec::new();
        let mut alive = HashSet::new();
        for (sid, state) in servers {
            let mut watched: Vec<UserId> = state
                .profiles
                .values()
                .filter(|p| p.presence.is_visible_online())
                .map(|p| p.id)
                .chain(state.voice_states.keys().copied())
                .filter(|user| *user != me)
                .collect();
            watched.sort();
            watched.dedup();
            let mut gone = false;
            for user in watched {
                let last = *self.heard.entry((*sid, user)).or_insert(now);
                let lasting = self.lasting.contains_key(&(*sid, user));
                if now.duration_since(last) > expire && !lasting {
                    gone |= state.apply(ServerEvent::PresenceUpdate { user, presence: Presence::Offline }) == Ok(true);
                    gone |= state.end_voice(user);
                    continue;
                }
                alive.insert((*sid, user));
                gone |= self.end_seat_if_dead(state, user, now, expire);
            }
            if own_seat_held_elsewhere(*sid) && state.voice_states.contains_key(&me) {
                alive.insert((*sid, me));
                gone |= self.end_seat_if_dead(state, me, now, expire);
            }
            gone |= state.expire_screens(wall_ms);
            if gone {
                changed.push(*sid);
            }
        }
        self.heard.retain(|key, _| alive.contains(key));
        self.devices.retain(|key, _| alive.contains(key));
        self.device_heard.retain(|(sid, user, _), _| alive.contains(&(*sid, *user)));
        self.seats_heard.retain(|key, _| alive.contains(key));
        self.goodbyes.retain(|key, _| alive.contains(key));
        changed
    }

    fn end_seat_if_dead(&mut self, state: &mut ServerState, user: UserId, now: Instant, expire: Duration) -> bool {
        let dead = self.goodbye_stood(state, user, now) || self.voice_device_went_quiet(state, user, now, expire) || self.seat_went_unconfirmed(state, user, now, expire);
        dead && state.end_voice(user)
    }

    fn goodbye_stood(&mut self, state: &ServerState, user: UserId, now: Instant) -> bool {
        let key = (state.server.id, user);
        let Some(said) = self.goodbyes.get(&key).copied() else { return false };
        if !state.voice_states.contains_key(&user) {
            self.goodbyes.remove(&key);
            return false;
        }
        if now.duration_since(said) < GOODBYE_GRACE {
            return false;
        }
        self.goodbyes.remove(&key);
        true
    }

    fn seat_went_unconfirmed(&mut self, state: &ServerState, user: UserId, now: Instant, expire: Duration) -> bool {
        let key = (state.server.id, user);
        if !state.voice_states.contains_key(&user) {
            self.seats_heard.remove(&key);
            return false;
        }
        let last = *self.seats_heard.entry(key).or_insert(now);
        now.duration_since(last) > expire
    }

    fn voice_device_went_quiet(&mut self, state: &ServerState, user: UserId, now: Instant, expire: Duration) -> bool {
        let Some(node) = state.voice_device(user) else { return false };
        let last = *self.device_heard.entry((state.server.id, user, node.to_ascii_lowercase())).or_insert(now);
        now.duration_since(last) > expire
    }

    pub fn rest(&mut self) {
        self.heard.clear();
        self.lasting.clear();
        self.devices.clear();
        self.device_heard.clear();
        self.seats_heard.clear();
        self.goodbyes.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_service_rota_reaches_every_server_once_per_round_and_spreads_them() {
        let servers: Vec<ServerId> = (0..600).map(|_| ServerId::new()).collect();
        let mut rota = ServiceRota::new(7);
        let mut seen: HashMap<ServerId, u32> = HashMap::new();
        let mut biggest = 0;
        for _ in 0..SERVICE_TURNS {
            let due = rota.next_due(servers.iter().copied());
            biggest = biggest.max(due.len());
            for server in due {
                *seen.entry(server).or_default() += 1;
            }
        }
        assert_eq!(seen.len(), servers.len());
        assert!(seen.values().all(|times| *times == 1), "each server hears the service beat once a round");
        assert!(biggest < servers.len() / 3, "no turn carries most of the servers");
        let again = rota.next_due(servers.iter().copied());
        assert!(again.iter().all(|server| rota.turn_of(*server) == 0), "the next round starts over in the same order");
    }

    #[test]
    fn each_launch_orders_the_servers_its_own_way() {
        let servers: Vec<ServerId> = (0..64).map(|_| ServerId::new()).collect();
        let turns = |rota: &ServiceRota| servers.iter().map(|s| rota.turn_of(*s)).collect::<Vec<_>>();
        assert_eq!(turns(&ServiceRota::new(1)), turns(&ServiceRota::new(1)));
        assert_ne!(turns(&ServiceRota::fresh()), turns(&ServiceRota::fresh()));
    }

    #[test]
    fn a_round_of_turns_fits_inside_the_service_beat() {
        assert!(BEAT * SERVICE_TURNS <= SERVICE_BEAT);
        assert!(SERVICE_BEAT + BEAT < SERVICE_EXPIRE);
    }
    use commy_core::{ChannelId, Server, UserProfile};

    fn server_with(members: &[&UserProfile]) -> HashMap<ServerId, ServerState> {
        let server = Server::new("Moonbase", members[0].id);
        let sid = server.id;
        let mut state = ServerState::new(server);
        for profile in members {
            state.apply(ServerEvent::MemberJoin { server: sid, profile: (*profile).clone() }).unwrap();
        }
        HashMap::from([(sid, state)])
    }

    #[test]
    fn a_member_heard_only_through_the_service_goes_offline_after_its_window() {
        let me = UserProfile::new("me");
        let friend = UserProfile::new("friend");
        let mut servers = server_with(&[&me, &friend]);
        let sid = *servers.keys().next().unwrap();
        let mut live = Liveness::default();
        let start = Instant::now();
        live.heard_through_service(sid, friend.id, start);
        assert!(live.sweep(servers.iter_mut(), me.id, start + SERVICE_BEAT, 0, EXPIRE).is_empty());
        let later = start + SERVICE_EXPIRE + SWEEP_EVERY;
        assert_eq!(live.sweep(servers.iter_mut(), me.id, later, 15_000, EXPIRE), vec![sid]);
        assert_eq!(servers[&sid].profiles[&friend.id].presence, Presence::Offline);
        assert_eq!(servers[&sid].profiles[&me.id].presence, Presence::Online);
    }

    struct Room {
        servers: HashMap<ServerId, ServerState>,
        sid: ServerId,
        me: UserId,
        friend: UserId,
        voice: ChannelId,
    }

    const DESKTOP: [u8; 32] = [1; 32];
    const PHONE: [u8; 32] = [2; 32];

    fn room() -> Room {
        let me = UserProfile::new("me");
        let friend = UserProfile::new("friend");
        let servers = server_with(&[&me, &friend]);
        let sid = *servers.keys().next().unwrap();
        let voice = servers[&sid].server.channels[1].id;
        Room { servers, sid, me: me.id, friend: friend.id, voice }
    }

    impl Room {
        fn state(&mut self) -> &mut ServerState {
            self.servers.get_mut(&self.sid).unwrap()
        }

        fn announce(&mut self, node: [u8; 32], voice: Option<ChannelId>, since: i64) {
            let (sid, friend) = (self.sid, self.friend);
            let event = ServerEvent::DeviceAnnounce { server: sid, user: friend, node: node_hex(&node), voice, since: Some(since), screen: None };
            self.state().apply(event).unwrap();
        }

        fn seated(&self) -> Option<ChannelId> {
            self.servers[&self.sid].voice_states.get(&self.friend).copied()
        }

        fn sweep(&mut self, live: &mut Liveness, at: Instant, wall_ms: i64) -> Vec<ServerId> {
            live.sweep(self.servers.iter_mut(), self.me, at, wall_ms, EXPIRE)
        }
    }

    #[test]
    fn a_seat_whose_device_goes_quiet_is_emptied_while_another_device_keeps_the_person_online() {
        let mut room = room();
        let mut live = Liveness::default();
        let (sid, friend, voice) = (room.sid, room.friend, room.voice);
        let start = Instant::now();
        room.announce(PHONE, None, 0);
        room.announce(DESKTOP, Some(voice), 1_000);
        live.heard_device(sid, friend, &node_hex(&DESKTOP), start);
        live.heard(sid, friend, start);
        assert!(room.sweep(&mut live, start, 0).is_empty());

        let later = start + EXPIRE + SWEEP_EVERY;
        live.heard(sid, friend, later);
        live.heard_device(sid, friend, &node_hex(&PHONE), later);
        assert_eq!(room.sweep(&mut live, later, 15_000), vec![sid]);
        assert_eq!(room.seated(), None, "the desktop holding the seat went quiet");
        assert_eq!(room.servers[&sid].profiles[&friend].presence, Presence::Online, "the phone still speaks for them");
    }

    #[test]
    fn a_seat_stays_while_its_device_keeps_beating() {
        let mut room = room();
        let mut live = Liveness::default();
        let (sid, friend, voice) = (room.sid, room.friend, room.voice);
        let start = Instant::now();
        room.announce(DESKTOP, Some(voice), 1_000);
        let mut at = start;
        for beat in 0..6 {
            live.heard(sid, friend, at);
            live.heard_device(sid, friend, &node_hex(&DESKTOP), at);
            live.heard_seat_news(&room.servers[&sid], Some((friend, voice)), at);
            assert!(room.sweep(&mut live, at, beat * 15_000).is_empty());
            at += BEAT;
        }
        assert_eq!(room.seated(), Some(voice));
    }

    fn seat_ourselves_on(room: &mut Room, node: [u8; 32]) {
        let (sid, me, voice) = (room.sid, room.me, room.voice);
        let event = ServerEvent::DeviceAnnounce { server: sid, user: me, node: node_hex(&node), voice: Some(voice), since: Some(1_000), screen: None };
        room.state().apply(event).unwrap();
    }

    #[test]
    fn our_seat_on_another_of_our_devices_stays_while_it_beats_and_ends_when_it_goes_quiet() {
        let mut room = room();
        let mut live = Liveness::default();
        let (sid, me, friend, voice) = (room.sid, room.me, room.friend, room.voice);
        seat_ourselves_on(&mut room, DESKTOP);
        let mut at = Instant::now();
        for beat in 0..4 {
            live.heard(sid, friend, at);
            live.heard_device(sid, me, &node_hex(&DESKTOP), at);
            live.heard_seat_news(&room.servers[&sid], Some((me, voice)), at);
            assert!(live.sweep_from_device(room.servers.iter_mut(), me, None, at, beat * 15_000, EXPIRE).is_empty());
            at += BEAT;
        }
        assert_eq!(room.servers[&sid].voice_states.get(&me), Some(&voice), "our desktop keeps beating");
        let quiet = at + EXPIRE;
        live.heard(sid, friend, quiet);
        assert_eq!(live.sweep_from_device(room.servers.iter_mut(), me, None, quiet, 60_000, EXPIRE), vec![sid]);
        assert_eq!(room.servers[&sid].voice_states.get(&me), None, "our desktop went quiet");
        assert_eq!(room.servers[&sid].profiles[&me].presence, Presence::Online, "we never time ourselves out");
    }

    #[test]
    fn our_own_seat_is_never_swept_on_the_device_that_holds_it() {
        let mut room = room();
        let mut live = Liveness::default();
        let (sid, me, friend, voice) = (room.sid, room.me, room.friend, room.voice);
        seat_ourselves_on(&mut room, PHONE);
        let start = Instant::now();
        for step in 0..12 {
            let at = start + SWEEP_EVERY * step;
            live.heard(sid, friend, at);
            let wall_ms = i64::from(step) * 15_000;
            assert!(live.sweep_from_device(room.servers.iter_mut(), me, Some(sid), at, wall_ms, EXPIRE).is_empty());
            assert!(live.sweep(room.servers.iter_mut(), me, at, wall_ms, EXPIRE).is_empty());
        }
        assert_eq!(room.servers[&sid].voice_states.get(&me), Some(&voice));
    }

    #[test]
    fn a_seat_nobody_confirms_ends_while_the_person_stays_online() {
        let mut room = room();
        let mut live = Liveness::default();
        let (sid, friend, voice) = (room.sid, room.friend, room.voice);
        room.state().apply(ServerEvent::VoiceState { user: friend, channel: Some(voice), muted: false, deafened: false, since: None }).unwrap();
        room.announce(DESKTOP, None, 0);
        let start = Instant::now();
        let mut at = start;
        for beat in 0..3 {
            live.heard(sid, friend, at);
            live.heard_device(sid, friend, &node_hex(&DESKTOP), at);
            assert!(room.sweep(&mut live, at, beat * 15_000).is_empty());
            at += BEAT;
        }
        live.heard(sid, friend, at);
        assert_eq!(room.sweep(&mut live, at, 45_000), vec![sid]);
        assert_eq!(room.seated(), None, "a seat we only heard about once, and the leave we missed");
        assert_eq!(room.servers[&sid].profiles[&friend].presence, Presence::Online);
    }

    #[test]
    fn seat_news_only_counts_for_the_room_the_person_is_in() {
        let mut room = room();
        let mut live = Liveness::default();
        let (sid, friend, voice) = (room.sid, room.friend, room.voice);
        let elsewhere = ChannelId::new();
        room.announce(DESKTOP, Some(voice), 1_000);
        let start = Instant::now();
        room.sweep(&mut live, start, 0);
        let mut at = start;
        for beat in 1..4 {
            at += BEAT;
            live.heard(sid, friend, at);
            live.heard_device(sid, friend, &node_hex(&DESKTOP), at);
            live.heard_seat_news(&room.servers[&sid], Some((friend, elsewhere)), at);
            live.heard_seat_news(&room.servers[&sid], seat_news(&ServerEvent::TypingStart { channel: voice, user: friend }), at);
            room.sweep(&mut live, at, beat * 15_000);
        }
        assert_eq!(room.seated(), None);
    }

    #[test]
    fn someone_appearing_offline_in_voice_leaves_it_when_nobody_hears_from_them() {
        let mut room = room();
        let mut live = Liveness::default();
        let (sid, friend, voice) = (room.sid, room.friend, room.voice);
        room.state().apply(ServerEvent::PresenceUpdate { user: friend, presence: Presence::Invisible }).unwrap();
        room.state().apply(ServerEvent::VoiceState { user: friend, channel: Some(voice), muted: false, deafened: false, since: None }).unwrap();
        let start = Instant::now();
        assert!(room.sweep(&mut live, start, 0).is_empty());
        let later = start + EXPIRE + SWEEP_EVERY;
        assert_eq!(room.sweep(&mut live, later, 15_000), vec![sid]);
        assert_eq!(room.seated(), None);
    }

    #[test]
    fn a_seat_beating_only_through_the_service_stays() {
        let mut room = room();
        let mut live = Liveness::default();
        let (sid, friend, voice) = (room.sid, room.friend, room.voice);
        let start = Instant::now();
        room.announce(DESKTOP, Some(voice), 1_000);
        let mut at = start;
        for beat in 0..8 {
            live.heard_through_service(sid, friend, at);
            live.heard_device(sid, friend, &node_hex(&DESKTOP), at);
            live.heard_seat_news(&room.servers[&sid], Some((friend, voice)), at);
            assert!(room.sweep(&mut live, at, beat * 15_000).is_empty());
            at += BEAT;
        }
        assert!(at > start + SERVICE_BEAT);
        assert_eq!(room.seated(), Some(voice));
    }

    #[test]
    fn a_missed_leave_ends_within_the_short_window_while_the_service_still_hears_them() {
        let mut room = room();
        let mut live = Liveness::default();
        let (sid, friend, voice) = (room.sid, room.friend, room.voice);
        let start = Instant::now();
        room.announce(DESKTOP, Some(voice), 1_000);
        live.heard_seat_news(&room.servers[&sid], Some((friend, voice)), start);
        let mut at = start;
        let mut beat = 0;
        while at <= start + EXPIRE {
            live.heard_through_service(sid, friend, at);
            live.heard_device(sid, friend, &node_hex(&DESKTOP), at);
            assert!(room.sweep(&mut live, at, beat * 15_000).is_empty(), "the seat is still inside its window");
            at += SWEEP_EVERY;
            beat += 1;
        }
        live.heard_through_service(sid, friend, at);
        live.heard_device(sid, friend, &node_hex(&DESKTOP), at);
        assert_eq!(room.sweep(&mut live, at, beat * 15_000), vec![sid]);
        assert_eq!(room.seated(), None, "they left voice and stayed online, and we never got the leave");
        assert_eq!(room.servers[&sid].profiles[&friend].presence, Presence::Online);
    }

    #[test]
    fn going_offline_on_the_device_in_voice_empties_the_seat_and_a_stale_goodbye_does_not() {
        let mut room = room();
        let mut live = Liveness::default();
        let (sid, friend, voice) = (room.sid, room.friend, room.voice);
        let now = Instant::now();
        room.announce(PHONE, None, 0);
        room.announce(DESKTOP, Some(voice), 1_000);

        let state = room.servers.get_mut(&sid).unwrap();
        live.settle_device_presence(state, friend, &PHONE, Presence::Offline, now, Some(10));
        assert_eq!(room.seated(), Some(voice), "the phone quitting says nothing about voice");

        let state = room.servers.get_mut(&sid).unwrap();
        live.settle_device_presence(state, friend, &DESKTOP, Presence::Online, now, Some(50));
        let state = room.servers.get_mut(&sid).unwrap();
        live.settle_device_presence(state, friend, &DESKTOP, Presence::Offline, now, Some(20));
        assert_eq!(room.seated(), Some(voice), "a goodbye left earlier, from before the desktop came back");
        let state = room.servers.get_mut(&sid).unwrap();
        live.settle_device_presence(state, friend, &DESKTOP, Presence::Invisible, now, Some(60));
        assert_eq!(room.seated(), Some(voice), "appearing offline is not leaving");
        let state = room.servers.get_mut(&sid).unwrap();
        live.settle_device_presence(state, friend, &DESKTOP, Presence::Offline, now, Some(70));
        assert_eq!(room.seated(), Some(voice), "a goodbye waits in case the link comes straight back");
        live.heard(sid, friend, now);
        live.heard_device(sid, friend, &node_hex(&DESKTOP), now);
        assert!(room.sweep(&mut live, now + GOODBYE_GRACE / 2, 0).is_empty());
        assert_eq!(room.sweep(&mut live, now + GOODBYE_GRACE, 5_000), vec![sid]);
        assert_eq!(room.seated(), None);
        assert_eq!(room.servers[&sid].voice_device(friend), None);
    }

    #[test]
    fn a_goodbye_from_a_dropped_link_is_taken_back_when_the_device_greets_again() {
        let mut room = room();
        let mut live = Liveness::default();
        let (sid, friend, voice) = (room.sid, room.friend, room.voice);
        let start = Instant::now();
        room.announce(DESKTOP, Some(voice), 1_000);
        live.heard(sid, friend, start);
        live.heard_device(sid, friend, &node_hex(&DESKTOP), start);
        let state = room.servers.get_mut(&sid).unwrap();
        live.settle_device_presence(state, friend, &DESKTOP, Presence::Online, start, Some(10));
        let state = room.servers.get_mut(&sid).unwrap();
        live.settle_device_presence(state, friend, &DESKTOP, Presence::Offline, start, Some(20));

        let back = start + Duration::from_secs(2);
        room.announce(DESKTOP, Some(voice), 1_000);
        live.heard_seat_news(&room.servers[&sid], Some((friend, voice)), back);
        let state = room.servers.get_mut(&sid).unwrap();
        live.settle_device_presence(state, friend, &DESKTOP, Presence::Online, back, Some(30));
        live.heard(sid, friend, back);
        live.heard_device(sid, friend, &node_hex(&DESKTOP), back);

        assert!(room.sweep(&mut live, start + GOODBYE_GRACE + SWEEP_EVERY, 15_000).is_empty());
        assert_eq!(room.seated(), Some(voice));
    }

    #[test]
    fn a_goodbye_is_taken_back_by_seat_news_alone() {
        let mut room = room();
        let mut live = Liveness::default();
        let (sid, friend, voice) = (room.sid, room.friend, room.voice);
        let start = Instant::now();
        room.announce(DESKTOP, Some(voice), 1_000);
        live.heard(sid, friend, start);
        live.heard_device(sid, friend, &node_hex(&DESKTOP), start);
        let state = room.servers.get_mut(&sid).unwrap();
        live.settle_device_presence(state, friend, &DESKTOP, Presence::Offline, start, Some(20));

        let back = start + Duration::from_secs(1);
        live.heard_seat_news(&room.servers[&sid], Some((friend, voice)), back);
        live.heard(sid, friend, back);
        live.heard_device(sid, friend, &node_hex(&DESKTOP), back);

        assert!(room.sweep(&mut live, start + GOODBYE_GRACE, 15_000).is_empty());
        assert_eq!(room.seated(), Some(voice));
    }

    #[test]
    fn a_goodbye_stands_while_only_an_old_audio_link_is_still_open() {
        let mut room = room();
        let mut live = Liveness::default();
        let (sid, friend, voice) = (room.sid, room.friend, room.voice);
        let start = Instant::now();
        room.announce(DESKTOP, Some(voice), 1_000);
        let state = room.servers.get_mut(&sid).unwrap();
        live.settle_device_presence(state, friend, &DESKTOP, Presence::Offline, start, Some(20));

        let later = start + GOODBYE_GRACE;
        live.heard_seat(sid, friend, later);
        live.heard(sid, friend, later);
        live.heard_device(sid, friend, &node_hex(&DESKTOP), later);

        assert_eq!(room.sweep(&mut live, later, 15_000), vec![sid]);
        assert_eq!(room.seated(), None);
    }

    #[test]
    fn waking_from_sleep_gives_seats_a_fresh_window() {
        let mut room = room();
        let mut live = Liveness::default();
        let (sid, friend, voice) = (room.sid, room.friend, room.voice);
        let start = Instant::now();
        room.announce(DESKTOP, Some(voice), 1_000);
        live.heard(sid, friend, start);
        live.heard_device(sid, friend, &node_hex(&DESKTOP), start);
        room.sweep(&mut live, start, 0);
        let after_sleep = start + Duration::from_secs(3600);
        assert!(room.sweep(&mut live, after_sleep, 3_600_000).is_empty());
        assert_eq!(room.seated(), Some(voice));
    }
}
