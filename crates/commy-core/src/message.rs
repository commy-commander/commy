use crate::event::ServerEvent;
use crate::identity::{Identity, IdentityKey, Signature};
use crate::ids::{ChannelId, MessageId, ServerId, UserId};
use crate::permissions::Permissions;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub blob: String,
    pub filename: String,
    pub size_bytes: u64,
    pub mime_type: String,
    #[serde(default)]
    pub provider: Option<String>,
}

pub const VOICE_MESSAGE_FILENAME: &str = "voice-message.ogg";
pub const VOICE_MESSAGE_MIME: &str = "audio/ogg";
pub const TTS_MARKER_FILENAME: &str = "text-to-speech";
pub const TTS_MARKER_MIME: &str = "application/vnd.commy.tts";

impl Attachment {
    pub fn is_image(&self) -> bool {
        self.mime_type.starts_with("image/")
    }

    pub fn is_card(&self) -> bool {
        self.is_link_preview() || self.is_poll() || self.is_voice_invite() || self.is_tts_marker() || self.is_command() || self.is_persona()
    }

    pub fn tts_marker() -> Self {
        Self { blob: String::new(), filename: TTS_MARKER_FILENAME.into(), size_bytes: 0, mime_type: TTS_MARKER_MIME.into(), provider: None }
    }

    pub fn is_tts_marker(&self) -> bool {
        self.mime_type == TTS_MARKER_MIME
    }

    pub fn carries_a_file(&self) -> bool {
        !self.is_card() || !self.blob.is_empty()
    }

    pub fn voice_message(blob: String, size_bytes: u64, provider: Option<String>) -> Self {
        Self { blob, filename: VOICE_MESSAGE_FILENAME.into(), size_bytes, mime_type: VOICE_MESSAGE_MIME.into(), provider }
    }

    pub fn is_voice_message(&self) -> bool {
        self.mime_type == VOICE_MESSAGE_MIME && self.filename == VOICE_MESSAGE_FILENAME
    }

    pub fn is_plain_file(&self) -> bool {
        self.carries_a_file() && !self.is_voice_message()
    }
}

pub fn only_a_voice_message<'a>(content: &str, attachments: impl Iterator<Item = &'a Attachment>) -> bool {
    let mut any = false;
    for attachment in attachments {
        if !attachment.is_voice_message() {
            return false;
        }
        any = true;
    }
    any && content.trim().is_empty()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reaction {
    pub emoji: String,
    pub users: Vec<UserId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: MessageId,
    pub channel: ChannelId,
    pub author: UserId,
    pub content: String,
    pub created_at: DateTime<Utc>,
    pub edited_at: Option<DateTime<Utc>>,
    pub attachments: Vec<Attachment>,
    pub reactions: Vec<Reaction>,
    pub reply_to: Option<MessageId>,
    #[serde(default)]
    pub sig: Option<Signature>,
}

pub const GOSSIP_FRAME_BYTES: usize = 3800;
const SMALLEST_MESSAGE_CREATE_ENVELOPE_BYTES: usize = 36;
pub const MAX_MESSAGE_BYTES: usize = GOSSIP_FRAME_BYTES - SMALLEST_MESSAGE_CREATE_ENVELOPE_BYTES;

pub const MAX_RELAYED_REACTIONS: usize = 64;
pub const MAX_RELAYED_REACTORS: usize = 2000;

const MESSAGE_DOMAIN: &str = "commy-message/v1";
const DELETE_DOMAIN: &str = "commy-delete/v1";

#[derive(Serialize)]
struct SignedMessage<'a> {
    domain: &'static str,
    server: ServerId,
    id: MessageId,
    channel: ChannelId,
    author: UserId,
    content: &'a str,
    created_at: i64,
    edited_at: Option<i64>,
    attachments: Vec<(&'a str, &'a str, u64, &'a str, Option<&'a str>)>,
    reply_to: Option<MessageId>,
}

fn encode<T: Serialize>(value: &T) -> Vec<u8> {
    postcard::to_stdvec(value).expect("postcard encodes plain structs")
}

impl Message {
    pub fn new(channel: ChannelId, author: UserId, content: impl Into<String>) -> Self {
        Self {
            id: MessageId::for_author(author),
            channel,
            author,
            content: content.into(),
            created_at: Utc::now(),
            edited_at: None,
            attachments: vec![],
            reactions: vec![],
            reply_to: None,
            sig: None,
        }
    }

    pub fn signing_bytes(&self, server: ServerId) -> Vec<u8> {
        self.signing_bytes_with(server, &self.content, self.edited_at)
    }

    fn signing_bytes_with(&self, server: ServerId, content: &str, edited_at: Option<DateTime<Utc>>) -> Vec<u8> {
        encode(&SignedMessage {
            domain: MESSAGE_DOMAIN,
            server,
            id: self.id,
            channel: self.channel,
            author: self.author,
            content,
            created_at: self.created_at.timestamp_millis(),
            edited_at: edited_at.map(|t| t.timestamp_millis()),
            attachments: self
                .attachments
                .iter()
                .map(|a| (a.blob.as_str(), a.filename.as_str(), a.size_bytes, a.mime_type.as_str(), a.provider.as_deref()))
                .collect(),
            reply_to: self.reply_to,
        })
    }

    pub fn authored_size(&self) -> usize {
        encode(&self.without_reactions()).len()
    }

    pub(crate) fn without_reactions(&self) -> Message {
        Message {
            id: self.id,
            channel: self.channel,
            author: self.author,
            content: self.content.clone(),
            created_at: self.created_at,
            edited_at: self.edited_at,
            attachments: self.attachments.clone(),
            reactions: Vec::new(),
            reply_to: self.reply_to,
            sig: self.sig,
        }
    }

    pub fn files(&self) -> impl Iterator<Item = &Attachment> {
        self.attachments.iter().filter(|a| !a.is_card())
    }

    pub fn mark_tts(&mut self) {
        if !self.is_tts() {
            self.attachments.push(Attachment::tts_marker());
        }
    }

    pub fn is_tts(&self) -> bool {
        self.attachments.iter().any(Attachment::is_tts_marker)
    }

    pub fn speaks_for(&self, author_permissions: Permissions) -> bool {
        self.is_tts() && !self.content.trim().is_empty() && author_permissions.can_send_tts()
    }

    pub fn link_previews(&self) -> impl Iterator<Item = (crate::link_preview::LinkPreview, &Attachment)> {
        self.attachments
            .iter()
            .filter_map(|a| a.link_preview().map(|p| (p, a)))
            .filter(|(p, _)| self.content.contains(&p.url))
    }

    pub fn embeds_for(&self, author_permissions: Permissions) -> bool {
        author_permissions.can_embed_links()
    }

    pub fn previews_for(&self, author_permissions: Permissions) -> impl Iterator<Item = (crate::link_preview::LinkPreview, &Attachment)> {
        self.link_previews().filter(move |_| self.embeds_for(author_permissions))
    }

    pub fn sign(&mut self, server: ServerId, identity: &Identity) {
        self.sig = Some(identity.sign(&self.signing_bytes(server)));
    }

    pub fn verify(&self, server: ServerId, key: &IdentityKey) -> bool {
        self.sig.is_some_and(|sig| key.verify(&self.signing_bytes(server), &sig))
    }

    pub fn verify_edit(
        &self,
        server: ServerId,
        content: &str,
        edited_at: DateTime<Utc>,
        sig: &Signature,
        key: &IdentityKey,
    ) -> bool {
        key.verify(&self.signing_bytes_with(server, content, Some(edited_at)), sig)
    }

    pub fn edit_event(
        &self,
        server: ServerId,
        content: impl Into<String>,
        edited_at: DateTime<Utc>,
        identity: &Identity,
    ) -> ServerEvent {
        let content = content.into();
        let sig = identity.sign(&self.signing_bytes_with(server, &content, Some(edited_at)));
        ServerEvent::MessageEdit {
            channel: self.channel,
            message: self.id,
            content,
            edited_at,
            sig,
        }
    }

    pub fn toggle_reaction(&mut self, emoji: &str, user: UserId) -> bool {
        if let Some(reaction) = self.reactions.iter_mut().find(|r| r.emoji == emoji) {
            if let Some(pos) = reaction.users.iter().position(|u| *u == user) {
                reaction.users.remove(pos);
                if reaction.users.is_empty() {
                    self.reactions.retain(|r| r.emoji != emoji);
                }
                false
            } else {
                reaction.users.push(user);
                true
            }
        } else {
            self.reactions.push(Reaction {
                emoji: emoji.to_string(),
                users: vec![user],
            });
            true
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TombstoneProof {
    pub channel: ChannelId,
    pub message: MessageId,
    pub by: UserId,
    pub at: DateTime<Utc>,
    pub sig: Signature,
}

impl TombstoneProof {
    pub fn sign(
        server: ServerId,
        channel: ChannelId,
        message: MessageId,
        by: UserId,
        at: DateTime<Utc>,
        identity: &Identity,
    ) -> Self {
        let mut proof = Self { channel, message, by, at, sig: Signature([0; 64]) };
        proof.sig = identity.sign(&proof.signing_bytes(server));
        proof
    }

    pub fn signing_bytes(&self, server: ServerId) -> Vec<u8> {
        encode(&(DELETE_DOMAIN, server, self.channel, self.message, self.by, self.at.timestamp_millis()))
    }

    pub fn verify(&self, server: ServerId, key: &IdentityKey) -> bool {
        key.verify(&self.signing_bytes(server), &self.sig)
    }

    pub fn into_event(self) -> ServerEvent {
        ServerEvent::MessageDelete {
            channel: self.channel,
            message: self.message,
            by: self.by,
            at: self.at,
            sig: self.sig,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_messages_get_an_id_bound_to_their_author() {
        let author = UserId::new();
        let msg = Message::new(ChannelId::new(), author, "hi");
        assert!(msg.id.is_bound_to(author));
        assert!(!msg.id.is_bound_to(UserId::new()));
    }

    #[test]
    fn toggle_reaction_adds_then_removes() {
        let mut msg = Message::new(ChannelId::new(), UserId::new(), "hi");
        let user = UserId::new();
        assert!(msg.toggle_reaction(":wave:", user));
        assert_eq!(msg.reactions.len(), 1);
        assert!(!msg.toggle_reaction(":wave:", user));
        assert!(msg.reactions.is_empty());
    }

    #[test]
    fn multiple_users_share_a_reaction() {
        let mut msg = Message::new(ChannelId::new(), UserId::new(), "hi");
        let (a, b) = (UserId::new(), UserId::new());
        msg.toggle_reaction(":fire:", a);
        msg.toggle_reaction(":fire:", b);
        assert_eq!(msg.reactions.len(), 1);
        assert_eq!(msg.reactions[0].users.len(), 2);
        msg.toggle_reaction(":fire:", a);
        assert_eq!(msg.reactions[0].users, vec![b]);
    }

    #[test]
    fn attachment_image_detection() {
        let att = Attachment {
            blob: "abc".to_string(),
            filename: "cat.png".to_string(),
            size_bytes: 1024,
            mime_type: "image/png".to_string(),
            provider: None,
        };
        assert!(att.is_image());
        let doc = Attachment {
            mime_type: "application/pdf".to_string(),
            ..att
        };
        assert!(!doc.is_image());
    }

    #[test]
    fn a_voice_message_is_told_apart_by_its_fixed_name_and_mime() {
        let voice = Attachment::voice_message("blob".into(), 4096, None);
        assert!(voice.is_voice_message());
        assert!(voice.carries_a_file());
        assert!(!voice.is_plain_file());
        assert!(!voice.is_image());
        let renamed = Attachment { filename: "clip.ogg".into(), ..voice.clone() };
        assert!(!renamed.is_voice_message());
        assert!(renamed.is_plain_file());
        let other_mime = Attachment { mime_type: "audio/mpeg".into(), ..voice.clone() };
        assert!(!other_mime.is_voice_message());
        assert!(only_a_voice_message("", std::iter::once(&voice)));
        assert!(only_a_voice_message("  ", std::iter::once(&voice)));
        assert!(!only_a_voice_message("hear this", std::iter::once(&voice)));
        assert!(!only_a_voice_message("", std::iter::empty()));
        assert!(!only_a_voice_message("", [&voice, &renamed].into_iter()));
    }

    #[test]
    fn a_tts_marker_is_a_card_that_speaks_only_for_those_allowed_to() {
        let mut msg = Message::new(ChannelId::new(), UserId::new(), "hear me");
        assert!(!msg.is_tts());
        msg.mark_tts();
        msg.mark_tts();
        assert!(msg.is_tts());
        assert_eq!(msg.attachments.len(), 1, "marking twice adds one marker");
        let marker = &msg.attachments[0];
        assert!(marker.is_tts_marker());
        assert!(marker.is_card());
        assert!(!marker.carries_a_file());
        assert!(!marker.is_plain_file());
        assert!(!marker.is_voice_message());
        assert_eq!(msg.files().count(), 0);
        assert!(msg.speaks_for(Permissions::default_member()));
        assert!(msg.speaks_for(Permissions::ADMINISTRATOR));
        assert!(!msg.speaks_for(Permissions::SEND_MESSAGES));
        let silent = Message { content: "  ".into(), ..msg.clone() };
        assert!(!silent.speaks_for(Permissions::default_member()));
        let plain = Message::new(ChannelId::new(), UserId::new(), "hear me");
        assert!(!plain.speaks_for(Permissions::ADMINISTRATOR));
        let bytes = postcard::to_stdvec(&msg).unwrap();
        assert_eq!(postcard::from_bytes::<Message>(&bytes).unwrap(), msg);
    }

    #[test]
    fn link_previews_show_only_for_authors_allowed_to_embed() {
        let preview = crate::link_preview::LinkPreview {
            url: "https://example.org/a".into(),
            site: String::new(),
            title: "A page".into(),
            description: String::new(),
            image: None,
        };
        let mut msg = Message::new(ChannelId::new(), UserId::new(), "see https://example.org/a");
        msg.attachments.push(preview.into_attachment(None));
        assert_eq!(msg.link_previews().count(), 1);
        assert_eq!(msg.previews_for(Permissions::default_member()).count(), 1);
        assert_eq!(msg.previews_for(Permissions::NONE).count(), 1, "an unset bit allows");
        assert_eq!(msg.previews_for(Permissions::SEND_MESSAGES | Permissions::NO_EMBED_LINKS).count(), 0);
        assert!(msg.embeds_for(Permissions::SEND_MESSAGES));
        assert!(!msg.embeds_for(Permissions::NO_EMBED_LINKS));
        assert!(msg.embeds_for(Permissions::NO_SEND_POLLS), "other restrictions leave links alone");
        let plain = Message::new(ChannelId::new(), UserId::new(), "no links");
        assert_eq!(plain.previews_for(Permissions::ADMINISTRATOR).count(), 0);
    }

    fn sample(identity: &Identity, server: ServerId) -> Message {
        let mut msg = Message::new(ChannelId::new(), UserId::new(), "hi");
        msg.attachments.push(Attachment {
            blob: "abc".to_string(),
            filename: "cat.png".to_string(),
            size_bytes: 1024,
            mime_type: "image/png".to_string(),
            provider: Some("node".to_string()),
        });
        msg.reply_to = Some(MessageId::new());
        msg.edited_at = Some(Utc::now());
        msg.sign(server, identity);
        msg
    }

    #[test]
    fn signing_covers_every_field_but_reactions() {
        let identity = Identity::generate();
        let key = identity.public();
        let server = ServerId::new();
        let msg = sample(&identity, server);
        assert!(msg.verify(server, &key));
        assert!(!msg.verify(ServerId::new(), &key), "bound to the server");
        assert!(!msg.verify(server, &Identity::generate().public()));

        let ms = chrono::Duration::milliseconds(1);
        type Tamper = fn(&mut Message, chrono::Duration);
        let tampers: [(&str, Tamper); 14] = [
            ("id", |m, _| m.id = MessageId::for_author(m.author)),
            ("channel", |m, _| m.channel = ChannelId::new()),
            ("author", |m, _| m.author = UserId::new()),
            ("content", |m, _| m.content.push('!')),
            ("created_at", |m, d| m.created_at += d),
            ("edited_at", |m, d| m.edited_at = m.edited_at.map(|t| t + d)),
            ("edited_at cleared", |m, _| m.edited_at = None),
            ("blob", |m, _| m.attachments[0].blob.push('x')),
            ("filename", |m, _| m.attachments[0].filename.push('x')),
            ("size", |m, _| m.attachments[0].size_bytes += 1),
            ("mime", |m, _| m.attachments[0].mime_type = "image/gif".to_string()),
            ("provider", |m, _| m.attachments[0].provider = None),
            ("attachments", |m, _| m.attachments.clear()),
            ("reply_to", |m, _| m.reply_to = None),
        ];
        for (field, tamper) in tampers {
            let mut changed = msg.clone();
            tamper(&mut changed, ms);
            assert!(!changed.verify(server, &key), "{field} is covered");
        }

        let mut reacted = msg.clone();
        reacted.toggle_reaction(":fire:", UserId::new());
        assert!(reacted.verify(server, &key), "reactions are not covered");
        let mut unsigned = msg;
        unsigned.sig = None;
        assert!(!unsigned.verify(server, &key));
    }

    #[test]
    fn signing_bytes_start_with_the_domain_and_use_milliseconds() {
        let identity = Identity::generate();
        let server = ServerId::new();
        let msg = sample(&identity, server);
        let bytes = msg.signing_bytes(server);
        assert_eq!(bytes[0] as usize, MESSAGE_DOMAIN.len());
        assert_eq!(&bytes[1..1 + MESSAGE_DOMAIN.len()], MESSAGE_DOMAIN.as_bytes());
        let mut finer = msg.clone();
        let base = msg.created_at.timestamp_millis();
        finer.created_at = chrono::DateTime::from_timestamp_millis(base).unwrap() + chrono::Duration::microseconds(500);
        assert_eq!(finer.signing_bytes(server), bytes, "below a millisecond is not signed");
    }

    #[test]
    fn edit_event_signs_the_edited_message() {
        let identity = Identity::generate();
        let key = identity.public();
        let server = ServerId::new();
        let msg = sample(&identity, server);
        let at = Utc::now() + chrono::Duration::seconds(1);
        let ServerEvent::MessageEdit { channel, message, content, edited_at, sig } =
            msg.edit_event(server, "new", at, &identity)
        else {
            panic!("expected an edit");
        };
        assert_eq!((channel, message, content.as_str(), edited_at), (msg.channel, msg.id, "new", at));
        assert!(msg.verify_edit(server, &content, edited_at, &sig, &key));
        assert!(!msg.verify_edit(server, "other", edited_at, &sig, &key));
        assert!(!msg.verify_edit(server, &content, edited_at + chrono::Duration::milliseconds(1), &sig, &key));
        assert!(!msg.verify_edit(ServerId::new(), &content, edited_at, &sig, &key));
        let after = Message { content, edited_at: Some(edited_at), sig: Some(sig), ..msg };
        assert!(after.verify(server, &key));
    }

    #[test]
    fn tombstone_proof_signs_every_field() {
        let identity = Identity::generate();
        let key = identity.public();
        let server = ServerId::new();
        let proof = TombstoneProof::sign(server, ChannelId::new(), MessageId::new(), UserId::new(), Utc::now(), &identity);
        assert!(proof.verify(server, &key));
        assert!(!proof.verify(ServerId::new(), &key));
        assert!(!proof.verify(server, &Identity::generate().public()));
        let bytes = proof.signing_bytes(server);
        assert_eq!(&bytes[1..1 + DELETE_DOMAIN.len()], DELETE_DOMAIN.as_bytes());
        let tampered = [
            TombstoneProof { channel: ChannelId::new(), ..proof.clone() },
            TombstoneProof { message: MessageId::new(), ..proof.clone() },
            TombstoneProof { by: UserId::new(), ..proof.clone() },
            TombstoneProof { at: proof.at + chrono::Duration::milliseconds(1), ..proof.clone() },
        ];
        for t in tampered {
            assert!(!t.verify(server, &key));
        }
        let json = serde_json::to_string(&proof).unwrap();
        assert_eq!(serde_json::from_str::<TombstoneProof>(&json).unwrap(), proof);
        let ServerEvent::MessageDelete { channel, message, by, at, sig } = proof.clone().into_event() else {
            panic!("expected a delete");
        };
        assert_eq!(TombstoneProof { channel, message, by, at, sig }, proof);
    }

    #[test]
    fn signed_message_serializes_and_old_json_still_loads() {
        let identity = Identity::generate();
        let server = ServerId::new();
        let msg = sample(&identity, server);
        let json = serde_json::to_value(&msg).unwrap();
        assert_eq!(serde_json::from_value::<Message>(json.clone()).unwrap(), msg);
        let bytes = postcard::to_stdvec(&msg).unwrap();
        assert_eq!(postcard::from_bytes::<Message>(&bytes).unwrap(), msg);
        let mut old = json;
        old.as_object_mut().unwrap().remove("sig");
        let loaded: Message = serde_json::from_value(old).unwrap();
        assert_eq!(loaded.sig, None);
    }
}
