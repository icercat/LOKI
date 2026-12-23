//! The character's own window: no frame, no background, always in front.

use std::sync::{Mutex, PoisonError};

use tauri::{
    AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
    menu::{ContextMenu, Menu, MenuItem},
};

use crate::prefs::AvatarPrefs;

const LABEL: &str = "avatar";
pub const OPEN: &str = "avatar-open";
/// Starts or stops the glances at the screen.
pub const WATCH: &str = "avatar-watch";
pub const HIDE: &str = "avatar-hide";
pub const QUIT: &str = "avatar-quit";
/// From the edge of the screen, when it appears for the first time.
const INSET: f64 = 24.0;
/// Frames may be wider than tall; the window is square so none is cut.
const ASPECT: f64 = 1.0;
const BUBBLE_WIDTH: f64 = 260.0;
const BUBBLE_HEIGHT: f64 = 132.0;
pub const SIZES: std::ops::RangeInclusive<u32> = 80..=320;

/// Where the character's window is now, and whether it has room for a bubble.
#[derive(Default)]
pub struct Stand(Mutex<Standing>);

#[derive(Default, Clone, Copy)]
struct Standing {
    /// The middle of the bottom edge, which stays put when the bubble opens.
    foot: Option<(i32, i32)>,
    /// Where this module last put the window. Any other place is a drag.
    put: Option<(i32, i32)>,
    has_bubble: bool,
    size: u32,
}

impl Stand {
    fn with<T>(&self, change: impl FnOnce(&mut Standing) -> T) -> T {
        change(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn place(&self) -> Option<(i32, i32)> {
        self.with(|standing| standing.foot)
    }
}

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(LABEL)
}

fn extent(standing: Standing) -> LogicalSize<f64> {
    let size = f64::from(standing.size);
    let width = (size * ASPECT).max(if standing.has_bubble {
        BUBBLE_WIDTH
    } else {
        0.0
    });
    let height = size
        + if standing.has_bubble {
            BUBBLE_HEIGHT
        } else {
            0.0
        };
    LogicalSize::new(width, height)
}

fn on_a_screen(app: &AppHandle, (x, y): (i32, i32)) -> bool {
    let point = (f64::from(x), f64::from(y) - 40.0);
    matches!(app.monitor_from_point(point.0, point.1), Ok(Some(_)))
}

pub fn show(app: &AppHandle, prefs: AvatarPrefs) -> tauri::Result<()> {
    if let Some(window) = window(app) {
        let stand = app.state::<Stand>();
        stand.with(|standing| standing.size = prefs.size);
        fit(&window, &stand)?;
        return window.show();
    }
    let standing = Standing {
        foot: prefs.place,
        size: prefs.size,
        ..Standing::default()
    };
    let size = extent(standing);
    app.state::<Stand>().with(|current| *current = standing);
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("avatar.html".into()))
        .title("Loki")
        .inner_size(size.width, size.height)
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .focused(false)
        .accept_first_mouse(true)
        .visible(false)
        .build()?;

    let foot = match prefs.place.filter(|foot| on_a_screen(app, *foot)) {
        Some(foot) => Some(foot),
        None => app.primary_monitor()?.map(|monitor| {
            let area = monitor.work_area();
            let scale = monitor.scale_factor();
            let from_edge = (BUBBLE_WIDTH / 2.0 + INSET) * scale;
            (
                area.position.x + area.size.width as i32 - from_edge as i32,
                area.position.y + area.size.height as i32,
            )
        }),
    };
    let stand = app.state::<Stand>();
    stand.with(|standing| standing.foot = foot);
    fit(&window, &stand)?;
    let moved = window.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Moved(_)) {
            remember_place(&moved);
        }
    });
    window.show()
}

fn remember_place(window: &WebviewWindow) {
    if let (Ok(at), Ok(size)) = (window.outer_position(), window.outer_size()) {
        window.state::<Stand>().with(|standing| {
            if standing.put != Some((at.x, at.y)) {
                let middle = at.x + size.width as i32 / 2;
                standing.foot = Some((middle, at.y + size.height as i32));
                standing.put = None;
            }
        });
    }
}

pub fn close(app: &AppHandle) -> tauri::Result<()> {
    window(app).map_or(Ok(()), |window| window.destroy())
}

/// Makes room above the character, or gives it back so clicks there reach
/// whatever is behind.
pub fn set_bubble(app: &AppHandle, has_bubble: bool) -> tauri::Result<()> {
    let stand = app.state::<Stand>();
    let changed = stand.with(|standing| std::mem::replace(&mut standing.has_bubble, has_bubble));
    match window(app) {
        Some(window) if changed != has_bubble => fit(&window, &stand),
        _ => Ok(()),
    }
}

/// Sizes the window around the character's foot, kept on its screen.
fn fit(window: &WebviewWindow, stand: &Stand) -> tauri::Result<()> {
    let standing = stand.with(|standing| *standing);
    let monitor = standing.foot.and_then(|(x, y)| {
        let found = window.monitor_from_point(f64::from(x), f64::from(y - 40));
        found.ok().flatten()
    });
    // The scale of the screen it is going to, not the one it is on.
    let scale = match &monitor {
        Some(monitor) => monitor.scale_factor(),
        None => window.scale_factor()?,
    };
    let size: PhysicalSize<u32> = extent(standing).to_physical(scale);
    if let Some((x, y)) = standing.foot {
        let mut left = x - size.width as i32 / 2;
        let mut top = y - size.height as i32;
        if let Some(monitor) = &monitor {
            let start = monitor.position();
            let end = start.x + monitor.size().width as i32 - size.width as i32;
            left = left.min(end).max(start.x);
            // The bubble carries the buttons, so it must stay in sight.
            top = top.max(monitor.work_area().position.y);
        }
        stand.with(|standing| standing.put = Some((left, top)));
        window.set_position(PhysicalPosition::new(left, top))?;
    }
    window.set_size(size)
}

pub fn menu(app: &AppHandle, name: &str, is_watching: bool) -> tauri::Result<()> {
    let Some(window) = window(app) else {
        return Ok(());
    };
    let item = |id: &str, text: String| MenuItem::with_id(app, id, text, true, None::<&str>);
    let menu = Menu::with_items(
        app,
        &[
            &item(OPEN, "開啟對話".into())?,
            &item(
                WATCH,
                if is_watching {
                    "停止看螢幕"
                } else {
                    "定時看螢幕"
                }
                .into(),
            )?,
            &item(HIDE, format!("隱藏{name}"))?,
            &item(QUIT, "結束".into())?,
        ],
    )?;
    menu.popup(window.as_ref().window())
}

/// The screen the character stands on, as a point on it.
pub fn spot(app: &AppHandle) -> Option<(i32, i32)> {
    let (x, y) = app.state::<Stand>().place()?;
    Some((x, y - 40))
}
