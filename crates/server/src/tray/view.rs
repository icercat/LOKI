//! What the icon in the taskbar says and offers, for every state of the host.

use std::{ffi::OsString, net::IpAddr, path::Path, time::Duration};

use loki_server::{Action, Presence, address_for_devices};

/// Windows starts the host before anybody signs in, but signing in at once
/// can overtake it.
const HEAD_START: Duration = Duration::from_secs(30);

/// Something this program asked for that is not done yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waiting {
    /// For a host that was started.
    Start,
    For(Action),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Setup,
    AddDevice,
    OpenFolder,
    Start,
    Restart,
    Stop,
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    /// In colour while Loki runs, grey otherwise.
    pub is_running: bool,
    /// The first line of the menu, and what the icon says under the mouse.
    pub status: String,
    /// One line that starts or restarts, whichever makes sense.
    pub start: (&'static str, Choice),
    pub can_start: bool,
    pub can_stop: bool,
}

pub fn view(
    presence: &Presence,
    waiting: Option<Waiting>,
    trouble: Option<&str>,
    network: Option<IpAddr>,
) -> View {
    let address = match presence {
        Presence::Server(state) => state.address,
        _ => None,
    };
    let is_server = matches!(presence, Presence::Server(_));
    let status = match (presence, waiting) {
        (_, Some(Waiting::Start)) => "正在啟動 Loki".into(),
        (_, Some(Waiting::For(Action::Restart))) => "正在重新啟動 Loki".into(),
        (_, Some(Waiting::For(Action::Stop))) => "正在停止 Loki".into(),
        (Presence::App, None) => "Loki App 正在使用這份資料".into(),
        (Presence::Server(state), None) => match (address, &state.problem) {
            (Some(_), Some(_)) => "設定有誤，仍使用先前的設定".into(),
            (Some(address), None) => {
                format!("Loki 執行中，{}", address_for_devices(address, network))
            }
            (None, Some(_)) => "Loki 無法啟動，原因在 server.log".into(),
            (None, None) => "正在啟動 Loki".into(),
        },
        (Presence::Nobody { problem }, None) => match (trouble, problem) {
            (Some(trouble), _) => trouble.to_owned(),
            (None, Some(_)) => "Loki 無法啟動，原因在 server.log".into(),
            (None, None) => "Loki 沒有執行".into(),
        },
    };
    View {
        is_running: address.is_some() || *presence == Presence::App,
        status,
        start: match is_server {
            true => ("重新啟動", Choice::Restart),
            false => ("啟動", Choice::Start),
        },
        can_start: waiting.is_none() && *presence != Presence::App,
        can_stop: waiting.is_none() && is_server,
    }
}

/// Whether this program should start a host now that it has just begun.
pub fn wants_start(presence: &Presence, is_at_sign_in: bool, since: Duration) -> bool {
    matches!(presence, Presence::Nobody { .. }) && (!is_at_sign_in || since >= HEAD_START)
}

/// Grey and paler, so that it differs on a dark taskbar and a light one.
pub fn greyed(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4)
        .flat_map(|pixel| {
            let [red, green, blue] = [pixel[0], pixel[1], pixel[2]].map(u32::from);
            let grey = ((red * 299 + green * 587 + blue * 114) / 1000) as u8;
            [grey, grey, grey, pixel[3] / 2]
        })
        .collect()
}

/// What `loki-server` is told, by choice of the person or by itself.
pub fn arguments(data_dir: &Path, choice: Choice) -> Vec<OsString> {
    let folder = ["--data-dir".into(), data_dir.into()];
    let rest: Vec<OsString> = match choice {
        Choice::Setup => vec!["setup".into(), "--pause".into()],
        Choice::AddDevice => vec!["setup".into(), "device".into(), "--pause".into()],
        _ => vec![
            "run".into(),
            "--log".into(),
            data_dir.join("server.log").into(),
        ],
    };
    folder.into_iter().chain(rest).collect()
}

#[cfg(test)]
mod tests {
    use loki_server::ServerState;

    use super::*;

    fn server(address: Option<&str>, problem: Option<&str>) -> Presence {
        let mut state = ServerState::default();
        state.address = address.map(|address| address.parse().unwrap());
        state.problem = problem.map(str::to_owned);
        Presence::Server(state)
    }

    const NOBODY: Presence = Presence::Nobody { problem: None };

    #[test]
    fn a_running_host_shows_where_it_is() {
        let network = "192.168.1.5".parse().ok();
        let view = view(&server(Some("0.0.0.0:25654"), None), None, None, network);
        assert!(view.is_running && view.can_stop && view.can_start);
        assert_eq!(view.status, "Loki 執行中，192.168.1.5:25654");
        assert_eq!(view.start, ("重新啟動", Choice::Restart));
    }

    #[test]
    fn without_a_host_one_can_only_start() {
        let view = view(&NOBODY, None, None, None);
        assert!(!view.is_running && !view.can_stop && view.can_start);
        assert_eq!(view.start.1, Choice::Start);
        assert_eq!(view.status, "Loki 沒有執行");
    }

    #[test]
    fn nothing_is_asked_twice() {
        for waiting in [Waiting::Start, Waiting::For(Action::Restart)] {
            let view = view(&server(None, None), Some(waiting), None, None);
            assert!(!view.can_start && !view.can_stop && view.status.starts_with("正在"));
        }
    }

    #[test]
    fn trouble_is_told_in_the_menu() {
        let status = |presence: &Presence, trouble| view(presence, None, trouble, None).status;
        let kept = server(Some("127.0.0.1:1"), Some("bad"));
        assert!(status(&kept, None).contains("先前的設定"));
        assert!(view(&kept, None, None, None).is_running);
        assert!(status(&server(None, Some("bad")), None).contains("無法啟動"));
        assert_eq!(status(&NOBODY, Some("找不到")), "找不到");
    }

    #[test]
    fn the_app_is_left_alone() {
        let view = view(&Presence::App, None, None, None);
        assert!(!view.can_start && !view.can_stop && view.is_running);
        assert!(!wants_start(&Presence::App, false, HEAD_START));
    }

    #[test]
    fn at_sign_in_windows_goes_first() {
        assert!(wants_start(&NOBODY, false, Duration::ZERO));
        assert!(!wants_start(&NOBODY, true, Duration::ZERO));
        assert!(wants_start(&NOBODY, true, HEAD_START));
        assert!(!wants_start(&server(None, None), true, HEAD_START));
    }

    #[test]
    fn grey_keeps_the_shape() {
        assert_eq!(
            greyed(&[255, 0, 0, 255, 9, 9, 9, 0]),
            [76, 76, 76, 127, 9, 9, 9, 0]
        );
    }

    #[test]
    fn the_host_runs_without_questions() {
        let words = arguments(Path::new("/d"), Choice::Start);
        assert_eq!(words[..3], ["--data-dir", "/d", "run"]);
        assert!(arguments(Path::new("/d"), Choice::Setup).contains(&"setup".into()));
    }
}
