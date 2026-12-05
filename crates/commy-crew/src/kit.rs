use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use commy_bot::{Act, CommandInvoked, Ctx};
use commy_core::command::{BotCommand, CommandOption, OptionKind};
use commy_core::server::Role;
use commy_core::{ChannelId, Permissions, RoleId, ServerId, UserId};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

pub struct JsonFile<T> {
    path: PathBuf,
    kind: PhantomData<fn() -> T>,
}

impl<T: Serialize + DeserializeOwned + Default> JsonFile<T> {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), kind: PhantomData }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<T> {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| format!("could not read {}", self.path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(e).with_context(|| format!("could not open {}", self.path.display())),
        }
    }

    pub fn save(&self, value: &T) -> Result<()> {
        let fresh = self.path.with_extension("json.new");
        std::fs::write(&fresh, serde_json::to_vec_pretty(value)?).with_context(|| format!("could not write {}", fresh.display()))?;
        std::fs::rename(&fresh, &self.path).with_context(|| format!("could not replace {}", self.path.display()))
    }
}

pub struct Kept<T> {
    value: T,
    file: Option<JsonFile<T>>,
    dirty: bool,
}

impl<T: Serialize + DeserializeOwned + Default> Kept<T> {
    pub fn open(file: Option<JsonFile<T>>) -> Result<Self> {
        let value = match &file {
            Some(file) => file.load()?,
            None => T::default(),
        };
        Ok(Self { value, file, dirty: false })
    }

    pub fn get(&self) -> &T {
        &self.value
    }

    pub fn change(&mut self) -> &mut T {
        self.dirty = true;
        &mut self.value
    }

    pub fn save(&mut self) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        if let Some(file) = &self.file {
            if let Err(e) = file.save(&self.value) {
                self.dirty = true;
                tracing::warn!("could not save {}: {e}", file.path().display());
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PerServer<T> {
    servers: BTreeMap<String, T>,
}

impl<T> Default for PerServer<T> {
    fn default() -> Self {
        Self { servers: BTreeMap::new() }
    }
}

impl<T: Default> PerServer<T> {
    pub fn get(&self, server: ServerId) -> Option<&T> {
        self.servers.get(&server.to_string())
    }

    pub fn of(&mut self, server: ServerId) -> &mut T {
        self.servers.entry(server.to_string()).or_default()
    }
}

impl<T> PerServer<T> {
    pub fn forget(&mut self, server: ServerId) -> bool {
        self.servers.remove(&server.to_string()).is_some()
    }
}

impl<T: Serialize + DeserializeOwned + Default> Kept<PerServer<T>> {
    pub fn forget(&mut self, server: ServerId) {
        if self.value.forget(server) {
            self.dirty = true;
            self.save();
        }
    }
}

pub fn command(name: &str, description: &str, options: Vec<CommandOption>) -> BotCommand {
    BotCommand { name: name.into(), description: description.into(), options }
}

pub fn option(name: &str, description: &str, kind: OptionKind, required: bool) -> CommandOption {
    CommandOption { name: name.into(), description: description.into(), required, kind }
}

pub fn number(used: &CommandInvoked, name: &str, low: i64, high: i64) -> Option<i64> {
    used.option(name)?.trim().parse::<i64>().ok().filter(|n| (low..=high).contains(n))
}

pub fn member_of(used: &CommandInvoked, name: &str) -> Option<UserId> {
    used.option(name)?.trim().parse().ok()
}

pub fn channel_of(used: &CommandInvoked, name: &str) -> Option<ChannelId> {
    used.option(name)?.trim().parse().ok()
}

pub fn text_of(used: &CommandInvoked, name: &str, chars: usize) -> Option<String> {
    let text: String = used.option(name)?.chars().filter(|c| !c.is_control() || *c == '\n').take(chars).collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

pub fn role_named<'a>(ctx: &'a Ctx, text: &str) -> Option<&'a Role> {
    let text = text.trim().trim_start_matches('@');
    let parsed = text.parse::<RoleId>().ok();
    let roles = &ctx.state.server.roles;
    roles.iter().filter(|r| !r.is_everyone()).find(|r| Some(r.id) == parsed || r.name.eq_ignore_ascii_case(text))
}

pub fn harmless(ctx: &Ctx, role: &Role) -> Result<(), String> {
    let server = &ctx.state.server;
    let extra = role.permissions & !server.everyone_permissions() & !Permissions::RESTRICTIONS;
    if extra != Permissions::NONE {
        return Err(format!("{} gives permissions, so it can't be handed out by a bot.", role.name));
    }
    if !server.may_hand_out(ctx.me, role) {
        return Err(format!("Move {} below the bot's own role first.", role.name));
    }
    Ok(())
}

pub fn gate(ctx: &Ctx, used: &CommandInvoked, needs: Permissions, bot_needs: Permissions, bot: &str) -> Option<Act> {
    let server = &ctx.state.server;
    if !server.permissions_for(used.message.author).allows(needs) {
        return Some(used.reply(format!("You need {} to use /{}.", permission_name(needs), used.command)));
    }
    if !server.permissions_for(ctx.me).allows(bot_needs) {
        return Some(used.reply(format!("{bot} needs a role with {} for that.", permission_name(bot_needs))));
    }
    None
}

pub fn permission_name(permission: Permissions) -> &'static str {
    [
        (Permissions::MANAGE_MESSAGES, "Manage Messages"),
        (Permissions::TIME_OUT_MEMBERS, "Time Out Members"),
        (Permissions::KICK_MEMBERS, "Kick Members"),
        (Permissions::BAN_MEMBERS, "Ban Members"),
        (Permissions::MANAGE_SERVER, "Manage Server"),
        (Permissions::MANAGE_ROLES, "Manage Roles"),
        (Permissions::MANAGE_EVENTS, "Manage Events"),
        (Permissions::ADD_REACTIONS, "Add Reactions"),
        (Permissions::SEND_MESSAGES, "Send Messages"),
    ]
    .into_iter()
    .find(|(p, _)| *p == permission)
    .map_or("Send Messages", |(_, name)| name)
}

pub fn when(at: DateTime<Utc>) -> String {
    at.format("%b %-d, %H:%M UTC").to_string()
}

pub fn mention(ctx: &Ctx, user: UserId) -> String {
    match ctx.state.profiles.get(&user) {
        Some(profile) => format!("@{}", profile.username),
        None => "someone".into(),
    }
}

pub fn send(channel: ChannelId, content: impl Into<String>) -> Act {
    Act::Send { channel, content: content.into(), reply_to: None }
}
