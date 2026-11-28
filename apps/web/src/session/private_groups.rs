use std::cell::RefCell;
use std::collections::HashMap;

use commy_core::{Attachment, IdentityKey, Message, MessageId, ServerId, ServerState, UserId};
use commy_net::private_dm::{self, Privacy};
use commy_net::private_group::{GroupOpened, GroupShape};
use commy_net::private_history;
use commy_privacy::{DeviceKey, PrivacyError};
use commy_sync::SyncClient;

use super::private_dms::{now_ms, with_loaded_keeper, APPEND_WAIT};
use super::Session;

const WAITING: &str = "Waiting for everyone in this group to update Commy before sending privately.";
const UNREACHED: &str = "Some people in this group can't be reached privately yet. Try again in a moment.";
const NOT_READY: &str = "Private messages in this group are still getting ready. Try again in a moment.";
const WAITING_RECHECK_MS: i64 = 5 * 60 * 1000;
const OPENED_AT_MOST: usize = 10_000;

type Opened = (String, Vec<Attachment>);
type OpenedCache = HashMap<(ServerId, MessageId), (String, Opened)>;

thread_local! {
    static OPENED: RefCell<OpenedCache> = RefCell::new(HashMap::new());
}

pub(super) fn hooks() -> commy_view::keys::PrivateGroups {
    commy_view::keys::PrivateGroups { open: open_hook, seal: seal_hook }
}

fn open_hook(state: &ServerState, message: &Message) -> Option<Opened> {
    let server = state.server.id;
    let cached = OPENED.with(|cell| cell.borrow().get(&(server, message.id)).filter(|(content, _)| *content == message.content).map(|(_, opened)| opened.clone()));
    if cached.is_some() {
        return cached;
    }
    let author = state.identity_of(message.author);
    match with_loaded_keeper(|keeper| keeper.open_group(server, message, author))? {
        GroupOpened::Opened { content, attachments } => {
            let opened = (content, attachments);
            OPENED.with(|cell| {
                let mut cache = cell.borrow_mut();
                if cache.len() >= OPENED_AT_MOST {
                    cache.clear();
                }
                cache.insert((server, message.id), (message.content.clone(), opened.clone()));
            });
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
    with_loaded_keeper(|keeper| match keeper.privacy_of(&shape) {
        Privacy::Plain | Privacy::OlderApp => None,
        Privacy::WaitingForThem | Privacy::WaitingForUs => Some(Err(WAITING.to_string())),
        Privacy::Private => Some(keeper.seal_group(state.server.id, message, content, attachments).map_err(|_| NOT_READY.to_string())),
    })
    .unwrap_or_else(|| Some(Err(NOT_READY.to_string())))
}

impl Session {
    fn group_shape(&self, server: ServerId) -> Option<GroupShape> {
        let client = self.client.borrow();
        let servers = client.servers.lock().unwrap();
        servers.get(&server).and_then(GroupShape::of)
    }

    fn is_group(&self, server: ServerId) -> bool {
        let client = self.client.borrow();
        let servers = client.servers.lock().unwrap();
        servers.get(&server).is_some_and(|state| state.server.group)
    }

    fn group_privacy_now(&self, server: ServerId) -> Privacy {
        if !private_dm::OFFERED {
            return Privacy::Plain;
        }
        let Some(shape) = self.group_shape(server) else {
            return if self.is_group(server) { Privacy::WaitingForThem } else { Privacy::Plain };
        };
        self.with_keeper(|keeper| keeper.privacy_of(&shape)).unwrap_or(Privacy::Plain)
    }

    pub(super) fn save_private_group(&self, server: ServerId) {
        if self.group_privacy_now(server) == Privacy::Private {
            self.save_keeper();
        }
    }

    pub(super) fn account_keys_url(&self, account: &IdentityKey) -> Option<String> {
        let user = {
            let client = self.client.borrow();
            let servers = client.servers.lock().unwrap();
            servers.values().find_map(|state| state.profiles.iter().find(|(_, profile)| profile.identity.as_ref() == Some(account)).map(|(user, _)| *user))
        };
        match user {
            Some(user) => self.partner_keys_url(user),
            None => self.own_sync(),
        }
    }

    async fn refresh_group_member(&self, user: UserId, key: IdentityKey, now: i64) {
        let Some((checked, unknown, missing)) =
            self.with_keeper(|keeper| (keeper.partner_checked_ms(&key), keeper.partner_list(&key).is_none(), keeper.missing_sessions(&key).1))
        else {
            return;
        };
        let fresh_for = if unknown { WAITING_RECHECK_MS } else { private_dm::PARTNER_FRESH_MS };
        if !checked.is_none_or(|at| now - at >= fresh_for) && missing.is_empty() {
            return;
        }
        let Some(url) = self.partner_keys_url(user) else { return };
        if self.claim_into(&url, key, &missing).await {
            let still = self.with_keeper(|keeper| keeper.missing_sessions(&key).1).unwrap_or_default();
            if !still.is_empty() && still != missing {
                self.claim_into(&url, key, &still).await;
            }
        }
    }

    pub(super) async fn prepare_private_group(&self, server: ServerId) -> Privacy {
        if !private_dm::OFFERED {
            return Privacy::Plain;
        }
        let Some(shape) = self.group_shape(server) else { return self.group_privacy_now(server) };
        let Some((_, identity)) = self.me_and_key() else { return self.group_privacy_now(server) };
        let me = identity.public();
        let now = now_ms();
        let (owner_user, owner) = shape.owner;
        if owner == me {
            self.know_own_setting().await;
        } else {
            self.refresh_group_member(owner_user, owner, now).await;
        }
        if self.group_privacy_now(server) == Privacy::Plain {
            return Privacy::Plain;
        }
        for (user, key) in shape.members.iter().filter(|(_, key)| *key != me && *key != owner) {
            self.refresh_group_member(*user, *key, now).await;
        }
        self.meet_own_devices().await;
        self.group_privacy_now(server)
    }

    pub(super) async fn private_group_ready(&self, server: ServerId) -> Result<(), String> {
        match self.prepare_private_group(server).await {
            Privacy::Plain | Privacy::OlderApp => Ok(()),
            Privacy::WaitingForThem | Privacy::WaitingForUs => Err(WAITING.into()),
            Privacy::Private => self.share_group_key(server).await,
        }
    }

    async fn share_group_key(&self, server: ServerId) -> Result<(), String> {
        let shape = self.group_shape(server).ok_or(NOT_READY)?;
        let now = now_ms();
        let shares = self.with_keeper(|keeper| keeper.group_shares(server, &shape.accounts(), now)).ok_or(NOT_READY)?;
        self.save_keeper();
        let shares = match shares {
            Ok(shares) => shares,
            Err(PrivacyError::NeedsKeys(_)) => return Err(UNREACHED.into()),
            Err(_) => return Err(NOT_READY.into()),
        };
        if shares.is_empty() {
            return Ok(());
        }
        let me = self.me_and_key().map(|(_, identity)| identity.public());
        let mut by_url: HashMap<String, Vec<(DeviceKey, Vec<u8>)>> = HashMap::new();
        for (account, device, sealed) in shares {
            let url = match Some(account) == me {
                true => self.own_sync(),
                false => shape.user_of(&account).and_then(|user| self.partner_keys_url(user)),
            };
            if let Some(url) = url {
                by_url.entry(url).or_default().push((device, sealed));
            }
        }
        let mut delivered = Vec::new();
        for (url, entries) in by_url {
            let (client, _events) = SyncClient::spawn(url);
            for (device, sealed) in entries {
                let keys = private_history::mailbox(&device);
                let stream = keys.id;
                client.follow_tail(keys, 0, Some(0));
                if matches!(n0_future::time::timeout(APPEND_WAIT, client.append(stream, sealed)).await, Ok(Ok(_))) {
                    delivered.push(device);
                }
            }
        }
        self.with_keeper(|keeper| keeper.shares_delivered(server, &delivered));
        self.save_keeper();
        Ok(())
    }
}
