//! Starts the host with Windows, before anybody signs in.
//!
//! A scheduled task and not a Windows service: it runs as the person who set it
//! up, so it has their data folder and no more rights than they have.

use std::{net::SocketAddr, path::Path};

#[cfg(not(windows))]
use crate::Outcome;

#[derive(clap::Subcommand)]
pub enum ServiceCommand {
    /// Copy Loki to a fixed place, start it now and with every start of Windows.
    Install {
        /// 0.0.0.0:25654 lets devices on private networks in, 127.0.0.1:25654 nobody.
        #[arg(long, default_value = "0.0.0.0:25654")]
        listen: SocketAddr,
    },
    /// Stop it and undo all of that. Conversations and settings stay.
    Uninstall,
}

#[cfg(not(windows))]
pub fn manage(_data_dir: &Path, command: ServiceCommand) -> Outcome {
    match command {
        ServiceCommand::Install { .. } | ServiceCommand::Uninstall => Err(
            "only on Windows; elsewhere use the Docker image or your own service manager".into(),
        ),
    }
}

#[cfg(windows)]
pub use windows::manage;

/// A path as Windows programs read it from their command line, where a
/// backslash before the closing quote would make it part of the path.
#[cfg(any(windows, test))]
fn quoted(path: &Path) -> String {
    let path = path.display().to_string();
    let ending = path.len() - path.trim_end_matches('\\').len();
    format!("\"{path}{}\"", "\\".repeat(ending))
}

/// What Task Scheduler is told.
#[cfg(any(windows, test))]
fn task(user: &str, program: &Path, data_dir: &Path, listen: SocketAddr) -> String {
    let text = |value: &str| {
        value
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let arguments = format!(
        "--data-dir {} run --listen {listen} --log {}",
        quoted(data_dir),
        quoted(&data_dir.join("server.log")),
    );
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Loki host</Description></RegistrationInfo>
  <Triggers><BootTrigger><Enabled>true</Enabled></BootTrigger></Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>S4U</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
    <RestartOnFailure><Interval>PT1M</Interval><Count>999</Count></RestartOnFailure>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{program}</Command>
      <Arguments>{arguments}</Arguments>
    </Exec>
  </Actions>
</Task>
"#,
        user = text(user),
        program = text(&program.display().to_string()),
        arguments = text(&arguments),
    )
}

#[cfg(windows)]
mod windows {
    use std::{
        net::{SocketAddr, TcpStream},
        path::{Path, PathBuf},
        process::Command,
        time::{Duration, Instant},
    };

    use loki_server::is_in_use;

    use super::{ServiceCommand, task};
    use crate::Outcome;

    const NAME: &str = "Loki host";
    const STARTING: Duration = Duration::from_secs(30);
    const ENDING: Duration = Duration::from_secs(5);

    pub fn manage(data_dir: &Path, command: ServiceCommand) -> Outcome {
        match command {
            ServiceCommand::Install { listen } => install(data_dir, listen),
            ServiceCommand::Uninstall => uninstall(),
        }
    }

    /// The tools of Windows, not whatever has the same name nearby.
    fn system(program: &str, arguments: &[&str]) -> Result<(), String> {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let path = Path::new(&root).join("System32").join(program);
        let output = Command::new(path)
            .args(arguments)
            .output()
            .map_err(|error| format!("{program}: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        let said = [output.stderr, output.stdout].concat();
        Err(format!(
            "{program}: {}",
            String::from_utf8_lossy(&said).trim()
        ))
    }

    fn folder() -> Result<PathBuf, &'static str> {
        let programs = dirs::data_local_dir().ok_or("no folder for programs")?;
        Ok(programs.join("Programs").join("Loki Server"))
    }

    fn user() -> Result<String, std::env::VarError> {
        Ok(format!(
            r"{}\{}",
            std::env::var("USERDOMAIN")?,
            std::env::var("USERNAME")?
        ))
    }

    fn end_task() {
        // Neither is a problem when there is no such task.
        let _ = system("schtasks.exe", &["/End", "/TN", NAME]);
    }

    fn install(data_dir: &Path, listen: SocketAddr) -> Outcome {
        system("net.exe", &["session"])
            .map_err(|_| "open the terminal as an administrator and try again")?;
        let data_dir = std::path::absolute(data_dir)?;
        let folder = folder()?;
        let program = folder.join("loki-server.exe");
        std::fs::create_dir_all(&folder)?;
        end_task();
        copy(&std::env::current_exe()?, &program)?;
        check_free(&data_dir, listen.port())?;

        let xml = folder.join("task.xml");
        let text = task(&user()?, &program, &data_dir, listen);
        let bytes: Vec<u8> = std::iter::once(0xFEFF)
            .chain(text.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        std::fs::write(&xml, bytes)?;
        let made = system(
            "schtasks.exe",
            &[
                "/Create",
                "/F",
                "/TN",
                NAME,
                "/XML",
                &xml.display().to_string(),
            ],
        );
        std::fs::remove_file(&xml)?;
        made?;

        let _ = system(
            "netsh.exe",
            &["advfirewall", "firewall", "delete", "rule", &rule()],
        );
        if !listen.ip().is_loopback() {
            open_firewall(&program, listen.port())?;
        }
        system("schtasks.exe", &["/Run", "/TN", NAME])?;
        wait_until_it_answers(listen.port())
            .map_err(|error| format!("{error}; see {}", data_dir.join("server.log").display()))?;
        println!(
            "Loki runs now and starts with Windows, on port {}.",
            listen.port()
        );
        println!("Add a device with: loki-server device add <name>");
        println!("The app on this computer connects to it like any other device,");
        println!("unless it has a data folder of its own.");
        Ok(())
    }

    fn rule() -> String {
        format!("name={NAME}")
    }

    /// Only networks that Windows knows to be private.
    fn open_firewall(program: &Path, port: u16) -> Result<(), String> {
        system(
            "netsh.exe",
            &[
                "advfirewall",
                "firewall",
                "add",
                "rule",
                &rule(),
                "dir=in",
                "action=allow",
                "protocol=TCP",
                "profile=private",
                &format!("localport={port}"),
                &format!("program={}", program.display()),
            ],
        )
    }

    /// A program that is just ending holds on to its file for a moment.
    fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
        if to.exists() && std::fs::canonicalize(from)? == std::fs::canonicalize(to)? {
            return Ok(());
        }
        let begun = Instant::now();
        loop {
            match std::fs::copy(from, to) {
                Err(_) if begun.elapsed() < Duration::from_secs(5) => {
                    std::thread::sleep(Duration::from_millis(200));
                }
                other => return other.map(|_| ()),
            }
        }
    }

    /// With another host in the way, the new one would end at once and the
    /// other one would answer in its place.
    fn check_free(data_dir: &Path, port: u16) -> Result<(), String> {
        let begun = Instant::now();
        loop {
            let is_taken = TcpStream::connect(("127.0.0.1", port)).is_ok();
            let is_used = is_in_use(data_dir);
            if !is_taken && !is_used {
                return Ok(());
            }
            if begun.elapsed() > ENDING {
                return Err(match is_used {
                    true => format!("close the Loki that uses {} first", data_dir.display()),
                    false => format!("another program uses port {port}; choose one with --listen"),
                });
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn wait_until_it_answers(port: u16) -> Result<(), String> {
        let begun = Instant::now();
        while begun.elapsed() < STARTING {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        Err("it was set up but does not answer".into())
    }

    fn uninstall() -> Outcome {
        system("net.exe", &["session"])
            .map_err(|_| "open the terminal as an administrator and try again")?;
        end_task();
        system("schtasks.exe", &["/Delete", "/F", "/TN", NAME])?;
        let _ = system(
            "netsh.exe",
            &["advfirewall", "firewall", "delete", "rule", &rule()],
        );
        let program = folder()?.join("loki-server.exe");
        if let Err(error) = std::fs::remove_file(&program) {
            println!("Delete {} yourself: {error}", program.display());
        }
        println!("Loki no longer starts with Windows. Conversations and settings stay.");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_root_of_a_drive_stays_one_argument() {
        assert_eq!(quoted(Path::new(r"D:\")), r#""D:\\""#);
        assert_eq!(quoted(Path::new(r"D:\a b")), r#""D:\a b""#);
    }

    #[test]
    fn names_with_special_letters_do_not_break_the_task() {
        let task = task(
            r"PC\A&B",
            Path::new(r"C:\a b\loki-server.exe"),
            Path::new("data & more"),
            "0.0.0.0:25654".parse().unwrap(),
        );
        assert!(task.contains(r"<UserId>PC\A&amp;B</UserId>"));
        assert!(task.contains("--data-dir &quot;data &amp; more&quot; run --listen 0.0.0.0:25654"));
    }
}
