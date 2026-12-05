use commy_bot::{Act, BotEvent, CommandInvoked, Ctx};
use commy_core::{BotCommand, CommandOption, OptionKind, Permissions};

pub fn team(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::Ready => vec![Act::SetCommands {
            commands: vec![BotCommand {
                name: "team".into(),
                description: "Join a team".into(),
                options: vec![CommandOption { name: "name".into(), description: "The team's role".into(), required: true, kind: OptionKind::String }],
            }],
        }],
        BotEvent::CommandInvoked(used) if used.command == "team" => join(ctx, used),
        _ => Vec::new(),
    }
}

fn join(ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
    let server = &ctx.state.server;
    let wanted = used.option("name").unwrap_or_default().trim().trim_start_matches('@');
    let Some(role) = server.roles.iter().filter(|role| !role.is_everyone()).find(|role| role.name.eq_ignore_ascii_case(wanted)) else {
        return vec![used.reply("There is no role by that name.")];
    };
    let extra = role.permissions & !server.everyone_permissions() & !Permissions::RESTRICTIONS;
    if extra != Permissions::NONE {
        return vec![used.reply(format!("{} gives permissions, so a bot does not hand it out.", role.name))];
    }
    if !server.may_hand_out(ctx.me, role) {
        return vec![used.reply(format!("Move {} below this bot's own role first.", role.name))];
    }
    vec![Act::AddRole { user: used.message.author, role: role.id }, used.reply(format!("You are on {} now.", role.name))]
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    commy_bot::start(team).await
}
