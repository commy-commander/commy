use crate::doorman::{bot_folder, listing, Doorman};
use crate::{hire, CREW};
use anyhow::{Context, Result};
use commy_bot::installs::listen;
use commy_bot::runner::{require_profile, run_with, Setup};
use commy_bot::storage::DataDir;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::task::JoinSet;

pub use commy_bot::installs::{Desk, INSTALLS_PER_MINUTE, MAX_BODY_BYTES, MAX_CONNECTIONS};

pub fn desk(root: &Path, origins: Vec<String>) -> Desk {
    Desk::new(listing(root), origins)
}

pub fn prepare(root: &Path) -> Result<()> {
    for name in CREW {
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
    prepare(&root)?;
    let listener = TcpListener::bind(addr).await.with_context(|| format!("could not listen on {addr}"))?;
    tracing::info!("taking install requests on http://{addr}");
    tokio::spawn(listen(listener, Arc::new(desk(&root, origins))));
    let (stop, _) = tokio::sync::watch::channel(false);
    let mut crew = JoinSet::new();
    for name in CREW {
        let folder = bot_folder(&root, name);
        let data = DataDir::new(&folder);
        require_profile(&data)?;
        let crewmate = hire(name, Some(&folder))?;
        let doorman = Doorman::new(*name, folder);
        let mut told = stop.subscribe();
        crew.spawn(async move {
            let quit = async move {
                let _ = told.changed().await;
            };
            let setup = Setup { wait_for_servers: true, sync: commy_bot::sync::socket_from_env(), ..Setup::default() };
            let result = run_with(&data, setup, None, quit, |bot| bot.with(doorman).with(crewmate)).await;
            (*name, result)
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
