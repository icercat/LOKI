//! The icon itself: it looks every second how the host is, and asks for what
//! is picked in the menu.

use std::{
    ffi::OsStr,
    io::Cursor,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, ExitCode, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

use clap::Parser;
use loki_server::{
    Action, HostConfig, OnlyOne, Presence, TRAY_LOCK_FILE, Ticket, ask, default_data_dir,
    is_tray_to_close, network_address, presence,
};
use tao::{
    event::Event,
    event_loop::{ControlFlow, EventLoop, EventLoopBuilder},
};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

use crate::view::{Choice, View, Waiting, arguments, greyed, view, wants_start};

const PICTURE: &[u8] = include_bytes!("../../../../apps/desktop/src-tauri/icons/32x32.png");
const LOOK_AGAIN: Duration = Duration::from_secs(1);
/// Longer than any host needs to stop and start.
const PATIENCE: Duration = Duration::from_secs(60);
const CREATE_NEW_CONSOLE: u32 = 0x10;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Parser)]
#[command(version, about = "Loki's icon in the taskbar")]
struct Cli {
    /// The one that the host uses.
    #[arg(long, env = "LOKI_DATA_DIR")]
    data_dir: Option<PathBuf>,
    /// Windows starts this and may be about to start the host as well.
    #[arg(long, hide = true)]
    at_sign_in: bool,
}

pub fn main() -> ExitCode {
    let cli = Cli::parse();
    // There is no window to say anything in.
    let Some(data_dir) = cli
        .data_dir
        .or_else(default_data_dir)
        .and_then(|folder| std::path::absolute(folder).ok())
    else {
        return ExitCode::FAILURE;
    };
    if std::fs::create_dir_all(&data_dir).is_err() {
        return ExitCode::FAILURE;
    }
    let only = match OnlyOne::take(&data_dir.join(TRAY_LOCK_FILE)) {
        Ok(Some(only)) => only,
        Ok(None) => return open_again(&data_dir),
        Err(_) => return ExitCode::FAILURE,
    };
    // Whoever asked meant the one before.
    is_tray_to_close(&data_dir);
    run(Tray::new(data_dir, cli.at_sign_in, only))
}

/// Somebody opened it although the icon is there, so they want Loki to run.
fn open_again(data_dir: &Path) -> ExitCode {
    let is_needed = matches!(presence(data_dir), Presence::Nobody { .. });
    match is_needed.then(|| start_server(data_dir, Choice::Start)) {
        Some(Err(_)) => ExitCode::FAILURE,
        _ => ExitCode::SUCCESS,
    }
}

fn run(mut tray: Tray) -> ! {
    let events: EventLoop<Choice> = EventLoopBuilder::with_user_event().build();
    let proxy = events.create_proxy();
    let choices = tray.lines.choices();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let choice = choices.iter().find(|(id, _)| *id == event.id);
        if let Some((_, choice)) = choice {
            // It only fails when the program is ending.
            let _ = proxy.send_event(*choice);
        }
    })));
    let mut next = Instant::now();
    events.run(move |event, _, flow| {
        let is_done = match event {
            Event::UserEvent(choice) => tray.act(choice),
            // Every move of the mouse wakes it too.
            Event::NewEvents(_) if Instant::now() >= next => {
                next = Instant::now() + LOOK_AGAIN;
                tray.look()
            }
            Event::NewEvents(_) => false,
            _ => return,
        };
        *flow = match is_done {
            true => ControlFlow::Exit,
            false => ControlFlow::WaitUntil(next),
        };
    })
}

struct Lines {
    status: MenuItem,
    setup: MenuItem,
    device: MenuItem,
    folder: MenuItem,
    start: MenuItem,
    stop: MenuItem,
    close: MenuItem,
}

impl Lines {
    fn new() -> Self {
        let line = |text: &str| MenuItem::new(text, true, None);
        Self {
            status: MenuItem::new("Loki", false, None),
            setup: line("設定…"),
            device: line("新增裝置…"),
            folder: line("開啟資料夾"),
            start: line("啟動"),
            stop: line("停止"),
            close: line("關閉圖示"),
        }
    }

    fn menu(&self) -> tray_icon::menu::Result<Menu> {
        let between = PredefinedMenuItem::separator;
        Menu::with_items(&[
            &self.status,
            &between(),
            &self.setup,
            &self.device,
            &self.folder,
            &between(),
            &self.start,
            &self.stop,
            &between(),
            &self.close,
        ])
    }

    /// The line that starts also restarts; which of the two is known when it
    /// is picked.
    fn choices(&self) -> [(tray_icon::menu::MenuId, Choice); 6] {
        [
            (&self.setup, Choice::Setup),
            (&self.device, Choice::AddDevice),
            (&self.folder, Choice::OpenFolder),
            (&self.start, Choice::Start),
            (&self.stop, Choice::Stop),
            (&self.close, Choice::Close),
        ]
        .map(|(line, choice)| (line.id().clone(), choice))
    }
}

/// Asked for, but not done yet.
enum Pending {
    Start {
        host: Child,
        since: Instant,
    },
    Request {
        ticket: Ticket,
        action: Action,
        since: Instant,
    },
}

struct Tray {
    data_dir: PathBuf,
    lines: Lines,
    icon: Option<TrayIcon>,
    shown: Option<View>,
    pending: Option<Pending>,
    /// Why something could not be opened.
    trouble: Option<&'static str>,
    opened: Instant,
    is_at_sign_in: bool,
    /// Whether it is settled that this program starts the host, or does not.
    is_decided: bool,
    /// Open since the first start of all, before there is a host.
    first_setup: Option<Child>,
    _only: OnlyOne,
}

impl Tray {
    fn new(data_dir: PathBuf, is_at_sign_in: bool, only: OnlyOne) -> Self {
        let is_new = !HostConfig::path(&data_dir).exists() && !is_at_sign_in;
        let first_setup = is_new
            .then(|| start_server(&data_dir, Choice::Setup).ok())
            .flatten();
        Self {
            data_dir,
            lines: Lines::new(),
            icon: None,
            shown: None,
            pending: None,
            trouble: None,
            opened: Instant::now(),
            is_at_sign_in,
            is_decided: false,
            first_setup,
            _only: only,
        }
    }

    /// Returns whether the icon should go.
    fn look(&mut self) -> bool {
        if is_tray_to_close(&self.data_dir) {
            self.icon = None;
            return true;
        }
        let presence = presence(&self.data_dir);
        if self.is_settled(&presence) {
            self.pending = None;
        }
        self.decide(&presence);
        self.show(&presence);
        false
    }

    /// Starts the host once after this program began, if nobody else did.
    /// Whoever stops it later wants it to stay stopped.
    fn decide(&mut self, presence: &Presence) {
        if let Some(setup) = &mut self.first_setup {
            if matches!(setup.try_wait(), Ok(None)) {
                return;
            }
            self.first_setup = None;
        }
        if self.is_decided {
            return;
        }
        if wants_start(presence, self.is_at_sign_in, self.opened.elapsed()) {
            self.start();
        }
        self.is_decided = self.pending.is_some()
            || self.trouble.is_some()
            || !matches!(presence, Presence::Nobody { .. });
    }

    fn is_settled(&mut self, presence: &Presence) -> bool {
        match &mut self.pending {
            None => false,
            Some(Pending::Start { host, since }) => {
                let is_there =
                    matches!(presence, Presence::Server(state) if state.address.is_some());
                let has_ended = !matches!(host.try_wait(), Ok(None));
                is_there || has_ended || since.elapsed() > PATIENCE
            }
            Some(Pending::Request { ticket, since, .. }) => {
                ticket.outcome(&self.data_dir).is_some() || since.elapsed() > PATIENCE
            }
        }
    }

    fn show(&mut self, presence: &Presence) {
        let waiting = self.pending.as_ref().map(|pending| match pending {
            Pending::Start { .. } => Waiting::Start,
            Pending::Request { action, .. } => Waiting::For(*action),
        });
        let view = view(presence, waiting, self.trouble, network_address());
        if self.icon.is_none() {
            // Signing in, this can be here before the taskbar is.
            self.icon = make_icon(&self.lines, &view);
        }
        if self.icon.is_none() || self.shown.as_ref() == Some(&view) {
            return;
        }
        self.lines.status.set_text(&view.status);
        self.lines.start.set_text(view.start.0);
        self.lines.start.set_enabled(view.can_start);
        self.lines.stop.set_enabled(view.can_stop);
        if let Some(icon) = &self.icon {
            // The next look tries again what did not work.
            let is_shown = icon.set_icon(picture(view.is_running)).is_ok()
                && icon.set_tooltip(Some(&view.status)).is_ok();
            self.shown = is_shown.then_some(view);
        }
    }

    /// Returns whether the icon should go.
    fn act(&mut self, choice: Choice) -> bool {
        self.trouble = None;
        let presence = presence(&self.data_dir);
        match (choice, &presence) {
            (Choice::Close, _) => {
                self.icon = None;
                return true;
            }
            (Choice::OpenFolder, _) => {
                let explorer = Command::new(explorer()).arg(&self.data_dir).spawn();
                self.trouble = explorer.err().map(|_| "無法開啟資料夾");
            }
            (Choice::Setup | Choice::AddDevice, _) => {
                let opened = start_server(&self.data_dir, choice);
                self.trouble = opened.err().map(|_| NO_SERVER);
            }
            (Choice::Start | Choice::Restart, Presence::Server(_)) => self.ask(Action::Restart),
            (Choice::Start | Choice::Restart, _) => self.start(),
            (Choice::Stop, _) => self.ask(Action::Stop),
        }
        // A menu that says what was picked a moment ago is still right.
        self.look()
    }

    fn start(&mut self) {
        self.is_decided = true;
        match start_server(&self.data_dir, Choice::Start) {
            Ok(host) => {
                self.pending = Some(Pending::Start {
                    host,
                    since: Instant::now(),
                });
            }
            Err(_) => self.trouble = Some(NO_SERVER),
        }
    }

    fn ask(&mut self, action: Action) {
        match ask(&self.data_dir, action) {
            Ok(ticket) => {
                self.pending = Some(Pending::Request {
                    ticket,
                    action,
                    since: Instant::now(),
                });
            }
            Err(_) => self.trouble = Some("無法寫入資料夾"),
        }
    }
}

const NO_SERVER: &str = "找不到 loki-server.exe，請和 loki-tray.exe 放在一起";

/// Runs `loki-server` from beside this program: the host without any window,
/// the menu in a new one.
fn start_server(data_dir: &Path, choice: Choice) -> std::io::Result<Child> {
    let program = std::env::current_exe()?.with_file_name("loki-server.exe");
    let mut command = Command::new(program);
    command
        .args(arguments(data_dir, choice))
        // Not the folder of this program, which could then not be deleted.
        .current_dir(data_dir);
    if matches!(choice, Choice::Setup | Choice::AddDevice) {
        return command.creation_flags(CREATE_NEW_CONSOLE).spawn();
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
}

fn explorer() -> PathBuf {
    let root = std::env::var_os("SystemRoot");
    let root = root.as_deref().unwrap_or(OsStr::new(r"C:\Windows"));
    Path::new(root).join("explorer.exe")
}

fn make_icon(lines: &Lines, view: &View) -> Option<TrayIcon> {
    TrayIconBuilder::new()
        .with_menu(Box::new(lines.menu().ok()?))
        .with_tooltip(&view.status)
        .with_icon(picture(view.is_running)?)
        .build()
        .ok()
}

/// `None` only if the picture that is part of this program were broken.
fn picture(is_running: bool) -> Option<Icon> {
    let mut reader = png::Decoder::new(Cursor::new(PICTURE)).read_info().ok()?;
    let mut rgba = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut rgba).ok()?;
    let rgba = match is_running {
        true => rgba,
        false => greyed(&rgba),
    };
    Icon::from_rgba(rgba, frame.width, frame.height).ok()
}
