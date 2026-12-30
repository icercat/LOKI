//! Standalone rustc driver for the original attention state machine.
use std::hint::black_box;
use std::io::{self, Write};
use std::time::{Duration, Instant};

#[path = "../../crates/core/src/attention.rs"]
mod attention;

mod slots {
    // Keep the variant order from slots.rs without pulling in serde.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Commentary {
        #[default]
        Normal,
        Helpful,
        Playful,
        Roast,
    }
}

use slots::Commentary::{self, *};

const TRACE_STEPS: usize = 4096;
const BENCH_STEPS: usize = 1_000_000;
const STYLES: [Commentary; 4] = [Normal, Playful, Helpful, Roast];

fn digit(style: Commentary) -> u8 {
    match style {
        Normal => 1,
        Playful => 2,
        Helpful => 3,
        Roast => 4,
    }
}

fn run(steps: usize, mut consume: impl FnMut(Vec<Commentary>)) {
    let mut state = attention::Attention::default();
    let mut now = Instant::now();
    for i in 0..steps {
        now += Duration::from_secs(if i % 31 == 0 {
            300
        } else if i % 37 == 0 {
            299
        } else {
            1
        });
        for _ in 0..i % 4 {
            state.unchanged();
        }

        let mut allowed = [Normal; 4];
        let mut len = 0;
        let mask = i % 16;
        let rotation = (i / 16) % 4;
        for offset in 0..4 {
            let index = (rotation + offset) % 4;
            if mask & (1 << index) != 0 {
                allowed[len] = STYLES[index];
                len += 1;
            }
        }
        consume(state.choose(&allowed[..len], i % 3 != 1, now));
        if i % 5 != 2 {
            state.reacted(now);
        }
    }
}

fn main() -> io::Result<()> {
    let mut args = std::env::args().skip(1);
    match (args.next().as_deref(), args.next()) {
        (None | Some("trace"), None) => {
            let mut trace = Vec::with_capacity(TRACE_STEPS * 5);
            run(TRACE_STEPS, |order| {
                trace.extend(order.into_iter().map(|style| b'0' + digit(style)));
                trace.push(b'\n');
            });
            io::stdout().write_all(&trace)?;
        }
        (Some("bench"), None) => {
            let mut checksum = 0u64;
            run(BENCH_STEPS, |order| {
                checksum += black_box(order)
                    .into_iter()
                    .fold(0u64, |code, style| code * 10 + u64::from(digit(style)));
            });
            println!("{checksum}");
        }
        (Some("empty"), None) => {}
        _ => std::process::exit(2),
    }
    Ok(())
}
