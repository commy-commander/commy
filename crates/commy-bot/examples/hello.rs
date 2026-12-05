use commy_bot::{Act, BotEvent, Ctx};

pub fn hello(ctx: &Ctx, event: &BotEvent) -> Vec<Act> {
    match event {
        BotEvent::MessageCreate(message) if message.author != ctx.me && !ctx.is_late(message) && message.content.eq_ignore_ascii_case("hello") => {
            vec![Act::Send { channel: message.channel, content: format!("hi {}", ctx.name_of(message.author)), reply_to: Some(message.id) }]
        }
        _ => Vec::new(),
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    commy_bot::start(hello).await
}
