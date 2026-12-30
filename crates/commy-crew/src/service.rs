use crate::doorman::{bot_folder, Doorman};
use crate::talk_book::{self, TalkBook};
use crate::talk_desk::TalkDesk;
use crate::visits::Visits;
use crate::{buddy, hire, hire_for_pets, openrouter, CREW};
use anyhow::{Context, Result};
use commy_bot::installs::{listen, Listed};
use commy_bot::runner::{require_profile, run_with, Setup};
use commy_bot::storage::DataDir;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::task::JoinSet;

pub use commy_bot::installs::{Desk, INSTALLS_PER_MINUTE, MAX_BODY_BYTES, MAX_CONNECTIONS};

pub const ADDRESS_VARIABLE: &str = "CREW_URL";

#[derive(Clone)]
pub struct Talking {
    pub book: Arc<TalkBook>,
    pub address: String,
    pub visits: Arc<Visits>,
}

impl Talking {
    pub fn from_env(root: &Path) -> Option<Self> {
        let secret = talk_book::secret_from_env()?;
        let address = std::env::var(ADDRESS_VARIABLE).unwrap_or_default().trim().to_string();
        if !address.starts_with("https://") {
            tracing::error!("{ADDRESS_VARIABLE} is not an https address, so server pets can't talk");
            return None;
        }
        Some(Self { book: Arc::new(TalkBook::new(&bot_folder(root, buddy::NAME), secret, openrouter::API)), address, visits: Arc::default() })
    }
}

fn staff(talking: bool) -> impl Iterator<Item = &'static str> {
    CREW.iter().copied().chain(talking.then_some(buddy::NAME))
}

pub fn desk(root: &Path, origins: Vec<String>, talking: Option<Talking>) -> Desk {
    let bots = staff(talking.is_some()).map(|name| Listed::new(name, bot_folder(root, name))).collect();
    let desk = Desk::new(bots, origins);
    match talking {
        Some(Talking { book, address, visits }) => desk.with_counter(Arc::new(TalkDesk::new(&bot_folder(root, buddy::NAME), book, visits, &address))),
        None => desk,
    }
}

pub fn prepare(root: &Path, talking: bool) -> Result<()> {
    for name in staff(talking) {
        let data = DataDir::new(bot_folder(root, name));
        if data.profile()?.is_none() {
            std::fs::create_dir_all(data.root()).with_context(|| format!("could not create {}", data.root().display()))?;
            data.create_profile(name)?;
            tracing::info!("created {name} in {}", data.root().display());
        }
        crate::dress(&data, name)?;
    }
    Ok(())
}

pub async fn serve(root: PathBuf, addr: SocketAddr, origins: Vec<String>) -> Result<()> {
    let talking = Talking::from_env(&root);
    prepare(&root, talking.is_some())?;
    let listener = TcpListener::bind(addr).await.with_context(|| format!("could not listen on {addr}"))?;
    tracing::info!("taking install requests on http://{addr}");
    tokio::spawn(listen(listener, Arc::new(desk(&root, origins, talking.clone()))));
    let (stop, _) = tokio::sync::watch::channel(false);
    let mut crew = JoinSet::new();
    for name in staff(talking.is_some()) {
        let folder = bot_folder(&root, name);
        let data = DataDir::new(&folder);
        require_profile(&data)?;
        let crewmate = match &talking {
            Some(talking) if name == buddy::NAME => hire_for_pets(talking.book.clone(), talking.visits.clone())?,
            _ => hire(name, Some(&folder))?,
        };
        let doorman = Doorman::new(name, folder);
        let mut told = stop.subscribe();
        crew.spawn(async move {
            let quit = async move {
                let _ = told.changed().await;
            };
            let setup = Setup { wait_for_servers: true, sync: commy_bot::sync::socket_from_env(), ..Setup::default() };
            let result = run_with(&data, setup, None, quit, |bot| bot.with(doorman).with(crewmate)).await;
            (name, result)
        });
    }
    tokio::select! {
        _ = commy_bot::runner::stop_requested() => {}
        Some(ended) = crew.join_next() => {
            if let Ok((name, Err(e))) = ended {
                tracing::error!("{name} stopped: {e:#}");
            }
        }
    }
    let _ = stop.send(true);
    while crew.join_next().await.is_some() {}
    Ok(())
}
