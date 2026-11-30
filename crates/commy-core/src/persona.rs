use crate::ids::UserId;
use crate::message::{Attachment, Message};
use serde::{Deserialize, Serialize};

pub const PERSONA_MIME: &str = "application/vnd.commy.persona+json";
pub const MAX_PERSONA_NAME_CHARS: usize = 32;
pub const MAX_PERSONA_PICTURE_BYTES: u64 = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Persona {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<UserId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonaPicture {
    pub blob: String,
    pub size_bytes: u64,
    pub provider: Option<String>,
}

pub fn persona_name(name: &str) -> Option<String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let fits = (1..=MAX_PERSONA_NAME_CHARS).contains(&name.chars().count());
    (fits && !name.chars().any(char::is_control)).then_some(name)
}

impl Persona {
    pub fn new(name: &str, by: Option<UserId>) -> Option<Self> {
        Some(Self { name: persona_name(name)?, by })
    }

    pub fn tidy(self) -> Option<Self> {
        Self::new(&self.name, self.by)
    }

    pub fn into_attachment(self, picture: Option<PersonaPicture>) -> Attachment {
        let picture = picture.filter(|p| !p.blob.is_empty() && p.size_bytes <= MAX_PERSONA_PICTURE_BYTES);
        Attachment {
            blob: picture.as_ref().map(|p| p.blob.clone()).unwrap_or_default(),
            filename: serde_json::to_string(&self).expect("plain strings encode"),
            size_bytes: picture.as_ref().map_or(0, |p| p.size_bytes),
            mime_type: PERSONA_MIME.to_string(),
            provider: picture.and_then(|p| p.provider),
        }
    }
}

impl Attachment {
    pub fn is_persona(&self) -> bool {
        self.mime_type == PERSONA_MIME
    }

    pub fn persona(&self) -> Option<(Persona, Option<PersonaPicture>)> {
        if !self.is_persona() {
            return None;
        }
        let persona = serde_json::from_str::<Persona>(&self.filename).ok()?.tidy()?;
        let picture = (!self.blob.is_empty() && self.size_bytes <= MAX_PERSONA_PICTURE_BYTES).then(|| PersonaPicture {
            blob: self.blob.clone(),
            size_bytes: self.size_bytes,
            provider: self.provider.clone(),
        });
        Some((persona, picture))
    }
}

impl Message {
    pub fn persona(&self) -> Option<(Persona, Option<PersonaPicture>)> {
        self.attachments.iter().find_map(Attachment::persona)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::ChannelId;

    #[test]
    fn a_persona_rides_on_the_message_as_a_card() {
        let writer = UserId::new();
        let picture = PersonaPicture { blob: "b".repeat(52), size_bytes: 2048, provider: Some("node".into()) };
        let mut message = Message::new(ChannelId::new(), UserId::new(), "Hold the line!");
        message.attachments.push(Persona::new("  Captain   Vega ", Some(writer)).unwrap().into_attachment(Some(picture.clone())));
        let (persona, shown) = message.persona().unwrap();
        assert_eq!(persona, Persona { name: "Captain Vega".into(), by: Some(writer) });
        assert_eq!(shown, Some(picture));
        assert!(message.attachments[0].is_card());
        assert_eq!(message.files().count(), 0);
    }

    #[test]
    fn a_persona_needs_a_short_plain_name_and_a_small_picture() {
        assert!(Persona::new("", None).is_none());
        assert!(Persona::new(&"x".repeat(MAX_PERSONA_NAME_CHARS + 1), None).is_none());
        assert!(Persona::new("bad\u{7}name", None).is_none());
        let big = PersonaPicture { blob: "b".into(), size_bytes: MAX_PERSONA_PICTURE_BYTES + 1, provider: None };
        let card = Persona::new("Vega", None).unwrap().into_attachment(Some(big));
        assert!(card.blob.is_empty() && !card.carries_a_file());
        assert_eq!(card.persona().unwrap().1, None);
        let forged = Attachment { filename: r#"{"name":""}"#.into(), ..card };
        assert!(forged.persona().is_none());
    }
}
