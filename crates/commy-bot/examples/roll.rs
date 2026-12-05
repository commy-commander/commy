use commy_bot::{Act, BotEvent, Ctx};
use commy_core::{BotCommand, CommandOption, OptionKind};

pub fn roll(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::Ready => vec![Act::SetCommands {
            commands: vec![BotCommand {
                name: "roll".into(),
                description: "Roll a die".into(),
                options: vec![CommandOption { name: "sides".into(), description: "How many sides, 2 to 100".into(), required: false, kind: OptionKind::Integer }],
            }],
        }],
        BotEvent::CommandInvoked(used) if used.command == "roll" => {
            let sides = used.option("sides").and_then(|text| text.parse::<u32>().ok()).filter(|sides| (2..=100).contains(sides)).unwrap_or(6);
            let landed = rand::random::<u32>() % sides + 1;
            vec![used.reply(format!("{} rolled {landed} on a {sides}-sided die", ctx.name_of(used.message.author)))]
        }
        _ => Vec::new(),
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    commy_bot::start(roll).await
}
