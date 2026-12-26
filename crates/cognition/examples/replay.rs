//! CPU-only smoke run. Each baseline sees the same sequence of synthetic scenes.

use loki_cognition::{Burst, Middle, key_moment};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;

mod scene;

#[derive(Default, Debug, PartialEq, Eq)]
struct Counts {
    motion: usize,
    pattern: usize,
    background: usize,
    skipped: usize,
}

fn replay(seed: u64, count: usize, mut choose: impl FnMut(&Burst) -> Option<Middle>) -> Counts {
    let mut scenes = ChaCha8Rng::seed_from_u64(seed);
    let mut counts = Counts::default();
    for _ in 0..count {
        let trial = scene::Trial::generate(&mut scenes);
        match trial.select(&mut choose) {
            Some((scene::Event::Motion, _)) => counts.motion += 1,
            Some((scene::Event::Pattern, _)) => counts.pattern += 1,
            Some((scene::Event::Background, _)) => counts.background += 1,
            None => counts.skipped += 1,
        }
    }
    counts
}

fn random_baseline(seed: u64, count: usize) -> Counts {
    let mut choices = ChaCha8Rng::seed_from_u64(seed);
    choices.set_stream(1);
    replay(seed, count, |_| Middle::new(choices.random_range(1..=5)))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seed = std::env::args().nth(1).as_deref().unwrap_or("42").parse()?;
    let count = 100;
    let random = random_baseline(seed, count);
    let original = replay(seed, count, |frames| Some(key_moment(frames)));
    println!("smoke-v1 seed={seed} clips={count} ChaCha8 scenes=0 choices=1");
    println!("random     {random:?}");
    println!("key_moment {original:?}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_v1_replays_both_baselines() {
        assert_eq!(
            random_baseline(42, 100),
            Counts {
                motion: 15,
                pattern: 26,
                background: 59,
                skipped: 0,
            }
        );
        assert_eq!(
            replay(42, 100, |frames| Some(key_moment(frames))),
            Counts {
                motion: 51,
                pattern: 49,
                background: 0,
                skipped: 0,
            }
        );
    }

    #[test]
    fn abstentions_stay_in_the_denominator() {
        assert_eq!(
            replay(42, 8, |_| None),
            Counts {
                skipped: 8,
                ..Counts::default()
            }
        );
    }
}
