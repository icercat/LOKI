//! The host without a window, for a computer that stays on.

use std::{path::PathBuf, process::ExitCode};

use clap::{Parser, Subcommand};
use loki_server::{Host, HostOptions, default_data_dir, examine_reviewer, open_configured_store};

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
    Run,
    /// Tests whether the configured model can review commands. Takes minutes.
    Exam,
    /// Manage the devices that may connect.
    #[command(subcommand)]
    Device(DeviceCommand),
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
    tracing_subscriber::fmt().with_target(false).init();
    match run(Cli::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("loki-server: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Outcome {
    let data_dir = cli
        .data_dir
        .or_else(default_data_dir)
        .ok_or("no data folder; pass --data-dir")?;
    match cli.command.unwrap_or(Command::Run) {
        Command::Run => serve(data_dir).await,
        Command::Exam => exam(&data_dir).await,
        Command::Device(command) => manage(&data_dir, command).await,
    }
}

async fn serve(data_dir: PathBuf) -> Outcome {
    let host = Host::start(HostOptions {
        data_dir,
        listen: None,
        owner_token: None,
        allowed_origins: Vec::new(),
        personality: None,
        voice: None,
    })
    .await?;
    tokio::signal::ctrl_c().await?;
    host.stop().await;
    Ok(())
}

async fn exam(data_dir: &std::path::Path) -> Outcome {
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

async fn manage(data_dir: &std::path::Path, command: DeviceCommand) -> Outcome {
    std::fs::create_dir_all(data_dir)?;
    let store = open_configured_store(data_dir).await?;
    match command {
        DeviceCommand::Add { name } => {
            let (device, token) = store.add_device(name.trim()).await?;
            println!("{}\n{token}\nThis token is shown only once.", device.name);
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
