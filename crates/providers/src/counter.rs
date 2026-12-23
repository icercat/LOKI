use loki_core::slots::TokenCounter;

/// Overestimates on purpose: running out of context is worse than sending a
/// little less history. CJK characters count 2, everything else 1 per 3 bytes.
#[derive(Debug, Default, Clone, Copy)]
pub struct HeuristicCounter;

fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{2E80}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' | '\u{F900}'..='\u{FAFF}'
        | '\u{FF00}'..='\u{FFEF}' | '\u{20000}'..='\u{3FFFF}')
}

impl TokenCounter for HeuristicCounter {
    fn count(&self, text: &str) -> u32 {
        let (cjk, other_bytes) = text.chars().fold((0_usize, 0_usize), |(cjk, bytes), c| {
            if is_cjk(c) {
                (cjk + 1, bytes)
            } else {
                (cjk, bytes + c.len_utf8())
            }
        });
        u32::try_from(cjk * 2 + other_bytes.div_ceil(3)).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_by_script() {
        let counter = HeuristicCounter;
        assert_eq!(counter.count(""), 0);
        assert_eq!(counter.count("你好"), 4);
        assert_eq!(counter.count("hello"), 2);
        assert_eq!(counter.count("你好 ok"), 5);
    }
}
