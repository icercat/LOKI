//! The parts of Windows that start Loki: a task, a firewall rule and the
//! programs that run when somebody signs in.

use std::{
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use loki_server::{
    Action, HostConfig, OnlyOne, Presence, TRAY_LOCK_FILE, ask, ask_tray_to_close,
    default_data_dir, presence, set_setting,
};

use super::{firewall_rules, sign_in_command, task};

const NAME: &str = "Loki host";
const SERVER: &str = "loki-server.exe";
const TRAY: &str = "loki-tray.exe";
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "Loki";

const STARTING: Duration = Duration::from_secs(30);
const STOPPING: Duration = Duration::from_secs(30);
const ENDING: Duration = Duration::from_secs(5);

type Failure = Box<dyn std::error::Error>;

pub struct Installed {
    pub listen: SocketAddr,
    /// Whether there was a tray program to go with it.
    pub has_icon: bool,
}

fn in_system(program: &str) -> PathBuf {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    Path::new(&root).join("System32").join(program)
}

/// The tools of Windows, not whatever has the same name nearby.
fn system<T: AsRef<std::ffi::OsStr>>(program: &str, arguments: &[T]) -> Result<(), String> {
    let output = Command::new(in_system(program))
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

pub fn is_administrator() -> bool {
    system("net.exe", &["session"]).is_ok()
}

pub fn is_installed() -> bool {
    system("schtasks.exe", &["/Query", "/TN", NAME]).is_ok()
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

/// Politely first, so that a reply on its way is kept.
fn end_host(data_dir: &Path) {
    if matches!(presence(data_dir), Presence::Server(_))
        && let Ok(ticket) = ask(data_dir, Action::Stop)
    {
        let _ = ticket.wait(data_dir, STOPPING);
    }
    // Neither is a problem when there is no such task.
    let _ = system("schtasks.exe", &["/End", "/TN", NAME]);
}

fn end_tray(data_dir: &Path) {
    let lock = data_dir.join(TRAY_LOCK_FILE);
    if !OnlyOne::is_taken(&lock) || ask_tray_to_close(data_dir).is_err() {
        return;
    }
    let begun = Instant::now();
    while OnlyOne::is_taken(&lock) && begun.elapsed() < ENDING {
        std::thread::sleep(Duration::from_millis(200));
    }
}

pub fn install(data_dir: &Path, listen: Option<SocketAddr>) -> Result<Installed, Failure> {
    let data_dir = std::path::absolute(data_dir)?;
    let folder = folder()?;
    std::fs::create_dir_all(&folder)?;
    if let Some(listen) = listen {
        set_setting(&data_dir, "server.listen", &listen.to_string())?;
    }
    let listen = HostConfig::load(&data_dir)?.server.listen;

    end_tray(&data_dir);
    end_host(&data_dir);
    let here = std::env::current_exe()?;
    let program = folder.join(SERVER);
    copy(&here, &program)?;
    check_free(&data_dir, listen.port())?;
    make_task(&folder, &program, &data_dir)?;
    open_firewall(&program, listen.port())?;
    system("schtasks.exe", &["/Run", "/TN", NAME])?;
    wait_until_it_serves(&data_dir)
        .map_err(|error| format!("{error}; see {}", data_dir.join("server.log").display()))?;
    let has_icon = install_tray(&here, &folder, &data_dir)?;
    Ok(Installed { listen, has_icon })
}

fn make_task(folder: &Path, program: &Path, data_dir: &Path) -> Result<(), Failure> {
    let xml = folder.join("task.xml");
    let text = task(&user()?, program, data_dir);
    let bytes: Vec<u8> = std::iter::once(0xFEFF)
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    std::fs::write(&xml, bytes)?;
    let path = xml.display().to_string();
    let made = system(
        "schtasks.exe",
        &["/Create", "/F", "/TN", NAME, "/XML", &path],
    );
    std::fs::remove_file(&xml)?;
    Ok(made?)
}

/// Also when only this computer may connect: then nothing listens for others,
/// and letting them in later takes no administrator.
fn open_firewall(program: &Path, port: u16) -> Result<(), String> {
    close_firewall();
    for rule in firewall_rules(NAME, program, port) {
        system("netsh.exe", &rule)?;
    }
    Ok(())
}

/// Takes away every rule of this name.
fn close_firewall() {
    let name = format!("name={NAME}");
    let _ = system(
        "netsh.exe",
        &["advfirewall", "firewall", "delete", "rule", &name],
    );
}

/// `false` when there is no tray program beside this one.
fn install_tray(here: &Path, folder: &Path, data_dir: &Path) -> Result<bool, Failure> {
    let from = here.with_file_name(TRAY);
    if !from.is_file() {
        return Ok(false);
    }
    let tray = folder.join(TRAY);
    copy(&from, &tray)?;
    let usual = default_data_dir();
    let command = sign_in_command(&tray, data_dir, usual.as_deref());
    system(
        "reg.exe",
        &[
            "add", RUN_KEY, "/v", RUN_NAME, "/t", "REG_SZ", "/d", &command, "/f",
        ],
    )?;
    // Through the desktop, which does not hand on the rights of an
    // administrator, but no arguments either.
    if usual.as_deref() == Some(data_dir) {
        let explorer = in_system("").with_file_name("explorer.exe");
        let _ = Command::new(explorer).arg(&tray).spawn();
    }
    Ok(true)
}

/// A program that is just ending holds on to its file for a moment.
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if to.exists() && std::fs::canonicalize(from)? == std::fs::canonicalize(to)? {
        return Ok(());
    }
    let begun = Instant::now();
    loop {
        match std::fs::copy(from, to) {
            Err(_) if begun.elapsed() < ENDING => {
                std::thread::sleep(Duration::from_millis(200));
            }
            other => return other.map(|_| ()),
        }
    }
}

/// With another host in the way, the new one would end at once and the other
/// one would answer in its place.
fn check_free(data_dir: &Path, port: u16) -> Result<(), String> {
    let begun = Instant::now();
    loop {
        let is_taken = TcpStream::connect(("127.0.0.1", port)).is_ok();
        let is_used = !matches!(presence(data_dir), Presence::Nobody { .. });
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

fn wait_until_it_serves(data_dir: &Path) -> Result<(), String> {
    let begun = Instant::now();
    while begun.elapsed() < STARTING {
        if matches!(presence(data_dir), Presence::Server(state) if state.address.is_some()) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Err("it was set up but does not start".into())
}

/// Returns the files that could not be deleted, for example because one of
/// them runs this.
pub fn uninstall(data_dir: &Path) -> Result<Vec<PathBuf>, Failure> {
    let data_dir = std::path::absolute(data_dir)?;
    end_tray(&data_dir);
    end_host(&data_dir);
    let _ = system("reg.exe", &["delete", RUN_KEY, "/v", RUN_NAME, "/f"]);
    close_firewall();
    system("schtasks.exe", &["/Delete", "/F", "/TN", NAME])?;
    let folder = folder()?;
    let is_left = |path: &PathBuf| path.exists() && delete(path).is_err();
    Ok([folder.join(SERVER), folder.join(TRAY)]
        .into_iter()
        .filter(is_left)
        .collect())
}

fn delete(path: &Path) -> std::io::Result<()> {
    let begun = Instant::now();
    loop {
        match std::fs::remove_file(path) {
            Err(_) if begun.elapsed() < Duration::from_secs(2) => {
                std::thread::sleep(Duration::from_millis(200));
            }
            other => return other,
        }
    }
}
