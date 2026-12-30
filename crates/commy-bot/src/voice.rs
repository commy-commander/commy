use crate::handler::{Track, TrackSource, VoiceJob};
use crate::line::{Chat, Packet, VoiceLine};
use crate::player::{self, Control, Ending, Pcm, DEFAULT_VOLUME};
use crate::radio;
use crate::BotStore;
use commy_core::{ChannelId, ServerId, UserId};
use commy_net::media::{MediaHello, MediaPacket, TalkOver};
use commy_net::node::{blob_sources, MediaChannel};
use commy_net::CommyNode;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{Sender, UnboundedReceiver, UnboundedSender};

pub const REDIAL_EVERY: Duration = Duration::from_secs(5);
pub const MAX_TRACK_BYTES: u64 = 40 * 1024 * 1024;

pub type Links = Arc<Mutex<HashMap<UserId, UnboundedSender<MediaPacket>>>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackDone {
    pub server: ServerId,
    pub id: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TalkAsked {
    pub server: ServerId,
    pub channel: ChannelId,
    pub user: UserId,
    pub wish: Wish,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Talk,
    Stop,
    LinkEnded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended {
    pub server: ServerId,
    pub user: UserId,
    pub talk: u64,
    pub seconds: u32,
    pub over: Option<TalkOver>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TalkNews {
    Asked(TalkAsked),
    Over(Ended),
}

struct Ear {
    user: UserId,
    talk: u64,
    packets: Sender<Packet>,
}

type Ears = Arc<Mutex<Option<Ear>>>;

fn held<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone)]
struct Listening {
    server: ServerId,
    channel: ChannelId,
    ears: Ears,
    news: UnboundedSender<TalkNews>,
}

impl Listening {
    fn heard(&self, user: UserId, packet: MediaPacket) {
        match packet {
            MediaPacket::Opus { seq, data } => {
                if let Some(ear) = held(&self.ears).as_ref().filter(|ear| ear.user == user) {
                    let _ = ear.packets.try_send((seq, data));
                }
            }
            MediaPacket::PetTalk { with, .. } => self.tell(user, if with == Some(user) { Wish::Talk } else { Wish::Stop }),
            _ => {}
        }
    }

    fn tell(&self, user: UserId, wish: Wish) {
        let _ = self.news.send(TalkNews::Asked(TalkAsked { server: self.server, channel: self.channel, user, wish }));
    }
}

struct Playing {
    id: u64,
    control: std::sync::mpsc::Sender<Control>,
}

struct Room {
    channel: ChannelId,
    links: Links,
    dialing: Arc<Mutex<HashSet<UserId>>>,
    seq: Arc<AtomicU32>,
    playing: Option<Playing>,
    volume: u8,
    listening: Listening,
    follows_talk: HashSet<UserId>,
}

impl Room {
    fn new(server: ServerId, channel: ChannelId, news: UnboundedSender<TalkNews>) -> Self {
        Self {
            channel,
            links: Links::default(),
            dialing: Arc::default(),
            seq: Arc::default(),
            playing: None,
            volume: DEFAULT_VOLUME,
            listening: Listening { server, channel, ears: Ears::default(), news },
            follows_talk: HashSet::new(),
        }
    }

    fn talking_to(&self) -> Option<UserId> {
        held(&self.listening.ears).as_ref().map(|ear| ear.user)
    }

    fn stop_listening(&self) {
        *held(&self.listening.ears) = None;
    }

    fn say_who_is_heard(&self, over: Option<TalkOver>) {
        for user in &self.follows_talk {
            self.answer(*user, over);
        }
    }

    fn answer(&self, user: UserId, over: Option<TalkOver>) {
        if let Some(link) = held(&self.links).get(&user) {
            let _ = link.send(MediaPacket::PetTalk { with: self.talking_to(), over });
        }
    }

    fn stop(&mut self) {
        if let Some(playing) = self.playing.take() {
            let _ = playing.control.send(Control::Stop);
        }
    }

    fn close(&mut self) {
        self.stop();
        self.stop_listening();
    }

    fn control(&self, control: Control) {
        if let Some(playing) = &self.playing {
            let _ = playing.control.send(control);
        }
    }
}

pub struct Rooms {
    rooms: HashMap<ServerId, Room>,
    done: UnboundedSender<TrackDone>,
    news: UnboundedSender<TalkNews>,
    talks: u64,
}

pub fn should_dial(our_node: &str, their_node: &str) -> bool {
    our_node < their_node
}

impl Rooms {
    pub fn new() -> (Self, UnboundedReceiver<TrackDone>, UnboundedReceiver<TalkNews>) {
        let (done, finished) = tokio::sync::mpsc::unbounded_channel();
        let (news, talks) = tokio::sync::mpsc::unbounded_channel();
        (Self { rooms: HashMap::new(), done, news, talks: 0 }, finished, talks)
    }

    pub fn wants_to_talk(&mut self, asked: &TalkAsked) -> bool {
        let Some(room) = self.rooms.get_mut(&asked.server).filter(|room| room.channel == asked.channel) else { return false };
        let heard = room.talking_to();
        let linked = held(&room.links).get(&asked.user).is_some_and(|link| !link.is_closed());
        if linked {
            room.follows_talk.insert(asked.user);
        }
        match asked.wish {
            Wish::Talk if linked && heard.is_none() => return true,
            Wish::Talk => room.answer(asked.user, heard.filter(|user| *user != asked.user).map(|_| TalkOver::Busy)),
            Wish::Stop if heard == Some(asked.user) => room.stop_listening(),
            Wish::LinkEnded if !linked => {
                room.follows_talk.remove(&asked.user);
                if heard == Some(asked.user) {
                    room.stop_listening();
                }
            }
            Wish::Stop | Wish::LinkEnded => room.answer(asked.user, None),
        }
        false
    }

    pub fn talk(&mut self, asked: &TalkAsked, chat: Result<Chat, TalkOver>) {
        let Some(room) = self.rooms.get(&asked.server) else { return };
        let chat = match chat {
            Ok(chat) => chat,
            Err(why) => return room.answer(asked.user, Some(why)),
        };
        self.talks += 1;
        let (server, user, talk) = (asked.server, asked.user, self.talks);
        let (links, seq) = (room.links.clone(), room.seq.clone());
        let (packets, line) = VoiceLine::open(move |data| broadcast(&links, &seq, data));
        *held(&room.listening.ears) = Some(Ear { user, talk, packets });
        room.say_who_is_heard(None);
        let news = self.news.clone();
        tokio::spawn(async move {
            let started = Instant::now();
            let over = chat(line).await;
            let _ = news.send(TalkNews::Over(Ended { server, user, talk, seconds: started.elapsed().as_secs() as u32, over }));
        });
    }

    pub fn talk_over(&mut self, ended: &Ended) {
        let Some(room) = self.rooms.get(&ended.server) else { return };
        let another = held(&room.listening.ears).as_ref().is_some_and(|ear| ear.talk != ended.talk);
        if !another {
            room.stop_listening();
            room.say_who_is_heard(ended.over);
        }
    }

    pub fn channel(&self, server: ServerId) -> Option<ChannelId> {
        self.rooms.get(&server).map(|r| r.channel)
    }

    pub fn linked(&self, server: ServerId) -> Vec<UserId> {
        self.rooms.get(&server).map(|r| held(&r.links).keys().copied().collect()).unwrap_or_default()
    }

    pub fn run(&mut self, node: &CommyNode, store: &Arc<BotStore>, jobs: Vec<(ServerId, VoiceJob)>) {
        for (server, job) in jobs {
            match job {
                VoiceJob::Join(channel) => {
                    if self.channel(server) != Some(channel) {
                        if let Some(mut old) = self.rooms.remove(&server) {
                            old.close();
                        }
                        self.rooms.insert(server, Room::new(server, channel, self.news.clone()));
                    }
                    self.dial(node, store, server);
                }
                VoiceJob::Leave => {
                    if let Some(mut room) = self.rooms.remove(&server) {
                        room.close();
                    }
                }
                VoiceJob::Play(track) => self.play(node, store, server, track),
                VoiceJob::Pause(paused) => self.rooms.get(&server).into_iter().for_each(|r| r.control(Control::Pause(paused))),
                VoiceJob::Stop => {
                    if let Some(room) = self.rooms.get_mut(&server) {
                        room.stop();
                    }
                }
                VoiceJob::Volume(volume) => {
                    if let Some(room) = self.rooms.get_mut(&server) {
                        room.volume = volume;
                        room.control(Control::Volume(volume));
                    }
                }
            }
        }
    }

    pub fn attach(&mut self, media: MediaChannel) {
        let MediaHello::Voice { user, channel } = media.hello else { return };
        let Some(room) = self.rooms.values_mut().find(|r| r.channel == channel) else { return };
        let link = hold(media, user, room.listening.clone());
        held(&room.links).insert(user, link);
    }

    pub fn tend(&mut self, node: &CommyNode, store: &Arc<BotStore>) {
        let servers: Vec<ServerId> = self.rooms.keys().copied().collect();
        for server in servers {
            let seated = seated_in(store, server);
            if let Some(room) = self.rooms.get(&server) {
                held(&room.links).retain(|user, link| seated.contains_key(user) && !link.is_closed());
                if room.talking_to().is_some_and(|user| !held(&room.links).contains_key(&user)) {
                    room.stop_listening();
                }
            }
            self.dial(node, store, server);
        }
    }

    fn dial(&mut self, node: &CommyNode, store: &Arc<BotStore>, server: ServerId) {
        let Some(room) = self.rooms.get(&server) else { return };
        let me = store.bot().profile().id;
        let ours = node.node_id_hex();
        let linked: HashSet<UserId> = held(&room.links).keys().copied().collect();
        for (user, theirs) in seated_in(store, server) {
            if user == me || linked.contains(&user) || !should_dial(&ours, &theirs) {
                continue;
            }
            if !held(&room.dialing).insert(user) {
                continue;
            }
            let (dialer, links, dialing, listening) = (node.media_dialer(), room.links.clone(), room.dialing.clone(), room.listening.clone());
            let hello = MediaHello::Voice { user: me, channel: room.channel };
            tokio::spawn(async move {
                match dialer.connect(&theirs, hello).await {
                    Ok(media) => {
                        held(&links).insert(user, hold(media, user, listening));
                    }
                    Err(e) => tracing::debug!("voice link not made yet: {e:#}"),
                }
                held(&dialing).remove(&user);
            });
        }
    }

    fn play(&mut self, node: &CommyNode, store: &Arc<BotStore>, server: ServerId, track: Track) {
        let neighbors = node.neighbors(server);
        let fetcher = node.blob_fetcher();
        let done = self.done.clone();
        let Some(room) = self.rooms.get_mut(&server) else {
            let _ = done.send(TrackDone { server, id: track.id, error: Some("not in a voice channel".into()) });
            return;
        };
        room.stop();
        let (control, controls) = std::sync::mpsc::channel();
        room.playing = Some(Playing { id: track.id, control });
        let (links, seq, volume) = (room.links.clone(), room.seq.clone(), room.volume);
        let _ = store;
        tokio::spawn(async move {
            let id = track.id;
            let opened = open(track.source, fetcher, neighbors).await;
            let ending = match opened {
                Ok(pcm) => tokio::task::spawn_blocking(move || {
                    player::play(pcm, controls, volume, |data| broadcast(&links, &seq, data))
                })
                .await
                .unwrap_or_else(|e| Ending::Failed(e.to_string())),
                Err(e) => Ending::Failed(e.to_string()),
            };
            let error = match ending {
                Ending::Finished | Ending::Stopped => None,
                Ending::Failed(reason) => Some(reason),
            };
            let _ = done.send(TrackDone { server, id, error });
        });
    }

    pub fn finished(&mut self, done: &TrackDone) -> bool {
        let Some(room) = self.rooms.get_mut(&done.server) else { return false };
        if room.playing.as_ref().is_some_and(|p| p.id == done.id) {
            room.playing = None;
        }
        true
    }

    pub fn servers(&self) -> Vec<ServerId> {
        self.rooms.keys().copied().collect()
    }
}

fn hold(media: MediaChannel, user: UserId, listening: Listening) -> UnboundedSender<MediaPacket> {
    let MediaChannel { mut incoming, outgoing, connection, .. } = media;
    tokio::spawn(async move {
        while let Some(packet) = incoming.recv().await {
            listening.heard(user, packet);
        }
        drop(connection);
        listening.tell(user, Wish::LinkEnded);
    });
    outgoing
}

fn broadcast(links: &Links, seq: &AtomicU32, data: Vec<u8>) {
    let seq = seq.fetch_add(1, Ordering::Relaxed);
    held(links).retain(|_, link| link.send(MediaPacket::Opus { seq, data: data.clone() }).is_ok());
}

fn seated_in(store: &Arc<BotStore>, server: ServerId) -> HashMap<UserId, String> {
    let bot = store.bot();
    let Some(channel) = bot.seat(server).map(|s| s.channel) else { return HashMap::new() };
    let Some(state) = bot.replica(server).and_then(|r| r.state.as_ref()) else { return HashMap::new() };
    state
        .voice_states
        .iter()
        .filter(|(_, room)| **room == channel)
        .filter_map(|(user, _)| Some((*user, state.voice_node(*user)?)))
        .collect()
}

pub fn admits(store: &BotStore, peer: [u8; 32], hello: &MediaHello) -> bool {
    let MediaHello::Voice { user, channel } = *hello else { return false };
    let bot = store.bot();
    let node = data_encoding::HEXLOWER.encode(&peer);
    let admitted = bot.seats().filter(|(_, seat)| seat.channel == channel).any(|(server, _)| {
        bot.replica(server).and_then(|r| r.state.as_ref()).is_some_and(|state| state.media_peer_ok(user, &node, channel, true))
    });
    admitted
}

async fn open(source: TrackSource, fetcher: commy_net::node::BlobFetcher, neighbors: Vec<[u8; 32]>) -> anyhow::Result<Pcm> {
    match source {
        TrackSource::File { blob, provider, size, name } => {
            if size > MAX_TRACK_BYTES {
                anyhow::bail!("that file is larger than {} MB", MAX_TRACK_BYTES / 1024 / 1024);
            }
            let sources = blob_sources(provider.as_deref().unwrap_or_default(), neighbors);
            let bytes = fetcher
                .fetch_from(&blob, sources.iter().map(String::as_str), MAX_TRACK_BYTES)
                .await
                .map_err(|_| anyhow::anyhow!("nobody who has that file is online"))?;
            let extension = player::extension_of(&name).map(str::to_string);
            tokio::task::spawn_blocking(move || Pcm::from_bytes(bytes, extension.as_deref())).await?
        }
        TrackSource::Stream { url } => {
            let (response, extension) = radio::open(&url).await?;
            let (chunks, reader) = player::chunk_pipe(radio::PIPE_DEPTH);
            tokio::spawn(radio::pump(response, chunks));
            tokio::task::spawn_blocking(move || Pcm::from_reader(reader, extension.as_deref())).await?
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lower_node_dials() {
        assert!(should_dial("0a", "0b"));
        assert!(!should_dial("0b", "0a"));
    }

    #[test]
    fn closed_links_drop_out_of_the_broadcast() {
        let links = Links::default();
        let (open, mut heard) = tokio::sync::mpsc::unbounded_channel();
        let (closed, gone) = tokio::sync::mpsc::unbounded_channel();
        drop(gone);
        let (a, b) = (UserId::new(), UserId::new());
        links.lock().unwrap().insert(a, open);
        links.lock().unwrap().insert(b, closed);
        let seq = AtomicU32::new(7);
        broadcast(&links, &seq, vec![1, 2, 3]);
        assert_eq!(heard.try_recv().unwrap(), MediaPacket::Opus { seq: 7, data: vec![1, 2, 3] });
        assert_eq!(links.lock().unwrap().keys().copied().collect::<Vec<_>>(), vec![a]);
        broadcast(&links, &seq, vec![4]);
        assert_eq!(heard.try_recv().unwrap(), MediaPacket::Opus { seq: 8, data: vec![4] });
    }
    struct Call {
        rooms: Rooms,
        news: UnboundedReceiver<TalkNews>,
        server: ServerId,
        channel: ChannelId,
    }

    impl Call {
        fn start() -> Self {
            let (mut rooms, _, news) = Rooms::new();
            let (server, channel) = (ServerId::new(), ChannelId::new());
            rooms.rooms.insert(server, Room::new(server, channel, rooms.news.clone()));
            Self { rooms, news, server, channel }
        }

        fn link(&self, user: UserId) -> UnboundedReceiver<MediaPacket> {
            let (link, heard) = tokio::sync::mpsc::unbounded_channel();
            held(&self.rooms.rooms[&self.server].links).insert(user, link);
            heard
        }

        fn sends(&self, user: UserId, packet: MediaPacket) {
            self.rooms.rooms[&self.server].listening.heard(user, packet);
        }

        fn presses(&mut self, user: UserId, on: bool) -> bool {
            self.sends(user, MediaPacket::PetTalk { with: on.then_some(user), over: None });
            let Ok(TalkNews::Asked(asked)) = self.news.try_recv() else { panic!("a press is always passed on") };
            assert_eq!((asked.user, asked.channel), (user, self.channel));
            self.rooms.wants_to_talk(&asked)
        }

        fn starts(&mut self, user: UserId, chat: Result<Chat, TalkOver>) {
            let asked = TalkAsked { server: self.server, channel: self.channel, user, wish: Wish::Talk };
            self.rooms.talk(&asked, chat);
        }
    }

    fn notes(heard: &mut UnboundedReceiver<MediaPacket>) -> Vec<(Option<UserId>, Option<TalkOver>)> {
        std::iter::from_fn(|| heard.try_recv().ok())
            .filter_map(|packet| match packet {
                MediaPacket::PetTalk { with, over } => Some((with, over)),
                _ => None,
            })
            .collect()
    }

    fn counting(frames: Arc<Mutex<usize>>, over: Option<TalkOver>) -> Chat {
        Box::new(move |mut line| {
            Box::pin(async move {
                while let Some(pcm) = line.hear().await {
                    *frames.lock().unwrap() += usize::from(pcm.iter().any(|s| *s != 0));
                }
                over
            })
        })
    }

    #[tokio::test]
    async fn only_the_person_who_pressed_talk_is_heard() {
        let mut call = Call::start();
        let (nova, sam, old_app) = (UserId::new(), UserId::new(), UserId::new());
        let (mut to_nova, mut to_sam, mut to_old_app) = (call.link(nova), call.link(sam), call.link(old_app));
        let mut encoder = commy_audio::codec::VoiceEncoder::new();
        let tone: Vec<i16> = (0..commy_audio::FRAME_SIZE).map(|i| ((i as f32 * 0.06).sin() * 9000.0) as i16).collect();
        let mut sound = |seq| MediaPacket::Opus { seq, data: encoder.encode(&tone).unwrap() };
        let frames = Arc::new(Mutex::new(0));

        call.sends(nova, sound(0));
        assert!(call.presses(nova, true));
        call.starts(nova, Ok(counting(frames.clone(), None)));
        assert_eq!(notes(&mut to_nova), [(Some(nova), None)]);
        assert!(!call.presses(sam, true));
        assert_eq!(notes(&mut to_sam), [(Some(nova), Some(TalkOver::Busy))]);
        for seq in 1..=5 {
            call.sends(sam, sound(seq));
            call.sends(old_app, sound(seq));
        }
        for seq in 1..=5 {
            call.sends(nova, sound(seq));
        }
        assert!(!call.presses(sam, false), "nobody can stop someone else's talk");
        assert_eq!(notes(&mut to_sam), [(Some(nova), None)]);
        assert!(!call.presses(nova, false));
        call.sends(nova, sound(6));
        let Some(TalkNews::Over(ended)) = call.news.recv().await else { panic!("the talk ends") };
        call.rooms.talk_over(&ended);
        let heard = *frames.lock().unwrap();
        assert!((1..=5).contains(&heard), "only what nova said while talking: {heard}");
        assert_eq!((notes(&mut to_nova), notes(&mut to_sam)), (vec![(None, None)], vec![(None, None)]));
        assert!(notes(&mut to_old_app).is_empty(), "an app that never pressed is told nothing");
        assert!(call.presses(sam, true), "it's sam's turn now");
    }

    #[tokio::test]
    async fn losing_the_link_ends_the_talk_and_a_refusal_says_why() {
        let mut call = Call::start();
        let nova = UserId::new();
        let mut to_nova = call.link(nova);
        assert!(call.presses(nova, true));
        call.starts(nova, Err(TalkOver::OutOfCredit));
        assert_eq!(notes(&mut to_nova), [(None, Some(TalkOver::OutOfCredit))]);
        assert!(call.presses(nova, true));
        call.starts(nova, Ok(counting(Arc::default(), None)));
        drop(to_nova);
        let gone = TalkAsked { server: call.server, channel: call.channel, user: nova, wish: Wish::LinkEnded };
        assert!(!call.rooms.wants_to_talk(&gone));
        let ended = tokio::time::timeout(Duration::from_secs(2), call.news.recv()).await.expect("nobody is left to hear");
        assert!(matches!(ended, Some(TalkNews::Over(Ended { user, .. })) if user == nova));
    }
}
