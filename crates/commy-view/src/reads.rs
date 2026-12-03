use std::collections::{BTreeMap, HashSet};

use commy_core::{ChannelId, Message, ServerState, UserId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadMark {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub at: i64,
    #[serde(default)]
    pub set: i64,
    #[serde(default)]
    pub back: bool,
}

impl ReadMark {
    pub fn covers(&self, message: &Message) -> bool {
        self.id.as_deref() == Some(message.id.to_string().as_str()) || message.created_at.timestamp_millis() <= self.at
    }

    pub fn newer_than(&self, other: &ReadMark) -> bool {
        if self.back || other.back {
            (self.set, self.at, &self.id) > (other.set, other.at, &other.id)
        } else {
            (self.at, &self.id, self.set) > (other.at, &other.id, other.set)
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadState {
    #[serde(default)]
    pub channels: BTreeMap<String, ReadMark>,
}

impl ReadState {
    pub fn merge(a: &ReadState, b: &ReadState) -> ReadState {
        let mut channels = a.channels.clone();
        for (channel, mark) in &b.channels {
            let take = channels.get(channel).map_or(true, |mine| mark.newer_than(mine));
            if take {
                channels.insert(channel.clone(), mark.clone());
            }
        }
        ReadState { channels }
    }

    pub fn already_read(&self, message: &Message) -> bool {
        self.channels.get(&message.channel.to_string()).is_some_and(|mark| mark.covers(message))
    }

    pub fn changed_from(&self, before: &ReadState) -> Vec<String> {
        self.channels
            .iter()
            .filter(|(channel, mark)| before.channels.get(*channel) != Some(*mark))
            .map(|(channel, _)| channel.clone())
            .collect()
    }
}

pub fn count_after(messages: &[Message], mark: &ReadMark, me: Option<UserId>, blocked: &HashSet<UserId>) -> usize {
    let anchored = mark.id.as_deref().and_then(|id| messages.iter().position(|m| m.id.to_string() == id));
    let unread: Box<dyn Iterator<Item = &Message>> = match anchored {
        Some(index) => Box::new(messages[index + 1..].iter()),
        None => Box::new(messages.iter().filter(|m| m.created_at.timestamp_millis() > mark.at)),
    };
    unread.filter(|m| Some(m.author) != me && !blocked.contains(&m.author)).count()
}

pub fn latest_mark(messages: &[Message], now: i64) -> Option<ReadMark> {
    let last = messages.last()?;
    Some(ReadMark { id: Some(last.id.to_string()), at: last.created_at.timestamp_millis(), set: now, back: false })
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ChannelRead {
    pub mark: ReadMark,
    pub server: Option<String>,
    pub unread: usize,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ReadView {
    pub channels: BTreeMap<String, ChannelRead>,
}

pub fn view<'a>(
    servers: impl Iterator<Item = &'a ServerState> + Clone,
    state: &ReadState,
    only: Option<&[String]>,
    me: Option<UserId>,
    blocked: &HashSet<UserId>,
) -> ReadView {
    let channels = state
        .channels
        .iter()
        .filter(|(channel, _)| only.map_or(true, |list| list.contains(channel)))
        .map(|(channel, mark)| {
            let cid: Option<ChannelId> = channel.parse().ok();
            let found = cid.and_then(|cid| servers.clone().find(|s| s.server.channel(cid).is_some()).map(|s| (s, cid)));
            let (server, unread) = match found {
                Some((state, cid)) if me.is_none_or(|me| state.server.can_view(cid, me)) => {
                    (Some(state.server.id.to_string()), count_after(state.messages(cid), mark, me, blocked))
                }
                Some((state, _)) => (Some(state.server.id.to_string()), 0),
                None => (None, 0),
            };
            (channel.clone(), ChannelRead { mark: mark.clone(), server, unread })
        })
        .collect();
    ReadView { channels }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrefPiece {
    #[serde(default)]
    pub value: serde_json::Value,
    pub at: i64,
}

impl PrefPiece {
    pub fn beats(&self, other: Option<&PrefPiece>) -> bool {
        other.is_none_or(|old| (self.at, self.value.to_string()) > (old.at, old.value.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use commy_core::MessageId;

    fn message(channel: ChannelId, minute: i64) -> Message {
        Message {
            id: MessageId::new(),
            channel,
            author: UserId::new(),
            content: "hi".into(),
            created_at: Utc.timestamp_opt(1_760_000_000 + minute * 60, 0).unwrap(),
            edited_at: None,
            attachments: vec![],
            reactions: vec![],
            reply_to: None,
            sig: None,
        }
    }

    #[test]
    fn messages_up_to_the_read_mark_are_already_read_when_they_reach_another_device() {
        let (channel, other) = (ChannelId::new(), ChannelId::new());
        let history = [message(channel, 0), message(channel, 1), message(channel, 2)];
        let mark = latest_mark(&history[..2], 9).unwrap();
        let reads = ReadState { channels: BTreeMap::from([(channel.to_string(), mark)]) };
        assert!(reads.already_read(&history[0]));
        assert!(reads.already_read(&history[1]), "the marked message itself");
        assert!(!reads.already_read(&history[2]), "posted after the mark");
        assert!(!reads.already_read(&message(other, 0)), "a channel never opened");
    }

    #[test]
    fn marking_unread_from_a_message_makes_it_and_later_ones_unread_again() {
        let channel = ChannelId::new();
        let history = [message(channel, 0), message(channel, 1)];
        let back = ReadMark { id: Some(history[0].id.to_string()), at: history[0].created_at.timestamp_millis(), set: 9, back: true };
        let reads = ReadState { channels: BTreeMap::from([(channel.to_string(), back)]) };
        assert!(reads.already_read(&history[0]));
        assert!(!reads.already_read(&history[1]));
    }
}
