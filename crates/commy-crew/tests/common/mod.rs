#![allow(dead_code)]

use chrono::{DateTime, Utc};
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx, Handler};
use commy_core::test_support::{fixture, join, post_at, signed};
use commy_core::{ChannelId, Message, Permissions, Role, RoleId, ServerEvent, ServerState, UserId};
use std::collections::BTreeMap;

pub struct Room {
    pub state: ServerState,
    pub channel: ChannelId,
    pub owner: UserId,
    pub bot: UserId,
    pub moderator: UserId,
    pub member: UserId,
}

pub fn give(state: &mut ServerState, user: UserId, name: &str, permissions: Permissions, position: u32) -> RoleId {
    let id = role(state, name, permissions, position);
    let server = state.server.id;
    state.apply(ServerEvent::RoleAssign { server, user, role: id }).unwrap();
    id
}

pub fn role(state: &mut ServerState, name: &str, permissions: Permissions, position: u32) -> RoleId {
    let server = state.server.id;
    let role = Role {
        id: RoleId::new(),
        name: name.into(),
        color: None,
        permissions,
        position,
        hoist: false,
        self_assignable: false,
        mentionable: false,
        tag: None,
        banner: None,
    };
    let id = role.id;
    state.apply(ServerEvent::RoleCreate { server, role }).unwrap();
    id
}

impl Room {
    pub fn new(bot_name: &str, bot_powers: Permissions, mod_powers: Permissions) -> Self {
        let (mut state, channel, owner) = fixture();
        let bot = join(&mut state, bot_name);
        let moderator = join(&mut state, "mod");
        let member = join(&mut state, "loud");
        give(&mut state, bot, "bots", bot_powers | Permissions::SEND_MESSAGES | Permissions::ADD_REACTIONS, 5);
        give(&mut state, moderator, "mods", mod_powers, 4);
        Self { state, channel, owner, bot, moderator, member }
    }

    pub fn ctx_at(&self, now: DateTime<Utc>) -> Ctx<'_> {
        Ctx { server: self.state.server.id, state: &self.state, me: self.bot, now }
    }

    pub fn ctx(&self) -> Ctx<'_> {
        self.ctx_at(Utc::now())
    }

    pub fn event(&self, handler: &mut impl Handler, event: BotEvent) -> Vec<Act> {
        handler.handle(&self.ctx(), &event)
    }

    pub fn event_at(&self, handler: &mut impl Handler, event: BotEvent, now: DateTime<Utc>) -> Vec<Act> {
        handler.handle(&self.ctx_at(now), &event)
    }

    pub fn by(&mut self, handler: &mut impl Handler, author: UserId, command: &str, options: &[(&str, String)]) -> Vec<Act> {
        let message = post_at(&self.state, self.channel, author, &format!("/{command}"), Utc::now());
        self.state.apply(ServerEvent::MessageCreate { message: message.clone() }).unwrap();
        let used = CommandInvoked {
            message,
            command: command.into(),
            options: options.iter().map(|(k, v)| (k.to_string(), v.clone())).collect::<BTreeMap<_, _>>(),
        };
        handler.handle(&self.ctx(), &BotEvent::CommandInvoked(used))
    }

    pub fn post(&mut self, handler: &mut impl Handler, author: UserId, text: &str, at: DateTime<Utc>) -> Vec<Act> {
        let message = post_at(&self.state, self.channel, author, text, at);
        self.state.apply(ServerEvent::MessageCreate { message: message.clone() }).unwrap();
        handler.handle(&self.ctx_at(at), &BotEvent::MessageCreate(message))
    }

    pub fn land(&mut self, acts: &[Act]) {
        for act in acts {
            if let Act::Post { id, channel, content } = act {
                let message = signed(&self.state, Message { id: *id, ..Message::new(*channel, self.bot, content.clone()) });
                self.state.apply(ServerEvent::MessageCreate { message }).unwrap();
            }
        }
    }

    pub fn join(&mut self, name: &str) -> UserId {
        join(&mut self.state, name)
    }
}

pub fn replies(acts: &[Act]) -> Vec<String> {
    acts.iter()
        .filter_map(|a| match a {
            Act::Send { content, .. } | Act::Post { content, .. } | Act::Edit { content, .. } => Some(content.clone()),
            _ => None,
        })
        .collect()
}
