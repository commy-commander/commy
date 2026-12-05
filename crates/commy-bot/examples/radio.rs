use commy_bot::{Act, BotEvent, CommandInvoked, Ctx, Track, TrackSource};
use commy_core::{BotCommand, CommandOption, OptionKind};

pub fn radio(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::Ready => vec![Act::SetCommands {
            commands: vec![
                BotCommand {
                    name: "radio".into(),
                    description: "Play an internet radio station where you are sitting".into(),
                    options: vec![CommandOption { name: "address".into(), description: "The station's stream address".into(), required: true, kind: OptionKind::String }],
                },
                BotCommand { name: "radio-off".into(), description: "Stop the radio".into(), options: Vec::new() },
            ],
        }],
        BotEvent::CommandInvoked(used) if used.command == "radio" => tune_in(ctx, used),
        BotEvent::CommandInvoked(used) if used.command == "radio-off" => vec![Act::StopPlaying, Act::LeaveVoice, used.reply("The radio is off.")],
        BotEvent::TrackEnded { .. } => vec![Act::LeaveVoice],
        _ => Vec::new(),
    }
}

fn tune_in(ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
    let Some(room) = ctx.state.voice_states.get(&used.message.author).copied() else {
        return vec![used.reply("Join a voice channel first.")];
    };
    let Some(address) = used.option("address").map(str::trim).filter(|address| address.starts_with("https://")) else {
        return vec![used.reply("Give the station's address, starting with https://.")];
    };
    let mut acts = Vec::new();
    if ctx.state.voice_states.get(&ctx.me) != Some(&room) {
        acts.push(Act::JoinVoice { channel: room });
    }
    acts.push(Act::Play { track: Track { id: 1, title: "Radio".into(), source: TrackSource::Stream { url: address.into() } } });
    acts.push(Act::SetVoiceStatus { text: "Playing the radio".into() });
    acts.push(used.reply("Tuning in."));
    acts
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    commy_bot::start(radio).await
}
