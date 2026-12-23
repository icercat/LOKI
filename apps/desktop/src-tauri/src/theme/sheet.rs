//! Turns a generated picture into clean frames: the background goes, every
//! pose stands on the same spot, and a white edge keeps it visible anywhere.

use std::{collections::VecDeque, io::Cursor};

use image::{
    ImageBuffer, ImageFormat, ImageReader, Limits, Rgba, RgbaImage,
    imageops::{FilterType, resize},
};

pub const COLUMNS: u32 = 4;
pub const ROWS: u32 = 7;
/// The same as in the built-in theme, whose timing imported sheets use.
const WIDTH: u32 = 384;
const HEIGHT: u32 = 410;
const FLOOR: u32 = 398;
const MARGIN: u32 = 8;
const RIM: i32 = 5;
const MAX_SIDE: u32 = 4096;
/// Smaller specks are noise. As a share of one cell.
const MIN_PART: f32 = 0.0005;
/// Colour distance from the background where a pixel starts and ends blending.
const KEY_FROM: f32 = 0.08;
const KEY_TO: f32 = 0.55;

type Picture = ImageBuffer<Rgba<f32>, Vec<f32>>;

#[derive(Clone, Copy)]
struct Bounds {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}

impl Bounds {
    fn join(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

pub fn cut(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let unreadable = |error: &dyn std::fmt::Display| format!("無法讀取圖片：{error}");
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| unreadable(&error))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let source = reader
        .decode()
        .map_err(|error| unreadable(&error))?
        .into_rgba8();
    if source.width() < COLUMNS * 32 || source.height() < ROWS * 32 {
        return Err("圖片太小，建議至少 1024 × 1792".into());
    }

    let picture = without_background(&source);
    let poses = find_poses(&picture)?;
    let sheet = arrange(&picture, &poses);
    let mut png = Cursor::new(Vec::new());
    sheet
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    Ok(png.into_inner())
}

/// Colours come out multiplied by their opacity, ready for resizing.
fn without_background(source: &RgbaImage) -> Picture {
    let (width, height) = source.dimensions();
    let clear = source.pixels().filter(|pixel| pixel.0[3] < 128).count();
    let has_alpha = clear * 10 > source.pixels().len();
    let edge = |channel: usize| {
        let mut values: Vec<u8> = (0..width)
            .flat_map(|x| [(x, 0), (x, height - 1)])
            .chain((0..height).flat_map(|y| [(0, y), (width - 1, y)]))
            .map(|(x, y)| source.get_pixel(x, y).0[channel])
            .collect();
        values.sort_unstable();
        f32::from(values[values.len() / 2]) / 255.0
    };
    let back = [edge(0), edge(1), edge(2)];
    ImageBuffer::from_fn(width, height, |x, y| {
        let [r, g, b, a] = source
            .get_pixel(x, y)
            .0
            .map(|value| f32::from(value) / 255.0);
        if has_alpha {
            return Rgba([r * a, g * a, b * a, a]);
        }
        let color = [r, g, b];
        let distance = color
            .iter()
            .zip(back)
            .map(|(one, other)| (one - other).powi(2))
            .sum::<f32>()
            .sqrt();
        let alpha = ((distance - KEY_FROM) / (KEY_TO - KEY_FROM)).clamp(0.0, 1.0);
        // What is left once the background's share is taken out.
        let own =
            |channel: usize| (color[channel] - (1.0 - alpha) * back[channel]).clamp(0.0, alpha);
        let kept = [own(0), own(1), own(2)];
        let kept = if alpha < 1.0 {
            without_tint(kept, back)
        } else {
            kept
        };
        Rgba([kept[0], kept[1], kept[2], alpha])
    })
}

/// Edges also reflect a strong background colour. Takes out what all of its
/// strong channels have in excess of its weak ones.
fn without_tint(color: [f32; 3], back: [f32; 3]) -> [f32; 3] {
    let is_strong = back.map(|value| value > 0.5);
    let of = |strong: bool| {
        color
            .into_iter()
            .zip(is_strong)
            .filter(move |(_, is)| *is == strong)
            .map(|(value, _)| value)
    };
    let excess = of(true).fold(f32::MAX, f32::min) - of(false).fold(0.0, f32::max);
    if of(false).next().is_none() || of(true).next().is_none() || excess <= 0.0 {
        return color;
    }
    std::array::from_fn(|channel| {
        if is_strong[channel] {
            color[channel] - excess
        } else {
            color[channel]
        }
    })
}

/// Bounds of the pose in each cell. A pose may lean over its cell's edge, so
/// whole shapes are assigned by where their middle is.
fn find_poses(picture: &Picture) -> Result<Vec<Bounds>, String> {
    let (width, height) = picture.dimensions();
    let smallest = (width * height) as f32 / (COLUMNS * ROWS) as f32 * MIN_PART;
    let mut seen = vec![false; (width * height) as usize];
    let mut poses: Vec<Option<Bounds>> = vec![None; (COLUMNS * ROWS) as usize];
    let is_solid = |x: u32, y: u32| picture.get_pixel(x, y).0[3] > 0.5;

    for start in 0..width * height {
        let (x, y) = (start % width, start / width);
        if seen[start as usize] || !is_solid(x, y) {
            continue;
        }
        seen[start as usize] = true;
        let mut bounds = Bounds {
            left: x,
            top: y,
            right: x + 1,
            bottom: y + 1,
        };
        let mut size = 0_u32;
        let mut queue = VecDeque::from([(x, y)]);
        while let Some((x, y)) = queue.pop_front() {
            size += 1;
            bounds = bounds.join(Bounds {
                left: x,
                top: y,
                right: x + 1,
                bottom: y + 1,
            });
            let around = [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ];
            for (x, y) in around {
                if x < width && y < height && is_solid(x, y) {
                    let place = (y * width + x) as usize;
                    if !seen[place] {
                        seen[place] = true;
                        queue.push_back((x, y));
                    }
                }
            }
        }
        if (size as f32) < smallest {
            continue;
        }
        let column = (bounds.left + bounds.right) / 2 * COLUMNS / width;
        let row = (bounds.top + bounds.bottom) / 2 * ROWS / height;
        let pose = &mut poses[(row * COLUMNS + column) as usize];
        *pose = Some(pose.map_or(bounds, |known| known.join(bounds)));
    }

    poses
        .into_iter()
        .enumerate()
        .map(|(place, pose)| {
            let place = place as u32;
            let (row, column) = (place / COLUMNS + 1, place % COLUMNS + 1);
            let pose = pose.ok_or_else(|| {
                format!("第 {row} 排第 {column} 格沒有角色，圖片需要 {COLUMNS} 欄 {ROWS} 排")
            })?;
            let too_wide = pose.right - pose.left > width / COLUMNS * 3 / 2;
            let too_tall = pose.bottom - pose.top > height / ROWS * 3 / 2;
            if too_wide || too_tall {
                return Err(format!(
                    "第 {row} 排第 {column} 格和旁邊連在一起，請重新產生圖片"
                ));
            }
            Ok(pose)
        })
        .collect()
}

/// The middle of the feet, which raised arms and tools do not move.
fn middle_of_feet(picture: &Picture, pose: Bounds) -> f32 {
    let from = pose.bottom - ((pose.bottom - pose.top) / 10).max(1);
    let columns = || {
        (pose.left..pose.right)
            .filter(|x| (from..pose.bottom).any(|y| picture.get_pixel(*x, y).0[3] > 0.5))
    };
    match (columns().min(), columns().max()) {
        (Some(left), Some(right)) => (left + right + 1) as f32 / 2.0,
        _ => (pose.left + pose.right) as f32 / 2.0,
    }
}

fn arrange(picture: &Picture, poses: &[Bounds]) -> RgbaImage {
    let feet: Vec<f32> = poses
        .iter()
        .map(|pose| middle_of_feet(picture, *pose))
        .collect();
    let floors: Vec<u32> = poses
        .chunks(COLUMNS as usize)
        .map(|row| row.iter().map(|pose| pose.bottom).max().unwrap_or(0))
        .collect();
    // One scale for all, or the character would change size between actions.
    let (mut reach, mut rise) = (1.0_f32, 1.0_f32);
    for (place, pose) in poses.iter().enumerate() {
        reach = reach
            .max(feet[place] - pose.left as f32)
            .max(pose.right as f32 - feet[place]);
        rise = rise.max((floors[place / COLUMNS as usize] - pose.top) as f32);
    }
    let scale = ((WIDTH / 2 - MARGIN) as f32 / reach).min((FLOOR - MARGIN) as f32 / rise);

    let mut sheet = RgbaImage::new(WIDTH * COLUMNS, HEIGHT * ROWS);
    for (place, pose) in poses.iter().enumerate() {
        let (width, height) = (pose.right - pose.left, pose.bottom - pose.top);
        let part =
            image::imageops::crop_imm(picture, pose.left, pose.top, width, height).to_image();
        let size = |length: u32| ((length as f32 * scale).round() as u32).max(1);
        let part = resize(&part, size(width), size(height), FilterType::CatmullRom);
        let left = WIDTH as f32 / 2.0 - (feet[place] - pose.left as f32) * scale;
        let lift = (floors[place / COLUMNS as usize] - pose.bottom) as f32 * scale;
        let top = FLOOR as f32 - lift - part.height() as f32;
        let frame = with_rim(&part, left.round() as i32, top.round() as i32);
        let place = place as u32;
        let (x, y) = (place % COLUMNS * WIDTH, place / COLUMNS * HEIGHT);
        image::imageops::replace(&mut sheet, &frame, i64::from(x), i64::from(y));
    }
    sheet
}

fn with_rim(part: &Picture, left: i32, top: i32) -> RgbaImage {
    let at = |x: i32, y: i32| {
        let (x, y) = (x - left, y - top);
        let inside =
            (0..part.width() as i32).contains(&x) && (0..part.height() as i32).contains(&y);
        if inside {
            part.get_pixel(x as u32, y as u32).0
        } else {
            [0.0; 4]
        }
    };
    let near: Vec<(i32, i32, f32)> = (-RIM..=RIM)
        .flat_map(|dy| (-RIM..=RIM).map(move |dx| (dx, dy)))
        .map(|(dx, dy)| {
            (
                dx,
                dy,
                (RIM as f32 + 0.5 - (dx as f32).hypot(dy as f32)).clamp(0.0, 1.0),
            )
        })
        .filter(|(_, _, share)| *share > 0.0)
        .collect();
    RgbaImage::from_fn(WIDTH, HEIGHT, |x, y| {
        let (x, y) = (x as i32, y as i32);
        let own = at(x, y);
        let alpha = own[3].clamp(0.0, 1.0);
        let rim = if alpha >= 1.0 {
            1.0
        } else {
            near.iter()
                .map(|(dx, dy, share)| share * at(x + dx, y + dy)[3].clamp(0.0, 1.0))
                .fold(alpha, f32::max)
        };
        if rim <= 0.0 {
            return Rgba([0; 4]);
        }
        // The pose over white, where the white shows as far as the rim goes.
        let white = rim - alpha * rim;
        let total = alpha + white;
        let mix =
            |channel: usize| ((own[channel].clamp(0.0, 1.0) + white) / total * 255.0).round() as u8;
        Rgba([
            mix(0),
            mix(1),
            mix(2),
            (total.min(1.0) * 255.0).round() as u8,
        ])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One blob per cell on magenta; `skip` leaves a cell empty.
    fn picture(skip: Option<u32>) -> Vec<u8> {
        let (cell_w, cell_h) = (100, 120);
        let image = RgbaImage::from_fn(cell_w * COLUMNS, cell_h * ROWS, |x, y| {
            let place = y / cell_h * COLUMNS + x / cell_w;
            let (dx, dy) = ((x % cell_w) as i32 - 50, (y % cell_h) as i32 - 60);
            if skip != Some(place) && dx * dx + dy * dy < 30 * 30 {
                Rgba([20, 20, 30, 255])
            } else {
                Rgba([255, 0, 255, 255])
            }
        });
        let mut png = Cursor::new(Vec::new());
        image.write_to(&mut png, ImageFormat::Png).unwrap();
        png.into_inner()
    }

    #[test]
    fn poses_stand_on_the_floor_without_their_background() {
        let sheet = image::load_from_memory(&cut(&picture(None)).unwrap())
            .unwrap()
            .into_rgba8();
        assert_eq!(sheet.dimensions(), (WIDTH * COLUMNS, HEIGHT * ROWS));
        for place in 0..COLUMNS * ROWS {
            let (x, y) = (place % COLUMNS * WIDTH, place / COLUMNS * HEIGHT);
            assert_eq!(sheet.get_pixel(x, y).0[3], 0, "clear corner");
            let foot = sheet.get_pixel(x + WIDTH / 2, y + FLOOR - 6).0;
            assert!(foot[3] == 255 && foot[0] < 60, "{foot:?}");
            assert_eq!(
                sheet.get_pixel(x + WIDTH / 2, y + FLOOR + 3).0,
                [255; 4],
                "rim"
            );
        }
        let is_magenta = |p: &Rgba<u8>| p.0[3] > 40 && p.0[0] > 180 && p.0[1] < 90 && p.0[2] > 180;
        assert!(!sheet.pixels().any(is_magenta));
    }

    #[test]
    fn says_what_is_wrong_with_a_picture() {
        assert!(
            cut(&picture(Some(5)))
                .unwrap_err()
                .contains("第 2 排第 2 格")
        );
        assert!(cut(b"not a picture").is_err());
    }
}
