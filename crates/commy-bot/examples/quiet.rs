use chrono::Duration;
use commy_bot::{Act, BotEvent, CommandInvoked, Ctx};
use commy_core::{BotCommand, CommandOption, OptionKind, Permissions, UserId};

pub fn quiet(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::Ready => vec![Act::SetCommands {
            commands: vec![BotCommand {
                name: "quiet".into(),
                description: "Time a member out".into(),
                options: vec![
                    CommandOption { name: "member".into(), description: "Who to time out".into(), required: true, kind: OptionKind::User },
                    CommandOption { name: "minutes".into(), description: "For how long, up to a day".into(), required: false, kind: OptionKind::Integer },
                ],
            }],
        }],
        BotEvent::CommandInvoked(used) if used.command == "quiet" => time_out(ctx, used),
        _ => Vec::new(),
    }
}

fn time_out(ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
    let server = &ctx.state.server;
    if !server.permissions_for(used.message.author).allows(Permissions::TIME_OUT_MEMBERS) {
        return vec![used.reply("You need Time Out Members to use /quiet.")];
    }
    if !server.permissions_for(ctx.me).allows(Permissions::TIME_OUT_MEMBERS) {
        return vec![used.reply("Give this bot a role with Time Out Members first.")];
    }
    let Some(user) = used.option("member").and_then(|text| text.parse::<UserId>().ok()).filter(|user| server.is_current_member(*user)) else {
        return vec![used.reply("Pick someone who is in this server.")];
    };
    let minutes = used.option("minutes").and_then(|text| text.parse::<i64>().ok()).filter(|minutes| (1..=1440).contains(minutes)).unwrap_or(10);
    vec![
        Act::Timeout { user, until: Some(ctx.now + Duration::minutes(minutes)) },
        used.reply(format!("{} is timed out for {minutes} minutes.", ctx.name_of(user))),
    ]
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    commy_bot::start(quiet).await
}
