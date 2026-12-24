//! Makes a picture small enough to send, and nothing but a picture: whatever
//! else the file held, such as where it was taken, is left behind.

use std::{borrow::Cow, io::Cursor};

use image::{
    DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits,
    codecs::{jpeg::JpegEncoder, webp::WebPEncoder},
    imageops::FilterType,
    metadata::Orientation,
};

use super::{Picture, PictureError};

const MAX_SIDE: u32 = 20_000;
/// Room for a photo of 100 million pixels.
const MAX_DECODED_BYTES: u64 = 320 * 1024 * 1024;
const MAX_PROFILE_BYTES: usize = 64 * 1024;
const MAX_LOSSLESS: u32 = 64;
const PNG_MARK: &[u8] = b"\x89PNG\r\n\x1a\n";
const ICON_MARK: &[u8] = b"\0\0\x01\0";
const JPEG_QUALITY: u8 = 85;
const JPEG: &str = "image/jpeg";
const WHITE: image::Rgba<u8> = image::Rgba([255; 4]);

impl From<image::ImageError> for PictureError {
    fn from(_: image::ImageError) -> Self {
        Self::NotAPicture
    }
}

/// Bytes 16 to 20 of a color profile name the colors that it is for.
fn is_for_rgb(profile: &[u8]) -> bool {
    profile.len() <= MAX_PROFILE_BYTES && profile.get(16..20) == Some(b"RGB ")
}

/// Whether no part of a WebP says that it is longer than the file. The decoder
/// believes it, and makes room for up to 4 GB before it reads.
fn has_honest_parts(webp: &[u8]) -> bool {
    const PART_HEADER: usize = 8;
    let size_at = |at: usize| {
        let size = webp.get(at + 4..at + PART_HEADER)?;
        u32::from_le_bytes(size.try_into().ok()?).try_into().ok()
    };
    let end = size_at(0).unwrap_or(0_usize).saturating_add(PART_HEADER);
    let mut at = 12;
    while at < end {
        let Some(size) = size_at(at) else {
            return true;
        };
        at += PART_HEADER;
        if size > webp.len() - at {
            return false;
        }
        at += size.next_multiple_of(2);
    }
    true
}

/// The best picture in an icon file: a PNG as it is, or an icon file with only
/// that one in it. The icon decoder reads a PNG without any limit, and one can
/// unpack to many gigabytes.
fn best_in_icon(icon: &[u8]) -> Option<Cow<'_, [u8]>> {
    const HEAD: usize = 6;
    const ENTRY: usize = 16;
    let count = usize::from(u16::from_le_bytes([*icon.get(4)?, *icon.get(5)?]));
    // A side of 256 is written as 0.
    let side = |entry: &[u8]| (entry[0].wrapping_sub(1), entry[6]);
    let entry = icon
        .get(HEAD..)?
        .chunks_exact(ENTRY)
        .take(count)
        .max_by_key(|entry| side(entry))?;
    let number = |at: usize| {
        let bytes = entry.get(at..at + 4)?.try_into().ok()?;
        usize::try_from(u32::from_le_bytes(bytes)).ok()
    };
    let (size, start) = (number(8)?, number(12)?);
    let picture = icon.get(start..start.checked_add(size)?)?;
    if picture.starts_with(PNG_MARK) {
        return Some(Cow::Borrowed(picture));
    }
    let mut alone = vec![0, 0, 1, 0, 1, 0];
    alone.extend_from_slice(&entry[..12]);
    alone.extend(u32::try_from(HEAD + ENTRY).ok()?.to_le_bytes());
    alone.extend_from_slice(picture);
    Some(Cow::Owned(alone))
}

fn fit(image: DynamicImage, longest: u32) -> DynamicImage {
    let side = image.width().max(image.height());
    if side <= longest {
        return image;
    }
    // Fast and rough first, because a careful filter takes long on a big photo.
    let image = if side > longest * 3 {
        image.thumbnail(longest * 2, longest * 2)
    } else {
        image
    };
    image.resize(longest, longest, FilterType::CatmullRom)
}

fn encode(image: DynamicImage, profile: Option<Vec<u8>>) -> Result<Picture, PictureError> {
    let (width, height) = (image.width(), image.height());
    let mut data = Vec::new();
    let see_through =
        image.color().has_alpha() && image.to_rgba8().pixels().any(|pixel| pixel.0[3] < u8::MAX);
    // On few pixels, every flaw of a JPEG shows.
    let is_icon = width.max(height) <= MAX_LOSSLESS;
    let media_type = if see_through || is_icon {
        let mut encoder = WebPEncoder::new_lossless(&mut data);
        if let Some(profile) = profile {
            // Only a format without profiles refuses one.
            let _ = encoder.set_icc_profile(profile);
        }
        image.into_rgba8().write_with_encoder(encoder)?;
        "image/webp"
    } else {
        let mut encoder = JpegEncoder::new_with_quality(&mut data, JPEG_QUALITY);
        if let Some(profile) = profile {
            let _ = encoder.set_icc_profile(profile);
        }
        image.into_rgb8().write_with_encoder(encoder)?;
        JPEG
    };
    Ok(Picture {
        media_type,
        data,
        width,
        height,
    })
}

/// Without colors that shine through: what is behind them becomes white.
pub(super) fn jpeg(bytes: &[u8], longest: u32) -> Result<Vec<u8>, PictureError> {
    let picture = shrink(bytes, longest)?;
    if picture.media_type == JPEG {
        return Ok(picture.data);
    }
    let image = image::load_from_memory(&picture.data)?.into_rgba8();
    let mut sheet = image::RgbaImage::from_pixel(image.width(), image.height(), WHITE);
    image::imageops::overlay(&mut sheet, &image, 0, 0);
    let mut data = Vec::new();
    DynamicImage::from(sheet)
        .into_rgb8()
        .write_with_encoder(JpegEncoder::new_with_quality(&mut data, JPEG_QUALITY))?;
    Ok(data)
}

/// The first frame, upright, with at most `longest` pixels on its long side.
pub(super) fn shrink(bytes: &[u8], longest: u32) -> Result<Picture, PictureError> {
    let bytes = if bytes.starts_with(ICON_MARK) {
        best_in_icon(bytes).ok_or(PictureError::NotAPicture)?
    } else {
        Cow::Borrowed(bytes)
    };
    let bytes = bytes.as_ref();
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| PictureError::NotAPicture)?;
    let is_known = matches!(
        reader.format(),
        Some(
            ImageFormat::Jpeg
                | ImageFormat::Png
                | ImageFormat::WebP
                | ImageFormat::Gif
                | ImageFormat::Ico
        )
    );
    if !is_known {
        return Err(PictureError::NotAPicture);
    }
    if reader.format() == Some(ImageFormat::WebP) && !has_honest_parts(bytes) {
        return Err(PictureError::NotAPicture);
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    if decoder.total_bytes() > MAX_DECODED_BYTES {
        return Err(PictureError::TooBig);
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let profile = decoder.icc_profile().ok().flatten();
    let mut image = fit(DynamicImage::from_decoder(decoder)?, longest);
    image.apply_orientation(orientation);
    encode(image, profile.filter(|profile| is_for_rgb(profile)))
}

#[cfg(test)]
pub(super) mod tests {
    use image::{Rgb, RgbImage, Rgba, RgbaImage};

    use super::*;

    pub fn photo(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
        let image = RgbImage::from_fn(width, height, |x, _| {
            Rgb([if x < width / 2 { 250 } else { 5 }, 40, 40])
        });
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    /// A JPEG with the tag that phones write when they are held upright.
    fn sideways(mut jpeg: Vec<u8>) -> Vec<u8> {
        let mut exif = b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01".to_vec();
        exif.extend(b"\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0");
        jpeg.splice(2..2, exif);
        jpeg
    }

    #[test]
    fn makes_big_pictures_small_and_leaves_small_ones() {
        for format in [
            ImageFormat::Jpeg,
            ImageFormat::Png,
            ImageFormat::WebP,
            ImageFormat::Gif,
        ] {
            let picture = shrink(&photo(1600, 800, format), 720).unwrap();
            assert_eq!((picture.width, picture.height), (720, 360), "{format:?}");
            assert_eq!(picture.media_type, "image/jpeg");
            let again = image::load_from_memory(&picture.data).unwrap();
            assert_eq!((again.width(), again.height()), (720, 360));
        }
        let small = shrink(&photo(30, 20, ImageFormat::Png), 720).unwrap();
        assert_eq!((small.width, small.height), (30, 20));
        let mut icon = Cursor::new(Vec::new());
        RgbaImage::from_pixel(128, 128, Rgba([9, 9, 9, 255]))
            .write_to(&mut icon, ImageFormat::Ico)
            .unwrap();
        let icon = shrink(&icon.into_inner(), 64).unwrap();
        assert_eq!((icon.media_type, icon.width), ("image/webp", 64));
        let thin = shrink(&photo(5_000, 1, ImageFormat::Png), 720).unwrap();
        assert_eq!((thin.width, thin.height), (720, 1));
    }

    /// An icon file with these in it, each with the side that it claims.
    fn icon(pictures: &[(u8, &[u8])]) -> Vec<u8> {
        let count = u8::try_from(pictures.len()).unwrap();
        let mut file = vec![0, 0, 1, 0, count, 0];
        let mut start = 6 + 16 * pictures.len();
        for (side, picture) in pictures {
            file.extend([*side, *side, 0, 0, 1, 0, 32, 0]);
            for number in [picture.len(), start] {
                file.extend(u32::try_from(number).unwrap().to_le_bytes());
            }
            start += picture.len();
        }
        pictures
            .iter()
            .for_each(|(_, picture)| file.extend(*picture));
        file
    }

    #[test]
    fn takes_the_best_picture_of_an_icon_and_holds_it_to_the_limits() {
        let png = |side| photo(side, side, ImageFormat::Png);
        let (small, large) = (png(16), png(256));
        for order in [
            [(16, &small[..]), (0, &large[..])],
            [(0, &large[..]), (16, &small[..])],
        ] {
            assert_eq!(shrink(&icon(&order), 64).unwrap().width, 64);
        }
        // Two pixels of 32 bits, and the mask that counts as two rows more.
        let mut drawn = Vec::new();
        for number in [40_u32, 1, 2, 0x0020_0001, 0, 0, 0, 0, 0, 0] {
            drawn.extend(number.to_le_bytes());
        }
        drawn.extend([10, 20, 30, 255, 0, 0, 0, 0]);
        let picture = shrink(&icon(&[(1, &drawn)]), 64).unwrap();
        assert_eq!((picture.width, picture.height), (1, 1));

        let mut wide = png(8);
        wide[16..20].copy_from_slice(&60_000_u32.to_be_bytes());
        let mut cut = icon(&[(16, &small)]);
        cut.truncate(60);
        for bad in [icon(&[(8, &wide)]), icon(&[]), cut, ICON_MARK.to_vec()] {
            assert!(shrink(&bad, 64).is_err());
        }
        // One icon file inside another is not opened again.
        let inner = icon(&[(16, &small)]);
        assert!(shrink(&icon(&[(16, &inner)]), 64).is_err());
    }

    #[test]
    fn a_png_in_an_icon_never_reaches_the_icon_decoder() {
        let png = photo(16, 16, ImageFormat::Png);
        let file = icon(&[(16, &png)]);
        assert!(matches!(best_in_icon(&file), Some(Cow::Borrowed(found)) if found == png));
    }

    #[test]
    fn turns_photos_upright_and_drops_what_the_camera_wrote() {
        let original = sideways(photo(400, 200, ImageFormat::Jpeg));
        let picture = shrink(&original, 720).unwrap();
        assert_eq!((picture.width, picture.height), (200, 400));
        let turned = image::load_from_memory(&picture.data).unwrap().into_rgb8();
        assert!(turned.get_pixel(100, 20).0[0] > 200, "left is now on top");
        assert!(turned.get_pixel(100, 380).0[0] < 60);
        let holds_exif = |bytes: &[u8]| bytes.windows(4).any(|part| part == b"Exif");
        assert!(holds_exif(&original) && !holds_exif(&picture.data));
    }

    #[test]
    fn keeps_what_is_see_through() {
        let write = |alpha| {
            let mut bytes = Cursor::new(Vec::new());
            RgbaImage::from_pixel(900, 900, Rgba([9, 9, 9, alpha]))
                .write_to(&mut bytes, ImageFormat::Png)
                .unwrap();
            shrink(&bytes.into_inner(), 720).unwrap()
        };
        let glass = write(100);
        assert_eq!((glass.media_type, glass.width), ("image/webp", 720));
        let again = image::load_from_memory(&glass.data).unwrap().into_rgba8();
        assert_eq!(again.get_pixel(5, 5).0[3], 100);
        assert_eq!(write(255).media_type, "image/jpeg");
    }

    #[test]
    fn keeps_a_color_profile_only_for_its_own_colors() {
        let mut profile = vec![0; 128];
        profile[16..20].copy_from_slice(b"RGB ");
        assert!(is_for_rgb(&profile));
        let mut jpeg = Vec::new();
        let mut encoder = JpegEncoder::new(&mut jpeg);
        encoder.set_icc_profile(profile.clone()).unwrap();
        RgbImage::new(20, 20).write_with_encoder(encoder).unwrap();
        let kept = shrink(&jpeg, 720).unwrap().data;
        assert!(kept.windows(128).any(|part| part == profile));
        profile[16..20].copy_from_slice(b"CMYK");
        assert!(!is_for_rgb(&profile) && !is_for_rgb(b""));
    }

    #[test]
    fn refuses_what_is_no_picture_or_unpacks_to_too_much() {
        for bytes in [
            &b""[..],
            b"hello",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>",
            b"\x89PNG\r\n\x1a\nnothing",
            b"BM\0\0\0\0",
        ] {
            assert_eq!(shrink(bytes, 720), Err(PictureError::NotAPicture));
        }
        // Has a part that says it is 4 GB long, after the picture.
        let mut webp = photo(8, 8, ImageFormat::WebP);
        let plain = webp.split_off(12);
        webp.extend(b"VP8X\x0a\0\0\0\x08\0\0\0\x07\0\0\x07\0\0");
        webp.extend(plain);
        let with_exif = |size: u32| {
            let mut webp = webp.clone();
            webp.extend(b"EXIF");
            webp.extend(size.to_le_bytes());
            webp.extend([0; 4]);
            let length = u32::try_from(webp.len() - 8).unwrap();
            webp[4..8].copy_from_slice(&length.to_le_bytes());
            webp
        };
        assert_eq!(shrink(&with_exif(4), 720).unwrap().width, 8);
        let bomb = shrink(&with_exif(0xffff_ff00), 720);
        assert_eq!(bomb, Err(PictureError::NotAPicture));
        // Says that it is 60000 pixels wide, in a few bytes.
        let mut png = photo(8, 8, ImageFormat::Png);
        png[16..20].copy_from_slice(&60_000_u32.to_be_bytes());
        assert!(shrink(&png, 720).is_err());
    }
}
