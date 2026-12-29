use crate::handler::Act;
use crate::Bot;
use chrono::{DateTime, Duration, Utc};
use commy_core::channel_key::{self, Keyring};
use commy_core::server::{clean_nickname, valid_reaction};
use commy_core::command::{valid_commands, MAX_COMMANDS, MAX_DESCRIPTION_CHARS, MAX_NAME_CHARS, MAX_OPTIONS};
use commy_core::persona::{Persona, MAX_PERSONA_NAME_CHARS};
use commy_core::server::{Channel, ChannelKind, Role, EVERYONE_ROLE_POSITION};
use commy_core::{
    action, Identity, Message, Permissions, ServerEvent, ServerId, ServerState, SignedEvent, TombstoneProof, UserId,
};
use commy_net::protocol::{gossip_size, MAX_GOSSIP_BYTES};
use commy_net::WirePayload;

pub const MAX_CONTENT_BYTES: usize = 4000;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ActError {
    #[error("the bot is not in that server")]
    UnknownServer,
    #[error("the bot has no copy of that server yet; it gets one when the owner's app is online")]
    NotReady,
    #[error("the bot is not a member of that server any more")]
    NotMember,
    #[error("no such channel")]
    UnknownChannel,
    #[error("no such message (the bot keeps one day of messages)")]
    UnknownMessage,
    #[error("no such member")]
    UnknownMember,
    #[error("no such role")]
    UnknownRole,
    #[error("the bot needs a role with {0}")]
    Missing(&'static str),
    #[error("the bot can only edit its own messages")]
    NotOwn,
    #[error("a message with that id already exists")]
    Duplicate,
    #[error("a bot's message ids come from Ctx::message_id")]
    ForeignId,
    #[error("that person is not banned")]
    NotBanned,
    #[error("a ban or timeout has to end in the future")]
    EndsInPast,
    #[error("the server owner cannot be removed")]
    Owner,
    #[error("the bot cannot remove itself")]
    Itself,
    #[error("a message needs some text")]
    Empty,
    #[error("that message is too long")]
    TooLong,
    #[error("this server's auto moderation would hold that message ({0})")]
    Held(String),
    #[error("the bot has not been given the key to that private channel yet")]
    KeyPending,
    #[error("a reaction is one emoji, or a custom emoji of this server written as :name:")]
    BadEmoji,
    #[error("the server did not accept that: {0}")]
    Refused(String),
    #[error("a character's name is 1 to {MAX_PERSONA_NAME_CHARS} characters")]
    BadPersona,
    #[error("pictures are kept by the bot's runner, not sent to the server")]
    KeptLocally,
    #[error("that is not a voice channel")]
    NotVoice,
    #[error("the bot is not in a voice channel there")]
    NotInVoice,
    #[error("names are 1 to {MAX_CREATED_NAME_CHARS} characters")]
    BadName,
    #[error("that role ranks at or above the bot's own")]
    RoleAbove,
    #[error("commands need unique lowercase names of up to {MAX_NAME_CHARS} letters, digits and dashes, descriptions of up to {MAX_DESCRIPTION_CHARS} characters, at most {MAX_OPTIONS} options with required ones first, and at most {MAX_COMMANDS} commands")]
    BadCommands,
}

impl Act {
    fn needs(&self) -> &'static str {
        match self {
            Act::Send { .. } | Act::Post { .. } | Act::Edit { .. } | Act::SendAs { .. } => "Send Messages in that channel",
            Act::Typing { .. } => "Send Messages in that channel",
            Act::React { .. } => "Add Reactions",
            Act::Remove { .. } => "Manage Messages",
            Act::Kick { .. } => "Kick Members",
            Act::Ban { .. } | Act::BanFor { .. } | Act::Unban { .. } => "Ban Members",
            Act::Timeout { .. } => "Time Out Members",
            Act::AddRole { .. } | Act::RemoveRole { .. } | Act::CreateRole { .. } | Act::DeleteRole { .. } => "Manage Roles",
            Act::CreateChannel { .. } | Act::DeleteChannel { .. } => "Manage Channels",
            Act::SetCommands { .. } | Act::Leave => "membership",
            Act::Rename { .. } => "Change Nickname",
            Act::KeepPicture { .. } | Act::ForgetPicture { .. } => "nothing",
            Act::JoinVoice { .. } | Act::SetVoiceStatus { .. } => "Connect and Speak in that voice channel",
            Act::LeaveVoice | Act::Play { .. } | Act::Pause { .. } | Act::StopPlaying | Act::SetVolume { .. } => "nothing",
        }
    }
}

impl Bot {
    pub fn perform(&mut self, server: ServerId, act: Act, wall: DateTime<Utc>) -> Result<WirePayload, ActError> {
        let me = self.profile.id;
        let needs = act.needs();
        let leaving = act == Act::Leave;
        let replica = self.replicas.get_mut(&server).ok_or(ActError::UnknownServer)?;
        let state = replica.state.as_mut().ok_or(ActError::NotReady)?;
        if !state.server.is_current_member(me) {
            return Err(ActError::NotMember);
        }
        let identity = &self.identity;
        let own_node = self.profile.node.clone();
        let seat = self.seats.get(&server).map(|s| s.channel);
        let signed = |event: ServerEvent| {
            let at = state.signing_time(&event, wall.timestamp_millis());
            WirePayload::Signed(SignedEvent::sign(server, me, at, event, identity))
        };
        let payload = match act {
            Act::KeepPicture { .. } | Act::ForgetPicture { .. } => return Err(ActError::KeptLocally),
            Act::Play { .. } | Act::Pause { .. } | Act::StopPlaying | Act::SetVolume { .. } => return Err(ActError::KeptLocally),
            Act::JoinVoice { channel } => {
                let room = state.server.channel(channel).ok_or(ActError::UnknownChannel)?;
                if room.kind != ChannelKind::Voice {
                    return Err(ActError::NotVoice);
                }
                let perms = state.server.permissions_for(me);
                if !state.server.can_view(channel, me) || !perms.allows(Permissions::CONNECT_VOICE) || !perms.allows(Permissions::SPEAK) {
                    return Err(ActError::Missing(needs));
                }
                signed(voice_seat(me, Some(channel), wall))
            }
            Act::LeaveVoice => signed(voice_seat(me, None, wall)),
            Act::SetVoiceStatus { text } => {
                let channel = seat.ok_or(ActError::NotInVoice)?;
                if !state.server.permissions_for(me).can_set_voice_status(state.voice_states.get(&me) == Some(&channel)) {
                    return Err(ActError::Missing(needs));
                }
                signed(ServerEvent::VoiceStatusSet { server, channel, text, by: me })
            }
            Act::Send { .. } | Act::Post { .. } | Act::SendAs { .. } => {
                let (id, channel, content, reply_to, speaker) = match act {
                    Act::Post { id, channel, content } => (Some(id), channel, content, None, None),
                    Act::Send { channel, content, reply_to } => (None, channel, content, reply_to, None),
                    Act::SendAs { id, channel, content, reply_to, persona, picture } => {
                        (Some(id), channel, content, reply_to, Some((persona.tidy().ok_or(ActError::BadPersona)?, picture)))
                    }
                    _ => unreachable!(),
                };
                state.server.channel(channel).ok_or(ActError::UnknownChannel)?;
                if !state.server.can_post_in(channel, me) {
                    return Err(ActError::Missing(needs));
                }
                let mut message = Message::new(channel, me, clean(&content)?);
                if let Some(id) = id {
                    if !id.is_bound_to(me) {
                        return Err(ActError::ForeignId);
                    }
                    if state.has_message(id) {
                        return Err(ActError::Duplicate);
                    }
                    message.id = id;
                }
                message.created_at = wall;
                message.reply_to = reply_to.filter(|id| state.has_message(*id));
                if let Some((persona, picture)) = speaker {
                    let attaches = state.server.permissions_for(me).allows(Permissions::ATTACH_FILES);
                    let picture = picture.filter(|_| attaches).map(|p| commy_core::PersonaPicture { provider: own_node.clone().or(p.provider), ..p });
                    message.attachments.push(Persona::into_attachment(persona, picture));
                }
                if let Some(hold) = state.hold(&message) {
                    return Err(ActError::Held(hold.describe().to_string()));
                }
                if private(state, channel) {
                    let ring = Keyring::unlock(state, channel, me, identity);
                    let (key, secret) = ring.sending_key(state, channel).ok_or(ActError::KeyPending)?;
                    channel_key::seal_message(server, &mut message, key, secret);
                }
                message.sign(server, identity);
                WirePayload::Event(ServerEvent::MessageCreate { message })
            }
            Act::Edit { message, content } => {
                let stored = state.message(message).ok_or(ActError::UnknownMessage)?.clone();
                if stored.author != me {
                    return Err(ActError::NotOwn);
                }
                let original = crate::readable(state, me, identity, &stored).ok_or(ActError::KeyPending)?;
                let content = clean(&content)?;
                let edited_at = match original.edited_at {
                    Some(last) if wall <= last => last + Duration::milliseconds(1),
                    _ => wall,
                };
                let edited = Message { content: content.clone(), edited_at: Some(edited_at), ..original.clone() };
                if let Some(hold) = state.hold(&edited) {
                    return Err(ActError::Held(hold.describe().to_string()));
                }
                let content = seal_edit(state, me, identity, &stored, &original, content)?;
                WirePayload::Event(stored.edit_event(server, content, edited_at, identity))
            }
            Act::Remove { message } => {
                let found = state.message(message).ok_or(ActError::UnknownMessage)?;
                if found.author != me && !state.server.permissions_for(me).allows(Permissions::MANAGE_MESSAGES) {
                    return Err(ActError::Missing(needs));
                }
                let proof = TombstoneProof::sign(server, found.channel, message, me, wall, identity);
                WirePayload::Event(proof.into_event())
            }
            Act::React { message, emoji, active } => {
                let emoji = emoji.trim().to_string();
                if !valid_reaction(&emoji) {
                    return Err(ActError::BadEmoji);
                }
                let channel = state.message(message).ok_or(ActError::UnknownMessage)?.channel;
                signed(ServerEvent::ReactionSet { channel, message, emoji, user: me, active })
            }
            Act::Kick { user } => signed(ServerEvent::MemberLeave { server, user: removable(state, me, user)? }),
            Act::Typing { channel } => {
                state.server.channel(channel).ok_or(ActError::UnknownChannel)?;
                if !state.server.can_post_in(channel, me) {
                    return Err(ActError::Missing(needs));
                }
                return Ok(WirePayload::Event(ServerEvent::TypingStart { channel, user: me }));
            }
            Act::Rename { name } => {
                let nickname = Some(clean_nickname(&name).ok_or(ActError::BadName)?);
                signed(ServerEvent::MemberNickname { server, user: me, nickname })
            }
            Act::Leave => signed(ServerEvent::MemberLeave { server, user: me }),
            Act::Ban { user } => signed(ServerEvent::MemberBan { server, user: removable(state, me, user)? }),
            Act::BanFor { user, until } => signed(ServerEvent::MemberBanUntil {
                server,
                user: removable(state, me, user)?,
                at: wall.timestamp_millis(),
                until: Some(ahead(wall, until)?.timestamp_millis()),
            }),
            Act::Unban { user } => signed(ServerEvent::MemberUnban { server, user: banned(state, user, wall)? }),
            Act::Timeout { user, until } => signed(ServerEvent::MemberTimeout {
                server,
                user: removable(state, me, user)?,
                by: me,
                at: wall,
                until: until.map(|end| ahead(wall, end)).transpose()?,
            }),
            Act::AddRole { user, role } => signed(ServerEvent::RoleAssign { server, user: member(state, user)?, role: known_role(state, role)? }),
            Act::RemoveRole { user, role } => {
                signed(ServerEvent::RoleUnassign { server, user: member(state, user)?, role: known_role(state, role)? })
            }
            Act::CreateRole { id, name } => {
                let role = Role {
                    id,
                    name: created_name(&name)?,
                    color: None,
                    permissions: Permissions::NONE,
                    position: EVERYONE_ROLE_POSITION + 1,
                    hoist: false,
                    self_assignable: false,
                    mentionable: false,
                    tag: None,
                    banner: None,
                };
                if state.server.roles.iter().any(|r| r.id == id) {
                    return Err(ActError::Duplicate);
                }
                signed(ServerEvent::RoleCreate { server, role })
            }
            Act::DeleteRole { role } => {
                let found = state.server.roles.iter().find(|r| r.id == role).ok_or(ActError::UnknownRole)?;
                if found.is_everyone() || !state.server.ranks_above(me, found) {
                    return Err(ActError::RoleAbove);
                }
                signed(ServerEvent::RoleDelete { server, role })
            }
            Act::CreateChannel { id, name, parent, view } => {
                if state.server.channel(id).is_some() || state.server.deleted_channels.contains(&id) {
                    return Err(ActError::Duplicate);
                }
                let parent = parent.filter(|p| state.server.channel(*p).is_some_and(|c| c.kind == ChannelKind::Category));
                for role in &view {
                    known_role(state, *role)?;
                }
                let position = state.server.channels.iter().map(|c| c.position).max().map_or(0, |p| p + 1);
                let mut channel = Channel::new(created_name(&name)?, ChannelKind::Text, position);
                channel.id = id;
                channel.parent = parent;
                channel.view_roles = view;
                signed(ServerEvent::ChannelCreate { server, channel })
            }
            Act::DeleteChannel { channel } => {
                state.server.channel(channel).ok_or(ActError::UnknownChannel)?;
                signed(ServerEvent::ChannelDelete { server, channel })
            }
            Act::SetCommands { commands } => {
                if !valid_commands(&commands) {
                    return Err(ActError::BadCommands);
                }
                signed(ServerEvent::BotCommandsSet { server, bot: me, commands, by: me })
            }
        };
        if gossip_size(&payload) > MAX_GOSSIP_BYTES {
            return Err(ActError::TooLong);
        }
        let applied = match &payload {
            WirePayload::Signed(signed) => {
                if !action::authorized(&state.server, me, &signed.event) {
                    return Err(ActError::Missing(needs));
                }
                state.apply_signed(signed)
            }
            WirePayload::Event(event) => state.apply(event.clone()),
            _ => Ok(false),
        };
        applied.map_err(|e| ActError::Refused(e.to_string()))?;
        if let WirePayload::Signed(SignedEvent { event: ServerEvent::BotCommandsSet { commands, .. }, .. }) = &payload {
            self.commands.insert(server, commands.clone());
        }
        if leaving {
            self.left.insert(server);
        }
        Ok(payload)
    }
}

fn private(state: &ServerState, channel: commy_core::ChannelId) -> bool {
    state.server.channel(channel).is_some_and(|c| c.is_private())
}

fn seal_edit(
    state: &ServerState,
    me: UserId,
    identity: &Identity,
    stored: &Message,
    opened: &Message,
    content: String,
) -> Result<String, ActError> {
    if !channel_key::is_sealed(&stored.content) && !private(state, stored.channel) {
        return Ok(content);
    }
    let ring = Keyring::unlock(state, stored.channel, me, identity);
    let (key, secret) = ring.sending_key(state, stored.channel).ok_or(ActError::KeyPending)?;
    Ok(channel_key::seal_body(state.server.id, stored, &content, &opened.attachments, key, secret))
}

fn clean(content: &str) -> Result<String, ActError> {
    let content = content.trim();
    match content.len() {
        0 => Err(ActError::Empty),
        n if n > MAX_CONTENT_BYTES => Err(ActError::TooLong),
        _ => Ok(content.to_string()),
    }
}

fn member(state: &ServerState, user: UserId) -> Result<UserId, ActError> {
    state.server.is_current_member(user).then_some(user).ok_or(ActError::UnknownMember)
}

fn removable(state: &ServerState, me: UserId, user: UserId) -> Result<UserId, ActError> {
    if user == me {
        return Err(ActError::Itself);
    }
    if user == state.server.owner {
        return Err(ActError::Owner);
    }
    member(state, user)
}

fn banned(state: &ServerState, user: UserId, wall: DateTime<Utc>) -> Result<UserId, ActError> {
    state.server.banned_at(user, wall.timestamp_millis()).then_some(user).ok_or(ActError::NotBanned)
}

fn ahead(wall: DateTime<Utc>, end: DateTime<Utc>) -> Result<DateTime<Utc>, ActError> {
    (end > wall).then_some(end).ok_or(ActError::EndsInPast)
}

fn known_role(state: &ServerState, role: commy_core::RoleId) -> Result<commy_core::RoleId, ActError> {
    state.server.roles.iter().any(|r| r.id == role).then_some(role).ok_or(ActError::UnknownRole)
}

pub const MAX_CREATED_NAME_CHARS: usize = 64;

fn created_name(name: &str) -> Result<String, ActError> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(MAX_CREATED_NAME_CHARS).collect();
    if name.is_empty() {
        return Err(ActError::BadName);
    }
    Ok(name)
}

pub fn voice_seat(me: UserId, channel: Option<commy_core::ChannelId>, wall: DateTime<Utc>) -> ServerEvent {
    ServerEvent::VoiceState { user: me, channel, muted: false, deafened: true, since: channel.map(|_| wall.timestamp()) }
}
