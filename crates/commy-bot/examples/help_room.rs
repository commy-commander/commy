use commy_bot::{Act, BotEvent, CommandInvoked, Ctx};
use commy_core::{BotCommand, ChannelId, Permissions, RoleId};

const PREFIX: &str = "help-";

pub fn help_room(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::Ready => vec![Act::SetCommands {
            commands: vec![
                BotCommand { name: "help-room".into(), description: "Open a private room for you and the bot".into(), options: Vec::new() },
                BotCommand { name: "done".into(), description: "Close this help room".into(), options: Vec::new() },
            ],
        }],
        BotEvent::CommandInvoked(used) if used.command == "help-room" => open(ctx, used),
        BotEvent::CommandInvoked(used) if used.command == "done" => close(ctx, used),
        _ => Vec::new(),
    }
}

fn open(ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
    let perms = ctx.state.server.permissions_for(ctx.me);
    if !perms.allows(Permissions::MANAGE_CHANNELS) || !perms.allows(Permissions::MANAGE_ROLES) {
        return vec![used.reply("Give this bot a role with Manage Channels and Manage Roles first.")];
    }
    let by = used.message.author;
    let name: String = format!("{PREFIX}{}", ctx.name_of(by)).chars().take(32).collect();
    let role = RoleId::new();
    let channel = ChannelId::new();
    vec![
        Act::CreateRole { id: role, name: name.clone() },
        Act::AddRole { user: ctx.me, role },
        Act::CreateChannel { id: channel, name: name.clone(), parent: None, view: vec![role] },
        Act::AddRole { user: by, role },
        Act::Send { channel, content: "Only you and this bot can read this room. Use /done to close it.".into(), reply_to: None },
        used.reply(format!("Opened #{name} for you.")),
    ]
}

fn close(ctx: &Ctx, used: &CommandInvoked) -> Vec<Act> {
    let server = &ctx.state.server;
    let Some(room) = server.channel(used.message.channel).filter(|room| room.name.starts_with(PREFIX)) else {
        return vec![used.reply("Use /done inside a help room.")];
    };
    let Some(role) = server.roles.iter().find(|role| role.name == room.name && room.view_roles.contains(&role.id)) else {
        return vec![used.reply("This room was not opened by this bot.")];
    };
    vec![Act::DeleteChannel { channel: room.id }, Act::DeleteRole { role: role.id }]
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    commy_bot::start(help_room).await
}
