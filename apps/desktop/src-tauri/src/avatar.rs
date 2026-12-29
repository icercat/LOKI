//! The character's own window: no frame, no background, always in front.

use std::{
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use tauri::{
    AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
    menu::{CheckMenuItem, ContextMenu, Menu, MenuItem},
};

use crate::{place, prefs::AvatarPrefs};

const LABEL: &str = "avatar";
pub const OPEN: &str = "avatar-open";
/// Starts or stops the glances at the screen.
pub const WATCH: &str = "avatar-watch";
pub const PRANK: &str = "avatar-prank";
/// Lets it walk about, or stay where it is.
pub const ROAM: &str = "avatar-roam";
pub const SINGLE_SCREEN: &str = "avatar-single-screen";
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
    roams: bool,
    single_screen: bool,
    bounded: bool,
    size: u32,
    /// The walk under way, if any, and how many there were.
    outing: Option<u64>,
    outings: u64,
    /// When somebody last moved it by hand.
    dragged: Option<Instant>,
}

/// A reservation made before looking up monitors. A drag or settings change
/// can invalidate it while the window manager is answering.
pub struct WalkStart {
    pub id: u64,
    pub foot: (i32, i32),
    pub height: f64,
    pub bounded: bool,
    pub single_screen: bool,
}

impl Stand {
    fn with<T>(&self, change: impl FnOnce(&mut Standing) -> T) -> T {
        change(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn place(&self) -> Option<(i32, i32)> {
        self.with(|standing| standing.foot)
    }

    pub fn bounded(&self) -> bool {
        self.with(|standing| standing.bounded)
    }

    pub fn begin_outing(&self, left_alone: Duration) -> Option<WalkStart> {
        self.with(|standing| {
            let is_held = standing
                .dragged
                .is_some_and(|dragged| dragged.elapsed() < left_alone);
            if !standing.roams || is_held || standing.has_bubble || standing.outing.is_some() {
                return None;
            }
            let foot = standing.foot?;
            standing.outings += 1;
            standing.outing = Some(standing.outings);
            Some(WalkStart {
                id: standing.outings,
                foot,
                height: f64::from(standing.size),
                bounded: standing.bounded,
                single_screen: standing.single_screen,
            })
        })
    }

    pub fn end_outing(&self, outing: u64) {
        self.with(|standing| {
            standing.outing = standing.outing.filter(|current| *current != outing)
        });
    }

    /// Stops where it is.
    pub fn halt(&self) {
        self.with(|standing| standing.outing = None);
    }

    /// `false` once this outing was called off. Moves while nobody else can
    /// change the stand, so a late step never follows a change.
    pub fn step(
        &self,
        outing: u64,
        foot: (i32, i32),
        put: (i32, i32),
        shift: impl FnOnce() -> tauri::Result<()>,
    ) -> bool {
        self.with(|standing| {
            if standing.outing != Some(outing) {
                return false;
            }
            (standing.foot, standing.put) = (Some(foot), Some(put));
            let is_on = shift().is_ok();
            if !is_on {
                standing.outing = None;
            }
            is_on
        })
    }
}

pub fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(LABEL)
}

/// The width it needs at most, in points.
pub fn widest(height: f64) -> f64 {
    (height * ASPECT).max(BUBBLE_WIDTH)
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
    place::monitor_at(app, x, y - 40).is_some()
}

/// A separate, fixed-size surface for OBS window capture. Private chat
/// bubbles and approval buttons stay on the interactive desktop character.
pub fn studio(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("studio") {
        return window.destroy();
    }
    let window = WebviewWindowBuilder::new(app, "studio", WebviewUrl::App("avatar.html".into()))
        .title("Loki OBS")
        .inner_size(640., 560.)
        .transparent(true)
        .decorations(false)
        .resizable(false)
        .shadow(false)
        .visible(false)
        .build()?;
    if let Some(icon) = app.state::<crate::character_icon::Icons>().current() {
        window.set_icon(icon)?;
    }
    window.show()
}

pub fn show(app: &AppHandle, prefs: AvatarPrefs) -> tauri::Result<()> {
    if let Some(window) = window(app) {
        let stand = app.state::<Stand>();
        stand.with(|standing| {
            standing.size = prefs.size;
            standing.roams = prefs.roams;
            standing.single_screen = prefs.single_screen;
            standing.bounded = prefs.bounded;
            standing.outing = None;
        });
        fit(&window, &stand)?;
        return window.show();
    }
    let standing = Standing {
        foot: prefs.place,
        size: prefs.size,
        roams: prefs.roams,
        single_screen: prefs.single_screen,
        bounded: prefs.bounded,
        ..Standing::default()
    };
    let size = extent(standing);
    app.state::<Stand>().with(|current| {
        *current = Standing {
            outings: current.outings,
            ..standing
        };
    });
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
    if let Some(icon) = app.state::<crate::character_icon::Icons>().current() {
        let _ = window.set_icon(icon);
    }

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
            // Its own steps arrive here late, one after the other.
            if standing.outing.is_none() && standing.put != Some((at.x, at.y)) {
                standing.dragged = Some(Instant::now());
                let middle = at.x + size.width as i32 / 2;
                standing.foot = Some((middle, at.y + size.height as i32));
                standing.put = None;
            }
        });
    }
}

pub fn close(app: &AppHandle) -> tauri::Result<()> {
    app.state::<Stand>().halt();
    window(app).map_or(Ok(()), |window| window.destroy())
}

/// Makes room above the character, or gives it back so clicks there reach
/// whatever is behind.
pub fn set_bubble(app: &AppHandle, has_bubble: bool) -> tauri::Result<()> {
    let stand = app.state::<Stand>();
    let changed = stand.with(|standing| {
        standing.outing = None;
        std::mem::replace(&mut standing.has_bubble, has_bubble)
    });
    match window(app) {
        Some(window) if changed != has_bubble => fit(&window, &stand),
        _ => Ok(()),
    }
}

/// Physical work area, excluding the taskbar or dock. A window too large
/// for a dimension stays aligned with the start of that dimension.
#[derive(Clone, Copy)]
pub struct Bounds {
    start: PhysicalPosition<i32>,
    room: PhysicalSize<u32>,
}

impl Bounds {
    pub fn of(monitor: &tauri::Monitor) -> Self {
        let area = monitor.work_area();
        Self {
            start: area.position,
            room: area.size,
        }
    }

    pub fn constrain(
        self,
        at: PhysicalPosition<i32>,
        size: PhysicalSize<u32>,
    ) -> PhysicalPosition<i32> {
        let limit = |value: i32, start: i32, room: u32, length: u32| {
            value.clamp(
                start,
                start.saturating_add_unsigned(room.saturating_sub(length)),
            )
        };
        PhysicalPosition::new(
            limit(at.x, self.start.x, self.room.width, size.width),
            limit(at.y, self.start.y, self.room.height, size.height),
        )
    }
}

/// Follow the pointer across displays, keeping the complete window on one of them.
pub fn drag_inside(window: &WebviewWindow, x: f64, y: f64) -> tauri::Result<()> {
    let app = window.app_handle();
    let Some((monitor, cursor)) = place::monitor_and_pointer(app)? else {
        return Ok(());
    };
    let scale = monitor.scale_factor();
    let at = PhysicalPosition::new(
        (cursor.0 - x * scale).round() as i32,
        (cursor.1 - y * scale).round() as i32,
    );
    let stand = window.state::<Stand>();
    let standing = stand.with(|standing| *standing);
    let size: PhysicalSize<u32> = extent(standing).to_physical(scale);
    let at = Bounds::of(&monitor).constrain(at, size);
    stand.with(|standing| {
        standing.dragged = Some(Instant::now());
        standing.foot = Some((at.x + size.width as i32 / 2, at.y + size.height as i32));
        standing.put = Some((at.x, at.y));
    });
    if window.scale_factor()? != scale {
        return place::put(window, at, size, scale);
    }
    place::shift(window, at, scale)
}

/// Sizes the window around the character's foot, kept on its screen.
fn fit(window: &WebviewWindow, stand: &Stand) -> tauri::Result<()> {
    let standing = stand.with(|standing| *standing);
    let mut monitor = standing
        .foot
        .and_then(|foot| place::monitor_for_window(window, foot));
    if standing.bounded && monitor.is_none() {
        monitor = window.current_monitor()?;
        if monitor.is_none() {
            monitor = window.primary_monitor()?;
        }
    }
    // The scale of the screen it is going to, not the one it is on.
    let scale = match &monitor {
        Some(monitor) => monitor.scale_factor(),
        None => window.scale_factor()?,
    };
    let size: PhysicalSize<u32> = extent(standing).to_physical(scale);
    if let Some((x, y)) = standing.foot {
        let mut left = x - size.width as i32 / 2;
        let mut top = y - size.height as i32;
        if let Some(monitor) = &monitor
            && standing.bounded
        {
            let at = Bounds::of(monitor).constrain(PhysicalPosition::new(left, top), size);
            (left, top) = (at.x, at.y);
        } else if let Some(monitor) = &monitor {
            let start = monitor.position();
            let end = start.x + monitor.size().width as i32 - size.width as i32;
            left = left.min(end).max(start.x);
            // The bubble carries the buttons, so it must stay in sight.
            top = top.max(monitor.work_area().position.y);
        }
        stand.with(|standing| {
            standing.put = Some((left, top));
            if standing.bounded {
                standing.foot = Some((left + size.width as i32 / 2, top + size.height as i32));
            }
        });
        return place::put(window, PhysicalPosition::new(left, top), size, scale);
    }
    window.set_size(size)
}

pub fn screen_choice(app: &AppHandle, checked: bool) -> tauri::Result<CheckMenuItem<tauri::Wry>> {
    CheckMenuItem::with_id(
        app,
        SINGLE_SCREEN,
        "只在目前螢幕走動",
        true,
        checked,
        None::<&str>,
    )
}

pub fn menu(
    app: &AppHandle,
    name: &str,
    is_watching: bool,
    prefs: AvatarPrefs,
) -> tauri::Result<()> {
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
            &item(
                ROAM,
                if prefs.roams {
                    "待在原地"
                } else {
                    "四處走動"
                }
                .into(),
            )?,
            &screen_choice(app, prefs.single_screen)?,
            &item(
                crate::privacy::MENU,
                if crate::privacy::paused() {
                    "解除隱私暫停"
                } else {
                    "隱私暫停"
                }
                .into(),
            )?,
            &item(
                PRANK,
                if prefs.pranks {
                    "關閉惡作劇影像"
                } else {
                    "開啟惡作劇影像（反色 2 秒）"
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

/// The part of its screen that it covers, with room to spare for its bubble:
/// left, top, right and bottom, from 0 to 1.
pub fn shade(app: &AppHandle) -> Option<[f32; 4]> {
    let standing = app.state::<Stand>().with(|standing| *standing);
    let window = window(app)?;
    let (x, y) = standing.foot?;
    let monitor = place::monitor_for_window(&window, (x, y))?;
    let size: PhysicalSize<f64> = extent(standing).to_physical(monitor.scale_factor());
    let (at, all) = (monitor.position(), monitor.size());
    let across = |x: f64| ((x - f64::from(at.x)) / f64::from(all.width)) as f32;
    let down = |y: f64| ((y - f64::from(at.y)) / f64::from(all.height)) as f32;
    let (x, y) = (f64::from(x), f64::from(y));
    Some([
        across(x - size.width / 2.0),
        down(y - size.height),
        across(x + size.width / 2.0),
        down(y),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_screens_cancels_the_old_route_without_disabling_roaming() {
        let stand = Stand::default();
        stand.with(|s| {
            s.roams = true;
            s.size = 150;
            s.foot = Some((400, 900));
        });
        let old = stand.begin_outing(Duration::ZERO).unwrap();
        stand.halt();
        stand.with(|s| {
            s.single_screen = true;
            s.foot = Some((-400, 900));
        });
        let new = stand.begin_outing(Duration::ZERO).unwrap();
        assert!(new.single_screen);
        assert!(!new.bounded);
        assert_eq!(new.foot, (-400, 900));
        assert!(!stand.step(old.id, (500, 900), (425, 750), || panic!("stale move")));
        assert_eq!(stand.place(), Some(new.foot));
        stand.end_outing(old.id);
        assert!(stand.begin_outing(Duration::ZERO).is_none());
        stand.end_outing(new.id);
        stand.with(|s| s.roams = false);
        assert!(stand.begin_outing(Duration::ZERO).is_none());
    }

    #[test]
    fn keeps_the_entire_window_inside_a_secondary_work_area() {
        let bounds = Bounds {
            start: PhysicalPosition::new(-1920, -300),
            room: PhysicalSize::new(1920, 1040),
        };
        let bubble = PhysicalSize::new(390, 423);
        let point = PhysicalPosition::new;
        assert_eq!(
            bounds.constrain(point(-2200, -400), bubble),
            point(-1920, -300)
        );
        assert_eq!(bounds.constrain(point(10, 880), bubble), point(-390, 317));
        assert_eq!(bounds.constrain(point(-700, 50), bubble), point(-700, 50));
        let huge = PhysicalSize::new(2000, 1100);
        assert_eq!(bounds.constrain(point(-100, 10), huge), bounds.start);
    }
}
