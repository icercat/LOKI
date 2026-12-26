//! A picture of the screen, small enough for a model.

use image::{DynamicImage, codecs::jpeg::JpegEncoder, imageops::FilterType};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Text on a full HD screen can still be read at this size.
const LONGEST: u32 = 1_440;
/// For a question about the screen, where every word may matter.
#[cfg(any(target_os = "macos", windows, test))]
const LONGEST_SHOWN: u32 = 1_920;
/// The host hangs up on a message of more than 3 MB, and Base64 adds a third.
#[cfg(any(target_os = "macos", windows, test))]
const MAX_SHOWN_BYTES: usize = 2 * 1024 * 1024;
#[cfg(any(target_os = "macos", windows, test))]
const SHOWN_QUALITIES: [u8; 2] = [QUALITY, 50];
/// Until windows that ask to be left out of pictures really are.
#[cfg(any(target_os = "macos", windows))]
const VANISHING: std::time::Duration = std::time::Duration::from_millis(150);
const QUALITY: u8 = 78;
const SKETCH: (u32, u32) = (64, 36);
/// A clock or a cursor changes less than this share of the picture.
const CHANGED_SHARE: f32 = 0.02;
const CHANGED_LEVELS: u8 = 12;

/// A tiny grey copy, to tell whether anything happened.
#[derive(Debug, Clone, PartialEq)]
pub struct Sketch {
    levels: Vec<u8>,
    /// The part that the character covers, which walks about.
    shade: Option<[f32; 4]>,
}

pub struct Shot {
    pub frames: Vec<Vec<u8>>,
    pub jpeg: Vec<u8>,
    pub sketch: Sketch,
}

impl Sketch {
    fn of(picture: &DynamicImage, shade: Option<[f32; 4]>) -> Self {
        let (width, height) = SKETCH;
        let small = picture.resize_exact(width, height, FilterType::Triangle);
        Self {
            levels: small.to_luma8().into_raw(),
            shade,
        }
    }

    fn is_shaded(&self, place: usize) -> bool {
        let (width, height) = SKETCH;
        let (x, y) = ((place as u32 % width) as f32, (place as u32 / width) as f32);
        self.shade.is_some_and(|[left, top, right, bottom]| {
            x + 1.0 > left * width as f32
                && x < right * width as f32
                && y + 1.0 > top * height as f32
                && y < bottom * height as f32
        })
    }

    pub fn is_like(&self, other: &Self) -> bool {
        let changed = self
            .levels
            .iter()
            .zip(&other.levels)
            .enumerate()
            .filter(|(place, _)| !self.is_shaded(*place) && !other.is_shaded(*place))
            .filter(|(_, (one, other))| one.abs_diff(**other) > CHANGED_LEVELS)
            .count();
        (changed as f32) < self.levels.len() as f32 * CHANGED_SHARE
    }
}

fn fitted(picture: DynamicImage, longest: u32) -> DynamicImage {
    if picture.width().max(picture.height()) > longest {
        picture.resize(longest, longest, FilterType::Triangle)
    } else {
        picture
    }
}

/// Small enough to send, however much there is on it.
#[cfg(any(target_os = "macos", windows, test))]
fn to_show(picture: DynamicImage) -> Result<Vec<u8>, String> {
    let picture = fitted(picture, LONGEST_SHOWN);
    for quality in SHOWN_QUALITIES {
        let shown = jpeg(&picture, quality)?;
        if shown.len() <= MAX_SHOWN_BYTES {
            return Ok(shown);
        }
    }
    // Noise all over. Nothing on it is lost by making it small.
    jpeg(&fitted(picture, LONGEST_SHOWN / 2), QUALITY)
}

fn jpeg(picture: &DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut jpeg = Vec::new();
    picture
        .to_rgb8()
        .write_with_encoder(JpegEncoder::new_with_quality(&mut jpeg, quality))
        .map_err(|error| format!("無法處理截圖：{error}"))?;
    Ok(jpeg)
}

fn shrink(picture: DynamicImage, shade: Option<[f32; 4]>) -> Result<Shot, String> {
    let picture = fitted(picture, LONGEST);
    Ok(Shot {
        frames: vec![],
        sketch: Sketch::of(&picture, shade),
        jpeg: jpeg(&picture, QUALITY)?,
    })
}

#[cfg(any(target_os = "macos", windows))]
fn failed(error: xcap::XCapError) -> String {
    tracing::warn!(%error, "no screenshot");
    "無法截取畫面".to_owned()
}

// The inbox takes an exclusive guard BEFORE returning any audience text.
// Keep a read guard in the actual blocking capture, even if its caller is cancelled.
static CAMERA: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());
static GENERATION: AtomicU64 = AtomicU64::new(0);
static STREAMING: AtomicBool = AtomicBool::new(false);

pub fn protect_stream(enabled: bool) {
    STREAMING.store(enabled, Ordering::Release);
}

pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

pub fn finish_if_current(started: u64) -> Option<tokio::sync::RwLockReadGuard<'static, ()>> {
    let guard = CAMERA.try_read().ok()?;
    (started == generation()).then_some(guard)
}

pub async fn pause() -> tokio::sync::RwLockWriteGuard<'static, ()> {
    let guard = CAMERA.write().await;
    GENERATION.fetch_add(1, Ordering::Release);
    guard
}

pub fn paused() -> bool {
    CAMERA.try_read().is_err()
}

pub const PAUSED: &str = "請先離開直播聊天室，再擷取畫面";

/// Without permission macOS hands out a picture of the bare desktop.
#[cfg(any(target_os = "macos", windows))]
fn capture_permit() -> Result<tokio::sync::RwLockReadGuard<'static, ()>, String> {
    let permit = CAMERA.try_read().map_err(|_| PAUSED)?;
    #[cfg(target_os = "macos")]
    if !core_graphics::access::ScreenCaptureAccess.preflight() {
        return Err("請在系統設定的「隱私權與安全性」允許 Loki 錄製螢幕，再重新開啟 Loki".into());
    }
    Ok(permit)
}

/// Mask our own visible windows rather than exposing whatever is underneath.
/// Applies to periodic desktop captures only, before encoding or storing.
pub fn own_windows(app: &tauri::AppHandle, spot: Option<(i32, i32)>) -> Vec<[f32; 4]> {
    use tauri::Manager;
    let Some(monitor) = spot
        .and_then(|(x, y)| crate::place::monitor_at(app, x, y))
        .or_else(|| app.primary_monitor().ok().flatten())
    else {
        return vec![];
    };
    let origin = monitor.position();
    let size = monitor.size();
    app.webview_windows()
        .into_values()
        .filter_map(|window| {
            if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(false) {
                return None;
            }
            if window.label() != "avatar"
                && !window.is_focused().unwrap_or(false)
                && !window.is_always_on_top().unwrap_or(false)
            {
                return None;
            }
            let p = window.outer_position().ok()?;
            let s = window.outer_size().ok()?;
            let left = (p.x - origin.x) as f32;
            let top = (p.y - origin.y) as f32;
            Some([
                left / size.width as f32,
                top / size.height as f32,
                (left + s.width as f32) / size.width as f32,
                (top + s.height as f32) / size.height as f32,
            ])
        })
        .collect()
}

#[cfg(any(target_os = "macos", windows, test))]
fn mask_windows(pixels: &mut image::RgbaImage, masks: &[[f32; 4]]) {
    let (w, h) = pixels.dimensions();
    for &[left, top, right, bottom] in masks {
        let from = (left * w as f32).floor() as u32;
        let to = ((right * w as f32).ceil() as u32).min(w);
        for y in (top * h as f32).floor() as u32..((bottom * h as f32).ceil() as u32).min(h) {
            for x in from..to {
                pixels.put_pixel(x, y, image::Rgba([32, 32, 32, 255]));
            }
        }
    }
}

#[cfg(any(target_os = "macos", windows, test))]
fn chat_surface(app: &str, title: &str) -> bool {
    let app = app.to_ascii_lowercase();
    let title = title.to_ascii_lowercase();
    ["onecomme", "わんコメ", "obs studio", "obs64", "obs-studio"]
        .iter()
        .any(|name| app.contains(name) || title.contains(name))
        || matches!(app.as_str(), "obs" | "obs.exe")
        || title.starts_with("obs ")
        || title.contains("twitch chat")
        || title.contains("youtube live chat")
        || title.contains("直播聊天室")
}

#[cfg(any(target_os = "macos", windows))]
fn chat_window(window: &xcap::Window) -> bool {
    chat_surface(
        &window.app_name().unwrap_or_default(),
        &window.title().unwrap_or_default(),
    )
}

// The same audience can be visible outside Loki. Cover known chat/preview
// windows even when unfocused. Check both sides of the capture so a window
// moving or appearing doesn't leave its old rectangle unprotected.
#[cfg(any(target_os = "macos", windows))]
fn stream_masks(monitor: &xcap::Monitor) -> Result<Vec<[f32; 4]>, String> {
    let x = monitor.x().map_err(failed)? as f32;
    let y = monitor.y().map_err(failed)? as f32;
    let w = monitor.width().map_err(failed)? as f32;
    let h = monitor.height().map_err(failed)? as f32;
    let mut masks = Vec::new();
    for window in xcap::Window::all().map_err(failed)? {
        if window.is_minimized().unwrap_or(false) || !chat_window(&window) {
            continue;
        }
        let left = window.x().map_err(failed)? as f32 - x;
        let top = window.y().map_err(failed)? as f32 - y;
        let right = left + window.width().map_err(failed)? as f32;
        let bottom = top + window.height().map_err(failed)? as f32;
        masks.push([left / w, top / h, right / w, bottom / h]);
    }
    Ok(masks)
}

#[cfg(any(target_os = "macos", windows))]
fn desktop_pixels(monitor: &xcap::Monitor) -> Result<image::RgbaImage, String> {
    if !STREAMING.load(Ordering::Acquire) {
        return monitor.capture_image().map_err(failed);
    }
    let mut masks = stream_masks(monitor)?;
    let mut pixels = monitor.capture_image().map_err(failed)?;
    masks.extend(stream_masks(monitor)?);
    mask_windows(&mut pixels, &masks);
    Ok(pixels)
}

/// The screen with this point on it, or the main one. `shade` is the part of it
/// where a change does not count.
#[cfg(any(target_os = "macos", windows))]
pub fn capture(
    spot: Option<(i32, i32)>,
    shade: Option<[f32; 4]>,
    masks: &[[f32; 4]],
) -> Result<Shot, String> {
    use xcap::Monitor;

    let _permit = capture_permit()?;
    let monitors = Monitor::all().map_err(failed)?;
    let monitor = spot
        .and_then(|(x, y)| Monitor::from_point(x, y).ok())
        .or_else(|| {
            monitors
                .iter()
                .find(|monitor| monitor.is_primary().unwrap_or(false))
                .cloned()
        })
        .or_else(|| monitors.first().cloned())
        .ok_or("找不到螢幕")?;
    let mut pixels = desktop_pixels(&monitor)?;
    mask_windows(&mut pixels, masks);
    shrink(pixels.into(), shade)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn capture(_: Option<(i32, i32)>, _: Option<[f32; 4]>, _: &[[f32; 4]]) -> Result<Shot, String> {
    Err("這個系統還不能截取畫面".into())
}

#[cfg(any(target_os = "macos", windows))]
pub fn negative_source((x, y): (i32, i32)) -> Result<Vec<u8>, String> {
    let _permit = capture_permit()?;
    let monitor = xcap::Monitor::from_point(x, y).map_err(failed)?;
    jpeg(&desktop_pixels(&monitor)?.into(), 93)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn negative_source(_: (i32, i32)) -> Result<Vec<u8>, String> {
    Err("這個系統無法反色".into())
}

#[tauri::command]
pub async fn game_windows() -> Result<Vec<([u32; 2], String)>, String> {
    #[cfg(any(target_os = "macos", windows))]
    {
        let _permit = capture_permit()?;
        let windows = xcap::Window::all().map_err(failed)?;
        Ok(windows
            .into_iter()
            .filter_map(|window| {
                let title = window.title().ok()?;
                let pid = window.pid().ok()?;
                if pid == std::process::id()
                    || title.trim().is_empty()
                    || (STREAMING.load(Ordering::Acquire) && chat_window(&window))
                {
                    return None;
                }
                Some(([window.id().ok()?, pid], title))
            })
            .collect())
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    Err("這個系統無法擷取遊戲視窗".into())
}

#[cfg(any(target_os = "macos", windows))]
fn focused([id, pid]: [u32; 2]) -> Option<xcap::Window> {
    xcap::Window::all().ok()?.into_iter().find(|window| {
        window.id().ok() == Some(id)
            && window.pid().ok() == Some(pid)
            && window.is_focused().unwrap_or(false)
            && pid != std::process::id()
            && (!STREAMING.load(Ordering::Acquire) || !chat_window(window))
    })
}

/// Only keep a window id and process id in memory while a desktop remark is
/// pending. Do not take another screenshot or save window titles.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Foreground {
    window: [u32; 2],
    pub discussion: bool,
}

pub fn foreground() -> Option<Foreground> {
    #[cfg(any(target_os = "macos", windows))]
    {
        let active = xcap::Window::all()
            .ok()?
            .into_iter()
            .find(|window| window.is_focused().unwrap_or(false))?;
        let app = active.app_name().unwrap_or_default().to_ascii_lowercase();
        let discussion = [
            "codex", "chatgpt", "discord", "slack", "telegram", "claude", "teams", "loki",
        ]
        .iter()
        .any(|name| app.contains(name));
        Some(Foreground {
            window: [active.id().ok()?, active.pid().ok()?],
            discussion,
        })
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    None
}

pub fn game_active(target: [u32; 2]) -> bool {
    #[cfg(any(target_os = "macos", windows))]
    return focused(target).is_some();
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = target;
        false
    }
}

/// A single downscaled frame for the in-memory reaction window.
pub fn game_frame(target: [u32; 2]) -> Result<Option<DynamicImage>, String> {
    #[cfg(any(target_os = "macos", windows))]
    {
        let _permit = capture_permit()?;
        let Some(window) = focused(target) else {
            return Ok(None);
        };
        let raw = window.capture_image().map_err(failed)?;
        if !game_active(target) {
            return Ok(None);
        }
        let frame = fitted(raw.into(), 720);
        let sketch = Sketch::of(&frame, None);
        if sketch
            .levels
            .iter()
            .max()
            .unwrap_or(&0)
            .saturating_sub(*sketch.levels.iter().min().unwrap_or(&0))
            < 12
        {
            return Err("遊戲視窗沒有可用畫面，請試試無邊框視窗模式".into());
        }
        Ok(Some(frame))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = target;
        Err("這個系統無法擷取遊戲視窗".into())
    }
}

pub fn recent(frames: &[DynamicImage], include_still: bool) -> Result<Option<Shot>, String> {
    if frames.len() != 7 {
        return Ok(None);
    }
    let a = Sketch::of(&frames[0], None);
    let b = Sketch::of(&frames[6], None);
    let mean =
        |s: &Sketch| s.levels.iter().map(|v| u32::from(*v)).sum::<u32>() / s.levels.len() as u32;
    if mean(&b) < 20 && mean(&b) * 4 < mean(&a) {
        return Ok(None);
    }
    let middle = key_moment(frames);
    if !include_still && a.is_like(&b) && a.is_like(&Sketch::of(&frames[middle], None)) {
        return Ok(None);
    }
    strip(&[frames[0].clone(), frames[middle].clone(), frames[6].clone()]).map(Some)
}

/// One JPEG for image-only models. Never substitute the desktop for a game.
#[cfg(any(target_os = "macos", windows))]
pub fn game_strip(target: [u32; 2]) -> Result<Option<Shot>, String> {
    let _permit = capture_permit()?;
    let mut frames = Vec::with_capacity(7);
    let began = std::time::Instant::now();
    for index in 0..7 {
        let due = std::time::Duration::from_millis(index * 1300 / 6);
        std::thread::sleep(due.saturating_sub(began.elapsed()));
        let Some(window) = focused(target) else {
            return Ok(None);
        };
        let frame = window.capture_image().map_err(failed)?;
        if !game_active(target) {
            return Ok(None);
        }
        frames.push(fitted(frame.into(), 800));
    }
    // Only three pictures leave the client; prefer a brief event over a
    // redundant middle sample. The oldest and newest always keep their places.
    let middle = key_moment(&frames);
    let selected = frames.into_iter().enumerate().filter_map(|(index, frame)| {
        (index == 0 || index == middle || index == 6).then_some(frame)
    });
    let images: Vec<_> = selected.collect();
    strip(&images).map(Some)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn game_strip(_: [u32; 2]) -> Result<Option<Shot>, String> {
    Err("這個系統無法擷取遊戲視窗".into())
}

fn key_moment(frames: &[DynamicImage]) -> usize {
    let tiny: Vec<_> = frames
        .iter()
        .map(|frame| {
            frame
                .resize_exact(64, 36, FilterType::Triangle)
                .into_rgb8()
                .into_raw()
        })
        .collect();
    let last = tiny.len() - 1;
    let difference = |a: &[u8], b: &[u8]| -> u64 {
        a.iter()
            .zip(b)
            .map(|(x, y)| u64::from(x.abs_diff(*y)))
            .sum()
    };
    (1..last)
        .max_by_key(|&i| {
            let change = difference(&tiny[i], &tiny[0]).min(difference(&tiny[i], &tiny[last]));
            (change, std::cmp::Reverse(i.abs_diff(last / 2)))
        })
        .unwrap_or(last / 2)
}

fn strip(frames: &[DynamicImage]) -> Result<Shot, String> {
    let width = frames.iter().map(DynamicImage::width).max().unwrap_or(0);
    let height = frames.iter().map(DynamicImage::height).sum();
    let mut sheet = DynamicImage::new_rgb8(width, height);
    let mut y = 0;
    for frame in frames {
        image::imageops::replace(&mut sheet, frame, 0, y);
        y += i64::from(frame.height());
    }
    let mut shot = shrink(sheet, None)?;
    shot.frames = frames
        .iter()
        .map(|frame| jpeg(frame, 82))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(shot)
}

/// Every screen, the one with this point on it first.
#[cfg(any(target_os = "macos", windows))]
fn capture_all(spot: Option<(i32, i32)>) -> Result<Vec<Vec<u8>>, String> {
    use xcap::Monitor;

    let _permit = capture_permit()?;
    let first = spot
        .and_then(|(x, y)| Monitor::from_point(x, y).ok())
        .and_then(|monitor| monitor.id().ok());
    let mut monitors = Monitor::all().map_err(failed)?;
    // Keeps the order of the others.
    monitors.sort_by_key(|monitor| first.is_none() || monitor.id().ok() != first);
    let pictures: Vec<_> = monitors
        .iter()
        .filter_map(|monitor| desktop_pixels(monitor).ok())
        .map(|picture| to_show(picture.into()))
        .collect::<Result<_, _>>()?;
    match pictures.is_empty() {
        true => Err("無法截取畫面".into()),
        false => Ok(pictures),
    }
}

/// Keeps Loki's own windows out of pictures while it lives. They would cover
/// what the user is talking about.
#[cfg(any(target_os = "macos", windows))]
struct OutOfSight(Vec<tauri::WebviewWindow>);

#[cfg(any(target_os = "macos", windows))]
impl OutOfSight {
    fn new(app: &tauri::AppHandle) -> Self {
        use tauri::Manager;

        let windows = Self(app.webview_windows().into_values().collect());
        windows.protect(true);
        windows
    }

    fn protect(&self, is_hidden: bool) {
        for window in &self.0 {
            if let Err(error) = window.set_content_protected(is_hidden) {
                tracing::warn!(%error, "a window may be in the picture");
            }
        }
    }
}

#[cfg(any(target_os = "macos", windows))]
impl Drop for OutOfSight {
    fn drop(&mut self) {
        self.protect(false);
    }
}

/// Whether [`capture_screens`] can work here.
#[tauri::command]
pub fn can_show_screen() -> bool {
    cfg!(any(target_os = "macos", windows))
}

/// Pictures of all screens as JPEG in Base64, for the user to look at. They go
/// nowhere before the user says yes to one.
#[cfg(any(target_os = "macos", windows))]
#[tauri::command]
pub async fn capture_screens(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<Vec<String>, String> {
    use base64::{Engine, engine::general_purpose::STANDARD};

    /// One at a time, or the first to end would bring the windows back.
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    let _turn = TURN.lock().await;
    let _permit = CAMERA.try_read().map_err(|_| PAUSED)?;
    ask_permission();
    let spot = window.current_monitor().ok().flatten().map(|monitor| {
        let (at, size) = (monitor.position(), monitor.size());
        (at.x + size.width as i32 / 2, at.y + size.height as i32 / 2)
    });
    let unseen = OutOfSight::new(&app);
    tokio::time::sleep(VANISHING).await;
    let pictures = tauri::async_runtime::spawn_blocking(move || capture_all(spot)).await;
    drop(unseen);
    let pictures = pictures.map_err(|error| {
        tracing::error!(%error, "the screenshot failed");
        "無法截取畫面".to_owned()
    })??;
    Ok(pictures
        .into_iter()
        .map(|picture| STANDARD.encode(picture))
        .collect())
}

#[cfg(not(any(target_os = "macos", windows)))]
#[tauri::command]
pub async fn capture_screens() -> Result<Vec<String>, String> {
    Err("這個系統還不能截取畫面".into())
}

/// macOS asks the user the first time. Other systems need no permission.
pub fn ask_permission() {
    #[cfg(target_os = "macos")]
    core_graphics::access::ScreenCaptureAccess.request();
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};

    use super::*;

    #[tokio::test]
    async fn the_inbox_waits_for_existing_captures_and_excludes_new_ones() {
        let previous = generation();
        let old = CAMERA.try_read().unwrap();
        let mut pending = std::pin::pin!(pause());
        assert!(futures::poll!(&mut pending).is_pending());
        drop(old);
        let privacy = pending.await;
        assert!(paused());
        #[cfg(any(target_os = "macos", windows))]
        {
            assert_eq!(capture_permit().unwrap_err(), PAUSED);
            assert_eq!(game_frame([0, 0]).unwrap_err(), PAUSED);
            assert_eq!(capture_all(None).unwrap_err(), PAUSED);
            assert_eq!(negative_source((0, 0)).unwrap_err(), PAUSED);
            assert!(matches!(game_strip([0, 0]), Err(e) if e == PAUSED));
            assert!(matches!(capture(None, None, &[]), Err(e) if e == PAUSED));
        }
        drop(privacy);
        assert!(!paused());
        assert!(finish_if_current(previous).is_none());
        assert!(finish_if_current(generation()).is_some());
    }

    #[test]
    fn exclude_known_chat_and_broadcast_windows_from_game_and_desktop_capture() {
        for (app, title) in [
            ("OneComme.exe", "Chat"),
            ("わんコメ", ""),
            ("OBS Studio", ""),
            ("obs64.exe", "Preview"),
            ("", "OBS 33.0.3"),
            ("Browser", "Twitch Chat"),
            ("Browser", "YouTube Live Chat"),
            ("Browser", "直播聊天室"),
        ] {
            assert!(chat_surface(app, title));
        }
        assert!(!chat_surface("game.exe", "Minecraft"));
        assert!(!chat_surface("Obsidian", "Field notes"));
    }

    fn screen(window: Option<(u32, u32)>) -> DynamicImage {
        let mut picture = RgbImage::from_pixel(2_560, 1_440, Rgb([240, 240, 240]));
        if let Some((width, height)) = window {
            for (x, y) in (0..width).flat_map(|x| (0..height).map(move |y| (x, y))) {
                picture.put_pixel(x + 100, y + 100, Rgb([20, 20, 20]));
            }
        }
        picture.into()
    }

    #[test]
    fn masks_only_the_client_area_even_across_monitor_edges() {
        let mut pixels = image::RgbaImage::new(100, 100);
        mask_windows(&mut pixels, &[[-0.1, 0.5, 0.25, 1.2]]);
        assert_eq!(pixels.get_pixel(4, 90).0, [32, 32, 32, 255]);
        assert_eq!(pixels.get_pixel(70, 90).0, [0, 0, 0, 0]);
    }

    #[test]
    fn a_picture_is_made_small_and_a_ticking_clock_is_no_news() {
        let shot = shrink(screen(None), None).unwrap();
        let read = image::load_from_memory(&shot.jpeg).unwrap();
        assert_eq!((read.width(), read.height()), (1_440, 810));

        let clock = shrink(screen(Some((120, 30))), None).unwrap();
        assert!(shot.sketch.is_like(&clock.sketch));
        let window = shrink(screen(Some((900, 700))), None).unwrap();
        assert!(!shot.sketch.is_like(&window.sketch));
    }

    #[test]
    fn even_noise_is_small_enough_to_send() {
        let mut seed = 1_u32;
        let noise = RgbImage::from_fn(1_920, 1_920, |_, _| {
            let mut next = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            };
            Rgb([next(), next(), next()])
        });
        let shown = to_show(noise.into()).unwrap();
        assert!(shown.len() <= MAX_SHOWN_BYTES, "{}", shown.len());
        let plain = to_show(screen(None)).unwrap();
        let read = image::load_from_memory(&plain).unwrap();
        assert_eq!((read.width(), read.height()), (1_920, 1_080));
    }

    #[test]
    fn brief_game_events_survive_between_regular_samples() {
        let mut frames = vec![DynamicImage::new_rgb8(64, 36); 7];
        assert_eq!(key_moment(&frames), 3);
        frames[1] =
            DynamicImage::ImageRgb8(image::RgbImage::from_pixel(64, 36, image::Rgb([255, 0, 0])));
        assert_eq!(key_moment(&frames), 1);
    }

    #[test]
    fn only_an_active_sequence_yields_three_ordered_inputs() {
        let solid = |level| DynamicImage::ImageRgb8(RgbImage::from_pixel(80, 48, Rgb([level; 3])));
        let mut frames = vec![solid(100); 7];
        assert!(recent(&frames[..6], false).unwrap().is_none());
        assert!(recent(&frames, false).unwrap().is_none());
        // A player can react after a result has already settled.
        assert_eq!(recent(&frames, true).unwrap().unwrap().frames.len(), 3);
        frames[2] = solid(240);
        frames[6] = solid(0);
        assert!(recent(&frames, true).unwrap().is_none());
        assert!(recent(&frames, false).unwrap().is_none());
        frames[6] = solid(125);
        let shot = recent(&frames, false).unwrap().unwrap();
        assert_eq!(shot.frames.len(), 3);
        for (input, expected) in shot.frames.iter().zip([100, 240, 125]) {
            let decoded = image::load_from_memory(input).unwrap().to_luma8();
            assert!(decoded.get_pixel(30, 20)[0].abs_diff(expected) <= 3);
        }
    }

    #[test]
    fn game_frames_are_ordered_and_not_cropped() {
        let frames = [20, 110, 230].map(|level| {
            DynamicImage::ImageRgb8(image::RgbImage::from_pixel(80, 48, image::Rgb([level; 3])))
        });
        let shot = strip(&frames).unwrap();
        let decoded = image::load_from_memory(&shot.jpeg).unwrap().to_luma8();
        assert_eq!(decoded.dimensions(), (80, 144));
        for (y, level) in [(24, 20), (72, 110), (120, 230)] {
            assert!(decoded.get_pixel(40, y)[0].abs_diff(level) <= 3);
        }
    }

    #[test]
    fn a_walk_of_the_character_is_no_news() {
        let empty = shrink(screen(None), None).unwrap().sketch;
        // The picture has it from 100 to 400, on a screen of 2560 by 1440.
        let shade = [0.035, 0.065, 0.16, 0.28];
        let there = shrink(screen(Some((300, 300))), Some(shade))
            .unwrap()
            .sketch;
        assert!(there.is_like(&empty) && empty.is_like(&there));
        let unknown = shrink(screen(Some((300, 300))), None).unwrap().sketch;
        assert!(!unknown.is_like(&empty));
    }
}
