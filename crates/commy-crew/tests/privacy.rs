mod common;

use chrono::{Duration, Utc};
use commy_bot::{BotEvent, Handler};
use commy_core::test_support::edit;
use commy_core::Permissions;
use commy_crew::{hire, runnable_names};
use common::Room;
use std::path::{Path, PathBuf};

const SAID: &str = "walrus-teacup-9173";

fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn holds(path: &Path, needle: &str) -> bool {
    std::fs::read(path).is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(needle))
}

#[test]
fn no_crew_bot_saves_the_words_of_an_ordinary_message() {
    let mut noticed = Vec::new();
    for name in runnable_names() {
        let dir = std::env::temp_dir().join(format!("commy-crew-privacy-{}", commy_core::UserId::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut room = Room::new(&name.to_lowercase(), Permissions::all(), Permissions::MANAGE_SERVER);
        let mut bot = hire(name, Some(&dir)).unwrap();
        let (member, moderator, channel) = (room.member, room.moderator, room.channel);
        let start = Utc::now() - Duration::hours(2);
        let acts = room.event_at(&mut bot, BotEvent::Ready, start);
        room.land(&acts);
        let mut last = None;
        for turn in 0..40 {
            let at = start + Duration::minutes(turn * 2);
            let author = if turn % 3 == 0 { moderator } else { member };
            let acts = room.post(&mut bot, author, &format!("{SAID} number {turn}, with a link https://example.com/{SAID}"), at);
            last = room.state.messages(channel).iter().filter(|m| m.author == author).max_by_key(|m| m.created_at).cloned();
            room.land(&acts);
        }
        let message = last.expect("the room has messages");
        let at = start + Duration::minutes(90);
        let changed = edit(&room.state, &message, &format!("{SAID} after an edit"), at);
        room.state.apply(changed).unwrap();
        let edited = room.state.messages(channel).iter().find(|m| m.id == message.id).cloned().unwrap_or(message.clone());
        let acts = room.event_at(&mut bot, BotEvent::MessageUpdate(edited), at);
        room.land(&acts);
        room.event_at(&mut bot, BotEvent::ReactionAdd { channel, message: message.id, user: member, emoji: "👍".into() }, at);
        room.event_at(&mut bot, BotEvent::ReactionRemove { channel, message: message.id, user: member, emoji: "👍".into() }, at);
        room.event_at(&mut bot, BotEvent::MessageDelete { channel, message: message.id }, at);
        room.event_at(&mut bot, BotEvent::Tick, at + Duration::minutes(5));
        bot.tidy(at + Duration::minutes(10));
        drop(bot);

        let mut files = Vec::new();
        files_under(&dir, &mut files);
        if files.iter().any(|file| holds(file, &member.to_string())) {
            noticed.push(name);
        }
        for file in &files {
            assert!(!holds(file, SAID), "{name} saved what a member wrote in {}", file.display());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
    assert!(!noticed.is_empty(), "no bot saved anything about the member who wrote, so this test looked at nothing");
}

fn sources() -> Vec<(PathBuf, String)> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    files_under(&here.join("src"), &mut files);
    files_under(&here.join("../commy-bot/src"), &mut files);
    let read: Vec<(PathBuf, String)> = files.into_iter().filter(|p| p.extension().is_some_and(|e| e == "rs")).map(|p| (p.clone(), std::fs::read_to_string(&p).unwrap())).collect();
    assert!(read.len() > 20, "found only {} source files", read.len());
    read
}

fn log_calls(source: &str) -> Vec<String> {
    let mut calls = Vec::new();
    let mut rest = source;
    while let Some(at) = rest.find("tracing::") {
        let tail = &rest[at..];
        let Some(open) = tail.find("!(").filter(|open| tail[..*open].chars().skip("tracing::".len()).all(|c| c.is_ascii_lowercase())) else {
            rest = &tail["tracing::".len()..];
            continue;
        };
        let mut depth = 0usize;
        let mut end = tail.len();
        for (i, c) in tail.char_indices().skip(open + 1) {
            match c {
                '(' => depth += 1,
                ')' if depth == 1 => {
                    end = i + 1;
                    break;
                }
                ')' => depth -= 1,
                _ => {}
            }
        }
        calls.push(tail[..end].to_string());
        rest = &tail[end..];
    }
    calls
}

fn named_in(call: &str) -> Vec<String> {
    let mut kept = String::new();
    let (mut quoted, mut braced, mut escaped) = (false, false, false);
    for c in call.chars() {
        if quoted {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => quoted = false,
                '{' => braced = true,
                '}' => {
                    braced = false;
                    kept.push(' ');
                }
                _ if braced => kept.push(c),
                _ => {}
            }
        } else if c == '"' {
            quoted = true;
            kept.push(' ');
        } else {
            kept.push(c);
        }
    }
    kept.replace("message.id", " ").split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty()).map(str::to_string).collect()
}

const WORDS_PEOPLE_WRITE: &[&str] = &["content", "text", "body", "topic", "reason", "record", "message", "messages", "edited", "attachment", "attachments", "nickname", "bio", "emoji", "options", "option"];

#[test]
fn the_log_reader_finds_a_log_line_that_carries_a_message() {
    let source = "fn f() { tracing::info!(\"got {} in {}\", message.content, server.name); tracing::warn!(\"no text channel named {name}\"); tracing::debug!(\"said {text:?}\"); }";
    let calls = log_calls(source);
    assert_eq!(calls.len(), 3);
    let carries = |call: &str| named_in(call).iter().any(|w| WORDS_PEOPLE_WRITE.contains(&w.as_str()));
    assert!(carries(&calls[0]));
    assert!(!carries(&calls[1]), "words in the fixed part of a log line are fine");
    assert!(carries(&calls[2]));
    assert!(!carries("tracing::info!(\"removed {}\", message.id)"));
}

#[test]
fn the_bot_kit_and_the_crew_never_log_what_people_write() {
    let mut lines = 0;
    for (path, source) in sources() {
        for call in log_calls(&source) {
            lines += 1;
            let named = named_in(&call);
            let carried: Vec<&String> = named.iter().filter(|w| WORDS_PEOPLE_WRITE.contains(&w.as_str())).collect();
            assert!(carried.is_empty(), "{} logs {carried:?}: {}", path.display(), call.split_whitespace().collect::<Vec<_>>().join(" "));
        }
        for printer in ["println!", "eprintln!", "dbg!"] {
            let main = path.file_name().is_some_and(|f| f == "main.rs");
            assert!(main || !source.contains(printer), "{} prints with {printer}", path.display());
        }
    }
    assert!(lines > 40, "found only {lines} log lines, so the reader missed some");
}

#[test]
fn a_bot_throws_direct_messages_away_unopened() {
    let mut drained = false;
    for (path, source) in sources() {
        for opened in ["DmEnvelope", "IncomingDm", "commy_core::dm", "dm::"] {
            assert!(!source.contains(opened), "{} handles direct messages ({opened})", path.display());
        }
        if path.file_name().is_some_and(|f| f == "runner.rs") {
            drained = source.contains("while dms.recv().await.is_some() {}");
        }
    }
    assert!(drained, "the bot no longer drops the direct messages it is sent");
}
