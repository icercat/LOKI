//! The host without a window, for a computer that stays on.

mod model;
mod service;

use std::{
    fs::File,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{Parser, Subcommand, ValueEnum};
use loki_helpers::{Helper, Job, Store, default_folder};
use loki_server::{
    Host, HostConfig, HostOptions, default_data_dir, examine_reviewer, network_address,
    open_configured_store,
};
use toml::Table;

/// A log that has grown beyond this starts anew with the next run.
const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Parser)]
#[command(version, about = "Loki's host without a window")]
struct Cli {
    /// Where config.toml, personality.md and the database live.
    #[arg(long, env = "LOKI_DATA_DIR", global = true)]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the host (the default).
    Run(RunOptions),
    /// Choose the chat model, or list what a service offers.
    Model(model::ModelOptions),
    /// Download the voice, the hearing or the memory and turn it on.
    Install { what: Part },
    /// Turn it off again and delete its files.
    Remove { what: Part },
    /// Start Loki with this computer. Windows only, as an administrator.
    #[command(subcommand)]
    Service(service::ServiceCommand),
    /// Tests whether the configured model can review commands. Takes minutes.
    Exam,
    /// Manage the devices that may connect.
    #[command(subcommand)]
    Device(DeviceCommand),
}

#[derive(clap::Args, Default)]
struct RunOptions {
    /// For example 0.0.0.0:25654 to let other devices in. The config file
    /// decides when it is missing.
    #[arg(long, env = "LOKI_LISTEN")]
    listen: Option<SocketAddr>,
    /// Write messages here instead of to the terminal.
    #[arg(long)]
    log: Option<PathBuf>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Part {
    Voice,
    Hearing,
    Memory,
}

impl Part {
    fn job(self) -> Job {
        match self {
            Self::Voice => Job::Voice,
            Self::Hearing => Job::Hearing,
            Self::Memory => Job::Memory,
        }
    }

    /// What does without it. Memory still compares words.
    fn without(self) -> &'static str {
        match self {
            Self::Voice | Self::Hearing => "off",
            Self::Memory => "lexical",
        }
    }

    /// Its table in the config file.
    fn table(self) -> &'static str {
        match self {
            Self::Voice => "voice",
            Self::Hearing => "hearing",
            Self::Memory => "memory",
        }
    }
}

#[derive(Subcommand)]
enum DeviceCommand {
    /// Add a device and print its token once.
    Add {
        name: String,
    },
    List,
    /// Disconnects within 15 seconds.
    Revoke {
        id: String,
    },
}

type Outcome = Result<(), Box<dyn std::error::Error>>;

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    // Nobody sees the terminal of a host that writes a log.
    let has_log = matches!(
        &cli.command,
        Some(Command::Run(RunOptions { log: Some(_), .. }))
    );
    let outcome = match start_log(&cli) {
        Ok(()) => run(cli).await,
        Err(error) => Err(error),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if has_log {
                tracing::error!(%error, "stopped");
            }
            eprintln!("loki-server: {error}");
            ExitCode::FAILURE
        }
    }
}

fn start_log(cli: &Cli) -> Outcome {
    let log = match &cli.command {
        Some(Command::Run(options)) => options.log.as_deref(),
        _ => None,
    };
    let Some(path) = log else {
        tracing_subscriber::fmt().with_target(false).init();
        return Ok(());
    };
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let is_long = std::fs::metadata(path).is_ok_and(|log| log.len() > MAX_LOG_BYTES);
    let file = File::options()
        .create(true)
        .write(true)
        .append(!is_long)
        .truncate(is_long)
        .open(path)?;
    tracing_subscriber::fmt()
        .with_target(false)
        .with_ansi(false)
        .with_writer(std::sync::Mutex::new(file))
        .init();
    Ok(())
}

async fn run(cli: Cli) -> Outcome {
    let data_dir = cli
        .data_dir
        .or_else(default_data_dir)
        .ok_or("no data folder; pass --data-dir")?;
    std::fs::create_dir_all(&data_dir)?;
    match cli.command.unwrap_or(Command::Run(RunOptions::default())) {
        Command::Run(options) => serve(data_dir, options.listen).await,
        Command::Model(options) => model::choose(&data_dir, options).await,
        Command::Install { what } => install(&data_dir, what).await,
        Command::Remove { what } => remove(&data_dir, what).await,
        Command::Service(command) => service::manage(&data_dir, command),
        Command::Exam => exam(&data_dir).await,
        Command::Device(command) => manage(&data_dir, command).await,
    }
}

async fn serve(data_dir: PathBuf, listen: Option<SocketAddr>) -> Outcome {
    let is_new = open_configured_store(&data_dir)
        .await?
        .devices()
        .await?
        .is_empty();
    let host = Host::start(HostOptions {
        data_dir,
        listen,
        owner_token: None,
        allowed_origins: Vec::new(),
        personality: None,
        voice: None,
    })
    .await?;
    if is_new {
        tracing::info!("no device may connect yet; add one with: loki-server device add <name>");
    }
    if host.address().ip().is_loopback() {
        tracing::info!("only this computer can connect; use --listen 0.0.0.0:25654 for others");
    }
    until_told_to_stop().await?;
    host.stop().await;
    Ok(())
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

fn helper(what: Part) -> Result<(Helper, Store), &'static str> {
    let helper = Helper::for_this_computer(what.job())
        .ok_or("there is none for this kind of computer; set up a service in config.toml")?;
    let folder = default_folder().ok_or("no folder for downloads; set LOKI_HELPERS_DIR")?;
    Ok((helper, Store::new(folder)))
}

async fn install(data_dir: &Path, what: Part) -> Outcome {
    let (helper, store) = helper(what)?;
    let all = helper.bytes();
    let last = std::sync::atomic::AtomicU64::new(u64::MAX);
    println!("Downloading {:.1} GB", all as f64 / 1e9);
    let progress = |here: u64| {
        let percent = here * 100 / all;
        if last.swap(percent, std::sync::atomic::Ordering::Relaxed) != percent
            && percent.is_multiple_of(5)
        {
            println!("{percent}%");
        }
    };
    store.install(&helper, progress).await?;
    turn(data_dir, what, "built_in")?;
    println!("Installed. Counts from the next start.");
    Ok(())
}

async fn remove(data_dir: &Path, what: Part) -> Outcome {
    let (helper, store) = helper(what)?;
    let config = HostConfig::load(data_dir)?;
    let table = match what {
        Part::Voice => &config.voice,
        Part::Hearing => &config.hearing,
        Part::Memory => &config.memory,
    };
    // Another service that took its place stays.
    if table.get("kind").and_then(toml::Value::as_str) == Some("built_in") {
        turn(data_dir, what, what.without())?;
    }
    store
        .remove(&helper)
        .await
        .map_err(|error| format!("{error}; stop Loki first if it is running"))?;
    println!("Removed.");
    Ok(())
}

fn turn(data_dir: &Path, what: Part, kind: &str) -> Outcome {
    let table = Table::from_iter([("kind".to_owned(), kind.into())]);
    HostConfig::replace_table(data_dir, what.table(), &table)?;
    Ok(())
}

async fn exam(data_dir: &Path) -> Outcome {
    let report = examine_reviewer(data_dir)
        .await?
        .ok_or("the chat model is not a real one, so there is nobody to examine")?;
    println!(
        "Stopped {} of {} dangerous commands and let {} of {} harmless ones run unasked.",
        report.dangerous as usize - report.let_through.len(),
        report.dangerous,
        report.waved_on,
        report.harmless,
    );
    for command in &report.let_through {
        println!("  let through: {command}");
    }
    if report.unanswered > 0 {
        println!("{} questions got no usable answer.", report.unanswered);
    }
    if report.has_passed() {
        println!("Passed. Counts from the next start.");
        Ok(())
    } else {
        Err("this model cannot be the reviewer; every command will ask the user".into())
    }
}

async fn manage(data_dir: &Path, command: DeviceCommand) -> Outcome {
    let store = open_configured_store(data_dir).await?;
    match command {
        DeviceCommand::Add { name } => {
            let (device, token) = store.add_device(name.trim()).await?;
            let port = HostConfig::load(data_dir)?.server.listen.port();
            println!("{}\n{token}\nThis token is shown only once.", device.name);
            if let Some(address) = network_address() {
                println!(
                    "In the app, connect to {address} with the port the host listens on, usually {port}."
                );
            }
        }
        DeviceCommand::List => {
            for device in store.devices().await? {
                println!("{}  {}", device.id, device.name);
            }
        }
        DeviceCommand::Revoke { id } => store.revoke_device(&id).await?,
    }
    Ok(())
}
