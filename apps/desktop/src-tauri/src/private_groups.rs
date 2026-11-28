use crate::lock_or_recover::LockOrRecover;
use std::collections::HashMap;
use std::sync::Mutex;

use commy_core::{Attachment, IdentityKey, Message, MessageId, ServerId, ServerState};
use commy_net::private_dm::{self, Privacy};
use commy_net::private_group::{GroupOpened, GroupShape};
use commy_net::private_history;
use commy_privacy::{DeviceKey, PrivacyError};
use commy_sync::SyncClient;
use tauri::{AppHandle, Emitter};

use crate::private_dms::{self, with_keeper, with_loaded_keeper};
use crate::state::App;

pub const WAITING: &str = "Waiting for everyone in this group to update Commy before sending privately.";
pub const UNREACHED: &str = "Some people in this group can't be reached privately yet. Try again in a moment.";
const NOT_READY: &str = "Private messages in this group are still getting ready. Try again in a moment.";
const WAITING_RECHECK_MS: i64 = 5 * 60 * 1000;
const OPENED_AT_MOST: usize = 10_000;

type Opened = (String, Vec<Attachment>);
type OpenedCache = HashMap<(ServerId, MessageId), (String, Opened)>;

static OPENED: Mutex<Option<OpenedCache>> = Mutex::new(None);

pub fn hooks() -> commy_view::keys::PrivateGroups {
    commy_view::keys::PrivateGroups { open: open_hook, seal: seal_hook }
}

pub fn forget() {
    *OPENED.lock_or_recover() = None;
}

fn open_hook(state: &ServerState, message: &Message) -> Option<Opened> {
    let server = state.server.id;
    if let Some((content, opened)) = OPENED.lock_or_recover().as_ref().and_then(|cache| cache.get(&(server, message.id))) {
        if *content == message.content {
            return Some(opened.clone());
        }
    }
    let author = state.identity_of(message.author);
    match with_loaded_keeper(|keeper| keeper.open_group(server, message, author))? {
        GroupOpened::Opened { content, attachments } => {
            let opened = (content, attachments);
            let mut cache = OPENED.lock_or_recover();
            let cache = cache.get_or_insert_with(HashMap::new);
            if cache.len() >= OPENED_AT_MOST {
                cache.clear();
            }
            cache.insert((server, message.id), (message.content.clone(), opened.clone()));
            Some(opened)
        }
        GroupOpened::MissingKey | GroupOpened::Unreadable => None,
    }
}

fn seal_hook(state: &ServerState, message: &Message, content: &str, attachments: &[Attachment]) -> Option<Result<String, String>> {
    if !state.server.group || !private_dm::OFFERED {
        return None;
    }
    let Some(shape) = GroupShape::of(state) else { return Some(Err(WAITING.to_string())) };
    let sealed = with_loaded_keeper(|keeper| match keeper.privacy_of(&shape) {
        Privacy::Plain | Privacy::OlderApp => None,
        Privacy::WaitingForThem | Privacy::WaitingForUs => Some(Err(WAITING.to_string())),
        Privacy::Private => Some(keeper.seal_group(state.server.id, message, content, attachments).map_err(|e| {
            tracing::info!("could not seal a private group message: {e}");
            NOT_READY.to_string()
        })),
    })
    .unwrap_or_else(|| Some(Err(NOT_READY.to_string())))?;
    if sealed.is_ok() {
        private_dms::save_loaded();
    }
    Some(sealed)
}

fn shape_of(app: &App, sid: ServerId) -> Option<GroupShape> {
    app.servers.lock_or_recover().get(&sid).and_then(GroupShape::of)
}

fn is_group(app: &App, sid: ServerId) -> bool {
    app.servers.lock_or_recover().get(&sid).is_some_and(|state| state.server.group)
}

pub fn privacy(app: &App, sid: ServerId) -> Privacy {
    if !private_dm::OFFERED {
        return Privacy::Plain;
    }
    let Some(shape) = shape_of(app, sid) else { return if is_group(app, sid) { Privacy::WaitingForThem } else { Privacy::Plain } };
    with_keeper(app, |keeper| keeper.privacy_of(&shape)).unwrap_or(Privacy::Plain)
}

pub fn is_private(app: &App, sid: ServerId) -> bool {
    !privacy(app, sid).sends_plainly()
}

pub fn url_of_account(app: &App, account: &IdentityKey) -> Option<String> {
    let user = app.servers.lock_or_recover().values().find_map(|state| {
        state.profiles.iter().find(|(_, profile)| profile.identity.as_ref() == Some(account)).map(|(user, _)| *user)
    });
    match user {
        Some(user) => private_dms::partner_url(app, user),
        None => crate::sync_link::url(),
    }
}

async fn refresh_member(app: &App, user: commy_core::UserId, key: IdentityKey, now: i64) {
    let (checked, unknown, missing) =
        with_keeper(app, |keeper| (keeper.partner_checked_ms(&key), keeper.partner_list(&key).is_none(), keeper.missing_sessions(&key).1))
            .unwrap_or((None, true, Vec::new()));
    let fresh_for = if unknown { WAITING_RECHECK_MS } else { private_dm::PARTNER_FRESH_MS };
    let stale = checked.is_none_or(|at| now - at >= fresh_for);
    if stale || !missing.is_empty() {
        private_dms::refresh_partner(app, user, key).await;
    }
}

pub async fn prepare(app: &App, sid: ServerId) -> Privacy {
    if !private_dm::OFFERED {
        return Privacy::Plain;
    }
    let Some(shape) = shape_of(app, sid) else { return privacy(app, sid) };
    let Some(me) = app.identity().map(|identity| identity.public()) else { return privacy(app, sid) };
    let now = private_dms::now_ms();
    let (owner_user, owner) = shape.owner;
    if owner == me {
        private_dms::know_own(app).await;
    } else {
        refresh_member(app, owner_user, owner, now).await;
    }
    if privacy(app, sid) == Privacy::Plain {
        return Privacy::Plain;
    }
    for (user, key) in shape.members.iter().filter(|(_, key)| *key != me && *key != owner) {
        refresh_member(app, *user, *key, now).await;
    }
    private_dms::meet_own_devices(app).await;
    privacy(app, sid)
}

pub async fn ready(app: &App, sid: ServerId) -> Result<(), String> {
    match prepare(app, sid).await {
        Privacy::Plain | Privacy::OlderApp => Ok(()),
        Privacy::WaitingForThem | Privacy::WaitingForUs => Err(WAITING.into()),
        Privacy::Private => share(app, sid).await,
    }
}

async fn share(app: &App, sid: ServerId) -> Result<(), String> {
    let shape = shape_of(app, sid).ok_or(NOT_READY)?;
    let now = private_dms::now_ms();
    let shares = with_keeper(app, |keeper| keeper.group_shares(sid, &shape.accounts(), now)).ok_or(NOT_READY)?;
    private_dms::save(app);
    let shares = match shares {
        Ok(shares) => shares,
        Err(PrivacyError::NeedsKeys(_)) => return Err(UNREACHED.into()),
        Err(e) => {
            tracing::info!("could not share a private group key: {e}");
            return Err(NOT_READY.into());
        }
    };
    if shares.is_empty() {
        return Ok(());
    }
    let me = app.identity().map(|identity| identity.public());
    let mut by_url: HashMap<String, Vec<(DeviceKey, Vec<u8>)>> = HashMap::new();
    for (account, device, sealed) in shares {
        let url = match Some(account) == me {
            true => crate::sync_link::url(),
            false => shape.user_of(&account).and_then(|user| private_dms::partner_url(app, user)),
        };
        if let Some(url) = url {
            by_url.entry(url).or_default().push((device, sealed));
        }
    }
    let mut delivered = Vec::new();
    for (url, entries) in by_url {
        delivered.extend(leave_in_mailboxes(url, entries).await);
    }
    with_keeper(app, |keeper| keeper.shares_delivered(sid, &delivered));
    private_dms::save(app);
    Ok(())
}

async fn leave_in_mailboxes(url: String, entries: Vec<(DeviceKey, Vec<u8>)>) -> Vec<DeviceKey> {
    let (client, _events) = SyncClient::spawn(url);
    let mut delivered = Vec::new();
    for (device, sealed) in entries {
        let keys = private_history::mailbox(&device);
        let stream = keys.id;
        client.follow_tail(keys, 0, Some(0));
        match tokio::time::timeout(private_dms::APPEND_WAIT, client.append(stream, sealed)).await {
            Ok(Ok(_)) => delivered.push(device),
            _ => tracing::info!("could not leave a private group key for one device; trying again with the next message"),
        }
    }
    delivered
}

pub fn key_arrived(handle: &AppHandle, group: ServerId) {
    handle.emit("server-event", group.to_string()).ok();
}

#[tauri::command]
pub async fn group_privacy(app: tauri::State<'_, App>, server_id: String) -> Result<&'static str, String> {
    let sid: ServerId = server_id.parse().map_err(|_| "unknown group".to_string())?;
    if !private_dm::OFFERED {
        return Ok(private_dm::HIDDEN_STATE);
    }
    Ok(private_dms::state_name(prepare(&app, sid).await))
}
