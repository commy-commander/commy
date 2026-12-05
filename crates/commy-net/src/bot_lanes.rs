use commy_core::bot_install::LetterKey;
use commy_core::bot_keys::LaneKeys;
use commy_core::channel_key::{KeyId, KeyScope};
use commy_core::day_chain;
use commy_core::{ChannelId, Identity, ServerId, ServerState, UserId};
use commy_sync::StreamSecret;

use crate::community_streams::{day_entry_bytes, day_entry_parts, day_place, Lane, Want, DAY_CHANNEL};

pub const EPOCHS_KEPT: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
struct HeldLane {
    lane: Option<ChannelId>,
    key: KeyId,
    keys: LaneKeys,
}

impl HeldLane {
    fn dated(&self) -> bool {
        self.keys.days().is_some()
    }

    fn want(&self, writes: bool) -> Want {
        let lane = self.lane.map_or(Lane::State, Lane::Channel);
        Want { lane, scope: KeyScope::Community, key: self.key, keys: StreamSecret::from_bytes(self.keys.stream).keys(), writes, days: self.dated() }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BotLanes {
    held: Vec<HeldLane>,
}

impl BotLanes {
    pub fn from_letter(keys: &[LetterKey]) -> Self {
        let mut lanes = Self::default();
        for key in keys {
            lanes.admit(key.lane, key.key, key.keys());
        }
        lanes
    }

    pub fn unlock(state: &ServerState, me: UserId, identity: &Identity, arrived: &[LetterKey]) -> Self {
        let mut lanes = Self::from_letter(arrived);
        for entry in state.bot_keys().of(me) {
            if let Some(keys) = entry.grant.open(state.server.id, me, entry.lane, identity) {
                lanes.admit(entry.lane, entry.grant.key, keys);
            }
        }
        lanes
    }

    pub fn admit(&mut self, lane: Option<ChannelId>, key: KeyId, keys: LaneKeys) {
        let new = HeldLane { lane, key, keys };
        if !self.held.contains(&new) {
            self.held.push(new);
        }
    }

    pub fn keep(&mut self, earlier: &BotLanes, state: &ServerState) {
        for held in &earlier.held {
            self.admit(held.lane, held.key, held.keys.clone());
        }
        let recent = |dated: bool| {
            let mut known: Vec<(i64, KeyId)> = match dated {
                true => state.day_chain().epochs.iter().map(|epoch| (epoch.at, epoch.id)).collect(),
                false => state.community_keys().keys.iter().map(|record| (record.at, record.id)).collect(),
            };
            known.sort_unstable_by(|a, b| b.cmp(a));
            known.into_iter().take(EPOCHS_KEPT).map(|(_, id)| id).collect::<Vec<KeyId>>()
        };
        let (plain, dated) = (recent(false), recent(true));
        self.held.retain(|held| if held.dated() { dated.contains(&held.key) } else { plain.contains(&held.key) });
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    pub fn bootstrap(&self) -> Option<Want> {
        self.held.iter().find(|held| held.lane.is_none()).map(|held| held.want(false))
    }

    pub fn wants(&self, state: &ServerState, me: UserId) -> Vec<Want> {
        let server = &state.server;
        if !server.is_current_member(me) || state.is_deleted() {
            return Vec::new();
        }
        let days_on = day_chain::is_on(server);
        let newest = state.community_keys().newest().map(|record| record.id);
        let newest_days = state.day_chain().newest().map(|epoch| epoch.id).filter(|_| days_on);
        let mut out: Vec<Want> = Vec::new();
        for held in &self.held {
            let known = match held.dated() {
                true => days_on && state.day_chain().epoch(held.key).is_some(),
                false => state.community_keys().record(held.key).is_some(),
            };
            let open = held.lane.is_none_or(|channel| server.channel(channel).is_some_and(|c| c.kind.holds_messages() && !c.is_private()) && server.can_view(channel, me));
            if !known || !open {
                continue;
            }
            let writes = match (held.dated(), held.lane) {
                (true, _) => Some(held.key) == newest_days,
                (false, None) => Some(held.key) == newest,
                (false, Some(_)) => Some(held.key) == newest && !days_on,
            };
            let want = held.want(writes);
            match out.iter_mut().find(|known| known.keys.id == want.keys.id) {
                Some(known) => known.writes |= want.writes,
                None => out.push(want),
            }
        }
        out
    }

    fn entry_key(&self, channel: ChannelId, epoch: KeyId, day: u32) -> Option<&[u8; 32]> {
        self.held.iter().filter(|held| held.lane == Some(channel) && held.key == epoch).find_map(|held| held.keys.entry(day))
    }

    pub fn open_day_entry(&self, server: ServerId, lane: Lane, body: &[u8]) -> Option<Vec<u8>> {
        let Lane::Channel(channel) = lane else { return None };
        let sealed = day_entry_parts(body)?;
        let key = self.entry_key(channel, sealed.epoch, sealed.day)?;
        commy_core::day_keys::open_with_entry_key(key, server, &sealed, DAY_CHANNEL, &day_place(server, channel))
    }

    pub fn seal_day_entry(&self, server: ServerId, lane: Lane, epoch: (KeyId, i64), plain: &[u8], now_ms: i64) -> Option<Vec<u8>> {
        let Lane::Channel(channel) = lane else { return None };
        let day = day_chain::day_of(epoch.1, now_ms);
        let key = self.entry_key(channel, epoch.0, day)?;
        day_entry_bytes(commy_core::day_keys::seal_with_entry_key(key, server, epoch.0, day, DAY_CHANNEL, &day_place(server, channel), plain))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::community_streams::{day_stream_for, encode_entry, open_day_entry, seal_day_entry, stream_for, wanted_with_days, CommunityLanes};
    use crate::WirePayload;
    use commy_core::bot_install::letter_keys;
    use commy_core::bot_keys::{bot_key_events, keys_for_arrival};
    use commy_core::bot_scope::BotScope;
    use commy_core::channel_key::{community_key_task, KeyTask, Keyring};
    use commy_core::day_keys::{day_key_task, DayKeyring};
    use commy_core::test_support::{fixture, identity_for, keyed_profile, post};
    use commy_core::{Channel, ChannelKind, ServerEvent};
    use commy_sync::StreamId;

    fn now() -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    fn settle(state: &mut ServerState, me: UserId) -> (Keyring, DayKeyring) {
        for _ in 0..24 {
            let mut ring = Keyring::unlock_community(state, me, &identity_for(me));
            if let Some(task) = community_key_task(state, me, &ring) {
                for event in ring.task_events(state, KeyScope::Community, task, now()) {
                    state.apply(event).unwrap();
                }
                continue;
            }
            let mut days = DayKeyring::unlock(state, me, &identity_for(me));
            if let Some(task) = day_key_task(state, me, &days, now()) {
                for event in days.task_events(state, task, now()) {
                    state.apply(event).unwrap();
                }
                continue;
            }
            let grants = bot_key_events(state, me, &ring, &days, &CommunityLanes(state.server.id), now());
            if grants.is_empty() {
                return (ring, days);
            }
            for event in grants {
                state.apply(event).unwrap();
            }
        }
        panic!("the keys never settled");
    }

    struct World {
        state: ServerState,
        general: ChannelId,
        side: ChannelId,
        owner: UserId,
        bot: commy_core::UserProfile,
    }

    fn world() -> World {
        let (mut state, general, owner) = fixture();
        let server = state.server.id;
        let side = Channel::new("side", ChannelKind::Text, 5);
        let side_id = side.id;
        state.apply(ServerEvent::ChannelCreate { server, channel: side }).unwrap();
        let bot = keyed_profile("Echo");
        let scope = BotScope { channels: vec![general], role: None };
        state.apply(ServerEvent::BotScopeSet { server, bot: bot.id, scope: Some(scope) }).unwrap();
        World { state, general, side: side_id, owner, bot }
    }

    fn arrive(world: &mut World) {
        let server = world.state.server.id;
        world.state.apply(ServerEvent::MemberJoin { server, profile: world.bot.clone() }).unwrap();
        world.state.apply(ServerEvent::BotSet { server, user: world.bot.id, bot: true }).unwrap();
    }

    fn ids(wants: &[Want]) -> Vec<StreamId> {
        wants.iter().map(|want| want.keys.id).collect()
    }

    #[test]
    fn a_limited_bot_follows_the_settings_and_its_own_channels_without_the_server_key() {
        let mut world = world();
        let server = world.state.server.id;
        let me = world.bot.id;
        let (ring, days) = settle(&mut world.state, world.owner);
        let (first, secret) = ring.newest_in(&world.state, KeyScope::Community).map(|(id, secret)| (id, secret.clone())).unwrap();
        let letter = letter_keys(keys_for_arrival(&world.state, me, &ring, &days, &CommunityLanes(server), now()));
        assert_eq!(letter.len(), 2, "the settings and the one channel");

        let arriving = BotLanes::from_letter(&letter);
        let start = arriving.bootstrap().expect("the settings key opens the server on the sync service");
        let lasting = stream_for(&secret, server, KeyScope::Community, Lane::State);
        assert_eq!((start.keys.id, start.writes), (lasting.id, false));
        assert!(arriving.wants(&world.state, me).is_empty(), "nothing is followed for a server the bot is not in");

        arrive(&mut world);
        let general = stream_for(&secret, server, KeyScope::Community, Lane::Channel(world.general));
        let side = stream_for(&secret, server, KeyScope::Community, Lane::Channel(world.side));
        let wants = BotLanes::unlock(&world.state, me, &identity_for(me), &letter).wants(&world.state, me);
        assert_eq!(ids(&wants), vec![lasting.id, general.id]);
        assert!(wants.iter().all(|want| want.writes && !want.days));
        assert!(!ids(&wants).contains(&side.id));

        settle(&mut world.state, world.owner);
        assert_eq!(world.state.bot_keys().of(me).count(), 2, "a member hands the same two keys in the server");
        let granted = BotLanes::unlock(&world.state, me, &identity_for(me), &[]);
        assert_eq!(granted.wants(&world.state, me), wants, "a bot that lost its invite finds the same streams");
        assert!(Keyring::unlock_community(&world.state, me, &identity_for(me)).newest_in(&world.state, KeyScope::Community).is_none());
        let none = |_| Keyring::default();
        let own_ring = Keyring::unlock_community(&world.state, me, &identity_for(me));
        assert!(wanted_with_days(&world.state, me, &own_ring, &DayKeyring::default(), none, now()).is_empty(), "the server key opens nothing for it");

        let mut owner_ring = Keyring::unlock_community(&world.state, world.owner, &identity_for(world.owner));
        for event in owner_ring.task_events(&world.state, KeyScope::Community, KeyTask::Rotate { links: vec![first] }, now() + 1_000) {
            world.state.apply(event).unwrap();
        }
        let (ring, _) = settle(&mut world.state, world.owner);
        let (second, fresh) = ring.newest_in(&world.state, KeyScope::Community).map(|(id, secret)| (id, secret.clone())).unwrap();
        assert_ne!(second, first);
        let mut after = BotLanes::unlock(&world.state, me, &identity_for(me), &letter);
        after.keep(&granted, &world.state);
        let wants = after.wants(&world.state, me);
        let fresh_lasting = stream_for(&fresh, server, KeyScope::Community, Lane::State).id;
        let fresh_general = stream_for(&fresh, server, KeyScope::Community, Lane::Channel(world.general)).id;
        let writes = |stream: StreamId| wants.iter().find(|want| want.keys.id == stream).map(|want| want.writes);
        assert_eq!((writes(fresh_lasting), writes(fresh_general)), (Some(true), Some(true)), "the bot moves to the new key");
        assert_eq!((writes(lasting.id), writes(general.id)), (Some(false), Some(false)), "and still reads what was written under the last one");

        let scope = BotScope { channels: vec![world.side], role: None };
        world.state.apply(ServerEvent::BotScopeSet { server, bot: me, scope: Some(scope) }).unwrap();
        let wants = after.wants(&world.state, me);
        assert!(wants.iter().all(|want| want.lane == Lane::State), "a channel taken out of the limit is dropped at once");
    }

    #[test]
    fn a_limited_bot_reads_and_writes_daily_keyed_messages_in_its_channels_only() {
        let mut world = world();
        let server = world.state.server.id;
        let me = world.bot.id;
        arrive(&mut world);
        settle(&mut world.state, world.owner);
        world.state.apply(ServerEvent::DayKeysSet { server, on: true, since: now(), history_days: 30 }).unwrap();
        let (ring, days) = settle(&mut world.state, world.owner);
        assert!(DayKeyring::unlock(&world.state, me, &identity_for(me)).newest(&world.state).is_none(), "the bot holds no share of the daily keys");

        let lanes = BotLanes::unlock(&world.state, me, &identity_for(me), &[]);
        let wants = lanes.wants(&world.state, me);
        let (epoch, share) = days.newest(&world.state).unwrap();
        let dated = day_stream_for(share.addressing(), server, world.general).id;
        let dated_side = day_stream_for(share.addressing(), server, world.side).id;
        let writers: Vec<&Want> = wants.iter().filter(|want| want.writes && want.lane == Lane::Channel(world.general)).collect();
        assert_eq!(writers.len(), 1);
        assert_eq!((writers[0].keys.id, writers[0].days), (dated, true), "messages are written to the same daily stream members use");
        assert!(!ids(&wants).contains(&dated_side));
        let none = |_| Keyring::default();
        let members: Vec<StreamId> = ids(&wanted_with_days(&world.state, world.owner, &ring, &days, none, now()));
        assert!(ids(&wants).iter().all(|stream| members.contains(stream)), "every stream the bot follows is one members follow");

        let sealer = days.sealer(&world.state).unwrap();
        let message = post(&world.state, world.general, world.owner, "the plan for friday");
        let plain = encode_entry(&WirePayload::Event(ServerEvent::MessageCreate { message })).unwrap();
        let sealed = seal_day_entry(&sealer, server, Lane::Channel(world.general), &plain, now()).unwrap();
        assert_eq!(lanes.open_day_entry(server, Lane::Channel(world.general), &sealed), Some(plain.clone()));
        let elsewhere = seal_day_entry(&sealer, server, Lane::Channel(world.side), &plain, now()).unwrap();
        assert_eq!(lanes.open_day_entry(server, Lane::Channel(world.side), &elsewhere), None, "another channel's messages stay shut");
        assert_eq!(lanes.open_day_entry(server, Lane::Channel(world.general), &elsewhere), None);

        let at = (epoch.id, epoch.at);
        let answer = lanes.seal_day_entry(server, Lane::Channel(world.general), at, &plain, now()).unwrap();
        assert!(!answer.windows(6).any(|w| w == b"friday"));
        assert_eq!(open_day_entry(&days, server, Lane::Channel(world.general), &answer), Some(plain.clone()), "members read what the bot writes");
        assert_eq!(lanes.seal_day_entry(server, Lane::Channel(world.side), at, &plain, now()), None);
        assert_eq!(lanes.seal_day_entry(server, Lane::State, at, &plain, now()), None);
    }
}
