//! Runs the host until somebody ends it, and starts it anew when asked.

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    pin::pin,
    time::Duration,
};

use loki_server::{
    Action, Control, Host, HostConfig, HostError, HostOptions, check_settings,
    open_configured_store,
};

use crate::Outcome;

/// Until then the port may be free again, or the database back.
const TRY_AGAIN: Duration = Duration::from_secs(30);

#[derive(clap::Args)]
pub struct RunOptions {
    /// For example 0.0.0.0:25654 to let other devices in. The config file
    /// decides when it is missing.
    #[arg(long, env = "LOKI_LISTEN")]
    pub listen: Option<SocketAddr>,
    /// Write messages here instead of to the terminal.
    #[arg(long)]
    pub log: Option<PathBuf>,
}

impl RunOptions {
    pub fn from_environment() -> Self {
        #[derive(clap::Parser)]
        struct Bare {
            #[command(flatten)]
            options: RunOptions,
        }
        <Bare as clap::Parser>::parse_from(["loki-server"]).options
    }
}

pub async fn serve(data_dir: PathBuf, listen: Option<SocketAddr>) -> Outcome {
    let mut control = Control::take(&data_dir)?;
    let first = match start(&data_dir, listen).await {
        Ok(host) => host,
        Err(error) => {
            control.report(None, Some(error.to_string()));
            return Err(error.into());
        }
    };
    control.report(Some(first.address()), None);
    advise(&data_dir, &first).await;

    let mut host = Some(first);
    let mut problem = None;
    let mut ended = pin!(until_told_to_stop());
    loop {
        let action = tokio::select! {
            ended = &mut ended => { ended?; Action::Stop }
            action = control.next() => action,
            () = tokio::time::sleep(TRY_AGAIN), if host.is_none() => Action::Restart,
        };
        if action == Action::Stop {
            break;
        }
        let (next, found) = renew(&data_dir, listen, host.take()).await;
        host = next;
        // Trying again and again should not fill the log.
        if let Some(found) = found
            .as_ref()
            .filter(|found| problem.as_ref() != Some(*found))
        {
            tracing::error!(problem = %found, is_running = host.is_some(), "not started anew");
        }
        problem = found;
        control.report(host.as_ref().map(Host::address), problem.clone());
    }
    if let Some(host) = host {
        host.stop().await;
    }
    control.report(None, None);
    Ok(())
}

/// Settings that do not work leave the host as it is. If it cannot start for
/// another reason, there is none until the next request or attempt.
async fn renew(
    data_dir: &Path,
    listen: Option<SocketAddr>,
    host: Option<Host>,
) -> (Option<Host>, Option<String>) {
    if let Err(error) = check_settings(data_dir) {
        return (host, Some(error.to_string()));
    }
    if let Some(host) = host {
        host.stop().await;
    }
    match start(data_dir, listen).await {
        Ok(host) => (Some(host), None),
        Err(error) => (None, Some(error.to_string())),
    }
}

async fn start(data_dir: &Path, listen: Option<SocketAddr>) -> Result<Host, HostError> {
    Host::start(HostOptions {
        data_dir: data_dir.to_owned(),
        listen,
        owner_token: None,
        allowed_origins: Vec::new(),
        personality: None,
        voice: None,
    })
    .await
}

/// What somebody may wonder about after the first start.
async fn advise(data_dir: &Path, host: &Host) {
    let is_simulated = HostConfig::load(data_dir).is_ok_and(|config| {
        config.model.get("kind").and_then(|kind| kind.as_str()) == Some("scripted")
    });
    if is_simulated {
        tracing::info!("the chat model is a simulated one; choose another with: loki-server setup");
    }
    let has_devices = match open_configured_store(data_dir).await {
        Ok(store) => store
            .devices()
            .await
            .is_ok_and(|devices| !devices.is_empty()),
        Err(_) => true,
    };
    if !has_devices {
        tracing::info!("no device may connect yet; add one with: loki-server device add <name>");
    }
    if host.address().ip().is_loopback() {
        tracing::info!("only this computer can connect; loki-server setup lets others in");
    }
}

/// Ctrl+C, or what a service manager and Docker send.
async fn until_told_to_stop() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate())?;
        tokio::select! {
            pressed = tokio::signal::ctrl_c() => pressed,
            _ = terminate.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await
}
