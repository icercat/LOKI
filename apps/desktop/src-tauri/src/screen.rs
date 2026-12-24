//! A picture of the screen, small enough for a model.

use image::{DynamicImage, codecs::jpeg::JpegEncoder, imageops::FilterType};

/// Text on a full HD screen can still be read at this size.
const LONGEST: u32 = 1_440;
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

fn shrink(picture: DynamicImage, shade: Option<[f32; 4]>) -> Result<Shot, String> {
    let picture = if picture.width().max(picture.height()) > LONGEST {
        picture.resize(LONGEST, LONGEST, FilterType::Triangle)
    } else {
        picture
    };
    let mut jpeg = Vec::new();
    picture
        .to_rgb8()
        .write_with_encoder(JpegEncoder::new_with_quality(&mut jpeg, QUALITY))
        .map_err(|error| format!("無法處理截圖：{error}"))?;
    Ok(Shot {
        sketch: Sketch::of(&picture, shade),
        jpeg,
    })
}

/// The screen with this point on it, or the main one. `shade` is the part of it
/// where a change does not count.
#[cfg(any(target_os = "macos", windows))]
pub fn capture(spot: Option<(i32, i32)>, shade: Option<[f32; 4]>) -> Result<Shot, String> {
    use xcap::Monitor;

    #[cfg(target_os = "macos")]
    if !core_graphics::access::ScreenCaptureAccess.preflight() {
        // Without it macOS hands out a picture of the bare desktop.
        return Err("請在系統設定的「隱私權與安全性」允許 Loki 錄製螢幕，再重新開啟 Loki".into());
    }
    let failed = |error: xcap::XCapError| {
        tracing::warn!(%error, "no screenshot");
        "無法截取畫面".to_owned()
    };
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
    shrink(monitor.capture_image().map_err(failed)?.into(), shade)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn capture(_: Option<(i32, i32)>, _: Option<[f32; 4]>) -> Result<Shot, String> {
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
