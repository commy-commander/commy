use crate::handler::{Track, TrackSource, VoiceJob};
use crate::player::{self, Control, Ending, Pcm, DEFAULT_VOLUME};
use crate::radio;
use crate::BotStore;
use commy_core::{ChannelId, ServerId, UserId};
use commy_net::media::{MediaHello, MediaPacket};
use commy_net::node::{blob_sources, MediaChannel};
use commy_net::CommyNode;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

pub const REDIAL_EVERY: Duration = Duration::from_secs(5);
pub const MAX_TRACK_BYTES: u64 = 40 * 1024 * 1024;

pub type Links = Arc<Mutex<HashMap<UserId, UnboundedSender<MediaPacket>>>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackDone {
    pub server: ServerId,
    pub id: u64,
    pub error: Option<String>,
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
}

impl Room {
    fn new(channel: ChannelId) -> Self {
        Self {
            channel,
            links: Links::default(),
            dialing: Arc::default(),
            seq: Arc::default(),
            playing: None,
            volume: DEFAULT_VOLUME,
        }
    }

    fn stop(&mut self) {
        if let Some(playing) = self.playing.take() {
            let _ = playing.control.send(Control::Stop);
        }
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
}

pub fn should_dial(our_node: &str, their_node: &str) -> bool {
    our_node < their_node
}

impl Rooms {
    pub fn new() -> (Self, UnboundedReceiver<TrackDone>) {
        let (done, finished) = tokio::sync::mpsc::unbounded_channel();
        (Self { rooms: HashMap::new(), done }, finished)
    }

    pub fn channel(&self, server: ServerId) -> Option<ChannelId> {
        self.rooms.get(&server).map(|r| r.channel)
    }

    pub fn linked(&self, server: ServerId) -> Vec<UserId> {
        self.rooms.get(&server).map(|r| r.links.lock().unwrap_or_else(|e| e.into_inner()).keys().copied().collect()).unwrap_or_default()
    }

    pub fn run(&mut self, node: &CommyNode, store: &Arc<BotStore>, jobs: Vec<(ServerId, VoiceJob)>) {
        for (server, job) in jobs {
            match job {
                VoiceJob::Join(channel) => {
                    if self.channel(server) != Some(channel) {
                        if let Some(mut old) = self.rooms.remove(&server) {
                            old.stop();
                        }
                        self.rooms.insert(server, Room::new(channel));
                    }
                    self.dial(node, store, server);
                }
                VoiceJob::Leave => {
                    if let Some(mut room) = self.rooms.remove(&server) {
                        room.stop();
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
        room.links.lock().unwrap_or_else(|e| e.into_inner()).insert(user, hold(media));
    }

    pub fn tend(&mut self, node: &CommyNode, store: &Arc<BotStore>) {
        let servers: Vec<ServerId> = self.rooms.keys().copied().collect();
        for server in servers {
            let seated = seated_in(store, server);
            if let Some(room) = self.rooms.get(&server) {
                room.links.lock().unwrap_or_else(|e| e.into_inner()).retain(|user, link| seated.contains_key(user) && !link.is_closed());
            }
            self.dial(node, store, server);
        }
    }

    fn dial(&mut self, node: &CommyNode, store: &Arc<BotStore>, server: ServerId) {
        let Some(room) = self.rooms.get(&server) else { return };
        let me = store.bot().profile().id;
        let ours = node.node_id_hex();
        let linked: HashSet<UserId> = room.links.lock().unwrap_or_else(|e| e.into_inner()).keys().copied().collect();
        for (user, theirs) in seated_in(store, server) {
            if user == me || linked.contains(&user) || !should_dial(&ours, &theirs) {
                continue;
            }
            if !room.dialing.lock().unwrap_or_else(|e| e.into_inner()).insert(user) {
                continue;
            }
            let (dialer, links, dialing) = (node.media_dialer(), room.links.clone(), room.dialing.clone());
            let hello = MediaHello::Voice { user: me, channel: room.channel };
            tokio::spawn(async move {
                match dialer.connect(&theirs, hello).await {
                    Ok(media) => {
                        links.lock().unwrap_or_else(|e| e.into_inner()).insert(user, hold(media));
                    }
                    Err(e) => tracing::debug!("voice link not made yet: {e:#}"),
                }
                dialing.lock().unwrap_or_else(|e| e.into_inner()).remove(&user);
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

fn hold(media: MediaChannel) -> UnboundedSender<MediaPacket> {
    let MediaChannel { mut incoming, outgoing, connection, .. } = media;
    tokio::spawn(async move {
        while incoming.recv().await.is_some() {}
        drop(connection);
    });
    outgoing
}

fn broadcast(links: &Links, seq: &AtomicU32, data: Vec<u8>) {
    let seq = seq.fetch_add(1, Ordering::Relaxed);
    links.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, link| link.send(MediaPacket::Opus { seq, data: data.clone() }).is_ok());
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
}
