//! A small per-screen personality state. It never stores pixels or model text.
use crate::slots::Commentary;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Attention {
    energy: u8,
    curiosity: u8,
    quiet: u8,
    recent: Option<Instant>,
    last: Option<Commentary>,
    proposed: Option<Commentary>,
}

impl Attention {
    pub fn unchanged(&mut self) {
        self.quiet = self.quiet.saturating_add(1).min(6);
        self.energy = self.energy.saturating_sub(1);
        self.curiosity = self.curiosity.saturating_add(1).min(4);
    }

    /// A quiet spell restores interest. A recent reaction makes Loki less
    /// inclined to interrupt. Only the approaches selected on this device count.
    pub fn choose(&mut self, allowed: &[Commentary], game: bool, now: Instant) -> Vec<Commentary> {
        let expired = self
            .recent
            .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(300));
        if expired {
            self.energy = 0;
            self.last = None;
        }
        self.energy = self.energy.saturating_add(if game { 2 } else { 1 }).min(5);
        let mut order = allowed.to_owned();
        order.sort_by_key(|&style| {
            let appeal = match style {
                Commentary::Roast if game && self.energy >= 2 => 5,
                Commentary::Helpful if self.curiosity >= 2 => 6,
                Commentary::Playful if self.energy >= 3 => 4,
                Commentary::Normal if self.quiet > 0 => 3,
                _ => 1,
            };
            (Some(style) == self.last, std::cmp::Reverse(appeal))
        });
        self.proposed = order.first().copied();
        order
    }

    pub fn reacted(&mut self, now: Instant) {
        self.last = self.proposed.take();
        self.recent = Some(now);
        self.curiosity = 0;
        self.energy = self.energy.saturating_sub(1);
        self.quiet = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rest_changes_the_preference_but_cannot_enable_new_styles() {
        let now = Instant::now();
        let mut state = Attention::default();
        let options = [Commentary::Helpful, Commentary::Roast];
        assert_eq!(state.choose(&options, true, now)[0], Commentary::Roast);
        state.reacted(now);
        assert_eq!(state.choose(&options, true, now)[0], Commentary::Helpful);
        for _ in 0..2500 {
            state.unchanged();
        }
        assert_eq!(state.choose(&options, false, now), options);
        state.reacted(now);
        assert!(state.choose(&[], true, now).is_empty());
    }
}
