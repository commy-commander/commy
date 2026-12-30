use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use chrono::Utc;
use commy_audio::codec::{ArrivalOrderDecoder, VoiceEncoder};
use commy_audio::speaking::{frame_has_signal, SpeakingDetector};
use commy_core::dm::{CallNote, CallSignal, DmAction, DmMessage};
use commy_core::{ChannelId, ServerEvent, ServerId, UserId};
use commy_net::node::{MediaChannel, MediaGate};
use commy_net::media::TalkOver;
use commy_net::pet_line::PetLine;
use commy_net::{DmEnvelope, MediaHello, MediaPacket, WirePayload};
use commy_view::afk::{self, IdleVoice};
use commy_view::calls::{self, CallBook, CallStep, DeviceNeed, DmCall, DmCallView, VoiceGates};
use commy_view::liveness::BEAT;
use commy_view::sync_host::{RoomRelay, ROOM_RELAY_DOWN};
use commy_view::voice_links;
use iroh::endpoint::Connection;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use crate::rt::spawn_local;

use super::{parse, to_json, Args, Session};
use crate::client::Seat;
use crate::dm_book;
use crate::recording::Recorder;
use crate::voice_prefs;

const RING_FOR: Duration = Duration::from_millis(calls::RING_FOR_MS as u64);
const TEND_EVERY: Duration = Duration::from_secs(1);
const QUIET_CHECK: Duration = Duration::from_millis(250);
const QUIET_AFTER_MS: i64 = 250;

pub(super) enum Gate {
    Call(UserId, ChannelId, String),
    Room(ChannelId),
}

pub(super) type Admit = Arc<StdMutex<Option<Gate>>>;

#[derive(Default)]
pub(super) struct Voice {
    pub(super) personal: Option<super::profile::Personal>,
    book: CallBook,
    muted: bool,
    deafened: bool,
    link: Option<Link>,
    recorder: Option<Recorder>,
    input_ms: i64,
    pub(super) online_since: Option<web_time::Instant>,
    pub(super) gate_tending: bool,
}

struct Link {
    server: Option<ServerId>,
    channel: ChannelId,
    me: UserId,
    since_ms: i64,
    encoder: VoiceEncoder,
    seq: u32,
    mine: SpeakingDetector,
    spoke_ms: i64,
    active_ms: i64,
    leaving_idle: bool,
    peers: HashMap<UserId, Peer>,
    answered: HashMap<UserId, i64>,
    siblings: HashMap<String, web_time::Instant>,
    unanswered: calls::Unanswered,
    generation: u64,
    gates: VoiceGates,
    pet_line: PetLine,
}

struct Peer {
    node: String,
    decoder: ArrivalOrderDecoder,
    generation: u64,
    out: Option<mpsc::UnboundedSender<MediaPacket>>,
    connection: Option<Connection>,
    dialing: bool,
    linked_at: Option<web_time::Instant>,
    join: Option<i64>,
    bot: bool,
    theirs: SpeakingDetector,
    heard_ms: i64,
    frames_in: u64,
    frames_out: u64,
}

impl Peer {
    fn new(node: &str) -> Self {
        Self {
            node: node.to_string(),
            decoder: ArrivalOrderDecoder::new(),
            generation: 0,
            out: None,
            connection: None,
            dialing: false,
            linked_at: None,
            join: None,
            bot: false,
            theirs: SpeakingDetector::default(),
            heard_ms: 0,
            frames_in: 0,
            frames_out: 0,
        }
    }

    fn close(&mut self, why: &[u8]) {
        self.out = None;
        self.linked_at = None;
        self.join = None;
        if let Some(connection) = self.connection.take() {
            connection.close(0u32.into(), why);
        }
    }
}

impl Peer {
    fn follow_join(&mut self, since: Option<i64>) -> bool {
        let link = self.linked_at.filter(|_| self.out.is_some()).map(|at| (self.node.as_str(), at.elapsed()));
        if voice_links::link_outlived(link, true, &self.node, self.join, since) {
            self.close(b"joined again");
            return true;
        }
        if link.is_some() && since.is_some() {
            self.join = since;
        }
        false
    }
}

impl Link {
    fn new(server: Option<ServerId>, channel: ChannelId, me: UserId) -> Self {
        Self {
            server,
            channel,
            me,
            since_ms: now_ms(),
            encoder: VoiceEncoder::new(),
            seq: 0,
            mine: SpeakingDetector::default(),
            spoke_ms: 0,
            active_ms: 0,
            leaving_idle: false,
            peers: HashMap::new(),
            answered: HashMap::new(),
            siblings: HashMap::new(),
            unanswered: calls::Unanswered::default(),
            generation: 0,
            gates: VoiceGates::default(),
            pet_line: PetLine::default(),
        }
    }

    fn peer(&mut self, user: UserId, node: &str) -> &mut Peer {
        let peer = self.peers.entry(user).or_insert_with(|| Peer::new(node));
        if !peer.node.eq_ignore_ascii_case(node) {
            peer.close(b"moved");
            *peer = Peer::new(node);
        }
        peer
    }
}

fn devices_for(voice: &Voice, gates: &VoiceGates) -> DeviceNeed {
    let quiet = voice.muted || voice.deafened || gates.mutes() || gates.deafens() || gates.audience;
    DeviceNeed::in_call(quiet, gates.afk, voice.recorder.is_some())
}

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

pub(super) fn media_gate(admit: Admit, shares: super::share::ShareGate) -> MediaGate {
    Arc::new(move |peer, hello| {
        if let Some((feed, _, channel)) = crate::sharing::feed_of(hello) {
            return shares.lock().unwrap().contains(&(feed, channel));
        }
        let MediaHello::Voice { user, channel } = hello else { return false };
        let node = data_encoding::HEXLOWER.encode(&peer);
        match admit.lock().unwrap().as_ref() {
            Some(Gate::Call(u, c, n)) => u == user && c == channel && n.eq_ignore_ascii_case(&node),
            Some(Gate::Room(c)) => c == channel,
            None => false,
        }
    })
}

impl Session {
    pub(super) fn voice_settings(&self) -> Value {
        let personal = self.personal();
        let voice = self.voice.borrow();
        let mut settings = json!({
            "noise_cancellation": true,
            "echo_cancellation": true,
            "auto_level": true,
            "muted": voice.muted,
            "deafened": voice.deafened,
            "pronouns": personal.pronouns,
            "presence_until": personal.presence_until,
            "status_until": personal.status_until,
            "output_volume": 1,
            "stream_volume": 1,
            "input_gain": 1,
            "input_device": null,
            "output_device": null,
            "user_volumes": {},
            "muted_users": [],
            "input_mode": "voice_activity",
            "talk_key": crate::mic_gate::DEFAULT_TALK_KEY,
            "talk_release_ms": crate::mic_gate::DEFAULT_RELEASE_MS,
            "auto_sensitivity": true,
            "sensitivity_db": -45,
            "mute_hotkey": "",
            "deafen_hotkey": "",
            "voice_filter": "off",
            "afk_timeout_minutes": personal.afk_timeout_minutes.unwrap_or(afk::DEFAULT_TIMEOUT_MINUTES),
        });
        drop(voice);
        let local = self.host.load(voice_prefs::LOCAL_VOICE_KEY).and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
        voice_prefs::overlay_local_voice(&mut settings, local);
        let changed = self.mic.borrow_mut().configure(crate::mic_gate::MicSettings::of(&settings));
        if let Some(held) = changed {
            let server = self.voice.borrow().link.as_ref().and_then(|link| link.server);
            self.emit("voice-filter-held", json!({ "held": held, "server": server.map(|s| s.to_string()), "news": true }));
        }
        settings
    }

    fn voice_filter_allowed(&self) -> (Option<ServerId>, bool) {
        let server = self.voice.borrow().link.as_ref().and_then(|link| link.server);
        let allowed = server.is_none_or(|server| self.read_state(server, |state, me| Ok(state.server.permissions_for(me).can_use_voice_filters())).unwrap_or(true));
        (server, allowed)
    }

    pub(super) fn announce_voice_filter(&self, joining: bool) {
        let (server, allowed) = self.voice_filter_allowed();
        let changed = self.mic.borrow_mut().allow_filter(allowed).is_some();
        if changed || joining {
            let held = self.mic.borrow().filter_held_back();
            self.emit("voice-filter-held", json!({ "held": held, "server": server.map(|s| s.to_string()), "news": changed }));
        }
    }

    pub fn filter_test_frame(&self, pcm: &[i16]) -> Vec<i16> {
        self.mic.borrow_mut().test_frame(pcm)
    }

    fn press_talk(self: &Rc<Self>, pressed: bool) {
        let Some(press) = self.mic.borrow_mut().press(pressed) else {
            if self.mic.borrow().settings().push_to_talk {
                self.emit("talk-key", json!(true));
            }
            return;
        };
        let wait = Duration::from_millis(u64::from(self.mic.borrow().settings().release_ms));
        let this = self.clone();
        spawn_local(async move {
            n0_future::time::sleep(wait).await;
            if this.mic.borrow_mut().release(press) {
                this.emit("talk-key", json!(false));
            }
        });
    }

    pub(super) fn voice_deafened(&self) -> bool {
        let voice = self.voice.borrow();
        voice.deafened || voice.link.as_ref().is_some_and(|link| link.gates.deafens())
    }

    pub(super) fn voice_link_open(&self) -> bool {
        self.voice.borrow().link.is_some()
    }

    pub(super) fn tend_devices(&self) {
        let need = {
            let voice = self.voice.borrow();
            let Some(link) = voice.link.as_ref() else { return };
            devices_for(&voice, &link.gates)
        };
        self.host.hold_devices(need);
    }

    pub(super) fn set_recorder(&self, recorder: Option<Recorder>) -> Option<Recorder> {
        std::mem::replace(&mut self.voice.borrow_mut().recorder, recorder)
    }

    pub(super) fn voice_here(&self, server: ServerId) -> Option<(ChannelId, i64)> {
        self.seat_here(server).map(|seat| (seat.channel, seat.since_ms))
    }

    pub(super) fn seat_here(&self, server: ServerId) -> Option<Seat> {
        let voice = self.voice.borrow();
        let link = voice.link.as_ref().filter(|link| link.server == Some(server))?;
        Some(Seat { channel: link.channel, since_ms: link.since_ms, muted: voice.muted, deafened: voice.deafened })
    }

    fn call_view(&self, call: &DmCall, state: &str, reason: Option<&str>) -> DmCallView {
        let name = {
            let client = self.client.borrow();
            let servers = client.servers.lock().unwrap();
            dm_book::known_name(&self.dms.borrow().store, &servers, call.partner)
        };
        call.view(name, state, reason, now_ms())
    }

    fn announce(&self, call: &DmCall, state: &str, reason: Option<&str>) -> DmCallView {
        let view = self.call_view(call, state, reason);
        self.emit("dm-call", json!(view));
        view
    }

    fn speaking(&self, user: UserId, speaking: bool) {
        self.emit("voice-speaking", json!({ "user": user.to_string(), "speaking": speaking }));
    }

    pub(super) async fn call_command(self: &Rc<Self>, cmd: &str, args: Args) -> Result<Value, String> {
        match cmd {
            "get_dm_call" => {
                let call = self.voice.borrow().book.current().cloned();
                match call {
                    Some(call) => to_json(&self.call_view(&call, call.state(), None)),
                    None => Ok(Value::Null),
                }
            }
            "start_dm_call" => {
                let (_, partner) = self.recipient(args.user_id.as_ref())?;
                self.leave_room().await;
                let call = self.voice.borrow_mut().book.start(partner, now_ms())?;
                if let Err(e) = self.send_call_signal(partner, call.channel, CallSignal::Ring).await {
                    self.voice.borrow_mut().book.end();
                    return Err(e);
                }
                self.ring_timeout(call.channel);
                to_json(&self.announce(&call, "ringing", None))
            }
            "answer_dm_call" => {
                let accept = args.accept.unwrap_or(false);
                let call = self.voice.borrow_mut().book.answer(accept)?;
                if !accept {
                    let _ = self.send_call_signal(call.partner, call.channel, CallSignal::Decline).await;
                    self.announce(&call, "ended", Some("declined"));
                    return Ok(Value::Null);
                }
                self.leave_room().await;
                if let Err(e) = self.send_call_signal(call.partner, call.channel, CallSignal::Accept).await {
                    self.end_call(false, "failed").await;
                    return Err(e);
                }
                self.connect(call).await.map(|_| Value::Null)
            }
            "end_dm_call" => {
                self.end_call(true, "hung_up").await;
                Ok(Value::Null)
            }
            "set_voice_channel" => {
                let server: ServerId = parse(args.server_id.as_ref(), "server")?;
                let channel: Option<ChannelId> = args.channel_id.as_ref().map(|c| parse(Some(c), "channel")).transpose()?;
                match channel {
                    Some(channel) => {
                        let joining_this_server = self.voice.borrow().link.as_ref().and_then(|link| link.server) != Some(server);
                        if joining_this_server {
                            let switch = self.node.lock().await.as_ref().map(commy_net::CommyNode::relay_switch);
                            let wanted = self.room_relay_of(server);
                            if let Some(text) = wanted.and_then(|wanted| wanted.refusal_before_joining(|url| switch.as_ref().is_some_and(|s| s.failed_recently(url)))) {
                                return Err(text.to_string());
                            }
                            if let Some(wait) = self.voice_wait(server).await {
                                return Err(wait.refusal());
                            }
                        }
                        self.join_room(server, channel).await?
                    }
                    None => {
                        if self.voice_here(server).is_some() {
                            self.leave_room().await;
                        }
                    }
                }
                Ok(Value::Null)
            }
            "get_voice_settings" => Ok(self.voice_settings()),
            "press_talk" => {
                self.press_talk(args.pressed.unwrap_or(false));
                Ok(Value::Null)
            }
            "talk_to_pet" => self.talk_to_pet(parse(args.server_id.as_ref(), "server")?, args.pressed.unwrap_or(false)),
            "set_afk_timeout" => {
                let mut personal = self.personal();
                personal.afk_timeout_minutes = Some(afk::clamp_timeout_minutes(args.minutes.unwrap_or(0)));
                self.save_personal(personal);
                Ok(self.voice_settings())
            }
            "note_user_activity" => {
                self.voice.borrow_mut().input_ms = now_ms();
                Ok(Value::Null)
            }
            "voice_stats" => {
                let checker = self.node.lock().await.as_ref().map(commy_net::CommyNode::connection_checker);
                self.voice_stats(checker)
            }
            "set_muted" => {
                self.voice.borrow_mut().muted = args.muted.unwrap_or(false);
                self.quiet_down(true);
                self.tend_devices();
                self.say_voice_flags();
                Ok(self.voice_settings())
            }
            "set_deafened" => {
                {
                    let mut voice = self.voice.borrow_mut();
                    voice.deafened = args.deafened.unwrap_or(false);
                    voice.muted |= voice.deafened;
                }
                self.quiet_down(true);
                self.tend_devices();
                self.say_voice_flags();
                Ok(self.voice_settings())
            }
            _ => Err(format!("{cmd} is not available in the web app yet")),
        }
    }

    async fn join_room(self: &Rc<Self>, server: ServerId, channel: ChannelId) -> Result<(), String> {
        if self.voice_here(server).is_some_and(|(here, _)| here == channel) {
            return Ok(());
        }
        let (muted, deafened) = {
            let voice = self.voice.borrow();
            (voice.muted, voice.deafened)
        };
        let since = Utc::now().timestamp();
        let joined = self.client.borrow().voice_state(server, Some(channel), muted, deafened, Some(since))?;
        let me = self.client.borrow().profile().ok_or("Your servers are not unlocked yet")?.id;
        self.drop_screen();
        self.end_call(true, "hung_up").await;
        let previous = self.voice.borrow().link.as_ref().and_then(|link| link.server).filter(|s| *s != server);
        if let Some(previous) = previous {
            self.say_left(previous);
        }
        self.hang_up_media();
        let _ = self.host.start_voice().await;
        let mut link = Link::new(Some(server), channel, me);
        link.since_ms = self.read_state(server, |state, me| Ok(state.voice_join_stamp(me, link.since_ms))).unwrap_or(link.since_ms);
        self.voice.borrow_mut().link = Some(link);
        self.refresh_gates();
        *self.admit.lock().unwrap() = Some(Gate::Room(channel));
        self.announce_voice_filter(true);
        self.say_seat(server, Some(joined)).await;
        self.say_here(server);
        self.emit("server-event", json!(server.to_string()));
        spawn_local(self.clone().keep_voice(channel));
        spawn_local(self.clone().say_seat_again(server, channel));
        self.follow_room_relay();
        Ok(())
    }

    async fn say_seat_again(self: Rc<Self>, server: ServerId, channel: ChannelId) {
        n0_future::time::sleep(Duration::from_secs(commy_view::activities::SAY_SEAT_AGAIN_SECS)).await;
        if self.voice_here(server).is_some_and(|(here, _)| here == channel) {
            self.keep_seat();
        }
    }

    pub(super) fn follow_room_relay(self: &Rc<Self>) {
        let this = self.clone();
        spawn_local(async move {
            let Some(switch) = this.node.lock().await.as_ref().map(commy_net::CommyNode::relay_switch) else { return };
            let server = this.voice.borrow().link.as_ref().and_then(|link| link.server);
            let Some(wanted) = server.map_or(Some(RoomRelay::Ours), |server| this.room_relay_of(server)) else { return };
            let refusal = match wanted {
                RoomRelay::Ours => {
                    let _ = switch.use_room(None).await;
                    None
                }
                RoomRelay::Theirs { url, public_fallback } => match switch.use_room(Some(&url)).await {
                    Ok(_) => None,
                    Err(_) if public_fallback => switch.use_public().await.err().map(|_| ROOM_RELAY_DOWN),
                    Err(_) => Some(ROOM_RELAY_DOWN),
                },
                RoomRelay::Public => switch.use_public().await.err().map(|_| ROOM_RELAY_DOWN),
                RoomRelay::Unavailable(text) => Some(text),
            };
            if let (Some(server), Some(text)) = (server, refusal) {
                this.leave_room_without_a_relay(server, text).await;
            }
        });
    }

    async fn leave_room_without_a_relay(self: &Rc<Self>, server: ServerId, text: &str) {
        if self.voice_here(server).is_none() {
            return;
        }
        self.leave_room().await;
        self.emit("voice-relay-down", json!({ "server": server.to_string(), "text": text }));
    }

    pub(super) fn seat_taken_from_another_server(&self, server: ServerId, event: &ServerEvent) -> bool {
        let Some(ours) = self.node_hex() else { return false };
        let joined = self.voice.borrow().link.as_ref().filter(|link| link.server.is_some_and(|here| here != server)).map(|link| link.since_ms);
        joined.is_some_and(|joined_ms| self.client.borrow().seat_taken_elsewhere(event, &ours, joined_ms))
    }

    pub(super) fn give_seat_to_sibling(self: &Rc<Self>) {
        let Some(server) = self.voice.borrow().link.as_ref().and_then(|link| link.server) else { return };
        let this = self.clone();
        spawn_local(async move {
            this.leave_room().await;
            this.emit("voice-elsewhere", json!(server.to_string()));
        });
    }

    pub(super) fn moved_me(&self, server: ServerId, event: &ServerEvent) -> Option<Option<ChannelId>> {
        let ServerEvent::VoiceMove { user, channel, .. } = event else { return None };
        let me = self.client.borrow().profile().map(|p| p.id);
        (me == Some(*user) && self.voice_here(server).is_some()).then_some(*channel)
    }

    pub(super) fn follow_voice_move(self: &Rc<Self>, server: ServerId, moved: Option<Option<ChannelId>>) {
        let Some(channel) = moved else { return };
        let name = channel.and_then(|c| {
            let client = self.client.borrow();
            let servers = client.servers.lock().unwrap();
            servers.get(&server).and_then(|s| s.server.channel(c)).map(|c| c.name.clone())
        });
        if channel.is_some() && name.is_none() {
            return;
        }
        let this = self.clone();
        spawn_local(async move {
            let moved = match channel {
                Some(channel) => this.join_room(server, channel).await.is_ok(),
                None => {
                    this.leave_room().await;
                    true
                }
            };
            if moved {
                this.emit("voice-moved", json!({ "server": server.to_string(), "channel": channel.map(|c| c.to_string()), "name": name }));
            }
        });
    }

    pub(super) async fn leave_room(self: &Rc<Self>) {
        let server = self.voice.borrow().link.as_ref().and_then(|link| link.server);
        let Some(server) = server else { return };
        self.hang_up_media();
        self.follow_room_relay();
        self.say_left(server);
    }

    fn say_left(self: &Rc<Self>, server: ServerId) {
        let Ok(left) = self.client.borrow().voice_state(server, None, false, false, None) else { return };
        let this = self.clone();
        spawn_local(async move {
            this.say_seat(server, Some(left)).await;
            this.say_here(server);
            this.emit("server-event", json!(server.to_string()));
        });
    }

    async fn say_seat(&self, server: ServerId, voice: Option<WirePayload>) {
        let Some(node) = self.node_bytes() else { return };
        let device = self.client.borrow().device_payload(server, &node, self.seat_here(server));
        for payload in device.into_iter().chain(voice) {
            self.send_voice(server, &payload).await;
        }
    }

    pub(super) fn answer_sibling(self: &Rc<Self>, server: ServerId, node: String) {
        let owed = {
            let mut voice = self.voice.borrow_mut();
            let Some(link) = voice.link.as_mut().filter(|link| link.server == Some(server)) else { return };
            let due = voice_links::sibling_answer_due(link.siblings.get(&node).map(|at| at.elapsed()));
            if due {
                link.siblings.insert(node, web_time::Instant::now());
            }
            due
        };
        if owed {
            self.keep_seat();
        }
    }

    fn keep_seat(self: &Rc<Self>) {
        let Some(server) = self.voice.borrow().link.as_ref().and_then(|link| link.server) else { return };
        let Some(seat) = self.seat_here(server) else { return };
        let Ok(voice) = self.client.borrow().voice_state(server, Some(seat.channel), seat.muted, seat.deafened, Some(seat.since_ms / 1000)) else {
            return;
        };
        let this = self.clone();
        spawn_local(async move { this.say_seat(server, Some(voice)).await });
    }

    fn say_voice_flags(self: &Rc<Self>) {
        let (server, channel, since, muted, deafened) = {
            let voice = self.voice.borrow();
            let Some(link) = voice.link.as_ref() else { return };
            let Some(server) = link.server else { return };
            (server, link.channel, link.since_ms / 1000, voice.muted, voice.deafened)
        };
        let Ok(payload) = self.client.borrow().voice_state(server, Some(channel), muted, deafened, Some(since)) else { return };
        let this = self.clone();
        spawn_local(async move {
            this.send_voice(server, &payload).await;
            this.emit("server-event", json!(server.to_string()));
        });
    }

    pub(super) async fn send_voice(&self, server: ServerId, payload: &WirePayload) {
        self.publish(server, payload);
        let node = self.node.lock().await;
        if let Some(node) = node.as_ref().filter(|node| node.neighbor_count(server) > 0) {
            let _ = node.broadcast(server, payload.clone()).await;
        }
    }

    pub(super) async fn hang_up_on_farewell(self: &Rc<Self>) {
        let server = self.voice.borrow().link.as_ref().and_then(|link| link.server);
        let Some(server) = server else { return };
        self.hang_up_media();
        let device = self.node_bytes().and_then(|node| self.client.borrow().device_payload(server, &node, None));
        let left = self.client.borrow().voice_state(server, None, false, false, None).ok();
        for payload in device.into_iter().chain(left) {
            self.publish(server, &payload);
        }
    }

    async fn send_call_signal(self: &Rc<Self>, to: UserId, call: ChannelId, note: impl Into<CallNote>) -> Result<(), String> {
        self.send_call_dm(to, |me| DmMessage::acting(me, to, DmAction::call(call, note), "")).await
    }

    async fn send_hang_up(self: &Rc<Self>, call: &DmCall) -> Result<(), String> {
        self.send_call_dm(call.partner, |me| commy_view::dms::hang_up(me, call.partner, call.channel, call.active)).await
    }

    async fn send_call_dm(self: &Rc<Self>, to: UserId, message: impl FnOnce(UserId) -> DmMessage) -> Result<(), String> {
        let (me, identity) = self.me_and_key().ok_or("Your servers are not unlocked yet")?;
        let node = self.node_hex().ok_or("Your servers are not unlocked yet")?;
        let mut message = message(me.id);
        message.sign(&node, &identity);
        let envelope = DmEnvelope::new(message, self.profile_for(&me, to));
        if self.deliver_call(&identity, to, envelope).await {
            Ok(())
        } else {
            Err("they are offline right now".into())
        }
    }

    pub(super) fn on_call_signal(self: &Rc<Self>, from: UserId, node: String, channel: ChannelId, note: CallNote) {
        let step = self.voice.borrow_mut().book.on_signal(from, &node, channel, note, now_ms());
        match step {
            CallStep::Nothing => {}
            CallStep::Reply(reply) => {
                let this = self.clone();
                spawn_local(async move {
                    let _ = this.send_call_signal(from, channel, reply).await;
                });
            }
            CallStep::Ringing(call) => {
                self.announce(&call, "ringing", None);
                self.ring_timeout(channel);
            }
            CallStep::Connect(call) => {
                let this = self.clone();
                spawn_local(async move {
                    if this.connect(call).await.is_err() {
                        this.end_call(true, "failed").await;
                    }
                });
            }
            CallStep::Changed(call) => {
                if !call.partner_camera {
                    self.watching.borrow_mut().end(crate::watching::Feed::Camera, call.partner, None);
                }
                self.announce(&call, call.state(), None);
            }
            CallStep::Activity { call, by, step } => {
                let heard = commy_view::calls::heard_call_activity(call.channel, by, &step);
                self.emit(heard.event(), heard.payload());
            }
            CallStep::Ended { call, reason } => {
                self.hang_up_media();
                self.announce(&call, "ended", Some(reason));
            }
        }
    }

    pub(super) async fn call_activity(self: &Rc<Self>, step: commy_core::CallActivity) -> Result<serde_json::Value, String> {
        let (me, _) = self.me_and_key().ok_or("Your servers are not unlocked yet")?;
        let call = self.voice.borrow_mut().book.local_activity(me.id, &step)?;
        if matches!(step, commy_core::CallActivity::Set { .. }) {
            let heard = commy_view::calls::heard_call_activity(call.channel, me.id, &step);
            self.emit(heard.event(), heard.payload());
        }
        self.send_call_signal(call.partner, call.channel, CallNote::Activity(step)).await?;
        Ok(serde_json::Value::Null)
    }

    pub(super) fn active_call(&self) -> Option<DmCall> {
        self.voice.borrow().book.active().cloned()
    }

    pub(super) fn call_admits(&self, user: UserId, channel: ChannelId, node: &str) -> bool {
        self.voice.borrow().book.admits(user, channel, node)
    }

    pub(super) fn call_camera_peer(&self, user: UserId) -> Option<(ChannelId, String)> {
        let voice = self.voice.borrow();
        let call = voice.book.active().filter(|c| c.partner == user && c.partner_camera)?;
        Some((call.channel, call.node.clone()?))
    }

    pub(super) async fn tell_call_camera(self: &Rc<Self>, call: &DmCall, on: bool) {
        let _ = self.send_call_signal(call.partner, call.channel, CallNote::Camera { on }).await;
    }

    pub(super) fn settled_elsewhere(&self, partner: UserId, channel: ChannelId, signal: CallSignal) {
        let settled = self.voice.borrow_mut().book.settled_elsewhere(partner, channel, signal);
        if let Some(call) = settled {
            self.announce(&call, "ended", Some("elsewhere"));
        }
    }

    fn ring_timeout(self: &Rc<Self>, channel: ChannelId) {
        let this = self.clone();
        spawn_local(async move {
            n0_future::time::sleep(RING_FOR).await;
            let step = this.voice.borrow_mut().book.ring_out(channel);
            if let CallStep::Ended { call, reason } = step {
                if call.outgoing {
                    let _ = this.send_call_signal(call.partner, call.channel, CallSignal::HangUp).await;
                }
                this.announce(&call, "ended", Some(reason));
            }
        });
    }

    async fn connect(self: &Rc<Self>, call: DmCall) -> Result<(), String> {
        let (me, _) = self.me_and_key().ok_or("Your servers are not unlocked yet")?;
        self.leave_room().await;
        let _ = self.host.start_voice().await;
        let Some(call) = self.voice.borrow_mut().book.connected(call.channel, now_ms()) else {
            self.release_mic();
            return Err("the call ended".into());
        };
        let mut link = Link::new(None, call.channel, me.id);
        if let Some(node) = call.node.as_deref() {
            link.peer(call.partner, node);
        }
        self.voice.borrow_mut().link = Some(link);
        self.tend_devices();
        *self.admit.lock().unwrap() = call.node.clone().map(|node| Gate::Call(call.partner, call.channel, node));
        self.announce(&call, "active", None);
        spawn_local(self.clone().keep_voice(call.channel));
        Ok(())
    }

    pub(super) async fn end_call(self: &Rc<Self>, notify: bool, reason: &str) {
        let Some(call) = self.voice.borrow_mut().book.end() else { return };
        self.hang_up_media();
        if notify {
            let _ = self.send_hang_up(&call).await;
        }
        self.announce(&call, "ended", Some(reason));
    }

    pub(super) fn hang_up_media(&self) {
        self.end_shares();
        *self.admit.lock().unwrap() = None;
        let link = self.voice.borrow_mut().link.take();
        let Some(mut link) = link else { return };
        let mut quiet = Vec::new();
        if link.mine.reset() {
            quiet.push(link.me);
        }
        for (user, peer) in link.peers.iter_mut() {
            peer.close(b"call ended");
            if peer.theirs.reset() {
                quiet.push(*user);
            }
        }
        for user in quiet {
            self.speaking(user, false);
        }
        self.release_mic();
    }

    fn release_mic(&self) {
        if self.voice.borrow().recorder.is_none() {
            self.host.stop_voice();
        }
    }

    async fn keep_voice(self: Rc<Self>, channel: ChannelId) {
        let mut since_tend = TEND_EVERY;
        let mut since_beat = Duration::ZERO;
        loop {
            if self.voice.borrow().link.as_ref().map(|link| link.channel) != Some(channel) {
                return;
            }
            self.quiet_down(false);
            if since_tend >= TEND_EVERY {
                since_tend = Duration::ZERO;
                self.tend(channel);
            }
            if since_beat >= BEAT {
                since_beat = Duration::ZERO;
                self.keep_seat();
            }
            n0_future::time::sleep(QUIET_CHECK).await;
            since_tend += QUIET_CHECK;
            since_beat += QUIET_CHECK;
        }
    }

    fn targets(&self, channel: ChannelId) -> Option<Vec<(UserId, String)>> {
        let voice = self.voice.borrow();
        let link = voice.link.as_ref().filter(|link| link.channel == channel)?;
        match link.server {
            Some(server) => Some(self.client.borrow().voice_targets(server, channel)),
            None => Some(voice.book.active().filter(|call| call.channel == channel).and_then(|call| Some((call.partner, call.node.clone()?))).into_iter().collect()),
        }
    }

    fn tend(self: &Rc<Self>, channel: ChannelId) {
        self.refresh_gates();
        let Some(ours) = self.node_hex() else { return };
        let room = self.voice.borrow().link.as_ref().and_then(|link| link.server);
        if let Some(server) = room {
            if self.client.borrow().voice_moved_away(server, &ours) {
                self.hang_up_media();
                self.say_here(server);
                self.emit("voice-elsewhere", json!(server.to_string()));
                self.emit("server-event", json!(server.to_string()));
                return;
            }
            if self.leave_if_idle(server, channel) {
                return;
            }
        }
        if let Some(server) = room {
            self.client.borrow().hear_voice_peers(server, &self.live_peers());
        }
        let Some(targets) = self.targets(channel) else { return };
        let mut gone = Vec::new();
        let mut dial = Vec::new();
        let mut answer = false;
        {
            let mut voice = self.voice.borrow_mut();
            let Some(link) = voice.link.as_mut() else { return };
            let wanted: HashMap<UserId, String> = targets.into_iter().collect();
            if link.server.is_some() {
                link.peers.retain(|user, peer| {
                    let keep = wanted.contains_key(user);
                    if !keep {
                        peer.close(b"left");
                        if peer.theirs.reset() {
                            gone.push(*user);
                        }
                    }
                    keep
                });
            }
            let room = link.server;
            link.unanswered.keep_only(|user| wanted.contains_key(user));
            for (user, node) in wanted {
                let since = room.and_then(|server| self.client.borrow().voice_join(server, user));
                let after_us = since.is_some_and(|since| since > link.since_ms);
                if after_us && voice_links::new_join(link.answered.get(&user).copied(), true, since) {
                    link.answered.extend(since.map(|since| (user, since)));
                    answer = true;
                }
                let peer = link.peer(user, &node);
                if room.is_some() && peer.follow_join(since) && peer.theirs.reset() {
                    gone.push(user);
                }
                let (linked, dialing) = (peer.out.is_some(), peer.dialing);
                if !dialing && link.unanswered.dials(user, &ours, &node, linked, now_ms()) {
                    if let Some(peer) = link.peers.get_mut(&user) {
                        peer.dialing = true;
                    }
                    dial.push((user, node));
                }
            }
        }
        if answer {
            self.keep_seat();
        }
        for user in gone {
            self.speaking(user, false);
        }
        for (user, node) in dial {
            spawn_local(self.clone().dial(channel, user, node));
        }
    }

    fn live_peers(&self) -> Vec<(UserId, String)> {
        let voice = self.voice.borrow();
        let Some(link) = voice.link.as_ref() else { return Vec::new() };
        link.peers.iter().filter(|(_, peer)| peer.out.is_some()).map(|(user, peer)| (*user, peer.node.clone())).collect()
    }

    fn idle_secs(&self) -> Option<i64> {
        let voice = self.voice.borrow();
        let link = voice.link.as_ref().filter(|link| !link.leaving_idle)?;
        let last = voice.input_ms.max(link.active_ms).max(link.since_ms);
        Some((now_ms() - last) / 1000)
    }

    fn leave_if_idle(self: &Rc<Self>, server: ServerId, channel: ChannelId) -> bool {
        let Some(idle) = self.idle_secs() else { return false };
        let personal = self.personal().afk_timeout_minutes.unwrap_or(afk::DEFAULT_TIMEOUT_MINUTES) as i64 * 60;
        let Some(ours) = self.node_hex() else { return false };
        let step = self.read_state(server, |state, me| {
            let timeout = afk::voice_timeout_secs(personal, state.server.afk_timeout_minutes);
            let name = |afk: ChannelId| state.server.channel(afk).map(|c| c.name.clone());
            Ok(match afk::idle_voice_step(state, state.server.permissions_for(me), me, &ours, channel, idle, timeout) {
                IdleVoice::MoveTo(afk) => Some((Some(afk), name(afk))),
                IdleVoice::Leave => Some((None, None)),
                IdleVoice::Stay => None,
            })
        });
        let Ok(Some((to, name))) = step else { return false };
        if let Some(link) = self.voice.borrow_mut().link.as_mut() {
            link.leaving_idle = true;
        }
        let this = self.clone();
        spawn_local(async move {
            match to {
                Some(afk) => match this.join_room(server, afk).await {
                    Ok(()) => this.emit("afk-moved", json!({ "server": server.to_string(), "channel": afk.to_string(), "name": name })),
                    Err(_) => {
                        if let Some(link) = this.voice.borrow_mut().link.as_mut().filter(|link| link.channel == channel) {
                            link.leaving_idle = false;
                        }
                    }
                },
                None => {
                    this.leave_room().await;
                    this.emit("afk-disconnected", Value::Null);
                }
            }
        });
        true
    }

    async fn dial(self: Rc<Self>, channel: ChannelId, user: UserId, theirs: String) {
        let me = self.voice.borrow().link.as_ref().map(|link| link.me);
        let dialer = {
            let node = self.node.lock().await;
            node.as_ref().map(|node| {
                node.reach_via_relays(std::slice::from_ref(&theirs));
                node.media_dialer()
            })
        };
        let dialed = match (me, dialer) {
            (Some(me), Some(dialer)) => dialer.connect(&theirs, MediaHello::Voice { user: me, channel }).await.ok(),
            _ => None,
        };
        if let Some(peer) = self.voice.borrow_mut().link.as_mut().and_then(|link| link.peers.get_mut(&user)) {
            peer.dialing = false;
        }
        if let Some(media) = dialed {
            self.attach(channel, user, theirs, media);
        }
    }

    pub(super) async fn run_media(self: Rc<Self>, mut incoming: mpsc::UnboundedReceiver<MediaChannel>) {
        while let Some(media) = incoming.recv().await {
            if crate::sharing::feed_of(&media.hello).is_some() {
                self.add_share_viewer(media);
                continue;
            }
            let MediaHello::Voice { user, channel } = media.hello else { continue };
            let node = data_encoding::HEXLOWER.encode(&media.peer);
            let room = self.voice.borrow().link.as_ref().filter(|link| link.channel == channel).map(|link| link.server);
            let welcome = match room {
                Some(Some(server)) => self.client.borrow().voice_peer_ok(server, user, &node, channel),
                Some(None) => self.voice.borrow().book.admits(user, channel, &node),
                None => false,
            };
            if welcome {
                self.attach(channel, user, node, media);
            } else {
                media.connection.close(0u32.into(), b"not in this call");
            }
        }
    }

    fn attach(self: &Rc<Self>, channel: ChannelId, user: UserId, node: String, media: MediaChannel) {
        let MediaChannel { mut incoming, outgoing, connection, .. } = media;
        let room = self.voice.borrow().link.as_ref().filter(|link| link.channel == channel).and_then(|link| link.server);
        let caller = room.map(|server| self.client.borrow().caller(server, user)).unwrap_or_default();
        let generation = {
            let mut voice = self.voice.borrow_mut();
            let Some(link) = voice.link.as_mut().filter(|link| link.channel == channel) else {
                connection.close(0u32.into(), b"call ended");
                return;
            };
            link.generation += 1;
            let generation = link.generation;
            let hello = caller.pet.then(|| link.pet_line.linked(user, link.me, now_ms()));
            let peer = link.peer(user, &node);
            if let Some(old) = peer.connection.replace(connection) {
                old.close(0u32.into(), b"replaced");
            }
            peer.generation = generation;
            if let Some(hello) = hello {
                let _ = outgoing.send(hello);
            }
            peer.out = Some(outgoing);
            peer.linked_at = Some(web_time::Instant::now());
            peer.join = caller.joined;
            peer.bot = caller.bot;
            peer.decoder = ArrivalOrderDecoder::new();
            generation
        };
        if caller.pet {
            self.say_pet_line();
        }
        let this = self.clone();
        spawn_local(async move {
            while let Some(packet) = incoming.recv().await {
                if !this.heard(user, generation, packet) {
                    return;
                }
            }
            let mut voice = this.voice.borrow_mut();
            let peer = voice.link.as_mut().and_then(|link| link.peers.get_mut(&user)).filter(|peer| peer.generation == generation);
            if let Some(peer) = peer {
                peer.out = None;
                peer.connection = None;
                let lost_the_pet = voice.link.as_mut().is_some_and(|link| link.pet_line.lost(user));
                drop(voice);
                if lost_the_pet {
                    this.say_pet_line();
                }
            }
        });
    }

    fn say_pet_line(&self) {
        let line = self.voice.borrow().link.as_ref().map(|link| link.pet_line.view(link.me));
        if let Some(line) = line {
            self.emit("pet-line", line);
        }
    }

    fn talk_to_pet(&self, server: ServerId, pressed: bool) -> Result<Value, String> {
        let pet = self.read_state(server, |state, _| Ok(commy_view::pet::out_loud(state)))?.ok_or(commy_view::pet::NO_VOICE)?;
        let (here, line) = {
            let mut voice = self.voice.borrow_mut();
            let link = voice.link.as_mut().filter(|link| link.server == Some(server)).ok_or(commy_view::pet::NOT_IN_CALL)?;
            if pressed {
                link.pet_line.press(pet, now_ms());
            } else {
                link.pet_line.let_go();
            }
            let wish = link.pet_line.wish(link.me);
            let here = link.peers.get(&pet).and_then(|peer| peer.out.as_ref()).is_some_and(|out| out.send(wish).is_ok());
            (here, link.pet_line.view(link.me))
        };
        self.say_pet_line();
        Ok(json!({ "here": here, "line": line }))
    }

    fn told_by_pet(&self, user: UserId, generation: u64, with: Option<UserId>, over: Option<TalkOver>) -> bool {
        let changed = {
            let mut voice = self.voice.borrow_mut();
            let Some(link) = voice.link.as_mut().filter(|link| link.peers.get(&user).is_some_and(|peer| peer.generation == generation)) else { return false };
            link.pet_line.told(user, link.me, with, over)
        };
        if changed {
            self.say_pet_line();
        }
        true
    }

    fn heard(&self, user: UserId, generation: u64, packet: MediaPacket) -> bool {
        if let MediaPacket::PetTalk { with, over } = packet {
            return self.told_by_pet(user, generation, with, over);
        }
        let mut voice = self.voice.borrow_mut();
        let now = now_ms();
        let gated = voice.link.as_ref().is_some_and(|link| link.gates.deafens() || link.gates.silenced(user, now));
        let deafened = voice.deafened || gated;
        let peer = voice.link.as_mut().and_then(|link| link.peers.get_mut(&user)).filter(|peer| peer.generation == generation);
        let Some(peer) = peer else { return false };
        let frames = match packet {
            MediaPacket::Opus { seq, data } => peer.decoder.decode(seq, &data),
            MediaPacket::Voice { pcm, .. } => vec![pcm],
            _ => return true,
        };
        peer.heard_ms = now;
        peer.frames_in += 1;
        let change = frames.iter().filter_map(|pcm| peer.theirs.push(pcm)).last();
        drop(voice);
        if let Some(speaking) = change {
            self.speaking(user, speaking);
        }
        if !deafened {
            for pcm in &frames {
                self.host.play_voice(&user.to_string(), pcm);
            }
        }
        true
    }

    pub fn voice_frame(&self, pcm: &[i16]) {
        let mut voice = self.voice.borrow_mut();
        if let Some(recorder) = voice.recorder.as_mut() {
            recorder.push(pcm);
        }
        if voice.muted {
            return;
        }
        let Some(link) = voice.link.as_mut() else { return };
        let now = now_ms();
        if link.gates.keeps_me_quiet(link.me, now) {
            return;
        }
        let mut pcm = pcm.to_vec();
        if !self.mic.borrow_mut().process(&mut pcm) {
            return;
        }
        link.spoke_ms = now;
        if frame_has_signal(&pcm) {
            link.active_ms = now;
        }
        let change = link.mine.push(&pcm);
        let me = link.me;
        if let Some(data) = link.encoder.encode(&pcm) {
            for (user, peer) in link.peers.iter_mut() {
                if peer.bot && !link.pet_line.hears_me(*user, me) {
                    continue;
                }
                if let Some(out) = &peer.out {
                    if out.send(MediaPacket::Opus { seq: link.seq, data: data.clone() }).is_ok() {
                        peer.frames_out += 1;
                    }
                }
            }
        }
        link.seq = link.seq.wrapping_add(1);
        drop(voice);
        if let Some(speaking) = change {
            self.speaking(me, speaking);
        }
    }

    pub(super) fn refresh_gates(&self) {
        self.announce_voice_filter(false);
        let here = self.voice.borrow().link.as_ref().and_then(|link| Some((link.server?, link.channel, link.me)));
        let Some((server, channel, me)) = here else { return };
        let Ok(gates) = self.read_state(server, |state, _| Ok(VoiceGates::of(state, channel, me, Utc::now()))) else { return };
        let was = {
            let mut voice = self.voice.borrow_mut();
            let Some(link) = voice.link.as_mut().filter(|link| link.server == Some(server) && link.channel == channel) else { return };
            std::mem::replace(&mut link.gates, gates.clone())
        };
        if (was.muted, was.deafened) != (gates.muted, gates.deafened) {
            self.emit("voice-moderated", json!({ "muted": gates.muted, "deafened": gates.deafened }));
        }
        if was.audience != gates.audience {
            self.emit("stage-role", json!({ "audience": gates.audience }));
        }
        if was.afk != gates.afk {
            self.emit("voice-afk", json!({ "server": server.to_string(), "channel": channel.to_string(), "afk": gates.afk }));
        }
        if gates.keeps_me_quiet(me, now_ms()) {
            self.quiet_down(true);
        }
        self.tend_devices();
    }

    pub(super) fn my_timeout(&self, event: &ServerEvent) -> Option<Option<i64>> {
        let ServerEvent::MemberTimeout { user, until, .. } = event else { return None };
        let me = self.client.borrow().profile().map(|p| p.id);
        (me == Some(*user)).then(|| until.map(|t| t.timestamp_millis()))
    }

    fn voice_stats(&self, checker: Option<commy_net::ConnectionChecker>) -> Result<Value, String> {
        let voice = self.voice.borrow();
        let link = voice.link.as_ref().ok_or("not in voice")?;
        let client = self.client.borrow();
        let servers = client.servers.lock().unwrap();
        let name_of = |user: UserId| match link.server.and_then(|server| servers.get(&server)) {
            Some(state) => state.profiles.get(&user).map(|p| p.visible_name().to_string()).unwrap_or_default(),
            None => dm_book::known_name(&self.dms.borrow().store, &servers, user),
        };
        let links: Vec<Value> = link
            .peers
            .iter()
            .filter(|(_, peer)| peer.out.is_some())
            .filter_map(|(user, peer)| Some((user, peer, peer.connection.as_ref()?)))
            .map(|(user, peer, connection)| {
                let stats = connection.stats();
                let rtt = connection.paths().iter().find(|p| p.is_selected()).map(|p| p.rtt()).unwrap_or_default();
                let path = commy_net::link_path(connection);
                json!({
                    "user": user.to_string(),
                    "name": name_of(*user),
                    "rtt_ms": rtt.as_secs_f32() * 1000.0,
                    "loss_pct": stats.lost_packets as f32 * 100.0 / stats.udp_tx.datagrams.max(1) as f32,
                    "lost_packets": stats.lost_packets,
                    "sent_packets": stats.udp_tx.datagrams,
                    "jitter_ms": 0.0,
                    "path": path.kind,
                    "relay": path.relay,
                    "addr": path.addr,
                    "tx_bytes": stats.udp_tx.bytes,
                    "rx_bytes": stats.udp_rx.bytes,
                    "frames_in": peer.frames_in,
                    "frames_out": peer.frames_out,
                })
            })
            .collect();
        let me = client.profile().zip(checker).map(|(profile, checker)| {
            let mut own = serde_json::to_value(checker.now()).unwrap_or_default();
            own["user"] = json!(profile.id.to_string());
            let name = name_of(profile.id);
            own["name"] = json!(if name.is_empty() { profile.visible_name().to_string() } else { name });
            own
        });
        Ok(json!({
            "me": me,
            "links": links,
            "codec": "Opus, 48 kHz mono, 10 ms frames",
            "bitrate_kbps": commy_audio::codec::VOICE_BITRATE / 1000,
        }))
    }

    fn quiet_down(&self, mine_now: bool) {
        let now = now_ms();
        let mut stopped = Vec::new();
        {
            let mut voice = self.voice.borrow_mut();
            let muted = voice.muted;
            let Some(link) = voice.link.as_mut() else { return };
            let muted = muted || link.gates.keeps_me_quiet(link.me, now);
            let mine_quiet = (mine_now && muted) || now - link.spoke_ms >= QUIET_AFTER_MS;
            if mine_quiet && link.mine.reset() {
                stopped.push(link.me);
            }
            for (user, peer) in link.peers.iter_mut() {
                if now - peer.heard_ms >= QUIET_AFTER_MS && peer.theirs.reset() {
                    stopped.push(*user);
                }
            }
        }
        for user in stopped {
            self.speaking(user, false);
        }
    }
}


#[cfg(test)]
mod device_tests {
    use super::*;

    #[test]
    fn muting_closes_the_browser_mic_and_keeps_the_speakers() {
        let mut voice = Voice::default();
        let gates = VoiceGates::default();
        assert_eq!(devices_for(&voice, &gates), DeviceNeed { mic: true, speaker: true });
        voice.muted = true;
        assert_eq!(devices_for(&voice, &gates), DeviceNeed { mic: false, speaker: true });
        voice.muted = false;
        voice.deafened = true;
        assert!(!devices_for(&voice, &gates).mic);
        let server_muted = VoiceGates { muted: true, ..VoiceGates::default() };
        assert!(!devices_for(&Voice::default(), &server_muted).mic);
    }

    #[test]
    fn the_afk_room_lets_go_of_mic_and_speakers_unless_a_voice_message_is_recording() {
        let afk = VoiceGates { afk: true, ..VoiceGates::default() };
        let mut voice = Voice::default();
        assert_eq!(devices_for(&voice, &afk), DeviceNeed::default());
        voice.recorder = Some(Recorder::new(1));
        assert_eq!(devices_for(&voice, &afk), DeviceNeed { mic: true, speaker: true });
    }
}
