//! The desktop and offline replay share only the existing thumbnail selector.
//! Capture, permission checks and the decision to send a picture stay on the client.

use std::cmp::Reverse;

pub const WIDTH: usize = 64;
pub const HEIGHT: usize = 36;
pub const FRAMES: usize = 7;
pub type Thumbnail = [u8; WIDTH * HEIGHT * 3];
pub type Burst = [Box<Thumbnail>; FRAMES];

/// A zero-based index in the original burst. The endpoints are never candidates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Middle(usize);

impl Middle {
    pub fn new(index: usize) -> Option<Self> {
        (1..FRAMES - 1).contains(&index).then_some(Self(index))
    }

    pub fn index(self) -> usize {
        self.0
    }
}

fn difference(a: &Thumbnail, b: &Thumbnail) -> u64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| u64::from(x.abs_diff(*y)))
        .sum()
}

/// Prefer change from both endpoints, then proximity to the center.
/// On a symmetric tie, max_by_key keeps the later frame, as in v0.3.17.
pub fn key_moment(frames: &Burst) -> Middle {
    let last = FRAMES - 1;
    let index = (1..last)
        .max_by_key(|&i| {
            let change =
                difference(&frames[i], &frames[0]).min(difference(&frames[i], &frames[last]));
            (change, Reverse(i.abs_diff(last / 2)))
        })
        .expect("a seven-frame burst always has middle frames");
    Middle(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(levels: [u8; FRAMES]) -> Burst {
        levels.map(|level| Box::new([level; WIDTH * HEIGHT * 3]))
    }

    #[test]
    fn only_middle_indices_are_valid() {
        for i in [0, 6, 7, usize::MAX] {
            assert_eq!(Middle::new(i), None);
        }
        for i in 1..=5 {
            assert_eq!(Middle::new(i).unwrap().index(), i);
        }
    }

    #[test]
    fn desktop_reference_cases() {
        for (levels, expected) in [
            ([0; 7], 3),
            ([0, 255, 0, 0, 0, 0, 0], 1),
            ([0, 255, 110, 50, 30, 10, 255], 2),
            ([0, 70, 70, 0, 70, 70, 0], 4),
        ] {
            assert_eq!(key_moment(&solid(levels)).index(), expected);
        }
    }
}
