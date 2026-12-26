//! Synthetic fixtures only. The chooser sees neither the event key nor the detail samples.

use loki_cognition::{Burst, HEIGHT, Middle, Thumbnail, WIDTH};
use rand::{Rng, seq::SliceRandom};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Motion,
    Pattern,
    Background,
}

pub struct Trial {
    frames: Burst,
    events: [Event; 5],
    details: [[u8; 3]; 5],
}

fn pixel(frame: &mut Thumbnail, x: usize, y: usize, level: u8) {
    let offset = (y * WIDTH + x) * 3;
    frame[offset..offset + 3].fill(level);
}

impl Trial {
    pub fn generate(rng: &mut impl Rng) -> Self {
        use Event::*;
        let mut events = [Motion, Pattern, Background, Background, Background];
        events.shuffle(rng);
        let x = rng.random_range(4..WIDTH - 6);
        let y = rng.random_range(2..HEIGHT - 3);
        let dx = if rng.random_bool(0.5) { 4 } else { -4 };
        let level = rng.random_range(120..=255);
        let mut base = Box::new([0; WIDTH * HEIGHT * 3]);
        for (i, j) in [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)] {
            pixel(&mut base, i, j, level);
        }

        let mut frames = std::array::from_fn(|_| base.clone());
        for (frame, event) in frames[1..6].iter_mut().zip(events) {
            // Both events move four equally bright pixels off the same square.
            match event {
                Motion => {
                    frame.fill(0);
                    let left = x.checked_add_signed(dx).unwrap();
                    for i in left..left + 2 {
                        for j in y..y + 2 {
                            pixel(frame, i, j, level);
                        }
                    }
                }
                Pattern => {
                    frame.fill(0);
                    for i in [x - 1, x + 2] {
                        for j in [y - 1, y + 2] {
                            pixel(frame, i, j, level);
                        }
                    }
                }
                Background => pixel(frame, x, y, level / 2),
            }
        }
        // Independent noise stands in for future high-resolution observations.
        Self {
            frames,
            events,
            details: rng.random(),
        }
    }

    /// Consuming the trial enforces one choice, including when the chooser abstains.
    pub fn select(self, choose: impl FnOnce(&Burst) -> Option<Middle>) -> Option<(Event, [u8; 3])> {
        let slot = choose(&self.frames)?.index() - 1;
        Some((self.events[slot], self.details[slot]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand_chacha::ChaCha8Rng;

    #[test]
    fn paired_events_have_equal_change_and_fixed_endpoints() {
        let mut rng = ChaCha8Rng::seed_from_u64(10);
        for _ in 0..20 {
            let trial = Trial::generate(&mut rng);
            assert_eq!(trial.frames[0], trial.frames[6]);
            let changed = |i: usize| {
                trial.frames[i]
                    .iter()
                    .zip(trial.frames[0].iter())
                    .map(|(x, y)| u32::from(x.abs_diff(*y)))
                    .sum::<u32>()
            };
            let [a, b] = [Event::Motion, Event::Pattern].map(|event| {
                let mut positions = trial
                    .events
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| **e == event);
                let (i, _) = positions.next().unwrap();
                assert!(positions.next().is_none());
                i + 1
            });
            assert!(changed(a) > 0);
            assert_eq!(changed(a), changed(b));
            assert_ne!(trial.frames[a], trial.frames[b]);
        }
    }

    #[test]
    fn one_selected_detail_or_none() {
        let mut rng = ChaCha8Rng::seed_from_u64(42);
        for i in 1..=5 {
            let trial = Trial::generate(&mut rng);
            let expected = Some((trial.events[i - 1], trial.details[i - 1]));
            assert_eq!(trial.select(|_| Middle::new(i)), expected);
        }
        assert_eq!(Trial::generate(&mut rng).select(|_| None), None);
    }
}
