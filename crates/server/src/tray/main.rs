//! Loki's icon in the taskbar of Windows, for a host without a window. The
//! host is another process and goes on when the icon is closed.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod view;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    windows::main()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("loki-tray: only on Windows; everything it does is in loki-server too");
    std::process::ExitCode::FAILURE
}
