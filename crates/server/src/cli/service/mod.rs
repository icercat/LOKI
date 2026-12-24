//! Starts the host with Windows, before anybody signs in.
//!
//! A scheduled task and not a Windows service: it runs as the person who set it
//! up, so it has their data folder and no more rights than they have.

#[cfg(windows)]
mod windows;

use std::{net::SocketAddr, path::Path};

#[cfg(windows)]
pub use windows::{install, is_administrator, is_installed, uninstall};

use crate::Outcome;

#[derive(clap::Subcommand)]
pub enum ServiceCommand {
    /// Copy Loki to a fixed place, start it now and with every start of
    /// Windows, and show its icon in the taskbar after signing in.
    Install {
        /// Written to the config file: 0.0.0.0:25654 lets devices on private
        /// networks in, 127.0.0.1:25654 nobody. Stays as it is when missing.
        #[arg(long)]
        listen: Option<SocketAddr>,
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
pub fn manage(data_dir: &Path, command: ServiceCommand) -> Outcome {
    if !is_administrator() {
        return Err("open the terminal as an administrator and try again".into());
    }
    match command {
        ServiceCommand::Install { listen } => {
            let done = install(data_dir, listen)?;
            println!("Loki runs now and starts with Windows, on {}.", done.listen);
            if done.listen.ip().is_loopback() {
                println!("Only this computer can connect; loki-server setup lets others in.");
            }
            if done.has_icon {
                println!("Its icon is in the taskbar, now or after you sign in again.");
            }
            println!("Add a device with: loki-server device add <name>");
            println!("The app on this computer connects to it like any other device,");
            println!("unless it has a data folder of its own.");
        }
        ServiceCommand::Uninstall => {
            for left in uninstall(data_dir)? {
                println!("Delete it yourself: {}", left.display());
            }
            println!("Loki no longer starts with Windows. Conversations and settings stay.");
        }
    }
    Ok(())
}

/// A path as Windows programs read it from their command line, where a
/// backslash before the closing quote would make it part of the path.
#[cfg(any(windows, test))]
fn quoted(path: &Path) -> String {
    let path = path.display().to_string();
    let ending = path.len() - path.trim_end_matches('\\').len();
    format!("\"{path}{}\"", "\\".repeat(ending))
}

/// What Windows runs when the person signs in. The usual data folder is left
/// out, because Windows ignores entries of more than 260 characters.
#[cfg(any(windows, test))]
fn sign_in_command(tray: &Path, data_dir: &Path, usual: Option<&Path>) -> String {
    let folder = match usual == Some(data_dir) {
        true => String::new(),
        false => format!(" --data-dir {}", quoted(data_dir)),
    };
    format!("{} --at-sign-in{folder}", quoted(tray))
}

/// Rules of the firewall, for networks that Windows knows to be private. The
/// second is for the question that other devices find this host with.
#[cfg(any(windows, test))]
fn firewall_rules(name: &str, program: &Path, port: u16) -> [Vec<String>; 2] {
    ["TCP", "UDP"].map(|protocol| {
        [
            "advfirewall",
            "firewall",
            "add",
            "rule",
            &format!("name={name}"),
            "dir=in",
            "action=allow",
            &format!("protocol={protocol}"),
            "profile=private",
            &format!("localport={port}"),
            &format!("program={}", program.display()),
        ]
        .map(str::to_owned)
        .to_vec()
    })
}

/// What Task Scheduler is told. The address stays in the config file, where
/// the settings can change it.
#[cfg(any(windows, test))]
fn task(user: &str, program: &Path, data_dir: &Path) -> String {
    let text = |value: &str| {
        value
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let arguments = format!(
        "--data-dir {} run --log {}",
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
        );
        assert!(task.contains(r"<UserId>PC\A&amp;B</UserId>"));
        assert!(task.contains("--data-dir &quot;data &amp; more&quot; run --log"));
    }

    #[test]
    fn signing_in_names_only_an_unusual_folder() {
        let (tray, data) = (Path::new(r"C:\a b\loki-tray.exe"), Path::new(r"D:\"));
        let command = sign_in_command(tray, data, Some(data));
        assert_eq!(command, r#""C:\a b\loki-tray.exe" --at-sign-in"#);
        assert!(sign_in_command(tray, data, None).ends_with(r#" --data-dir "D:\\""#));
    }

    #[test]
    fn both_ways_in_are_for_private_networks_only() {
        let rules = firewall_rules("Loki host", Path::new("loki-server.exe"), 7);
        for (rule, protocol) in rules.iter().zip(["protocol=TCP", "protocol=UDP"]) {
            for part in [protocol, "profile=private", "localport=7", "dir=in"] {
                assert!(rule.iter().any(|given| given == part), "{part}");
            }
        }
    }
}
