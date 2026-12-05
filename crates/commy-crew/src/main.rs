use anyhow::{bail, Context, Result};
use commy_bot::runner::{require_profile, run_with, Setup};
use commy_bot::storage::{invite_in, DataDir};
use commy_crew::{crew_member, hire, CREW};

const USAGE: &str = "\
commy-crew: run one of the Commy store's bots

Usage:
  commy-crew [--data FOLDER] init BOT
  commy-crew [--data FOLDER] join INVITE
  commy-crew [--data FOLDER] run
  commy-crew [--data FOLDER] serve [--listen ADDRESS] [--allow-origin ORIGIN]...

BOT is one of: {crew}. Put quotes around names with a space.
FOLDER defaults to $COMMY_CREW_DATA, then ./commy-crew-data. Use one folder per bot.
INVITE is the code from Invite People > Copy Invite Code in the app (it starts with commy).
serve runs the whole crew, one folder each inside FOLDER, and takes signed install
requests from the store on ADDRESS (default 127.0.0.1:47700). ORIGIN is a web
address allowed to send them, such as the web app's.
";

const DEFAULT_LISTEN: &str = "127.0.0.1:47700";

fn serve_flags(raw: &[&str]) -> Result<(std::net::SocketAddr, Vec<String>)> {
    let mut listen = DEFAULT_LISTEN.to_string();
    let mut origins = Vec::new();
    let mut rest = raw.iter();
    while let Some(flag) = rest.next() {
        let value = rest.next().with_context(|| format!("{flag} needs a value"))?;
        match *flag {
            "--listen" => listen = value.to_string(),
            "--allow-origin" => origins.push(value.trim_end_matches('/').to_string()),
            other => bail!("unknown option {other}"),
        }
    }
    Ok((listen.parse().with_context(|| format!("{listen} is not an address like 127.0.0.1:47700"))?, origins))
}

fn data_and_command(mut raw: Vec<String>) -> Result<(DataDir, Vec<String>)> {
    let mut data = std::env::var("COMMY_CREW_DATA").unwrap_or_else(|_| "commy-crew-data".into());
    if raw.first().map(String::as_str) == Some("--data") {
        raw.remove(0);
        if raw.is_empty() {
            bail!("--data needs a folder");
        }
        data = raw.remove(0);
    }
    Ok((DataDir::new(data), raw))
}

fn which_bot(data: &DataDir) -> Result<&'static str> {
    let profile = require_profile(data)?;
    crew_member(&profile.username)
        .or_else(|| crew_member(profile.visible_name()))
        .with_context(|| format!("{} is not one of the crew ({})", profile.username, CREW.join(", ")))
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "commy_crew=info,commy_bot=info,warn".into()),
        )
        .init();
    let (data, command) = data_and_command(std::env::args().skip(1).collect())?;
    match command.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["init", name] => {
            let bot = crew_member(name).with_context(|| format!("BOT is one of: {}", CREW.join(", ")))?;
            data.create_profile(bot)?;
            commy_crew::dress(&data, bot)?;
            println!("Created {bot} in {}", data.root().display());
            println!("Next: commy-crew join INVITE, then give it a role with the permissions its page lists.");
        }
        ["join", text @ ..] if !text.is_empty() => {
            require_profile(&data)?;
            let (ticket, arrival) = invite_in(&text.join(" "))?;
            if data.has_server(ticket.server_id) {
                println!("Already added {}.", ticket.server_name);
            } else {
                data.save_arrival(&ticket, &arrival)?;
                data.save_server(&ticket, None)?;
                println!("Added {}. Start it with: commy-crew run", ticket.server_name);
            }
        }
        ["run"] => {
            let bot = which_bot(&data)?;
            let stop = async {
                let _ = tokio::signal::ctrl_c().await;
            };
            commy_crew::dress(&data, bot)?;
            let crewmate = hire(bot, Some(data.root()))?;
            let setup = Setup { sync: commy_bot::sync::socket_from_env(), ..Setup::default() };
            run_with(&data, setup, None, stop, |b| b.with(crewmate)).await?;
        }
        ["serve", flags @ ..] => {
            let (listen, origins) = serve_flags(flags)?;
            commy_crew::service::serve(data.root().to_path_buf(), listen, origins).await?;
        }
        _ => print!("{}", USAGE.replace("{crew}", &CREW.join(", "))),
    }
    Ok(())
}
