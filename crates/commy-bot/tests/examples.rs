#![allow(dead_code)]

#[path = "../examples/hello.rs"]
mod hello;
#[path = "../examples/help_room.rs"]
mod help_room;
#[path = "../examples/quiet.rs"]
mod quiet;
#[path = "../examples/radio.rs"]
mod radio;
#[path = "../examples/roll.rs"]
mod roll;
#[path = "../examples/tally.rs"]
mod tally;
#[path = "../examples/team.rs"]
mod team;

use chrono::{DateTime, Duration, Utc};
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx, Handler, TrackSource};
use commy_core::test_support::{fixture, join, post_at};
use commy_core::{ChannelId, Permissions, Role, RoleId, ServerEvent, ServerState, UserId};

struct Room {
    state: ServerState,
    channel: ChannelId,
    owner: UserId,
    bot: UserId,
    member: UserId,
}

fn role(state: &mut ServerState, name: &str, permissions: Permissions, position: u32) -> RoleId {
    let server = state.server.id;
    let role = Role { id: RoleId::new(), name: name.into(), color: None, permissions, position, hoist: false, self_assignable: false, mentionable: false, tag: None, banner: None };
    let id = role.id;
    state.apply(ServerEvent::RoleCreate { server, role }).unwrap();
    id
}

impl Room {
    fn new(bot_powers: Permissions) -> Self {
        let (mut state, channel, owner) = fixture();
        let bot = join(&mut state, "bot");
        let member = join(&mut state, "member");
        let bots = role(&mut state, "bots", bot_powers | Permissions::SEND_MESSAGES, 5);
        let server = state.server.id;
        state.apply(ServerEvent::RoleAssign { server, user: bot, role: bots }).unwrap();
        Self { state, channel, owner, bot, member }
    }

    fn ctx_at(&self, now: DateTime<Utc>) -> Ctx<'_> {
        Ctx { server: self.state.server.id, state: &self.state, me: self.bot, now }
    }

    fn says(&self, handler: &mut impl Handler, author: UserId, text: &str, at: DateTime<Utc>) -> Vec<Act> {
        let message = post_at(&self.state, self.channel, author, text, at);
        handler.handle(&self.ctx_at(at), &BotEvent::MessageCreate(message))
    }

    fn uses_in(&self, handler: &mut impl Handler, channel: ChannelId, author: UserId, command: &str, options: &[(&str, String)]) -> Vec<Act> {
        let message = post_at(&self.state, channel, author, &format!("/{command}"), Utc::now());
        let used = CommandInvoked { message, command: command.into(), options: options.iter().map(|(name, value)| (name.to_string(), value.clone())).collect() };
        handler.handle(&self.ctx_at(Utc::now()), &BotEvent::CommandInvoked(used))
    }

    fn uses(&self, handler: &mut impl Handler, author: UserId, command: &str, options: &[(&str, String)]) -> Vec<Act> {
        self.uses_in(handler, self.channel, author, command, options)
    }
}

fn replies(acts: &[Act]) -> Vec<&str> {
    acts.iter()
        .filter_map(|act| match act {
            Act::Send { content, .. } => Some(content.as_str()),
            _ => None,
        })
        .collect()
}

fn offered(handler: &mut impl Handler, room: &Room) -> Vec<String> {
    match handler.handle(&room.ctx_at(Utc::now()), &BotEvent::Ready).as_slice() {
        [Act::SetCommands { commands }] => {
            assert!(commy_core::command::valid_commands(commands), "the example's commands are ones a server accepts");
            commands.iter().map(|command| command.name.clone()).collect()
        }
        other => panic!("expected the commands on ready, got {other:?}"),
    }
}

#[test]
fn hello_answers_a_greeting_once_and_only_a_fresh_one() {
    let room = Room::new(Permissions::NONE);
    let mut bot = hello::hello;
    let now = Utc::now();
    assert_eq!(replies(&room.says(&mut bot, room.member, "Hello", now)), vec!["hi member"]);
    assert!(room.says(&mut bot, room.member, "hello there", now).is_empty());
    assert!(room.says(&mut bot, room.bot, "hello", now).is_empty(), "it does not answer itself");
    let message = post_at(&room.state, room.channel, room.member, "hello", now - Duration::minutes(10));
    assert!(bot.handle(&room.ctx_at(now), &BotEvent::MessageCreate(message)).is_empty(), "it does not answer old messages after a restart");
}

#[test]
fn roll_offers_its_command_and_rolls_inside_the_range() {
    let room = Room::new(Permissions::NONE);
    let mut bot = roll::roll;
    assert_eq!(offered(&mut bot, &room), vec!["roll"]);
    for _ in 0..50 {
        let acts = room.uses(&mut bot, room.member, "roll", &[("sides", "4".into())]);
        let text = replies(&acts)[0].to_string();
        let landed: u32 = text.trim_start_matches("member rolled ").split(' ').next().unwrap().parse().unwrap();
        assert!((1..=4).contains(&landed), "{text}");
        assert!(text.ends_with("on a 4-sided die"));
    }
    assert!(replies(&room.uses(&mut bot, room.member, "roll", &[]))[0].ends_with("on a 6-sided die"));
    assert!(replies(&room.uses(&mut bot, room.member, "roll", &[("sides", "100000".into())]))[0].ends_with("on a 6-sided die"));
}

#[test]
fn quiet_checks_the_person_and_the_bot_before_timing_someone_out() {
    let room = Room::new(Permissions::NONE);
    let mut bot = quiet::quiet;
    assert_eq!(offered(&mut bot, &room), vec!["quiet"]);
    let target = [("member", room.member.to_string())];
    assert_eq!(replies(&room.uses(&mut bot, room.member, "quiet", &target)), vec!["You need Time Out Members to use /quiet."]);
    assert_eq!(replies(&room.uses(&mut bot, room.owner, "quiet", &target)), vec!["Give this bot a role with Time Out Members first."]);

    let room = Room::new(Permissions::TIME_OUT_MEMBERS);
    let target = [("member", room.member.to_string()), ("minutes", "30".into())];
    let acts = room.uses(&mut bot, room.owner, "quiet", &target);
    match &acts[0] {
        Act::Timeout { user, until: Some(until) } => {
            assert_eq!(*user, room.member);
            let minutes = (*until - Utc::now()).num_minutes();
            assert!((29..=30).contains(&minutes));
        }
        other => panic!("expected a timeout, got {other:?}"),
    }
    assert_eq!(replies(&acts), vec!["member is timed out for 30 minutes."]);
    assert_eq!(replies(&room.uses(&mut bot, room.owner, "quiet", &[("member", UserId::new().to_string())])), vec!["Pick someone who is in this server."]);
}

#[test]
fn team_hands_out_only_roles_that_give_nothing_and_sit_below_the_bot() {
    let mut room = Room::new(Permissions::MANAGE_ROLES);
    let red = role(&mut room.state, "Red", Permissions::NONE, 1);
    role(&mut room.state, "Helpers", Permissions::KICK_MEMBERS, 2);
    role(&mut room.state, "Elders", Permissions::NONE, 9);
    let mut bot = team::team;
    assert_eq!(offered(&mut bot, &room), vec!["team"]);
    let acts = room.uses(&mut bot, room.member, "team", &[("name", "@red".into())]);
    assert_eq!(acts[0], Act::AddRole { user: room.member, role: red });
    assert_eq!(replies(&acts), vec!["You are on Red now."]);
    assert_eq!(replies(&room.uses(&mut bot, room.member, "team", &[("name", "Helpers".into())])), vec!["Helpers gives permissions, so a bot does not hand it out."]);
    assert_eq!(replies(&room.uses(&mut bot, room.member, "team", &[("name", "Elders".into())])), vec!["Move Elders below this bot's own role first."]);
    assert_eq!(replies(&room.uses(&mut bot, room.member, "team", &[("name", "Blue".into())])), vec!["There is no role by that name."]);
}

#[test]
fn help_room_opens_a_private_room_and_closes_only_its_own() {
    let room = Room::new(Permissions::NONE);
    let mut bot = help_room::help_room;
    assert_eq!(offered(&mut bot, &room), vec!["help-room", "done"]);
    assert_eq!(replies(&room.uses(&mut bot, room.member, "help-room", &[])), vec!["Give this bot a role with Manage Channels and Manage Roles first."]);

    let mut room = Room::new(Permissions::MANAGE_CHANNELS | Permissions::MANAGE_ROLES);
    let acts = room.uses(&mut bot, room.member, "help-room", &[]);
    let (made_role, made_room) = match acts.as_slice() {
        [Act::CreateRole { id: made_role, name }, Act::AddRole { user: me, role: mine }, Act::CreateChannel { id: made_room, name: room_name, parent: None, view }, Act::AddRole { user, role: theirs }, Act::Send { channel, .. }, Act::Send { content, .. }] => {
            assert_eq!((name.as_str(), room_name.as_str()), ("help-member", "help-member"));
            assert_eq!((*me, *user), (room.bot, room.member));
            assert!(mine == made_role && theirs == made_role && view == &vec![*made_role]);
            assert_eq!(channel, made_room);
            assert_eq!(content, "Opened #help-member for you.");
            (*made_role, *made_room)
        }
        other => panic!("unexpected acts: {other:?}"),
    };

    assert_eq!(replies(&room.uses(&mut bot, room.member, "done", &[])), vec!["Use /done inside a help room."]);
    let server = room.state.server.id;
    let mut channel = room.state.server.channels[0].clone();
    channel.id = made_room;
    channel.name = "help-member".into();
    channel.view_roles = vec![made_role];
    let listed = Role { id: made_role, name: "help-member".into(), color: None, permissions: Permissions::NONE, position: 1, hoist: false, self_assignable: false, mentionable: false, tag: None, banner: None };
    room.state.apply(ServerEvent::RoleCreate { server, role: listed }).unwrap();
    room.state.apply(ServerEvent::ChannelCreate { server, channel }).unwrap();
    let acts = room.uses_in(&mut bot, made_room, room.member, "done", &[]);
    assert_eq!(acts, vec![Act::DeleteChannel { channel: made_room }, Act::DeleteRole { role: made_role }]);
}

#[test]
fn radio_plays_where_the_asker_sits() {
    let mut room = Room::new(Permissions::NONE);
    let mut bot = radio::radio;
    assert_eq!(offered(&mut bot, &room), vec!["radio", "radio-off"]);
    let station = [("address", "https://radio.example.org/live".to_string())];
    assert_eq!(replies(&room.uses(&mut bot, room.member, "radio", &station)), vec!["Join a voice channel first."]);
    let voice = room.state.server.channels[1].id;
    room.state.apply(ServerEvent::VoiceState { user: room.member, channel: Some(voice), muted: false, deafened: false, since: Some(Utc::now().timestamp()) }).unwrap();
    assert_eq!(replies(&room.uses(&mut bot, room.member, "radio", &[("address", "radio.example.org".into())])), vec!["Give the station's address, starting with https://."]);
    let acts = room.uses(&mut bot, room.member, "radio", &station);
    assert_eq!(acts[0], Act::JoinVoice { channel: voice });
    assert!(matches!(&acts[1], Act::Play { track } if track.source == TrackSource::Stream { url: "https://radio.example.org/live".into() }));
    assert_eq!(replies(&acts), vec!["Tuning in."]);
    let off = room.uses(&mut bot, room.member, "radio-off", &[]);
    assert_eq!(off[..2], [Act::StopPlaying, Act::LeaveVoice]);
    assert_eq!(bot.handle(&room.ctx_at(Utc::now()), &BotEvent::TrackEnded { id: 1, error: Some("the stream ended".into()) }), vec![Act::LeaveVoice]);
}

#[test]
fn tally_saves_counts_and_forgets_a_server_it_left() {
    let dir = std::env::temp_dir().join(format!("commy-bot-tally-{}", UserId::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tally.json");
    let room = Room::new(Permissions::NONE);
    let now = Utc::now();
    let mut bot = tally::Tally::open(&path);
    assert_eq!(offered(&mut bot, &room), vec!["tally"]);
    room.says(&mut bot, room.member, "one", now);
    room.says(&mut bot, room.member, "two", now);
    room.says(&mut bot, room.bot, "mine", now);
    assert_eq!(replies(&room.uses(&mut bot, room.member, "tally", &[])), vec!["You have written 2 messages since this bot joined."]);
    assert_eq!(replies(&room.uses(&mut bot, room.owner, "tally", &[])), vec!["You have written 0 messages since this bot joined."]);

    let mut again = tally::Tally::open(&path);
    assert_eq!(replies(&room.uses(&mut again, room.member, "tally", &[])), vec!["You have written 2 messages since this bot joined."], "the counts are read back after a restart");
    again.forget(room.state.server.id);
    let mut after = tally::Tally::open(&path);
    assert_eq!(replies(&room.uses(&mut after, room.member, "tally", &[])), vec!["You have written 0 messages since this bot joined."], "nothing is left for a server the bot is no longer in");
    std::fs::remove_dir_all(&dir).unwrap();
}

fn repo() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn pages() -> Vec<(String, String)> {
    let dir = repo().join("docs/developers");
    let mut pages: Vec<(String, String)> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .map(|path| (path.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(&path).unwrap()))
        .collect();
    pages.sort();
    pages
}

fn anchors(page: &str) -> Vec<String> {
    page.lines()
        .filter(|line| line.starts_with('#'))
        .map(|line| {
            let title = line.trim_start_matches('#').trim().to_lowercase();
            title.chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-').collect::<String>().replace(' ', "-")
        })
        .collect()
}

#[test]
fn the_developer_pages_show_the_examples_exactly_as_they_are_built() {
    const MARK: &str = "<!-- example: ";
    let pages = pages();
    assert_eq!(pages.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), vec!["README.md", "add-ons.md", "first-bot.md", "listing.md", "patterns.md", "plugins.md", "privacy.md", "sync.md", "testing.md"]);
    let mut shown = std::collections::BTreeSet::new();
    for (name, page) in &pages {
        let mut rest = page.as_str();
        while let Some(at) = rest.find(MARK) {
            let after = &rest[at + MARK.len()..];
            let (path, after) = after.split_once(" -->\n").unwrap_or_else(|| panic!("{name}: an example marker is not closed"));
            let (fence, after) = after.split_once('\n').unwrap();
            assert!(fence.starts_with("```"), "{name}: {path} is not followed by a code block");
            let (code, after) = after.split_once("\n```").unwrap_or_else(|| panic!("{name}: the code block for {path} is not closed"));
            let built = std::fs::read_to_string(repo().join(path)).unwrap_or_else(|_| panic!("{name}: {path} does not exist"));
            assert_eq!(code, built.trim_end_matches('\n'), "{name} shows {path} differently from the file that is built");
            shown.insert(path.to_string());
            rest = after;
        }
    }
    let mut built: Vec<String> = std::fs::read_dir(repo().join("crates/commy-bot/examples"))
        .unwrap()
        .map(|entry| format!("crates/commy-bot/examples/{}", entry.unwrap().file_name().to_string_lossy()))
        .collect();
    built.extend(std::fs::read_dir(repo().join("crates/commy-bot/clients/node/examples")).unwrap().map(|entry| format!("crates/commy-bot/clients/node/examples/{}", entry.unwrap().file_name().to_string_lossy())));
    built.sort();
    assert_eq!(shown.into_iter().collect::<Vec<_>>(), built, "every example is on a page, and every page example is a real file");
}

#[test]
fn links_between_the_developer_pages_lead_somewhere() {
    let pages = pages();
    let dir = repo().join("docs/developers");
    for (name, page) in &pages {
        for piece in page.split("](").skip(1) {
            let target = piece.split(')').next().unwrap();
            if target.starts_with("http") {
                continue;
            }
            let (file, anchor) = target.split_once('#').map_or((target, None), |(file, anchor)| (file, Some(anchor)));
            let path = if file.is_empty() { dir.join(name) } else { dir.join(file) };
            assert!(path.exists(), "{name} links to {target}, which is not there");
            if let Some(anchor) = anchor.filter(|_| path.extension().is_some_and(|ext| ext == "md")) {
                let text = std::fs::read_to_string(&path).unwrap();
                assert!(anchors(&text).iter().any(|known| known == anchor), "{name} links to {target}, but that heading is not there");
            }
        }
    }
}
