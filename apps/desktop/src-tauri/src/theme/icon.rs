//! Every character supplies its own local window and tray portrait.
//! A supplied icon.png always wins over a generated preview.
use image::{DynamicImage, ImageReader, RgbaImage, imageops::FilterType};
use std::{fs, io::Cursor, path::Path};

use super::{Avatar, MAX_IMAGE_BYTES, Themes, is_builtin, plain_size};

const AUTO: &str = "icon.auto.png";
const SIDE: u32 = 256;

fn decode(bytes: &[u8]) -> Option<RgbaImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(160 * 1024 * 1024);
    reader.limits(limits);
    Some(reader.decode().ok()?.into_rgba8())
}

fn portrait(frame: &RgbaImage) -> Option<RgbaImage> {
    let (mut left, mut top, mut right, mut bottom) = (frame.width(), frame.height(), 0, 0);
    for (x, y, pixel) in frame.enumerate_pixels() {
        if pixel[3] > 24 {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    if right <= left || bottom <= top {
        return None;
    }
    let part = image::imageops::crop_imm(frame, left, top, right - left, bottom - top).to_image();
    let fitted = DynamicImage::ImageRgba8(part).resize(SIDE - 8, SIDE - 8, FilterType::Lanczos3);
    let mut icon = RgbaImage::new(SIDE, SIDE);
    image::imageops::replace(
        &mut icon,
        &fitted,
        i64::from((SIDE - fitted.width()) / 2),
        i64::from((SIDE - fitted.height()) / 2),
    );
    Some(icon)
}

fn from_sheet(avatar: &Avatar, png: &[u8]) -> Option<RgbaImage> {
    let image = decode(png)?;
    let width = avatar.frame.width;
    let height = avatar.frame.height;
    let idle = avatar.actions.get("idle")?;
    let y = idle.row.checked_mul(height)?;
    if width > image.width() || y.checked_add(height)? > image.height() {
        return None;
    }
    for index in 0..idle.frames {
        let x = index.checked_mul(width)?;
        if x.checked_add(width)? > image.width() {
            break;
        }
        let frame = image::imageops::crop_imm(&image, x, y, width, height).to_image();
        if let Some(icon) = portrait(&frame) {
            return Some(icon);
        }
    }
    None
}

fn load(path: &Path) -> Option<RgbaImage> {
    if plain_size(path)? > MAX_IMAGE_BYTES {
        return None;
    }
    decode(&fs::read(path).ok()?)
}

fn cache(dir: &Path, icon: &RgbaImage) {
    let Ok(mut file) = tempfile::NamedTempFile::new_in(dir) else {
        return;
    };
    if icon.write_to(&mut file, image::ImageFormat::Png).is_ok() {
        let _ = file.persist(dir.join(AUTO));
    }
}

impl Themes {
    pub fn icon(&self, id: &str) -> Option<RgbaImage> {
        if is_builtin(id) {
            let (avatar, sheet) = self.avatar(id).ok()?;
            return from_sheet(&avatar, &sheet);
        }
        let dir = self.path(id).ok()?;
        if let Some(custom) = load(&dir.join("icon.png")).and_then(|source| portrait(&source)) {
            return Some(custom);
        }
        let avatar = self.manifest(id).ok()?.avatar?;
        let auto = dir.join(AUTO);
        let sheet = dir.join(&avatar.image);
        let modified = |path: &Path| fs::metadata(path).ok()?.modified().ok();
        if let (Some(cached), Some(source)) = (modified(&auto), modified(&sheet))
            && cached >= source
            && let Some(icon) = load(&auto)
            && icon.dimensions() == (SIDE, SIDE)
        {
            return Some(icon);
        }
        let (avatar, picture) = self.avatar(id).ok()?;
        let icon = from_sheet(&avatar, &picture)?;
        cache(&dir, &icon);
        Some(icon)
    }

    pub(super) fn make_icon(&self, id: &str, avatar: &Avatar, sheet: &[u8]) -> Result<(), String> {
        let dir = self.path(id)?;
        if let Some(icon) = from_sheet(avatar, sheet) {
            cache(&dir, &icon);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_built_in_characters_have_different_transparent_icons() {
        let temp = tempfile::tempdir().unwrap();
        let themes = Themes::new(temp.path());
        let fox = themes.icon(super::super::BUILT_IN).unwrap();
        let imp = themes.icon(super::super::CLASSIC).unwrap();
        assert_eq!(fox.dimensions(), (256, 256));
        assert_ne!(fox, imp);
        for icon in [fox, imp] {
            assert_eq!(icon.get_pixel(0, 0)[3], 0);
            assert!(icon.pixels().any(|pixel| pixel[3] > 200));
        }
    }

    #[test]
    fn a_new_sheet_also_makes_an_icon_and_a_custom_one_wins() {
        let temp = tempfile::tempdir().unwrap();
        let themes = Themes::new(temp.path());
        let base = themes.get(super::super::BUILT_IN).unwrap();
        let sheet = super::super::LOKI_SHEET;
        let made = themes
            .with_character(base, "Fox".into(), "a fox".into(), sheet)
            .unwrap();
        let folder = themes.path(&made.id).unwrap();
        let auto = folder.join(AUTO);
        assert!(auto.is_file());
        let expected = themes.icon(&made.id).unwrap();
        fs::remove_file(&auto).unwrap();
        assert_eq!(themes.icon(&made.id).unwrap(), expected);
        assert!(auto.exists());
        fs::write(&auto, b"bad").unwrap();
        assert_eq!(themes.icon(&made.id).unwrap(), expected);
        RgbaImage::from_pixel(8, 8, image::Rgba([12, 63, 249, 255]))
            .save(folder.join("icon.png"))
            .unwrap();
        assert_eq!(
            themes.icon(&made.id).unwrap().get_pixel(128, 128).0,
            [12, 63, 249, 255]
        );
    }
}
