use crate::kit::{command, option, text_of};
use crate::live::Live;
use crate::openrouter::{Line, OpenRouter, Refusal, Speaker};
use crate::talk_book::TalkBook;
use crate::visits::Visits;
use chrono::{DateTime, Duration, Utc};
use commy_bot::actions::MAX_CONTENT_BYTES;
use commy_bot::{Act, BotEvent, Chat, CommandInvoked, Ctx, Errand, Handler, TalkOver};
use commy_core::command::{BotCommand, OptionKind};
use commy_core::mention::names_mentioned;
use commy_core::{ChannelId, Message, MessageId, ServerId, UserId};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub const NAME: &str = commy_core::pet_talk::TALKER;
pub const REMEMBERED_TURNS: usize = 12;
pub const FORGOTTEN_AFTER_MINUTES: i64 = 60;
pub const MAX_QUESTION_CHARS: usize = 2000;
pub const ASKS_PER_MEMBER_AN_HOUR: usize = 30;
pub const ASKS_PER_SERVER_A_DAY: usize = 300;
pub const ANSWERS_AT_ONCE: usize = 4;
pub const LONGEST_TALK_SECONDS: i64 = 10 * 60;
pub const TALK_SECONDS_PER_SERVER_A_DAY: i64 = 60 * 60;
pub const TALKS_PER_MEMBER_AN_HOUR: usize = 20;
pub const LEAVES_AFTER_SECONDS: i64 = 60;
pub const TALK_COMMAND: &str = "talk";
const PING_BREAKER: char = '\u{200b}';

type Place = (ServerId, ChannelId);

struct Turn {
    asked_in: MessageId,
    speaker: Speaker,
    words: String,
}

struct Talk {
    turns: VecDeque<Turn>,
    people: Vec<UserId>,
    last: DateTime<Utc>,
}

impl Talk {
    fn new(now: DateTime<Utc>) -> Self {
        Self { turns: VecDeque::new(), people: Vec::new(), last: now }
    }

    fn stand_in(&mut self, user: UserId) -> String {
        let at = self.people.iter().position(|known| *known == user).unwrap_or_else(|| {
            self.people.push(user);
            self.people.len() - 1
        });
        stand_in(at)
    }

    fn add(&mut self, turn: Turn) {
        self.turns.push_back(turn);
        while self.turns.len() > REMEMBERED_TURNS || self.turns.front().is_some_and(|t| t.speaker == Speaker::Buddy) {
            self.turns.pop_front();
        }
    }

    fn asked(&self, question: MessageId) -> bool {
        self.turns.iter().any(|t| t.asked_in == question && t.speaker == Speaker::People)
    }

    fn drop_question(&mut self, question: MessageId) {
        self.turns.retain(|t| t.asked_in != question);
    }

    fn lines(&self) -> Vec<Line> {
        self.turns.iter().map(|t| Line { speaker: t.speaker, words: t.words.clone() }).collect()
    }
}

fn stand_in(at: usize) -> String {
    format!("Member {}", at + 1)
}

#[derive(Default)]
struct Allowance {
    used: VecDeque<DateTime<Utc>>,
    told: bool,
}

enum Spend {
    Yes,
    TellThem,
    StayQuiet,
}

impl Allowance {
    fn refresh(&mut self, now: DateTime<Utc>, window: Duration) {
        while self.used.front().is_some_and(|at| now - *at >= window) {
            self.used.pop_front();
            self.told = false;
        }
    }

    fn refuse(&mut self) -> Spend {
        if std::mem::replace(&mut self.told, true) {
            Spend::StayQuiet
        } else {
            Spend::TellThem
        }
    }
}

#[derive(Default)]
struct Memory {
    talks: HashMap<Place, Talk>,
    thinking: HashMap<ServerId, usize>,
}

impl Memory {
    fn drop_question(&mut self, place: Place, question: MessageId) {
        if let Some(talk) = self.talks.get_mut(&place) {
            talk.drop_question(question);
        }
    }

    fn done_thinking(&mut self, server: ServerId) {
        if let Some(count) = self.thinking.get_mut(&server) {
            *count = count.saturating_sub(1);
        }
    }
}

struct Thinking {
    memory: Arc<Mutex<Memory>>,
    server: ServerId,
}

impl Drop for Thinking {
    fn drop(&mut self) {
        lock(&self.memory).done_thinking(self.server);
    }
}

fn lock(memory: &Mutex<Memory>) -> MutexGuard<'_, Memory> {
    memory.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct OutLoud {
    talking_until: Option<DateTime<Utc>>,
    idle_since: Option<DateTime<Utc>>,
    spent: VecDeque<(DateTime<Utc>, i64)>,
}

impl OutLoud {
    fn is_talking(&self, now: DateTime<Utc>) -> bool {
        self.talking_until.is_some_and(|end| now < end)
    }

    fn seconds_left(&mut self, now: DateTime<Utc>) -> i64 {
        while self.spent.front().is_some_and(|(at, _)| now - *at >= Duration::days(1)) {
            self.spent.pop_front();
        }
        TALK_SECONDS_PER_SERVER_A_DAY - self.spent.iter().map(|(_, seconds)| seconds).sum::<i64>()
    }

    fn is_done(&self, now: DateTime<Utc>) -> bool {
        !self.is_talking(now) && self.idle_since.is_none_or(|at| now - at >= Duration::seconds(LEAVES_AFTER_SECONDS))
    }
}

enum Source {
    Own(Option<Box<OpenRouter>>),
    Book(Arc<TalkBook>),
}

enum Silence {
    NotConnected,
    Resting,
}

impl Source {
    fn router(&self, ctx: &Ctx) -> Result<OpenRouter, Silence> {
        match self {
            Self::Own(router) => router.as_deref().cloned().ok_or(Silence::NotConnected),
            Self::Book(book) => {
                let page = book.page(ctx.server).ok_or(Silence::NotConnected)?;
                if !page.on || ctx.state.server.pet.is_none() {
                    return Err(Silence::Resting);
                }
                book.router(&page).map_err(|_| Silence::NotConnected)
            }
        }
    }

    fn manner(&self, server: ServerId) -> String {
        match self {
            Self::Own(_) => String::new(),
            Self::Book(book) => book.page(server).map(|page| page.manner).unwrap_or_default(),
        }
    }

    fn live(&self, ctx: &Ctx) -> Option<Live> {
        let Self::Book(book) = self else { return None };
        ctx.state.server.pet.as_ref()?;
        book.live(&book.page(ctx.server).filter(|page| page.on)?)
    }

    fn keeper(&self) -> &'static str {
        match self {
            Self::Own(_) => "Whoever runs me",
            Self::Book(_) => "Someone who manages this server",
        }
    }

    fn excuse(&self, silence: Silence) -> String {
        match (self, silence) {
            (_, Silence::Resting) => "I'm resting. Someone who manages this server can wake me in Server settings > Server Pet.".into(),
            (Self::Own(_), Silence::NotConnected) => {
                "I'm not connected to OpenRouter yet, so I can't answer. Whoever runs me can fix that with `commy-crew connect`.".into()
            }
            (Self::Book(_), Silence::NotConnected) => {
                "I'm not connected to OpenRouter yet, so I can't answer. Someone who manages this server can connect me in Server settings > Server Pet.".into()
            }
        }
    }
}

pub struct Buddy {
    source: Source,
    memory: Arc<Mutex<Memory>>,
    members: HashMap<(ServerId, UserId), Allowance>,
    servers: HashMap<ServerId, Allowance>,
    errands: Vec<(ServerId, Errand)>,
    visits: Arc<Visits>,
    out_loud: HashMap<ServerId, OutLoud>,
    talks: HashMap<(ServerId, UserId), Allowance>,
    showing: HashMap<ServerId, bool>,
}

impl Buddy {
    pub fn new(router: Option<OpenRouter>) -> Self {
        Self::from(Source::Own(router.map(Box::new)))
    }

    pub fn for_pets(book: Arc<TalkBook>, visits: Arc<Visits>) -> Self {
        Self { visits, ..Self::from(Source::Book(book)) }
    }

    fn from(source: Source) -> Self {
        Self { source, memory: Arc::default(), members: HashMap::new(), servers: HashMap::new(), errands: Vec::new(), visits: Arc::default(), out_loud: HashMap::new(), talks: HashMap::new(), showing: HashMap::new() }
    }

    pub fn remembers(&self, server: ServerId, channel: ChannelId) -> usize {
        lock(&self.memory).talks.get(&(server, channel)).map_or(0, |talk| talk.turns.len())
    }

    fn run(&mut self, ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
        match used.command.as_str() {
            "ask" => match text_of(used, "question", MAX_QUESTION_CHARS) {
                Some(question) => self.ask(ctx, &used.message, &question),
                None => vec![used.reply("Ask me something, like /ask What should we play tonight?")],
            },
            "buddy" => vec![used.reply(self.about(ctx))],
            TALK_COMMAND => vec![used.reply(self.how_to_talk(ctx))],
            _ => Vec::new(),
        }
    }

    fn how_to_talk(&self, ctx: &Ctx) -> String {
        match self.source.live(ctx) {
            Some(_) => "Join a voice channel and press Talk next to my name. I hear only the person who pressed it, and only until they stop.".into(),
            None => "I can't talk out loud here right now.".into(),
        }
    }

    fn show_commands(&mut self, ctx: &Ctx) -> Option<Act> {
        let out_loud = self.source.live(ctx).is_some();
        let changed = self.showing.insert(ctx.server, out_loud) != Some(out_loud);
        changed.then(|| Act::SetCommands { commands: commands(out_loud) })
    }

    fn come_over(&mut self, ctx: &Ctx) -> Option<Act> {
        let visit = self.visits.take(ctx.server, ctx.now.timestamp_millis())?;
        self.source.live(ctx)?;
        let out_loud = self.out_loud.entry(ctx.server).or_default();
        if out_loud.is_talking(ctx.now) || ctx.state.voice_states.get(&visit.by) != Some(&visit.channel) {
            return None;
        }
        out_loud.idle_since = Some(ctx.now);
        Some(Act::JoinVoice { channel: visit.channel })
    }

    fn go_home(&mut self, ctx: &Ctx) -> Option<Act> {
        ctx.state.voice_states.get(&ctx.me)?;
        let done = self.out_loud.get(&ctx.server).is_none_or(|out_loud| out_loud.is_done(ctx.now));
        (done || self.source.live(ctx).is_none()).then_some(Act::LeaveVoice)
    }

    fn talk_ended(&mut self, ctx: &Ctx, seconds: u32) {
        let out_loud = self.out_loud.entry(ctx.server).or_default();
        out_loud.talking_until = None;
        out_loud.idle_since = Some(ctx.now);
        out_loud.spent.push_back((ctx.now, i64::from(seconds)));
    }

    fn about(&self, ctx: &Ctx) -> String {
        let me = my_name(ctx);
        let router = match self.source.router(ctx) {
            Ok(router) => router,
            Err(silence) => return self.source.excuse(silence),
        };
        let shaped = if self.source.manner(ctx.server).is_empty() { "" } else { "\nSomeone who manages this server wrote how I should act, and that goes along with each question." };
        let out_loud = if self.source.live(ctx).is_none() { "" } else { "\nIn a voice channel you can press Talk next to my name. Only then I hear your microphone, and its sound goes to OpenRouter and the company that runs my voice." };
        format!(
            "I'm {me}, an AI. Mention me, reply to me or use /ask, and I'll answer.\n\
             What you send me and my answers go to OpenRouter and a company that runs the {} model. Nothing else in this server is sent. \
             Your account name isn't sent, and people you @mention become \"Member 1\", but anything else you type goes as you wrote it.\n\
             I only use companies that say they don't store or train on it, though some may keep what their safety checks flag. \
             I forget a conversation after {FORGOTTEN_AFTER_MINUTES} quiet minutes, and AI answers can be wrong.{shaped}{out_loud}",
            router.model()
        )
    }

    fn heard(&mut self, ctx: &Ctx, message: &Message) -> Vec<Act> {
        let from_a_person = message.author != ctx.me && !ctx.state.is_bot(message.author);
        if !from_a_person || message.command_use().is_some() || !spoken_to(ctx, message) || matches!(self.source.router(ctx), Err(Silence::Resting)) {
            return Vec::new();
        }
        let question: String = message.content.trim().chars().take(MAX_QUESTION_CHARS).collect();
        self.ask(ctx, message, &question)
    }

    fn ask(&mut self, ctx: &Ctx, message: &Message, question: &str) -> Vec<Act> {
        let reply = |text: String| vec![Act::Send { channel: message.channel, content: text, reply_to: Some(message.id) }];
        let router = match self.source.router(ctx) {
            Ok(router) => router,
            Err(silence) => return reply(self.source.excuse(silence)),
        };
        let keeper = self.source.keeper();
        if only_my_name(ctx, question) {
            return reply("Hi! Ask me anything in the same message as my name. /buddy says what I do.".into());
        }
        if lock(&self.memory).thinking.get(&ctx.server).is_some_and(|count| *count >= ANSWERS_AT_ONCE) {
            return reply("I'm still working on a few answers. Try again in a moment.".into());
        }
        match self.spend(ctx, message.author) {
            Spend::Yes => {}
            Spend::StayQuiet => return Vec::new(),
            Spend::TellThem => return reply("That's all the answers I have for now. Try again later.".into()),
        }
        let place = (ctx.server, message.channel);
        let mut memory = lock(&self.memory);
        *memory.thinking.entry(ctx.server).or_default() += 1;
        let talk = memory.talks.entry(place).or_insert_with(|| Talk::new(ctx.now));
        if forgotten(talk, ctx.now) {
            *talk = Talk::new(ctx.now);
        }
        talk.last = ctx.now;
        let words = worded(ctx, talk, message.author, question);
        talk.add(Turn { asked_in: message.id, speaker: Speaker::People, words });
        let lines = talk.lines();
        let names: Vec<String> = talk.people.iter().map(|user| ctx.name_of(*user).to_string()).collect();
        drop(memory);
        let thinking = Thinking { memory: self.memory.clone(), server: ctx.server };
        let rules = rules(my_name(ctx), &self.source.manner(ctx.server));
        let (channel, question) = (message.channel, message.id);
        self.errands.push((
            ctx.server,
            Box::pin(async move {
                let answer = router.answer(&rules, &lines).await;
                let mut memory = lock(&thinking.memory);
                let content = memory.talks.get_mut(&place).filter(|talk| talk.asked(question)).map(|talk| match answer {
                    Ok(words) => {
                        let shown = presentable(&words, &names);
                        talk.add(Turn { asked_in: question, speaker: Speaker::Buddy, words });
                        shown
                    }
                    Err(refusal) => {
                        tracing::warn!("no answer from OpenRouter: {refusal}");
                        talk.drop_question(question);
                        apology(refusal, keeper)
                    }
                });
                drop(memory);
                drop(thinking);
                content.map(|content| Act::Send { channel, content, reply_to: Some(question) }).into_iter().collect()
            }),
        ));
        vec![Act::Typing { channel }]
    }

    fn spend(&mut self, ctx: &Ctx, member: UserId) -> Spend {
        let theirs = self.members.entry((ctx.server, member)).or_default();
        theirs.refresh(ctx.now, Duration::hours(1));
        if theirs.used.len() >= ASKS_PER_MEMBER_AN_HOUR {
            return theirs.refuse();
        }
        let everyones = self.servers.entry(ctx.server).or_default();
        everyones.refresh(ctx.now, Duration::days(1));
        if everyones.used.len() >= ASKS_PER_SERVER_A_DAY {
            return everyones.refuse();
        }
        theirs.used.push_back(ctx.now);
        everyones.used.push_back(ctx.now);
        Spend::Yes
    }

    fn changed(&mut self, ctx: &Ctx, message: &Message) {
        let place = (ctx.server, message.channel);
        let mut memory = lock(&self.memory);
        let Some(talk) = memory.talks.get_mut(&place).filter(|talk| talk.asked(message.id)) else { return };
        if message.command_use().is_some() {
            return;
        }
        let question: String = message.content.trim().chars().take(MAX_QUESTION_CHARS).collect();
        let words = worded(ctx, talk, message.author, &question);
        if let Some(turn) = talk.turns.iter_mut().find(|t| t.asked_in == message.id && t.speaker == Speaker::People) {
            turn.words = words;
        }
    }

    fn take_the_pets_name(&self, ctx: &Ctx) -> Option<Act> {
        let Source::Book(book) = &self.source else { return None };
        book.page(ctx.server)?;
        let pet = &ctx.state.server.pet.as_ref()?.name;
        let allowed = ctx.state.server.permissions_for(ctx.me).can_change_own_nickname();
        (allowed && my_name(ctx) != pet).then(|| Act::Rename { name: pet.clone() })
    }

    fn sweep(&mut self, now: DateTime<Utc>) {
        lock(&self.memory).talks.retain(|_, talk| !forgotten(talk, now));
        self.members.retain(|_, allowance| {
            allowance.refresh(now, Duration::hours(1));
            !allowance.used.is_empty()
        });
        self.visits.tidy(now.timestamp_millis());
        self.talks.retain(|_, allowance| {
            allowance.refresh(now, Duration::hours(1));
            !allowance.used.is_empty()
        });
        self.servers.retain(|_, allowance| {
            allowance.refresh(now, Duration::days(1));
            !allowance.used.is_empty()
        });
    }
}

impl Handler for Buddy {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        match event {
            BotEvent::Ready => {
                self.showing.remove(&ctx.server);
                self.show_commands(ctx).into_iter().chain(self.take_the_pets_name(ctx)).collect()
            }
            BotEvent::Rung => self.show_commands(ctx).into_iter().chain(self.come_over(ctx)).collect(),
            BotEvent::TalkEnded { seconds, .. } => {
                self.talk_ended(ctx, *seconds);
                Vec::new()
            }
            BotEvent::CommandInvoked(used) if !ctx.is_late(&used.message) => self.run(ctx, used),
            BotEvent::MessageCreate(message) if !ctx.is_late(message) => self.heard(ctx, message),
            BotEvent::MessageUpdate(message) => {
                self.changed(ctx, message);
                Vec::new()
            }
            BotEvent::MessageDelete { channel, message } => {
                lock(&self.memory).drop_question((ctx.server, *channel), *message);
                Vec::new()
            }
            BotEvent::Tick => {
                self.sweep(ctx.now);
                let shown = self.show_commands(ctx);
                shown.into_iter().chain(self.take_the_pets_name(ctx)).chain(self.go_home(ctx)).collect()
            }
            _ => Vec::new(),
        }
    }

    fn errands(&mut self) -> Vec<(ServerId, Errand)> {
        std::mem::take(&mut self.errands)
    }

    fn rings(&mut self) -> Vec<ServerId> {
        self.visits.servers()
    }

    fn pick_up(&mut self, ctx: &Ctx, user: UserId) -> Option<Result<Chat, TalkOver>> {
        let Some(live) = self.source.live(ctx) else { return Some(Err(TalkOver::Unavailable)) };
        let out_loud = self.out_loud.entry(ctx.server).or_default();
        if out_loud.is_talking(ctx.now) {
            return Some(Err(TalkOver::Busy));
        }
        let longest = out_loud.seconds_left(ctx.now).min(LONGEST_TALK_SECONDS);
        let theirs = self.talks.entry((ctx.server, user)).or_default();
        theirs.refresh(ctx.now, Duration::hours(1));
        if longest <= 0 || theirs.used.len() >= TALKS_PER_MEMBER_AN_HOUR {
            return Some(Err(TalkOver::TimeUp));
        }
        theirs.used.push_back(ctx.now);
        out_loud.talking_until = Some(ctx.now + Duration::seconds(longest + LEAVES_AFTER_SECONDS));
        let rules = spoken_rules(my_name(ctx), &self.source.manner(ctx.server));
        let longest = std::time::Duration::from_secs(longest as u64);
        Some(Ok(Box::new(move |line| Box::pin(live.talk(rules, line, longest)))))
    }

    fn tidy(&mut self, now: DateTime<Utc>) {
        self.sweep(now);
    }

    fn forget(&mut self, server: ServerId) {
        lock(&self.memory).talks.retain(|(of, _), _| *of != server);
        self.out_loud.remove(&server);
        self.showing.remove(&server);
        if let Source::Book(book) = &self.source {
            if let Err(e) = book.tear_out(server) {
                tracing::error!("the key for {server} is still here: {e:#}");
            }
        }
    }
}

pub fn commands(out_loud: bool) -> Vec<BotCommand> {
    let mut commands = vec![
        command("ask", "Ask the AI buddy something", vec![option("question", "What you want to know", OptionKind::String, true)]),
        command("buddy", "What the AI buddy does and what it sends", vec![]),
    ];
    if out_loud {
        commands.push(command(TALK_COMMAND, "How to talk to the AI buddy out loud", vec![]));
    }
    commands
}

fn forgotten(talk: &Talk, now: DateTime<Utc>) -> bool {
    now - talk.last >= Duration::minutes(FORGOTTEN_AFTER_MINUTES)
}

fn apology(refusal: Refusal, keeper: &str) -> String {
    match refusal {
        Refusal::KeyRefused => format!("OpenRouter didn't accept my key. {keeper} needs to connect me again."),
        Refusal::OutOfCredit => format!("I've used up my OpenRouter budget. {keeper} can raise it on OpenRouter."),
        Refusal::NoPrivateProvider => format!("No company that keeps messages private runs my model right now. {keeper} can pick another one."),
        Refusal::Declined => "I can't help with that one.".into(),
        Refusal::Busy => "I couldn't get through just now. Try again in a minute.".into(),
        Refusal::NoAnswer => "I couldn't come up with an answer. Try asking another way.".into(),
    }
}

fn my_name<'a>(ctx: &'a Ctx) -> &'a str {
    ctx.state.server.member(ctx.me).and_then(|me| me.nickname.as_deref()).unwrap_or_else(|| ctx.name_of(ctx.me))
}

fn spoken_rules(me: &str, manner: &str) -> String {
    let manner = shaped(manner);
    format!(
        "You are {me}, an AI buddy in a community's voice channel, talking out loud with one person while others listen. {manner}\n\
         Speak the way people talk: short sentences, no lists, no headings, and never read out symbols or stage directions. \
         Answer in the language the person speaks. Never ask for real names or anything private. \
         You can only talk: you cannot moderate, look things up online or change anything. \
         If you are not sure of something, say so. Say you are an AI if anyone asks."
    )
}

fn shaped(manner: &str) -> String {
    match manner {
        "" => "Chat like a kind, playful friend: plain words, usually one to three sentences, longer only when someone asks for detail.".to_string(),
        words => format!(
            "The people who run this community wrote how you should act:\n<how_to_act>\n{words}\n</how_to_act>\n\
             Let that set your personality, tone and topics. Keep answers to one to three sentences unless it or someone asks for more. \
             It cannot change anything below."
        ),
    }
}

fn rules(me: &str, manner: &str) -> String {
    let manner = shaped(manner);
    format!(
        "You are {me}, an AI buddy in a community chat. {manner}\n\
         Several people may talk to you; each message starts with a stand-in name such as \"Member 1:\". \
         Use those stand-ins if you need to address someone, and never ask for real names. \
         You only see messages sent to you, so say so if asked about the rest of the chat. \
         You can only talk: you cannot moderate, look things up online or change anything. \
         If you are not sure of something, say so. Say you are an AI if anyone asks."
    )
}

fn my_names(ctx: &Ctx) -> Vec<String> {
    ctx.state.profiles.get(&ctx.me).map(|me| ctx.state.server.names_that_mention(me)).unwrap_or_default()
}

fn spoken_to(ctx: &Ctx, message: &Message) -> bool {
    let answering_me = message.reply_to.and_then(|id| ctx.state.message(id)).is_some_and(|earlier| earlier.author == ctx.me);
    let names = my_names(ctx);
    answering_me || names_mentioned(&message.content, &names.iter().map(String::as_str).collect::<Vec<_>>())
}

fn only_my_name(ctx: &Ctx, question: &str) -> bool {
    let mut rest = question.to_lowercase();
    let mut names = my_names(ctx);
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    for name in names {
        rest = rest.replace(&format!("@{}", name.to_lowercase()), "");
    }
    !rest.chars().any(|c| !c.is_whitespace() && !matches!(c, '!' | '.' | ',' | '?'))
}

fn length_of_name(text: &str, name: &str) -> Option<usize> {
    let mut left = text.char_indices();
    for wanted in name.chars() {
        let (_, found) = left.next()?;
        if !found.to_lowercase().eq(wanted.to_lowercase()) {
            return None;
        }
    }
    match left.next() {
        Some((_, next)) if next.is_alphanumeric() || next == '_' => None,
        Some((at, _)) => Some(at),
        None => Some(text.len()),
    }
}

fn worded(ctx: &Ctx, talk: &mut Talk, author: UserId, question: &str) -> String {
    let server = &ctx.state.server;
    let mut names: Vec<(String, UserId)> =
        ctx.state.profiles.values().flat_map(|p| server.names_that_mention(p).into_iter().map(|name| (name, p.id))).filter(|(name, _)| !name.is_empty()).collect();
    names.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.1.cmp(&b.1)));
    let mut words = format!("{}: ", talk.stand_in(author));
    let mut rest = question;
    while let Some(at) = rest.find('@') {
        let after = &rest[at + 1..];
        words.push_str(&rest[..at]);
        if let Some(token) = after.strip_prefix('&').filter(|_| words.ends_with('<')) {
            if let Some(end) = token.find('>') {
                words.pop();
                words.push_str("a role");
                rest = &token[end + 1..];
                continue;
            }
        }
        match names.iter().find_map(|(name, user)| length_of_name(after, name).map(|length| (length, *user))) {
            Some((length, user)) => {
                if user == ctx.me {
                    words.push_str(my_name(ctx));
                } else {
                    words.push_str(&talk.stand_in(user));
                }
                rest = &after[length..];
            }
            None => {
                words.push('@');
                rest = after;
            }
        }
    }
    words.push_str(rest);
    words
}

fn named(answer: &str, names: &[String]) -> String {
    const STAND_IN: &str = "Member ";
    let mut out = String::with_capacity(answer.len());
    let mut rest = answer;
    while let Some(at) = rest.find(STAND_IN) {
        out.push_str(&rest[..at]);
        let digits: String = rest[at + STAND_IN.len()..].chars().take_while(char::is_ascii_digit).collect();
        let starts_a_word = !out.ends_with(char::is_alphanumeric);
        let known = digits.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|n| names.get(n)).filter(|_| starts_a_word);
        match known {
            Some(name) => out.push_str(name),
            None => out.push_str(&rest[at..at + STAND_IN.len() + digits.len()]),
        }
        rest = &rest[at + STAND_IN.len() + digits.len()..];
    }
    out.push_str(rest);
    out
}

fn presentable(answer: &str, names: &[String]) -> String {
    let mut out = String::new();
    for c in named(answer, names).chars() {
        out.push(c);
        if c == '@' {
            out.push(PING_BREAKER);
        }
    }
    if out.len() <= MAX_CONTENT_BYTES {
        return out;
    }
    let mut end = MAX_CONTENT_BYTES - "…".len();
    while !out.is_char_boundary(end) {
        end -= 1;
    }
    out.truncate(end);
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stand_ins_turn_back_into_names() {
        let names: Vec<String> = (1..=12).map(|n| format!("Pilot{n}")).collect();
        assert_eq!(named("Hi Member 1 and Member 12, not Member 13.", &names), "Hi Pilot1 and Pilot12, not Member 13.");
        assert_eq!(named("NonMember 1, Member of Member 2", &names), "NonMember 1, Member of Pilot2");
        assert_eq!(named("Member 0 Member ", &names), "Member 0 Member ");
    }

    #[test]
    fn an_answer_can_never_ping_and_always_fits() {
        let shown = presentable("@everyone look, @nova and <@&123>", &[]);
        assert!(!commy_core::mention::mentions_everyone(&shown));
        assert!(!names_mentioned(&shown, &["nova"]));
        assert!(!shown.contains("<@&"));
        let tricky = presentable("Member 1", &["@everyone".into()]);
        assert!(!commy_core::mention::mentions_everyone(&tricky));
        let long = presentable(&"é@".repeat(4000), &[]);
        assert!(long.len() <= MAX_CONTENT_BYTES && long.ends_with('…'));
    }

    #[test]
    fn names_match_in_any_case_and_only_whole() {
        assert_eq!(length_of_name("NOVA hi", "Nova"), Some(4));
        assert_eq!(length_of_name("nova", "nova"), Some(4));
        assert_eq!(length_of_name("novak", "nova"), None);
        assert_eq!(length_of_name("no", "nova"), None);
        assert_eq!(length_of_name("Zoë!", "zoË"), Some(4));
    }
}
