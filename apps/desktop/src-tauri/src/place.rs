//! Where windows go when screens differ in scale.
//!
//! Windows counts physical pixels across all screens. macOS counts points, and
//! its "physical" numbers only mean something together with one screen's scale.

use tauri::{AppHandle, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow};

fn contains((left, top): (i32, i32), (width, height): (u32, u32), (x, y): (f64, f64)) -> bool {
    let (left, top) = (f64::from(left), f64::from(top));
    x >= left && x < left + f64::from(width) && y >= top && y < top + f64::from(height)
}

fn holds(monitor: &Monitor, point: (f64, f64)) -> bool {
    let (at, size) = (monitor.position(), monitor.size());
    contains((at.x, at.y), (size.width, size.height), point)
}

/// The screen under a point in that screen's own pixels, as windows report it.
pub fn monitor_at(app: &AppHandle, x: i32, y: i32) -> Option<Monitor> {
    let monitors = app.available_monitors().ok()?;
    let point = (f64::from(x), f64::from(y));
    monitors.into_iter().find(|monitor| holds(monitor, point))
}

/// The foot belongs to the character, never to the current mouse position.
/// Per-display physical coordinates can overlap on mixed-scale macOS desktops.
pub fn monitor_for_window(window: &WebviewWindow, (x, y): (i32, i32)) -> Option<Monitor> {
    let y = y.saturating_sub(40);
    if let Some(current) = window.current_monitor().ok().flatten()
        && holds(&current, (f64::from(x), f64::from(y)))
    {
        return Some(current);
    }
    monitor_at(window.app_handle(), x, y)
}

/// The pointer in a screen's own pixels. macOS reports it in the main screen's.
fn pointer_on((x, y): (f64, f64), reported: f64, scale: f64) -> (f64, f64) {
    (x / reported * scale, y / reported * scale)
}

/// The screen the pointer is on, or else the main one.
pub fn monitor_in_use(app: &AppHandle) -> Option<Monitor> {
    monitor_and_pointer(app)
        .ok()
        .flatten()
        .map(|(monitor, _)| monitor)
        .or_else(|| app.primary_monitor().ok().flatten())
}

pub(crate) type Pointer = (Monitor, (f64, f64));

/// Sample the pointer once so the grab point and limits use the same display.
pub fn monitor_and_pointer(app: &AppHandle) -> tauri::Result<Option<Pointer>> {
    let at = app.cursor_position()?;
    let primary = app.primary_monitor()?;
    let main_scale = primary.as_ref().map_or(1.0, Monitor::scale_factor);
    let point = |monitor: &Monitor| {
        if cfg!(target_os = "macos") {
            pointer_on((at.x, at.y), main_scale, monitor.scale_factor())
        } else {
            (at.x, at.y)
        }
    };
    let found = app
        .available_monitors()?
        .into_iter()
        .find(|m| holds(m, point(m)));
    Ok(found.or(primary).map(|monitor| {
        let cursor = point(&monitor);
        (monitor, cursor)
    }))
}

/// Moves and sizes a window in the pixels of the screen it is going to, whose
/// scale this is.
pub fn put(
    window: &WebviewWindow,
    at: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    scale: f64,
) -> tauri::Result<()> {
    if cfg!(target_os = "macos") {
        window.set_position(at.to_logical::<f64>(scale))?;
        window.set_size(size.to_logical::<f64>(scale))
    } else {
        window.set_position(at)?;
        window.set_size(size)
    }
}

/// Moves a window that keeps its size, in the pixels of its screen.
pub fn shift(window: &WebviewWindow, at: PhysicalPosition<i32>, scale: f64) -> tauri::Result<()> {
    if cfg!(target_os = "macos") {
        window.set_position(at.to_logical::<f64>(scale))
    } else {
        window.set_position(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_on_a_plain_screen_beside_a_sharp_one_is_found_there() {
        // A 2x main screen 1512 points wide, with a 1x screen to its right.
        let (sharp, plain) = (((0, 0), (3024, 1964)), ((1512, 0), (1920, 1080)));
        let reported = (1600.0 * 2.0, 500.0 * 2.0);
        let on_plain = pointer_on(reported, 2.0, 1.0);
        assert!(contains(plain.0, plain.1, on_plain));
        assert!(!contains(sharp.0, sharp.1, pointer_on(reported, 2.0, 2.0)));
    }
}
