use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use chrono::Utc;
use commy_core::channel_key::{ChannelSecret, KeyId};
use commy_core::{ChannelId, MessageId, ServerEvent, ServerId};
use commy_net::entry_list::EntryList;
use commy_net::sealed::SealKey;
use commy_net::{
    CommyNode, EntryKeyReply, EntryKeyRequest, MirrorRequest, NetEvent, ServerTicket, SharedCatchupStore, WirePayload,
};
use n0_future::FutureExt;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::{mpsc, Mutex};
use crate::rt::spawn_local;

use commy_view::act;
use commy_view::catalog;
use commy_view::pins::Pins;
use commy_view::search::{Page, SearchQuery};

use crate::account::{self, AccountUser, Reply};
use crate::client::{Applied, Client, PollForm};
use crate::dm_book::DmBook;
use crate::host::Host;
use crate::relays::{public_fallback_for, relay_map_of};
use crate::store::WebStore;

mod activities;
mod away;
mod bot_store;
mod calls;
mod checkpoints;
mod cloud_files;
mod community;
mod copy;
mod directory;
mod dms;
mod drive;
mod expressions;
mod files;
mod handoff;
mod invites;
mod join_waits;
mod homes;
mod links;
mod moved;
mod passes;
mod private_dms;
mod private_groups;
mod pictures;
mod plex;
mod profile;
mod screen;
mod servers;
mod share;
mod sync;
mod voice_gate;
mod voice_invites;
mod wake;
mod watch;

const DEVICE_NAME: &str = "Web browser";
const MAX_PREF_KEY: usize = 200;
const MAX_PREFS_PER_CALL: usize = 500;
const FAREWELL_LINGER: std::time::Duration = std::time::Duration::from_millis(300);
const LOOK_FOR_KEY: std::time::Duration = std::time::Duration::from_secs(90);
const RECHECK_ACCOUNT_KEY: std::time::Duration = std::time::Duration::from_secs(5);
const FIND_OLDER_WAIT: std::time::Duration = std::time::Duration::from_secs(8);
const SEARCH_OLDER_WAIT: std::time::Duration = std::time::Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Unlock {
    SignedOut,
    Locked,
    Asking,
    Unlocked,
}

impl Unlock {
    fn name(self) -> &'static str {
        match self {
            Unlock::SignedOut => "signed_out",
            Unlock::Locked => "locked",
            Unlock::Asking => "asking",
            Unlock::Unlocked => "unlocked",
        }
    }
}

struct Status {
    unlock: Unlock,
    detail: String,
    account: Option<AccountUser>,
    device_linked: bool,
    sealed: Option<String>,
    features: Option<account::Features>,
    looking: bool,
    key: Option<SealKey>,
}


enum Started {
    Opened,
    Raced(String),
}


pub struct Session {
    host: Host,
    device_name: String,
    origin: String,
    relays: Vec<String>,
    client: RefCell<Client>,
    status: RefCell<Status>,
    node: Mutex<Option<CommyNode>>,
    store: RefCell<Option<SharedCatchupStore>>,
    sync: RefCell<Option<sync::Live>>,
    dms: RefCell<DmBook>,
    voice: RefCell<calls::Voice>,
    admit: calls::Admit,
    kept: RefCell<pictures::Kept>,
    files_answer: RefCell<cloud_files::Answers>,
    invited: RefCell<HashMap<ServerId, (KeyId, ChannelSecret)>>,
    invited_hosts: RefCell<HashMap<ServerId, String>>,
    sent_behind: RefCell<Vec<(ServerId, commy_core::Message)>>,
    held_changes: RefCell<Vec<(ServerId, WirePayload)>>,
    sending: RefCell<HashSet<MessageId>>,
    told_invite_shut: RefCell<HashSet<ServerId>>,
    invite_claims: RefCell<HashMap<String, String>>,
    invite_pending: RefCell<HashMap<String, (commy_net::invite::InviteLink, commy_net::invite_key::InviteSecrets, Option<String>)>>,
    links: RefCell<links::LinkSafety>,
    homes: RefCell<homes::HomeWatch>,
    moved: RefCell<moved::MoveWatch>,
    away: RefCell<away::Away>,
    watching: RefCell<crate::watching::Watching>,
    video_decoders: RefCell<Vec<commy_net::VideoCodec>>,
    video_chunks: RefCell<std::collections::HashMap<String, commy_net::video_chunks::ChunkQueue>>,
    mic: RefCell<crate::mic_gate::MicGate>,
    shares: RefCell<share::Shares>,
    share_gate: share::ShareGate,
    plex: RefCell<plex::PlexReach>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Args {
    server_id: Option<String>,
    codecs: Option<Vec<String>>,
    plain_video: Option<bool>,
    bot: Option<String>,
    bot_user: Option<String>,
    bot_key: Option<String>,
    slug: Option<String>,
    version: Option<u64>,
    letters: Option<String>,
    effect: Option<String>,
    avatar_border: Option<String>,
    card_effect: Option<String>,
    url: Option<String>,
    host: Option<String>,
    setup_code: Option<String>,
    label: Option<String>,
    trusted: Option<Vec<String>>,
    entry: Option<commy_view::saved::Entry>,
    user_id: Option<String>,
    to_server_id: Option<String>,
    to_channel_id: Option<String>,
    saved: Option<bool>,
    kept: Option<bool>,
    channel_id: Option<String>,
    content: Option<String>,
    reply_to: Option<String>,
    around: Option<String>,
    code: Option<String>,
    password: Option<String>,
    message_id: Option<String>,
    message_ids: Option<Vec<String>>,
    root_id: Option<String>,
    emoji: Option<String>,
    active: Option<bool>,
    pinned: Option<bool>,
    choices: Option<Vec<u8>>,
    name: Option<String>,
    archived: Option<bool>,
    locked: Option<bool>,
    question: Option<String>,
    options: Option<Vec<String>>,
    multi: Option<bool>,
    hours: Option<u32>,
    terms: Option<Vec<String>>,
    from: Option<String>,
    query: Option<String>,
    key: Option<String>,
    page: Option<u32>,
    category: Option<Value>,
    q: Option<String>,
    cursor: Option<String>,
    mentions: Option<String>,
    offset: Option<usize>,
    channels: Option<std::collections::BTreeMap<String, commy_view::reads::ReadMark>>,
    channel_ids: Option<Vec<String>>,
    changes: Option<std::collections::BTreeMap<String, Value>>,
    blocked: Option<bool>,
    policy: Option<String>,
    spam_filter: Option<bool>,
    action: Option<String>,
    note: Option<String>,
    user_ids: Option<Vec<String>>,
    accept: Option<bool>,
    admit: Option<bool>,
    muted: Option<bool>,
    deafened: Option<bool>,
    pressed: Option<bool>,
    jpeg: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    filename: Option<String>,
    data: Option<String>,
    poster: Option<String>,
    which: Option<String>,
    blob: Option<String>,
    provider: Option<String>,
    mime: Option<String>,
    size_bytes: Option<u64>,
    clicked: Option<bool>,
    shared: Option<bool>,
    image: Option<String>,
    expires: Option<String>,
    uses: Option<u32>,
    link: Option<String>,
    ticket: Option<String>,
    origin: Option<String>,
    template: Option<String>,
    kind: Option<String>,
    plex_server: Option<String>,
    plex_library: Option<String>,
    parent_id: Option<String>,
    item_id: Option<String>,
    retention_days: Option<u32>,
    moves: Option<Vec<servers::MoveArg>>,
    role_id: Option<String>,
    role_ids: Option<Vec<String>>,
    view_roles: Option<Vec<String>>,
    send_roles: Option<Vec<String>>,
    permissions: Option<Vec<String>>,
    color: Option<String>,
    look: Option<commy_core::pet::PetLook>,
    ask: Option<String>,
    words: Option<String>,
    tag: Option<String>,
    self_assignable: Option<bool>,
    hoist: Option<bool>,
    mentionable: Option<bool>,
    held: Option<bool>,
    grant: Option<Value>,
    revoke: Option<Vec<String>>,
    access: Option<String>,
    restricted: Option<bool>,
    nickname: Option<String>,
    rules: Option<Value>,
    minutes: Option<u32>,
    limit: Option<u32>,
    seconds: Option<u32>,
    sensitive: Option<bool>,
    public: Option<bool>,
    homes: Option<Vec<String>>,
    require_home: Option<bool>,
    confirm_name: Option<String>,
    username: Option<String>,
    display_name: Option<String>,
    custom_status: Option<String>,
    presence: Option<String>,
    status_emoji: Option<String>,
    about: Option<String>,
    pronouns: Option<String>,
    presence_until: Option<i64>,
    status_until: Option<i64>,
    text: Option<String>,
    volume: Option<f32>,
    mark: Option<Value>,
    stickers: Option<bool>,
    emoticons: Option<bool>,
    emojis_shareable: Option<bool>,
    soundboard_open: Option<bool>,
    shareable: Option<bool>,
    source_server_id: Option<String>,
    event_id: Option<String>,
    title: Option<String>,
    description: Option<String>,
    picture: Option<String>,
    picture_of: Option<String>,
    start: Option<String>,
    end: Option<String>,
    rsvp: Option<String>,
    tags: Option<Value>,
    meta: Option<Value>,
    speaker: Option<bool>,
    raised: Option<bool>,
    tts: Option<bool>,
    command: Option<commy_core::CommandUse>,
    onboarding: Option<Value>,
    enabled: Option<bool>,
    on: Option<bool>,
    switch: Option<String>,
    history_days: Option<u32>,
    megabytes: Option<u32>,
    reason: Option<String>,
    report_id: Option<String>,
    due: Option<i64>,
    id: Option<String>,
    activity: Option<commy_core::Activity>,
    watch: Option<commy_core::MediaWatch>,
    seq: Option<u64>,
    input: Option<commy_core::AnyInput>,
    change: Option<commy_core::QueueChange>,
    server: Option<String>,
    item: Option<String>,
    watched: Option<bool>,
    place: Option<commy_plex::view::Place>,
    pin: Option<u64>,
    state: Option<String>,
    position_ms: Option<u64>,
    choice: Option<commy_plex::view::PlayChoice>,
    session: Option<String>,
}

fn parse<T: std::str::FromStr>(raw: Option<&String>, what: &str) -> Result<T, String> {
    raw.ok_or_else(|| format!("missing {what}"))?.parse().map_err(|_| format!("invalid {what}"))
}

fn to_json<T: serde::Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

impl Session {
    pub fn new(host: Host, origin: String, relays: Option<String>) -> Rc<Self> {
        Self::named(host, origin, relays, DEVICE_NAME)
    }

    pub fn named(host: Host, origin: String, relays: Option<String>, device_name: &str) -> Rc<Self> {
        commy_view::keys::set_private_groups(Some(private_groups::hooks()));
        Rc::new(Self {
            host,
            device_name: device_name.into(),
            origin,
            relays: commy_net::relays::own_relays_from(relays.as_deref()),
            client: RefCell::new(Client::default()),
            status: RefCell::new(Status {
                unlock: Unlock::SignedOut,
                detail: String::new(),
                account: None,
                device_linked: false,
                sealed: None,
                features: None,
                looking: false,
                key: None,
            }),
            node: Mutex::new(None),
            store: RefCell::new(None),
            sync: RefCell::new(None),
            dms: RefCell::new(DmBook::default()),
            voice: RefCell::default(),
            admit: calls::Admit::default(),
            kept: RefCell::default(),
            files_answer: RefCell::default(),
            invited: RefCell::default(),
            invited_hosts: RefCell::default(),
            sent_behind: RefCell::default(),
            held_changes: RefCell::default(),
            sending: RefCell::default(),
            told_invite_shut: RefCell::default(),
            invite_claims: RefCell::default(),
            invite_pending: RefCell::default(),
            links: RefCell::default(),
            homes: RefCell::default(),
            moved: RefCell::default(),
            away: RefCell::default(),
            watching: RefCell::default(),
            video_decoders: RefCell::default(),
            video_chunks: RefCell::default(),
            mic: RefCell::default(),
            shares: RefCell::default(),
            share_gate: share::ShareGate::default(),
            plex: RefCell::default(),
        })
    }

    pub async fn invoke(self: &Rc<Self>, cmd: &str, args: &str) -> Result<Value, String> {
        let args: Args = serde_json::from_str(args).unwrap_or_default();
        self.keep_link_list_fresh();
        self.keep_homes_fresh();
        self.keep_move_checked();
        match cmd {
            "check_link" => self.check_link(args),
            "server_clock" => Ok(json!({ "offset": commy_sync::server_clock::offset_from(crate::rt::now_ms()) })),
            "account_status" => self.account_status().await,
            "verify_account_server" => self.account_status().await,
            "account_sign_out" => self.sign_out().await,
            "web_check_session" => {
                spawn_local(self.clone().follow_kept_list());
                self.check_session().await
            }
            "account_moved_to" => Ok(self.moved_view()),
            "account_delete_start" => self.delete_account_start().await,
            "account_delete_finish" => self.delete_account_finish(args.code.as_deref(), args.password.as_deref()).await,
            "web_unlock" => self.unlock().await,
            "web_try_again" => self.unlock().await,
            "entry_list_use_recovery_code" => self.use_recovery_code(args.code.as_deref().unwrap_or("")).await,
            "entry_list_status" => Ok(self.entry_status()),
            "entry_list_answer_held" => Ok(self.entry_status()),
            "entry_list_earlier" => to_json(&self.earlier_lists().await?),
            "entry_list_bring_back" => to_json(&self.bring_back(args.version.ok_or("Pick an earlier list")?).await?),
            "entry_list_key_copy" => Ok(json!(self.key_copy_kept().await?)),
            "entry_list_set_key_copy" => Ok(json!(self.set_key_copy(args.kept.ok_or("Choose whether your account keeps the key")?).await?)),
            "entry_list_recovery_code" => self.status.borrow().key.as_ref().map(|key| json!(key.to_text())).ok_or_else(|| account::NO_LIST_KEY.to_string()),
            "get_user" => to_json(&self.client.borrow().profile()),
            "list_servers" => {
                let list = self.client.borrow().list_servers();
                to_json(&list.into_iter().map(|s| self.with_host_removal(s)).collect::<Vec<_>>())
            }
            "get_server" => {
                let server: ServerId = parse(args.server_id.as_ref(), "server")?;
                let view = self.client.borrow().get_server(server)?;
                to_json(&commy_view::ServerView { host_removed: self.host_removed(server), host_blocked: self.sync_host_blocked(server), ..view })
            }
            "get_messages" => {
                let server: ServerId = parse(args.server_id.as_ref(), "server")?;
                let channel: ChannelId = parse(args.channel_id.as_ref(), "channel")?;
                let around: Option<MessageId> = args.around.as_ref().map(|a| parse(Some(a), "message")).transpose()?;
                let found = self.client.borrow().get_messages(server, channel, around);
                if found.is_ok() || around.is_none() {
                    return to_json(&found?);
                }
                let shown = || self.client.borrow().get_messages(server, channel, around).is_ok();
                self.deepen_history(server, Some(channel), FIND_OLDER_WAIT, shown).await;
                to_json(&self.client.borrow().get_messages(server, channel, around)?)
            }
            "send_message" => self.send_message(args).await,
            "send_poll" => self.send_poll(args).await,
            "read_state_load" | "read_state_sync" => to_json(&self.read_view(None)),
            "read_state_set" => {
                self.note_reads(args.channels.unwrap_or_default());
                Ok(Value::Null)
            }
            "read_state_mark_read" => {
                let server: ServerId = parse(args.server_id.as_ref(), "server")?;
                let marks = self.client.borrow().latest_marks(server, args.channel_ids.as_deref(), Utc::now().timestamp_millis())?;
                let touched: Vec<String> = marks.keys().cloned().collect();
                self.note_reads(marks);
                to_json(&self.read_view(Some(&touched)))
            }
            "sync_prefs_load" => to_json(&self.prefs()),
            "sync_prefs_set" => {
                let at = Utc::now().timestamp_millis();
                let set = args
                    .changes
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|(key, _)| !key.is_empty() && key.len() <= MAX_PREF_KEY)
                    .take(MAX_PREFS_PER_CALL)
                    .map(|(key, value)| (key, commy_view::reads::PrefPiece { value, at }))
                    .collect();
                self.note_prefs(set);
                Ok(Value::Null)
            }
            "search_messages" => {
                let server: ServerId = parse(args.server_id.as_ref(), "server")?;
                let user = |raw: Option<&String>| raw.map(|u| parse::<commy_core::UserId>(Some(u), "user")).transpose();
                let channel: Option<ChannelId> = args.channel_id.as_ref().map(|c| parse(Some(c), "channel")).transpose()?;
                let query = SearchQuery::new(&args.terms.unwrap_or_default(), user(args.from.as_ref())?, user(args.mentions.as_ref())?, channel);
                let page = args.offset.map_or(Page::newest(), Page::at);
                self.deepen_history(server, channel, SEARCH_OLDER_WAIT, || false).await;
                to_json(&self.client.borrow().search(server, &query, page)?)
            }
            "search_dms" => {
                let user = |raw: Option<&String>| raw.map(|u| parse::<commy_core::UserId>(Some(u), "user")).transpose();
                let query = SearchQuery::new(&args.terms.unwrap_or_default(), user(args.from.as_ref())?, user(args.mentions.as_ref())?, None);
                let partner = user(args.user_id.as_ref())?;
                let page = args.offset.map_or(Page::newest(), Page::at);
                let dms = self.dms.borrow();
                to_json(&self.client.borrow().search_dms(&dms.store, &query, partner, &dms.safety.blocked, page)?)
            }
            "gif_search" => {
                let params = [("q", catalog::gif_query(args.query.as_deref().unwrap_or("")))];
                let found: Option<catalog::Found<catalog::GifHit>> = self.search("gifs", &params).await?;
                to_json(&found.map(|found| catalog::safe_gifs(found.results)))
            }
            "search_games" => {
                let query = args.query.as_deref().unwrap_or("").trim();
                if query.chars().count() < 2 {
                    return Ok(Value::Array(Vec::new()));
                }
                let found: Option<catalog::Found<catalog::GameHit>> = self.search("games", &[("q", query.to_string())]).await?;
                to_json(&catalog::safe_games(found.map(|found| found.results).unwrap_or_default()))
            }
            "sticker_search" => {
                let params = catalog::sticker_params(args.query.as_deref().unwrap_or(""), args.from.as_deref(), args.page);
                let found: Option<catalog::StickerPage> = self.search("stickers", &params).await?;
                to_json(&found.map(catalog::safe_stickers))
            }
            "search_emoji_catalog" => {
                let params = catalog::emoji_params(args.query.as_deref().unwrap_or(""), args.category.as_ref().and_then(Value::as_u64).map(|c| c as u32), args.page);
                let found: Option<catalog::EmojiPage> = self.search("emojis", &params).await?;
                to_json(&catalog::safe_emojis(found.ok_or("This site does not offer emoji search")?))
            }
            "run_connection_check" => {
                let checker = self.node.lock().await.as_ref().map(CommyNode::connection_checker);
                to_json(&checker.ok_or("Commy is still starting its connection")?.run().await)
            }
            "pins_load" => to_json(&self.pins()),
            "pin_channel" => {
                let (server, channel) = (args.server_id.unwrap_or_default(), args.channel_id.unwrap_or_default());
                to_json(&self.change_pins(|pins| pins.set_channel(&server, &channel, args.pinned.unwrap_or(true)))?)
            }
            "pin_dm" => {
                let user = args.user_id.unwrap_or_default();
                to_json(&self.change_pins(|pins| pins.set_dm(&user, args.pinned.unwrap_or(true)))?)
            }
            "saved_list" => to_json(&self.saved()),
            "reminder_set" => {
                let entry: commy_view::saved::Entry = args.entry.ok_or("Pick a message for the reminder")?;
                let due = args.due.ok_or("Pick when to be reminded")?;
                to_json(&self.change_reminders(|store| store.set_reminder(entry, due, Utc::now().timestamp_millis()).map(|_| ()))?)
            }
            "reminder_cancel" => {
                let id = args.id.unwrap_or_default();
                to_json(&self.change_reminders(|store| {
                    store.cancel_reminder(&id);
                    Ok(())
                })?)
            }
            "saved_set" => {
                let entry: commy_view::saved::Entry = args.entry.ok_or("Pick a message to save")?;
                to_json(&self.set_saved(entry, args.saved.unwrap_or(true))?)
            }
            "get_pins" => {
                let server: ServerId = parse(args.server_id.as_ref(), "server")?;
                let channel: Option<ChannelId> = args.channel_id.as_ref().map(|c| parse(Some(c), "channel")).transpose()?;
                to_json(&self.client.borrow().get_pins(server, channel)?)
            }
            "send_typing" => {
                let server: ServerId = parse(args.server_id.as_ref(), "server")?;
                let channel: ChannelId = parse(args.channel_id.as_ref(), "channel")?;
                if let Some(payload) = self.client.borrow().typing(server, channel)? {
                    self.publish(server, &payload);
                }
                Ok(Value::Null)
            }
            "edit_message" => {
                let server: ServerId = parse(args.server_id.as_ref(), "server")?;
                self.private_group_ready(server).await?;
                let done = self.act(cmd, args);
                self.save_private_group(server);
                done
            }
            "group_privacy" => {
                let server: ServerId = parse(args.server_id.as_ref(), "server")?;
                if !commy_net::private_dm::OFFERED {
                    return Ok(json!(commy_net::private_dm::HIDDEN_STATE));
                }
                Ok(json!(private_dms::state_name(self.prepare_private_group(server).await)))
            }
            "delete_message" | "set_reaction" | "pin_message" | "vote_poll" | "close_poll" | "set_thread" => self.act(cmd, args),
            "web_nudge" => {
                self.nudge_sync();
                spawn_local(self.clone().follow_kept_list());
                if self.said_goodbye() {
                    self.say_here_everywhere();
                }
                Ok(Value::Null)
            }
            "list_dm_threads" => self.dm_command(cmd, args).await,
            "private_dms_on" => self.dm_command(cmd, args).await,
            "privacy_mode_offered" => self.dm_command(cmd, args).await,
            "set_private_dms" => self.dm_command(cmd, args).await,
            "dm_privacy" => self.dm_command(cmd, args).await,
            "private_backup_status" => self.dm_command(cmd, args).await,
            "turn_on_private_backup" => self.dm_command(cmd, args).await,
            "turn_off_private_backup" => self.dm_command(cmd, args).await,
            "restore_private_backup" => self.dm_command(cmd, args).await,
            "create_group_dm" => self.dm_command(cmd, args).await,
            "add_group_members" => self.dm_command(cmd, args).await,
            "get_dm_messages" => self.dm_command(cmd, args).await,
            "open_dm" => self.dm_command(cmd, args).await,
            "send_dm" => self.dm_command(cmd, args).await,
            "edit_dm" => self.dm_command(cmd, args).await,
            "delete_dm" => self.dm_command(cmd, args).await,
            "set_dm_reaction" => self.dm_command(cmd, args).await,
            "accept_dm_request" => self.dm_command(cmd, args).await,
            "decline_dm_request" => self.dm_command(cmd, args).await,
            "get_safety" => self.dm_command(cmd, args).await,
            "set_blocked" => self.dm_command(cmd, args).await,
            "set_dm_settings" => self.dm_command(cmd, args).await,
            "list_friends" => self.dm_command(cmd, args).await,
            "friend_action" => self.dm_command(cmd, args).await,
            "get_dm_call" => self.call_command(cmd, args).await,
            "start_dm_call" => self.call_command(cmd, args).await,
            "answer_dm_call" => self.call_command(cmd, args).await,
            "end_dm_call" => self.call_command(cmd, args).await,
            "set_voice_channel" => self.call_command(cmd, args).await,
            "set_activity" | "set_media_watch" | "send_activity_input" | "send_activity_queue" | "set_channel_autoplay" => self.activity_command(cmd, args).await,
            "plex_status" | "plex_sign_in" | "plex_link_code" | "plex_sign_in_check" | "plex_sign_out" | "plex_servers" | "plex_browse" | "plex_play" | "plex_report" | "plex_stop" | "plex_stop_all" => {
                self.plex_command(cmd, args).await
            }
            "set_screen_room" | "take_picture_back" => self.screen_command(cmd, args).await,
            "get_voice_settings" => self.call_command(cmd, args).await,
            "press_talk" => self.call_command(cmd, args).await,
            "talk_to_pet" => self.call_command(cmd, args).await,
            "list_join_waits" => self.join_wait_command(cmd, args).await,
            "cancel_join_request" => self.join_wait_command(cmd, args).await,
            "send_join_note" => self.join_wait_command(cmd, args).await,
            "drive_view" => self.drive_command(cmd, args).await,
            "drive_new_folder" => self.drive_command(cmd, args).await,
            "drive_rename" => self.drive_command(cmd, args).await,
            "drive_remove" => self.drive_command(cmd, args).await,
            "drive_stop_keeping" => self.drive_command(cmd, args).await,
            "set_muted" => self.call_command(cmd, args).await,
            "set_deafened" => self.call_command(cmd, args).await,
            "set_afk_timeout" | "note_user_activity" => self.call_command(cmd, args).await,
            "voice_stats" => self.call_command(cmd, args).await,
            "attach_dm_bytes" => self.file_command(cmd, args).await,
            "attach_bytes" => self.file_command(cmd, args).await,
            "start_voice_recording" => self.file_command(cmd, args).await,
            "cancel_voice_recording" => self.file_command(cmd, args).await,
            "send_voice_message" => self.file_command(cmd, args).await,
            "send_dm_voice_message" => self.file_command(cmd, args).await,
            "get_profile_image" => self.picture_command(cmd, args).await,
            "fetch_server_image" => self.picture_command(cmd, args).await,
            "fetch_expression" => self.picture_command(cmd, args).await,
            "get_attachment_preview" => self.file_command(cmd, args).await,
            "account_server_info" => self.invite_command(cmd, args).await,
            "get_invite" => self.invite_command(cmd, args).await,
            "store_crew" | "pet_talk" => self.bot_store_command(cmd, args).await,
            "add_store_bot" => self.bot_store_command(cmd, args).await,
            "store_listings" | "add_listed_bot" | "report_listed_bot" => self.listing_command(cmd, args).await,
            "create_invite_link" => self.invite_command(cmd, args).await,
            "resolve_invite_link" => self.invite_command(cmd, args).await,
            "invite_full_link" => self.invite_command(cmd, args).await,
            "join_server" => self.invite_command(cmd, args).await,
            "list_invites" => self.invite_command(cmd, args).await,
            "revoke_invite" => self.invite_command(cmd, args).await,
            "list_server_templates" => self.server_command(cmd, args).await,
            "preview_server_template" => self.server_command(cmd, args).await,
            "create_server" => self.server_command(cmd, args).await,
            "leave_server" => self.server_command(cmd, args).await,
            "rename_server" => self.server_command(cmd, args).await,
            "create_channel" => self.server_command(cmd, args).await,
            "create_category" => self.server_command(cmd, args).await,
            "update_channel" => self.server_command(cmd, args).await,
            "delete_channel" => self.server_command(cmd, args).await,
            "set_channel_kind" => self.server_command(cmd, args).await,
            "set_channel_activity" => self.server_command(cmd, args).await,
            "move_channels" => self.server_command(cmd, args).await,
            "delete_server" => self.server_command(cmd, args).await,
            "transfer_ownership" => self.server_command(cmd, args).await,
            "audit_log" => self.server_command(cmd, args).await,
            "set_sync_host" => self.server_command(cmd, args).await,
            "test_sync_host" | "sync_host_release" => self.server_command(cmd, args).await,
            "create_role" => self.server_command(cmd, args).await,
            "set_bot_scope" => self.server_command(cmd, args).await,
            "set_addon" => self.server_command(cmd, args).await,
            "update_role" => self.server_command(cmd, args).await,
            "delete_role" => self.server_command(cmd, args).await,
            "set_member_role" => self.server_command(cmd, args).await,
            "set_own_role" => self.server_command(cmd, args).await,
            "set_role_access" => self.server_command(cmd, args).await,
            "kick_member" => self.server_command(cmd, args).await,
            "set_join_approval" | "answer_join_request" | "set_day_keys" => self.server_command(cmd, args).await,
            "set_tip_jar" | "set_pet" | "set_pet_look" | "set_pet_voice" | "care_for_pet" => self.server_command(cmd, args).await,
            "set_file_store" => {
                let server: ServerId = parse(args.server_id.as_ref(), "server")?;
                self.pair_file_store(server, args.url.as_deref(), args.setup_code.as_deref()).await?;
                self.server_command(cmd, args).await
            }
            "set_gif_key" => self.server_command(cmd, args).await,
            "test_file_store" => self.test_file_store(args.url.as_deref().unwrap_or("")).await,
            "set_upload_limit" | "set_tts_allowed" => self.server_command(cmd, args).await,
            "move_voice_member" => self.server_command(cmd, args).await,
            "voice_gate" => to_json(&self.voice_gate_view().await),
            "send_voice_invite" | "send_dm_voice_invite" | "voice_channel_presence" => self.voice_invite_command(cmd, args).await,
            "ban_member" => self.server_command(cmd, args).await,
            "unban_member" => self.server_command(cmd, args).await,
            "time_out_member" => self.server_command(cmd, args).await,
            "clear_timeout" => self.server_command(cmd, args).await,
            "set_nickname" => self.server_command(cmd, args).await,
            "set_rules" | "set_game_tags" => self.server_command(cmd, args).await,
            "set_onboarding" | "answer_onboarding" | "set_automod" | "set_activities_enabled" => self.server_command(cmd, args).await,
            "export_server_template" => self.server_command(cmd, args).await,
            "browse_directory" | "server_listing" | "publish_listing" | "set_listing_picture" | "unlist_server" => self.directory_command(cmd, args).await,
            "report_user" | "list_reports" | "dismiss_report" => self.dm_command(cmd, args).await,
            "accept_rules" => self.server_command(cmd, args).await,
            "set_afk_channel" => self.server_command(cmd, args).await,
            "set_server_afk_timeout" => self.server_command(cmd, args).await,
            "set_server_public" => self.server_command(cmd, args).await,
            "set_blocked_homes" => self.server_command(cmd, args).await,
            "home_status" => self.home_status(args).await,
            "trust_sync_host" => self.trust_sync_host(args),
            "listed_servers" => self.listed_servers(),
            "set_channel_limit" => self.server_command(cmd, args).await,
            "set_channel_slow_mode" => self.server_command(cmd, args).await,
            "set_channel_color" => self.server_command(cmd, args).await,
            "set_server_image" | "set_channel_banner" | "set_role_banner" => self.server_command(cmd, args).await,
            "set_channel_sensitive" => self.server_command(cmd, args).await,
            "set_channel_access" => self.server_command(cmd, args).await,
            "add_emoji" | "add_sticker" | "add_emoticon" | "add_sound" => self.expression_command(cmd, args).await,
            "remove_emoji" | "remove_sticker" | "remove_emoticon" | "remove_sound" => self.expression_command(cmd, args).await,
            "set_sound_emoji" | "set_expression_sharing" | "set_expression_settings" | "set_sound_sharing" | "set_join_sounds_allowed" | "set_expression_switch" | "set_join_sound" | "set_server_tag" => {
                self.expression_command(cmd, args).await
            }
            "store_catalog_emoji" | "store_catalog_sticker" | "catalog_media_path" => self.expression_command(cmd, args).await,
            "list_shareable_expressions" | "list_shareable_sounds" => self.expression_command(cmd, args).await,
            "play_soundboard" | "play_shared_sound" => self.expression_command(cmd, args).await,
            "save_event" | "delete_event" | "set_rsvp" => self.community_command(cmd, args).await,
            "set_forum_tags" | "post_forum" | "edit_forum_post" => self.community_command(cmd, args).await,
            "set_voice_status" | "moderate_voice" | "set_stage_speaker" | "raise_hand" => self.community_command(cmd, args).await,
            "update_profile" => self.profile_command(cmd, args).await,
            "set_about" => self.profile_command(cmd, args).await,
            "set_avatar" => self.profile_command(cmd, args).await,
            "set_profile_banner" => self.profile_command(cmd, args).await,
            "set_pronouns" => self.profile_command(cmd, args).await,
            "wear_server_tag" => self.profile_command(cmd, args).await,
            "set_profile_look" => self.profile_command(cmd, args).await,
            "set_status_expiry" => self.profile_command(cmd, args).await,
            "set_profile_privacy" => self.profile_command(cmd, args).await,
            "watch_screen" | "watch_camera" | "stop_watching" | "stop_watching_camera" | "send_stream_ink" | "set_video_decoders" | "ask_keyframe" => self.watch_command(cmd, args).await,
            "start_screen_share" | "stop_screen_share" | "own_share_frame" | "start_camera" | "stop_camera" | "push_camera_frame" => self.share_command(cmd, args).await,
            "web_keep_copy" => {
                self.keep_copy();
                Ok(Value::Null)
            }
            "web_farewell" => {
                self.keep_copy();
                self.stop_all_watching();
                self.hang_up_on_farewell().await;
                self.say_goodbye();
                Ok(Value::Null)
            }
            _ => Err(format!("{cmd} is not available in the web app yet")),
        }
    }

    fn emit(&self, event: &str, payload: Value) {
        self.host.emit(event, &payload.to_string());
    }

    async fn search<T: serde::de::DeserializeOwned>(&self, kind: &str, params: &[(&str, String)]) -> Result<Option<T>, String> {
        let reply = self.request("GET", &account::search_path(kind, params), None).await?;
        account::search_reply(&reply)
    }

    async fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Reply, String> {
        let raw = self
            .host
            .request(method, path, body.map(|b| b.to_string()))
            .await
            .map_err(|_| "Could not reach your account server".to_string())?;
        raw.and_then(|raw| Reply::parse(&raw)).ok_or_else(|| "Unexpected reply from your account server".into())
    }

    fn serves_official_site(&self) -> bool {
        commy_core::official_server::is_official_origin(&self.origin)
    }

    fn host_name(&self) -> String {
        self.origin.split("://").nth(1).unwrap_or(&self.origin).to_string()
    }

    async fn account_status(&self) -> Result<Value, String> {
        let reply = self.request("GET", account::SESSION_PATH, None).await?;
        let user = account::parse_session(&reply);
        let known = self.status.borrow().features;
        let offers = match known {
            Some(features) => features,
            None => {
                let features = account::features(&self.request("GET", account::DISCOVERY_PATH, None).await?);
                self.status.borrow_mut().features = Some(features);
                features
            }
        };
        let offers = if user.is_some() { offers } else { account::Features::default() };
        let mut status = self.status.borrow_mut();
        status.account = user.clone();
        if user.is_none() {
            status.unlock = Unlock::SignedOut;
        }
        Ok(json!({
            "signed_in": user.is_some(),
            "user": user,
            "server": self.origin,
            "server_host": self.host_name(),
            "is_default_server": true,
            "default_server_host": self.host_name(),
            "server_from_env": true,
            "server_verified": self.serves_official_site(),
            "server_impostor": false,
            "device_linked": status.device_linked,
            "pending_code": null,
            "server_gifs": offers.gifs,
            "server_games": offers.games,
            "server_emojis": offers.emojis,
            "server_stickers": offers.stickers,
            "server_media": offers.media,
        }))
    }

    async fn leave_account(&self) {
        self.say_goodbye();
        n0_future::time::sleep(FAREWELL_LINGER).await;
        self.stop_sync();
        *self.dms.borrow_mut() = DmBook::default();
        self.forget_copy().await;
    }

    async fn sign_out(&self) -> Result<Value, String> {
        self.leave_account().await;
        Self::forget_private_dms();
        let _ = self.request("POST", account::SIGN_OUT_PATH, Some(json!({}))).await;
        self.host.remove(account::ENTRY_KEY_KEY);
        self.account_status().await
    }

    async fn check_session(&self) -> Result<Value, String> {
        if self.status.borrow().account.is_none() {
            return Ok(json!({ "signed_out": false }));
        }
        let reply = self.request("GET", account::SESSION_PATH, None).await?;
        if !account::session_ended(&reply) {
            return Ok(json!({ "signed_out": false }));
        }
        self.leave_account().await;
        self.host.remove(account::ENTRY_KEY_KEY);
        let mut status = self.status.borrow_mut();
        status.account = None;
        status.unlock = Unlock::SignedOut;
        Ok(json!({ "signed_out": true }))
    }

    async fn delete_account_start(&self) -> Result<Value, String> {
        self.account()?;
        let reply = self.request("POST", account::DELETE_START_PATH, Some(json!({}))).await?;
        if !reply.ok() {
            return Err(account::deletion_problem(&reply));
        }
        serde_json::from_str(&reply.body).map_err(|_| "Unexpected reply from your account server".into())
    }

    async fn delete_account_finish(&self, code: Option<&str>, password: Option<&str>) -> Result<Value, String> {
        let account = self.account()?;
        let reply = self.request("POST", account::DELETE_FINISH_PATH, Some(account::deletion_proof(code, password))).await?;
        if !reply.ok() {
            return Err(account::deletion_problem(&reply));
        }
        self.stop_sync();
        *self.dms.borrow_mut() = DmBook::default();
        self.forget_copy().await;
        for key in account::kept_for_account(&account.id) {
            self.host.remove(&key);
        }
        self.host.remove(account::ENTRY_KEY_KEY);
        self.account_status().await
    }

    fn unlock_view(&self) -> Value {
        let status = self.status.borrow();
        json!({
            "state": status.unlock.name(),
            "detail": status.detail,
            "servers": self.client.borrow().list_servers().len(),
        })
    }

    fn entry_status(&self) -> Value {
        let status = self.status.borrow();
        let unlocked = status.unlock == Unlock::Unlocked;
        account::entry_status(status.account.is_some(), unlocked, status.key.is_some(), self.client.borrow().list_servers().len())
    }

    fn set_unlock(&self, unlock: Unlock, detail: impl Into<String>) {
        {
            let mut status = self.status.borrow_mut();
            status.unlock = unlock;
            status.detail = detail.into();
        }
        self.emit("web-unlock-changed", self.unlock_view());
    }

    fn pins(&self) -> Pins {
        let Ok(account) = self.account() else { return Pins::default() };
        self.host.load(&account::pins_key(&account.id)).and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default()
    }

    fn change_pins(&self, edit: impl FnOnce(&mut Pins) -> bool) -> Result<Pins, String> {
        let account = self.account()?;
        let mut pins = self.pins();
        if edit(&mut pins) {
            self.host.save(&account::pins_key(&account.id), &serde_json::to_string(&pins).map_err(|e| e.to_string())?);
        }
        Ok(pins)
    }

    fn reminders(&self) -> Vec<commy_view::saved::Reminder> {
        let Ok(account) = self.account() else { return Vec::new() };
        self.host.load(&account::reminders_key(&account.id)).and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default()
    }

    fn change_reminders(&self, edit: impl FnOnce(&mut commy_view::saved::SavedStore) -> Result<(), String>) -> Result<commy_view::saved::SavedStore, String> {
        let account = self.account()?;
        let mut store = commy_view::saved::SavedStore { reminders: self.reminders(), ..Default::default() };
        edit(&mut store)?;
        self.host.save(&account::reminders_key(&account.id), &serde_json::to_string(&store.reminders).map_err(|e| e.to_string())?);
        Ok(self.saved())
    }

    fn account(&self) -> Result<AccountUser, String> {
        self.status.borrow().account.clone().ok_or_else(|| "Sign in first".to_string())
    }

    fn device_secret(&self, account: &AccountUser) -> [u8; 32] {
        let key = account::device_secret_key(&account.id);
        if let Some(secret) = account::parse_device_secret(self.host.load(&key).as_deref()) {
            return secret;
        }
        let shared = self.host.load(account::DEVICE_SECRET_KEY);
        let ours = account::shared_secret_belongs_to(self.host.load(account::ENTRY_KEY_KEY).as_deref(), &account.id);
        let secret = match account::parse_device_secret(shared.as_deref()) {
            Some(secret) if ours => secret,
            _ => CommyNode::generate_secret(),
        };
        if ours {
            self.host.remove(account::DEVICE_SECRET_KEY);
        }
        self.host.save(&key, &data_encoding::HEXLOWER.encode(&secret));
        secret
    }

    async fn unlock(self: &Rc<Self>) -> Result<Value, String> {
        if self.status.borrow().unlock == Unlock::Unlocked {
            return Ok(self.unlock_view());
        }
        if self.status.borrow().account.is_none() {
            self.account_status().await?;
        }
        let account = match self.account() {
            Ok(account) => account,
            Err(_) => {
                self.set_unlock(Unlock::SignedOut, "Sign in first");
                self.forget_copy().await;
                return Ok(self.unlock_view());
            }
        };
        let secret = self.device_secret(&account);
        let this = self.clone();
        spawn_local(async move {
            let ticket = this.relay_ticket_for_start(&node_id_of(&secret)).await;
            let _ = this.start_node(secret, ticket).await;
        });
        self.link_device(secret).await?;
        let this = self.clone();
        spawn_local(async move { this.renew_relay_ticket(&node_id_of(&secret)).await });
        let reply = self.request("GET", account::VAULT_PATH, None).await?;
        let sealed = match account::vault_data(&reply)? {
            Some(sealed) => sealed,
            None => match self.start_new_list(&account, account::vault_version(&reply).unwrap_or(0)).await? {
                Started::Opened => return Ok(self.unlock_view()),
                Started::Raced(sealed) => sealed,
            },
        };
        self.status.borrow_mut().sealed = Some(sealed.clone());
        let stored = account::stored_entry_key(self.host.load(account::ENTRY_KEY_KEY).as_deref(), &account.id);
        if let Some((key, list)) = stored.and_then(|key| Some((key.clone(), EntryList::open(&key, &sealed).ok()?))) {
            self.finish(list, key)?;
            return Ok(self.unlock_view());
        }
        if let Some(key) = self.kept_key(&account).await.filter(|key| EntryList::open(key, &sealed).is_ok()) {
            self.accept_key(&account, key)?;
            return Ok(self.unlock_view());
        }
        if let Some(key) = self.account_key().await {
            self.accept_key(&account, key)?;
            return Ok(self.unlock_view());
        }
        self.look_for_key(account);
        Ok(self.unlock_view())
    }

    fn look_for_key(self: &Rc<Self>, account: AccountUser) {
        if std::mem::replace(&mut self.status.borrow_mut().looking, true) {
            return;
        }
        let code = commy_net::key_handoff::code(&commy_core::Identity::from_bytes(&self.device_secret(&account)).public());
        self.set_unlock(Unlock::Asking, account::asking_note(&code));
        let this = self.clone();
        spawn_local(async move {
            let found = n0_future::time::timeout(LOOK_FOR_KEY, this.find_key(&account)).await.ok().flatten();
            if this.status.borrow().unlock == Unlock::Unlocked {
                this.status.borrow_mut().looking = false;
                return;
            }
            let result = match found {
                Some(key) => this.accept_key(&account, key),
                None => Err(account::key_not_here(&code)),
            };
            this.status.borrow_mut().looking = false;
            if let Err(e) = result {
                this.set_unlock(Unlock::Locked, e);
            }
        });
    }

    async fn find_key(self: &Rc<Self>, account: &AccountUser) -> Option<SealKey> {
        let (found, mut heard) = mpsc::unbounded_channel();
        self.ask_own_devices(account, found.clone()).await;
        loop {
            let from_device = async { heard.recv().await.map(Some) }
                .or(async {
                    n0_future::time::sleep(RECHECK_ACCOUNT_KEY).await;
                    Some(None)
                })
                .await?;
            if self.status.borrow().unlock == Unlock::Unlocked {
                return None;
            }
            let key = match from_device {
                Some(key) if self.opens_list(&key) || (self.refresh_list().await && self.opens_list(&key)) => Some(key),
                Some(_) => None,
                None => self.account_key().await,
            };
            if key.is_some() {
                return key;
            }
        }
    }

    async fn wrapping_key(&self) -> Option<SealKey> {
        let body = json!({ "lockId": commy_net::entry_escrow::LOCK_ID });
        account::folder_key(&self.request("POST", account::FOLDER_KEY_PATH, Some(body)).await.ok()?)
    }

    async fn escrowed_key(&self) -> Option<SealKey> {
        let reply = self.request("GET", &account::escrow_path(), None).await.ok()?;
        let sealed = account::vault_data(&reply).ok().flatten()?;
        commy_net::entry_escrow::unwrap(&self.wrapping_key().await?, &sealed)
    }

    async fn account_key(&self) -> Option<SealKey> {
        let key = self.escrowed_key().await?;
        (self.opens_list(&key) || (self.refresh_list().await && self.opens_list(&key))).then_some(key)
    }

    async fn escrow(&self, key: &SealKey) {
        let Ok(reply) = self.request("GET", &account::escrow_path(), None).await else { return };
        let Some(version) = account::vault_version(&reply) else { return };
        let Some(wrapping) = self.wrapping_key().await else { return };
        let held = account::vault_data(&reply).ok().flatten();
        let Some(sealed) = commy_net::entry_escrow::copy_to_keep(&wrapping, held.as_deref(), key) else { return };
        let body = json!({ "name": commy_net::entry_escrow::VAULT_ITEM, "data": sealed, "version": version, "writer": account::writer() });
        let _ = self.request("POST", account::VAULT_PUT_PATH, Some(body)).await;
    }

    async fn held_key_copy(&self) -> Result<(Option<String>, u64, SealKey), String> {
        let reply = self.request("GET", &account::escrow_path(), None).await?;
        let version = account::vault_version(&reply).ok_or(account::NO_KEY_COPY_HERE)?;
        let wrapping = self.wrapping_key().await.ok_or(account::NO_KEY_COPY_HERE)?;
        Ok((account::vault_data(&reply)?, version, wrapping))
    }

    async fn key_copy_kept(&self) -> Result<bool, String> {
        let (held, _, wrapping) = self.held_key_copy().await?;
        Ok(!held.is_some_and(|sealed| commy_net::entry_escrow::says_devices_only(&wrapping, &sealed)))
    }

    async fn set_key_copy(&self, kept: bool) -> Result<bool, String> {
        let key = self.status.borrow().key.clone().ok_or(account::NO_LIST_KEY)?;
        let (_, version, wrapping) = self.held_key_copy().await?;
        let sealed = if kept { commy_net::entry_escrow::wrap(&wrapping, &key) } else { commy_net::entry_escrow::devices_only(&wrapping) };
        let body = json!({ "name": commy_net::entry_escrow::VAULT_ITEM, "data": sealed, "version": version, "writer": account::writer() });
        let reply = self.request("POST", account::VAULT_PUT_PATH, Some(body)).await?;
        if reply.status == account::CONFLICT {
            return Err(account::KEY_COPY_RACED.into());
        }
        if !reply.ok() {
            return Err(account::NO_KEY_COPY_HERE.into());
        }
        if !kept {
            let body = json!({ "name": commy_net::entry_escrow::VAULT_ITEM });
            let forgot = self.request("POST", &account::forget_earlier_path(), Some(body)).await?;
            if !forgot.ok() {
                return Err(account::EARLIER_NOT_CLEARED.into());
            }
        }
        Ok(kept)
    }

    async fn start_new_list(self: &Rc<Self>, account: &AccountUser, version: u64) -> Result<Started, String> {
        let key = SealKey::generate();
        let list = EntryList::fresh(&account::username_for(account), &commy_core::Identity::generate());
        let sealed = list.seal(&key);
        let body = json!({ "name": account::LIST_ITEM, "data": sealed, "version": version, "writer": account::writer() });
        let reply = self.request("POST", account::VAULT_PUT_PATH, Some(body)).await?;
        if reply.status == account::CONFLICT {
            let reply = self.request("GET", account::VAULT_PATH, None).await?;
            return account::vault_data(&reply)?.map(Started::Raced).ok_or_else(|| "Your server list changed while this browser opened it. Press Try again.".into());
        }
        if !reply.ok() {
            return Err("Your account server could not keep your new server list. Press Try again.".into());
        }
        self.status.borrow_mut().sealed = Some(sealed);
        self.host.save(account::ENTRY_KEY_KEY, &account::entry_key_record(&account.id, &key));
        self.finish(list, key)?;
        Ok(Started::Opened)
    }

    fn opens_list(&self, key: &SealKey) -> bool {
        self.status.borrow().sealed.as_deref().is_some_and(|sealed| EntryList::open(key, sealed).is_ok())
    }

    async fn ask_own_devices(self: &Rc<Self>, account: &AccountUser, found: mpsc::UnboundedSender<SealKey>) {
        let node = commy_core::Identity::from_bytes(&self.device_secret(account));
        if let Some(url) = self.sync_service_url().await {
            let account = account.id.clone();
            let device_name = self.device_name.clone();
            spawn_local(async move {
                if let Some(key) = handoff::ask(&url, &account, &node, &device_name, LOOK_FOR_KEY).await {
                    let _ = found.send(key);
                }
            });
            return;
        }
        let Ok(devices) = self.other_devices().await else { return };
        let endpoint = self.node.lock().await.as_ref().map(|node| {
            node.reach_via_relays(&devices);
            node.endpoint()
        });
        let Some(endpoint) = endpoint else { return };
        let request = EntryKeyRequest { server: self.origin.clone(), account: account.id.clone(), device_name: self.device_name.clone() };
        for device in devices {
            let (found, endpoint, request) = (found.clone(), endpoint.clone(), request.clone());
            spawn_local(async move {
                let Ok(EntryKeyReply::Key(text)) = commy_net::entry_key::request(endpoint, &device, &request).await else { return };
                if let Ok(key) = SealKey::from_text(&text) {
                    let _ = found.send(key);
                }
            });
        }
    }

    async fn start_node(self: &Rc<Self>, secret: [u8; 32], ticket: Option<String>) -> Result<(), String> {
        let mut slot = self.node.lock().await;
        if slot.is_some() {
            return Ok(());
        }
        let relays = relay_map_of(&self.relays)?;
        let fallback = public_fallback_for(&relays);
        let relays = commy_net::relays::with_ticket(relays, ticket.clone());
        let (mut node, events, media, incoming) = CommyNode::spawn_with(Some(secret), Some(relays))
            .await
            .map_err(|e| format!("Could not connect to the Commy network: {e}"))?;
        if let Some(ticket) = ticket {
            node.relay_switch().present_ticket(ticket);
        }
        if !fallback.is_empty() {
            spawn_local(commy_net::relays::fall_back_when_unreachable(node.endpoint(), fallback));
        }
        let (changed_tx, changed_rx) = mpsc::unbounded_channel();
        let store: SharedCatchupStore = Arc::new(WebStore {
            servers: self.client.borrow().servers.clone(),
            me: self.client.borrow().me.clone(),
            changed: changed_tx,
        });
        node.set_catchup_store(store.clone());
        node.set_media_gate(calls::media_gate(self.admit.clone(), self.share_gate.clone()));
        node.set_gossip_keys(crate::client::gossip_keys(self.client.borrow().servers.clone(), self.client.borrow().me.clone()));
        let _ = node.take_entry_key_requests();
        let _ = node.take_mirror_requests();
        let _ = node.take_knock_requests();
        *self.store.borrow_mut() = Some(store);
        *slot = Some(node);
        spawn_local(self.clone().run_events(events));
        spawn_local(self.clone().run_changes(changed_rx));
        spawn_local(self.clone().run_dms(incoming));
        spawn_local(self.clone().run_media(media));
        spawn_local(self.clone().watch_knocks());
        self.start_voice_gate();
        Ok(())
    }

    async fn link_device(&self, secret: [u8; 32]) -> Result<(), String> {
        let key = iroh::SecretKey::from_bytes(&secret);
        let node_id = node_id_of(&secret);
        let reply = self.request("POST", account::LINK_CHALLENGE_PATH, Some(json!({ "nodeId": node_id }))).await?;
        let challenge = account::parse_challenge(&reply, &self.origin, &node_id)?;
        let signature = data_encoding::HEXLOWER.encode(&key.sign(challenge.message.as_bytes()).to_bytes());
        let body = json!({ "nodeId": node_id, "kind": "browser", "challenge": challenge.challenge, "signature": signature });
        let reply = self.request("POST", account::LINK_REGISTER_PATH, Some(body)).await?;
        if !reply.ok() {
            return Err("Your account server could not verify this browser".into());
        }
        self.status.borrow_mut().device_linked = true;
        Ok(())
    }

    fn offers_relay_tickets(&self) -> bool {
        self.status.borrow().features.is_some_and(|features| features.relay_tickets)
    }

    async fn relay_ticket_for_start(&self, node_id: &str) -> Option<String> {
        if !self.offers_relay_tickets() {
            return None;
        }
        let stored = self.host.load(account::RELAY_TICKET_KEY);
        if let Some(ticket) = account::usable_ticket(stored.as_deref(), &self.origin, node_id, crate::rt::now_ms()) {
            return Some(ticket);
        }
        self.fetch_relay_ticket(node_id).await
    }

    async fn fetch_relay_ticket(&self, node_id: &str) -> Option<String> {
        let reply = self.request("POST", account::RELAY_TICKET_PATH, Some(json!({ "nodeId": node_id }))).await.ok()?;
        let held = account::issued_ticket(&reply, &self.origin, node_id)?;
        self.host.save(account::RELAY_TICKET_KEY, &serde_json::to_string(&held).ok()?);
        Some(held.ticket)
    }

    async fn renew_relay_ticket(&self, node_id: &str) {
        let stored = self.host.load(account::RELAY_TICKET_KEY);
        if !self.offers_relay_tickets() || !account::wants_new_ticket(stored.as_deref(), &self.origin, node_id, crate::rt::now_ms()) {
            return;
        }
        let Some(ticket) = self.fetch_relay_ticket(node_id).await else { return };
        if let Some(switch) = self.node.lock().await.as_ref().map(|node| node.relay_switch()) {
            switch.present_ticket(ticket);
        }
    }

    async fn other_devices(&self) -> Result<Vec<String>, String> {
        let own = self.account().map(|account| node_id_of(&self.device_secret(&account))).unwrap_or_default();
        let reply = self.request("GET", account::DEVICES_PATH, None).await?;
        Ok(account::other_devices(&reply, &own))
    }

    async fn sync_service_url(&self) -> Option<String> {
        let reply = self.request("GET", account::DISCOVERY_PATH, None).await.ok()?;
        account::sync_url(&reply, &self.origin)
    }

    async fn use_recovery_code(self: &Rc<Self>, code: &str) -> Result<Value, String> {
        let account = self.account()?;
        let key = SealKey::from_text(code.trim()).map_err(|_| "That is not a recovery code".to_string())?;
        self.accept_key(&account, key.clone())?;
        if let Some(url) = self.sync_service_url().await {
            let me = commy_core::Identity::from_bytes(&self.device_secret(&account));
            spawn_local(async move { handoff::tell_devices_we_have_the_key(&url, &account.id, &me, &key).await });
        }
        Ok(self.unlock_view())
    }

    fn accept_key(self: &Rc<Self>, account: &AccountUser, key: SealKey) -> Result<(), String> {
        let sealed = self.status.borrow().sealed.clone().ok_or("Your server list has not loaded yet")?;
        let list = EntryList::open(&key, &sealed)?;
        self.host.save(account::ENTRY_KEY_KEY, &account::entry_key_record(&account.id, &key));
        self.finish(list, key)
    }

    async fn refresh_list(&self) -> bool {
        let Ok(reply) = self.request("GET", account::VAULT_PATH, None).await else { return false };
        let Ok(Some(sealed)) = account::vault_data(&reply) else { return false };
        let mut status = self.status.borrow_mut();
        let changed = status.sealed.as_deref() != Some(sealed.as_str());
        status.sealed = Some(sealed);
        changed
    }

    async fn follow_kept_list(self: Rc<Self>) {
        let Some(key) = self.status.borrow().key.clone().filter(|_| self.status.borrow().unlock == Unlock::Unlocked) else { return };
        if !self.refresh_list().await {
            return;
        }
        let list = self.status.borrow().sealed.as_deref().and_then(|sealed| EntryList::open(&key, sealed).ok());
        if let Some(list) = list {
            self.take_kept_list(list);
        }
    }

    async fn earlier(&self, name: &str) -> Result<commy_net::entry_list::EarlierCopies, String> {
        account::earlier_copies(&self.request("GET", &account::earlier_path(name), None).await?)
    }

    async fn keys_that_may_open(&self) -> Vec<SealKey> {
        let mut keys: Vec<SealKey> = self.status.borrow().key.clone().into_iter().collect();
        let Some(wrapping) = self.wrapping_key().await else { return keys };
        let current = match self.request("GET", &account::escrow_path(), None).await {
            Ok(reply) => account::vault_data(&reply).ok().flatten(),
            Err(_) => None,
        };
        let earlier = self.earlier(commy_net::entry_escrow::VAULT_ITEM).await.unwrap_or_default();
        for sealed in current.into_iter().chain(earlier.items.into_iter().map(|copy| copy.data)) {
            if let Some(key) = commy_net::entry_escrow::unwrap(&wrapping, &sealed) {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
        keys
    }

    fn servers_on_my_list(&self) -> std::collections::BTreeSet<ServerId> {
        self.sync.borrow().as_ref().map(|live| live.book.listed()).unwrap_or_default()
    }

    async fn earlier_lists(&self) -> Result<Vec<commy_net::entry_list::EarlierView>, String> {
        if self.status.borrow().unlock != Unlock::Unlocked {
            return Err("Open your servers first.".into());
        }
        if self.sync.borrow().is_none() {
            return Err(crate::sync_stall::NOT_STARTED.into());
        }
        let copies = self.earlier(account::LIST_ITEM).await?;
        let keys = self.keys_that_may_open().await;
        Ok(commy_net::entry_list::earlier_views(&copies.items, &keys, &self.servers_on_my_list()))
    }

    async fn bring_back(self: &Rc<Self>, version: u64) -> Result<Value, String> {
        let copies = self.earlier(account::LIST_ITEM).await?;
        let copy = copies.items.iter().find(|copy| copy.version == version).ok_or("That earlier list is gone. Open the list again.")?;
        let keys = self.keys_that_may_open().await;
        let list = commy_net::entry_list::open_with_any(&keys, &copy.data).ok_or("None of your keys open that earlier list.")?;
        let (mut joined, mut failed) = (Vec::new(), Vec::new());
        for (server, entry) in list.missing_from(&self.servers_on_my_list()) {
            if self.bring_back_server(server, &entry.ticket) {
                joined.push(entry.name.clone());
            } else {
                failed.push(entry.name.clone());
            }
        }
        self.emit("servers-changed", Value::Null);
        Ok(json!({ "joined": joined, "failed": failed }))
    }

    async fn browser_lock(&self) -> Option<SealKey> {
        let body = json!({ "lockId": account::BROWSER_LOCK_ID });
        account::folder_key(&self.request("POST", account::FOLDER_KEY_PATH, Some(body)).await.ok()?)
    }

    async fn kept_key(&self, account: &AccountUser) -> Option<SealKey> {
        let locked = self.host.load(&account::locked_key_name(&account.id))?;
        account::unlock_entry_key(&self.browser_lock().await?, &locked)
    }

    async fn keep_locked_copy(&self, key: SealKey) {
        let Ok(account) = self.account() else { return };
        if self.kept_key(&account).await.as_ref() == Some(&key) {
            return;
        }
        if let Some(lock) = self.browser_lock().await {
            self.host.save(&account::locked_key_name(&account.id), &account::lock_entry_key(&lock, &key));
        }
    }

    fn finish(self: &Rc<Self>, list: EntryList, key: SealKey) -> Result<(), String> {
        if self.status.borrow().unlock == Unlock::Unlocked {
            return Ok(());
        }
        let this = self.clone();
        let kept = key.clone();
        spawn_local(async move {
            this.keep_locked_copy(kept.clone()).await;
            this.escrow(&kept).await;
        });
        let identity = list.shared_identity().ok_or(
            "Your server list does not carry your identity yet. Update Commy on your computer and let it sync.",
        )?;
        let mut profile = list.profile.clone().ok_or("Your server list has no profile yet")?;
        profile.identity = Some(identity.public());
        let tickets: Vec<ServerTicket> = list.servers.values().filter_map(|e| ServerTicket::decode(&e.ticket).ok()).collect();
        {
            let mut client = self.client.borrow_mut();
            *client.me.lock().unwrap() = Some((profile, identity));
            client.tickets = tickets.iter().map(|t| (t.server_id, t.clone())).collect();
        }
        self.load_dms();
        self.status.borrow_mut().key = Some(key.clone());
        self.set_unlock(Unlock::Unlocked, "");
        self.watch_for_stall();
        let this = self.clone();
        spawn_local(async move {
            let resume = this.resume_from_copy(&key).await;
            spawn_local(this.clone().load_servers(tickets));
            this.start_sync(key, list, resume).await;
        });
        Ok(())
    }

    fn announce_if_loaded(&self) {
        let (here, total) = {
            let client = self.client.borrow();
            let here = client.tickets.keys().filter(|server| client.has(**server) || self.answered_by_sync(**server)).count();
            (here, client.tickets.len())
        };
        self.emit("web-servers-progress", json!({ "here": here, "total": total }));
        if here == total {
            self.emit("web-servers-loaded", json!(self.client.borrow().list_servers().len()));
        }
    }

    pub(super) async fn load_servers(self: Rc<Self>, tickets: Vec<ServerTicket>) {
        self.announce_if_loaded();
        let devices = self.other_devices().await.unwrap_or_default();
        if let Some(node) = self.node.lock().await.as_mut() {
            for ticket in &tickets {
                if node.rejoin_server(ticket).await.is_ok() {
                    let _ = node.join_peers(ticket.server_id, &devices).await;
                }
            }
        }
        let wanted: Vec<ServerId> = tickets.iter().map(|t| t.server_id).collect();
        for device in &devices {
            self.mirror_from(device, &wanted).await;
        }
        let missing: Vec<ServerId> = wanted.into_iter().filter(|id| !self.client.borrow().has(*id)).collect();
        self.emit("web-servers-loaded", json!(self.client.borrow().list_servers().len()));
        let node = self.node.lock().await;
        if let Some(node) = node.as_ref() {
            for server in missing {
                let _ = node.broadcast(server, WirePayload::SyncRequest).await;
            }
        }
    }

    async fn mirror_from(self: &Rc<Self>, device: &str, wanted: &[ServerId]) {
        let missing: Vec<ServerId> = wanted.iter().copied().filter(|id| !self.client.borrow().has(*id)).collect();
        if missing.is_empty() {
            return;
        }
        let Some(identity) = self.client.borrow().me.lock().unwrap().as_ref().map(|(_, identity)| identity.clone()) else {
            return;
        };
        let (endpoint, own) = {
            let node = self.node.lock().await;
            let Some(node) = node.as_ref() else { return };
            (node.endpoint(), node.node_id_bytes())
        };
        let Some(responder) = data_encoding::HEXLOWER_PERMISSIVE.decode(device.as_bytes()).ok().and_then(|b| b.try_into().ok()) else {
            return;
        };
        let request = MirrorRequest::new(&identity, own, responder, Utc::now().timestamp_millis(), missing);
        let Ok(copies) = commy_net::mirror::fetch(&endpoint, device, &request).await else { return };
        let mut installed = false;
        for copy in copies {
            let opened = self.client.borrow().install_mirror(copy.server, &copy.snapshot).unwrap_or(false);
            if opened {
                self.touch_copy(copy.server);
                self.release_parked(copy.server);
            }
            installed |= opened;
        }
        if installed {
            self.emit("servers-changed", Value::Null);
            self.announce_if_loaded();
            self.refresh_sync();
            let node = self.node.lock().await;
            if let Some(node) = node.as_ref() {
                for server in wanted.iter().filter(|s| node.is_joined(**s)) {
                    self.catch_up(node, *server, responder);
                }
            }
        }
    }

    fn catch_up(self: &Rc<Self>, node: &CommyNode, server: ServerId, peer: [u8; 32]) {
        let Some(store) = self.store.borrow().clone() else { return };
        if !self.client.borrow().has(server) {
            return;
        }
        let session = node.catch_up(server, peer, store);
        let this = self.clone();
        spawn_local(async move {
            if let Ok(report) = session.await {
                this.settle_delivered(server, &report.delivered);
            }
        });
    }

    fn settle_delivered(&self, server: ServerId, delivered: &[MessageId]) {
        let delivered: HashSet<&MessageId> = delivered.iter().collect();
        let mut client = self.client.borrow_mut();
        let before = client.pending.len();
        client.pending.retain(|id| !delivered.contains(id));
        if client.pending.len() != before {
            drop(client);
            self.emit("server-event", json!(server.to_string()));
        }
    }

    async fn run_events(self: Rc<Self>, mut events: mpsc::UnboundedReceiver<NetEvent>) {
        while let Some(event) = events.recv().await {
            match event {
                NetEvent::Event { server, sender, event, action } => {
                    if self.hear_sound(server, &event, action) || self.hear_activity(server, &event, action) {
                        continue;
                    }
                    if self.client.borrow().admits(server, &event, action) {
                        self.client.borrow().hear_peer(server, &sender, &event, action.as_ref());
                    }
                    let moved = self.moved_me(server, &event);
                    if self.apply_event(server, event, action, true, true) != Applied::Nothing {
                        self.follow_voice_move(server, moved);
                    }
                }
                NetEvent::SyncReceived { server, payload } => {
                    let installed = self.client.borrow().install_owner_snapshot(server, payload).unwrap_or(false);
                    if installed {
                        self.release_parked(server);
                        self.emit("servers-changed", Value::Null);
                        self.announce_if_loaded();
                        self.refresh_sync();
                        let node = self.node.lock().await;
                        if let Some(node) = node.as_ref() {
                            for peer in node.neighbors(server) {
                                self.catch_up(node, server, peer);
                            }
                        }
                    }
                }
                NetEvent::NeighborUp { server, peer } => {
                    let node = self.node.lock().await;
                    let Some(node) = node.as_ref() else { continue };
                    if self.client.borrow().has(server) {
                        self.catch_up(node, server, peer);
                    } else {
                        let _ = node.broadcast(server, WirePayload::SyncRequest).await;
                    }
                }
                NetEvent::CaughtUp { server, report, .. } => self.settle_delivered(server, &report.delivered),
                _ => {}
            }
        }
    }

    fn apply_event(self: &Rc<Self>, server: ServerId, event: ServerEvent, action: Option<commy_core::Action>, rings: bool, shown: bool) -> Applied {
        let timeout = self.my_timeout(&event);
        let heard_voice = self.voice_before(server, &event);
        let applied = self.client.borrow().apply_live(server, event, action);
        self.hand_over_runs(server, heard_voice);
        self.after_apply(server, applied, rings, shown, timeout)
    }

    fn apply_stored(self: &Rc<Self>, server: ServerId, event: ServerEvent, action: Option<commy_core::Action>, rings: bool, shown: bool) -> Applied {
        let timeout = self.my_timeout(&event);
        let applied = self.client.borrow().apply_stored(server, event, action, shown);
        self.after_apply(server, applied, rings, shown, timeout)
    }

    fn after_apply(self: &Rc<Self>, server: ServerId, applied: Applied, rings: bool, shown: bool, timeout: Option<Option<i64>>) -> Applied {
        if let Applied::Created(message) = &applied {
            let rings = rings && !self.hides_author(server, message.author);
            if let Some(payload) = self.client.borrow().message_created_payload(server, message).filter(|_| rings) {
                self.emit("message-created", payload);
            }
        }
        if applied != Applied::Nothing {
            self.refresh_gates();
        }
        if applied != Applied::Nothing && shown {
            if let Some(until) = timeout {
                self.emit("timed-out", json!({ "server": server.to_string(), "until": until }));
            }
            self.emit("server-event", json!(server.to_string()));
            self.follow_owner(server);
            self.retire_if_gone(server);
        }
        applied
    }

    async fn run_changes(self: Rc<Self>, mut changed: mpsc::UnboundedReceiver<ServerId>) {
        while let Some(server) = changed.recv().await {
            self.touch_copy(server);
            self.emit("server-event", json!(server.to_string()));
            self.follow_owner(server);
            self.retire_if_gone(server);
        }
    }

    fn act(&self, cmd: &str, args: Args) -> Result<Value, String> {
        let server: ServerId = parse(args.server_id.as_ref(), "server")?;
        let channel = || parse::<ChannelId>(args.channel_id.as_ref(), "channel");
        let message = || parse::<MessageId>(args.message_id.as_ref(), "message");
        let payload = match cmd {
            "edit_message" => {
                let (channel, message) = (channel()?, message()?);
                let content = crate::client::clean_message(args.content.as_deref().unwrap_or(""))?;
                self.client.borrow().act(server, |state, me, identity, keys| {
                    act::edit(state, me, identity, keys, channel, message, content)
                })?
            }
            "delete_message" => {
                let (channel, message) = (channel()?, message()?);
                self.client.borrow().act(server, |state, me, identity, _| act::delete(state, me, identity, channel, message))?
            }
            "set_reaction" => {
                let (channel, message) = (channel()?, message()?);
                let emoji = args.emoji.unwrap_or_default();
                let active = args.active.unwrap_or(true);
                self.client.borrow().act(server, |state, me, _, _| act::reaction(state, me, channel, message, &emoji, active))?
            }
            "pin_message" => {
                let (channel, message) = (channel()?, message()?);
                let pinned = args.pinned.unwrap_or(true);
                self.client.borrow().act(server, |state, me, _, _| act::pin(state, me, channel, message, pinned))?
            }
            "vote_poll" => {
                let message = message()?;
                let choices = args.choices.unwrap_or_default();
                self.client.borrow().act(server, |state, me, _, _| act::poll_vote(state, me, message, &choices))?
            }
            "close_poll" => {
                let message = message()?;
                self.client.borrow().act(server, |state, me, _, _| act::poll_close(state, me, message))?
            }
            "set_thread" => {
                let channel = channel()?;
                let root: MessageId = parse(args.root_id.as_ref(), "thread")?;
                let (archived, locked) = (args.archived.unwrap_or(false), args.locked.unwrap_or(false));
                let name = args.name;
                self.client.borrow().act(server, |state, me, _, keys| keys.seal_labels(state, act::thread(state, me, channel, root, name.as_deref(), archived, locked)?))?
            }
            _ => return Err(format!("{cmd} is not available in the web app yet")),
        };
        self.publish(server, &payload);
        self.emit("server-event", json!(server.to_string()));
        Ok(Value::Null)
    }

    fn with_host_removal(&self, summary: commy_view::ServerSummary) -> commy_view::ServerSummary {
        let removed = summary.id.parse().is_ok_and(|server| self.host_removed(server));
        let blocked = summary.id.parse().is_ok_and(|server| self.sync_host_blocked(server));
        commy_view::ServerSummary { host_removed: removed, host_blocked: blocked, ..summary }
    }

    fn sync_host_blocked(&self, server: ServerId) -> bool {
        let client = self.client.borrow();
        let servers = client.servers.lock().unwrap();
        servers.get(&server).is_some_and(|state| commy_view::sync_host::host_blocked(state, |origin| self.blocks_sync_origin(origin)))
    }

    async fn send_message(self: &Rc<Self>, args: Args) -> Result<Value, String> {
        let server: ServerId = parse(args.server_id.as_ref(), "server")?;
        commy_view::sync_host::refuse_when_removed(self.host_removed(server))?;
        commy_view::sync_host::refuse_when_blocked(self.sync_host_blocked(server))?;
        let channel: ChannelId = parse(args.channel_id.as_ref(), "channel")?;
        let reply_to: Option<MessageId> = args.reply_to.as_ref().map(|r| parse(Some(r), "message")).transpose()?;
        self.private_group_ready(server).await?;
        let (message, view) = self.client.borrow().compose(server, channel, args.content.as_deref().unwrap_or(""), reply_to, args.tts.unwrap_or(false), args.command)?;
        self.save_private_group(server);
        self.deliver(server, message, view).await
    }

    async fn send_poll(self: &Rc<Self>, args: Args) -> Result<Value, String> {
        let server: ServerId = parse(args.server_id.as_ref(), "server")?;
        commy_view::sync_host::refuse_when_removed(self.host_removed(server))?;
        commy_view::sync_host::refuse_when_blocked(self.sync_host_blocked(server))?;
        let channel: ChannelId = parse(args.channel_id.as_ref(), "channel")?;
        let form = PollForm {
            question: args.question.unwrap_or_default(),
            options: args.options.unwrap_or_default(),
            multi: args.multi.unwrap_or(false),
            hours: args.hours,
        };
        self.private_group_ready(server).await?;
        let (message, view) = self.client.borrow().compose_poll(server, channel, form)?;
        self.save_private_group(server);
        self.deliver(server, message, view).await
    }

    async fn deliver(self: &Rc<Self>, server: ServerId, message: commy_core::Message, view: commy_view::MessageView) -> Result<Value, String> {
        let sending = match self.node.lock().await.as_ref() {
            Some(node) if node.neighbor_count(server) > 0 => {
                Some(node.broadcast(server, WirePayload::Event(ServerEvent::MessageCreate { message: message.clone() })))
            }
            _ => None,
        };
        let delivered = match sending {
            Some(sending) => sending.await.is_ok(),
            None => false,
        };
        if !delivered {
            self.client.borrow_mut().pending.insert(message.id);
        }
        self.send_to_service(server, &message);
        self.emit("server-event", json!(server.to_string()));
        to_json(&view.with_pending(!delivered))
    }
}

fn node_id_of(secret: &[u8; 32]) -> String {
    data_encoding::HEXLOWER.encode(iroh::SecretKey::from_bytes(secret).public().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::Args;

    #[test]
    fn a_sent_command_arrives_with_its_bot_name_and_options() {
        let bot = commy_core::UserId::new();
        let sent = serde_json::json!({
            "serverId": "s",
            "channelId": "c",
            "content": "/queue 3",
            "replyTo": null,
            "previewUrl": null,
            "tts": false,
            "command": { "bot": bot.to_string(), "command": "queue", "options": { "page": "3" } },
        });
        let args: Args = serde_json::from_str(&sent.to_string()).unwrap();
        let used = args.command.expect("the command is kept");
        assert_eq!((used.bot, used.command.as_str(), used.options.get("page").map(String::as_str)), (bot, "queue", Some("3")));
        let plain: Args = serde_json::from_str(r#"{"serverId":"s","content":"hello","command":null}"#).unwrap();
        assert!(plain.command.is_none());
    }
}
