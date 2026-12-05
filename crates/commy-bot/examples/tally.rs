use commy_bot::{Act, BotEvent, Ctx, Handler};
use commy_core::{BotCommand, ServerId};
use std::collections::BTreeMap;
use std::path::PathBuf;

type Counts = BTreeMap<String, BTreeMap<String, u64>>;

pub struct Tally {
    path: PathBuf,
    counts: Counts,
}

impl Tally {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let counts = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Self { path, counts }
    }

    fn save(&self) {
        match serde_json::to_vec(&self.counts) {
            Ok(bytes) => {
                if let Err(e) = std::fs::write(&self.path, bytes) {
                    tracing::warn!("could not save {}: {e}", self.path.display());
                }
            }
            Err(e) => tracing::warn!("could not save the tally: {e}"),
        }
    }
}

impl Handler for Tally {
    fn handle(&mut self, ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
        match event {
            BotEvent::Ready => vec![Act::SetCommands {
                commands: vec![BotCommand { name: "tally".into(), description: "How many messages you have written".into(), options: Vec::new() }],
            }],
            BotEvent::CommandInvoked(used) if used.command == "tally" => {
                let mine = self.counts.get(&ctx.server.to_string()).and_then(|server| server.get(&used.message.author.to_string()));
                vec![used.reply(format!("You have written {} messages since this bot joined.", mine.copied().unwrap_or(0)))]
            }
            BotEvent::MessageCreate(message) if message.author != ctx.me && !ctx.state.is_bot(message.author) => {
                *self.counts.entry(ctx.server.to_string()).or_default().entry(message.author.to_string()).or_default() += 1;
                self.save();
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn forget(&mut self, server: ServerId) {
        if self.counts.remove(&server.to_string()).is_some() {
            self.save();
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    commy_bot::start(Tally::open("tally.json")).await
}
