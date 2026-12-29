//! The host without a window, for a computer that stays on.

mod device;
mod forms;
mod model;
mod parts;
mod remote;
mod serve;
mod service;
mod setup;
mod update;

use std::{
    fs::File,
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{Parser, Subcommand};
use loki_server::{HostConfig, default_data_dir, examine_reviewer, get_setting, set_setting};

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
    /// Go through the settings in a menu.
    Setup(setup::SetupOptions),
    /// Run the host (the default, after the menu when there is no config yet).
    Run(serve::RunOptions),
    /// Say whether the host runs, where, and what is turned on.
    Status,
    /// Have the running host start anew with the present config.
    Restart,
    /// End the running host.
    Stop,
    /// Read or change single settings, for scripts.
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Choose the chat model, or list what a service offers.
    Model(model::ModelOptions),
    /// Download the hearing or the memory and turn it on.
    Install { what: parts::Part },
    /// 下載並驗證 0.3.x 獨立 Server 的 Windows x64 ZIP，不會安裝或重啟服務。
    Update(update::UpdateOptions),
    /// Turn it off again and delete its files.
    Remove { what: parts::Part },
    /// Start Loki with this computer. Windows only, as an administrator.
    #[command(subcommand)]
    Service(service::ServiceCommand),
    /// Tests whether the configured model can review commands. Takes minutes.
    Exam,
    /// Manage the devices that may connect.
    #[command(subcommand)]
    Device(device::DeviceCommand),
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Print one setting such as hearing.kind, one table, or everything.
    Get { setting: Option<String> },
    /// Change one setting, unless the host could not start with it. A whole
    /// table goes in one go: search "{ kind = 'searxng', base_url = 'http://...' }"
    Set { setting: String, value: String },
}

type Outcome = Result<(), Box<dyn std::error::Error>>;

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    // Nobody sees the terminal of a host that writes a log.
    let has_log = log_of(&cli).is_some();
    let outcome = match start_log(log_of(&cli)) {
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

fn log_of(cli: &Cli) -> Option<&Path> {
    match &cli.command {
        Some(Command::Run(options)) => options.log.as_deref(),
        _ => None,
    }
}

fn start_log(log: Option<&Path>) -> Outcome {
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
    // 單獨下載更新時不需要查找或建立主機的資料目錄。
    let data_dir = || -> Result<PathBuf, Box<dyn std::error::Error>> {
        let dir = cli
            .data_dir
            .or_else(default_data_dir)
            .ok_or("no data folder; pass --data-dir")?;
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    };
    let Some(command) = cli.command else {
        return welcome(data_dir()?).await;
    };
    match command {
        Command::Update(options) => update::run(options).await,
        Command::Setup(options) => setup::open(&data_dir()?, options).await,
        Command::Run(options) => serve::serve(data_dir()?, options.listen).await,
        Command::Status => remote::status(&data_dir()?).await,
        Command::Restart => remote::restart(&data_dir()?),
        Command::Stop => remote::stop(&data_dir()?),
        Command::Config(command) => configure(&data_dir()?, command),
        Command::Model(options) => model::choose(&data_dir()?, options).await,
        Command::Install { what } => parts::install(&data_dir()?, what).await,
        Command::Remove { what } => parts::remove(&data_dir()?, what).await,
        Command::Service(command) => service::manage(&data_dir()?, command),
        Command::Exam => exam(&data_dir()?).await,
        Command::Device(command) => device::manage(&data_dir()?, command).await,
    }
}

/// Somebody who only typed the name of the program, or double-clicked it. A
/// folder without a config is set up first, if there is anybody to ask.
async fn welcome(data_dir: PathBuf) -> Outcome {
    let is_new = !HostConfig::path(&data_dir).exists();
    if is_new && setup::has_terminal() && !setup::welcome(&data_dir).await? {
        return Ok(());
    }
    // As if "run" had been typed, environment included.
    let listen = serve::RunOptions::from_environment().listen;
    serve::serve(data_dir, listen).await
}

fn configure(data_dir: &Path, command: ConfigCommand) -> Outcome {
    match command {
        ConfigCommand::Get { setting } => {
            println!("{}", get_setting(data_dir, setting.as_deref())?.trim_end());
        }
        ConfigCommand::Set { setting, value } => {
            set_setting(data_dir, &setting, &value)?;
            for part in parts::missing(data_dir)? {
                println!("Not downloaded yet: loki-server install {part}");
            }
            println!("Saved. {}", remote::when_it_counts(data_dir));
        }
    }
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
        println!("Passed. {}", remote::when_it_counts(data_dir));
        Ok(())
    } else {
        Err("this model cannot be the reviewer; every command will ask the user".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_and_run_keep_their_host_options() {
        let device =
            Cli::try_parse_from(["loki-server", "--data-dir", "data", "device", "add", "平板"])
                .unwrap();
        assert!(matches!(
            device.command,
            Some(Command::Device(device::DeviceCommand::Add { name })) if name == "平板"
        ));

        let run = Cli::try_parse_from([
            "loki-server",
            "--data-dir",
            "data",
            "run",
            "--log",
            "server.log",
            "--listen",
            "127.0.0.1:25654",
        ])
        .unwrap();
        assert_eq!(run.data_dir.as_deref(), Some(Path::new("data")));
        assert_eq!(log_of(&run), Some(Path::new("server.log")));
        let Some(Command::Run(options)) = run.command else {
            panic!("預期為 run 指令");
        };
        assert_eq!(options.listen, Some("127.0.0.1:25654".parse().unwrap()));
    }
}
