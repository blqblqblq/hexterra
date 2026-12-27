//! Fixed single-threaded workload: best time of several runs, plus a
//! fingerprint of the results that must survive any optimisation.
//!
//!     cargo run --release --example bench

use hexterra::*;
use std::time::Instant;

fn main() {
    for players in 2..=5 {
        let cfg = Config::new(players);
        let (mut best, mut moves, mut print) = (f64::MAX, 0u64, 0u64);
        for _ in 0..7 {
            let mut rng = Rng::new(42);
            let mut buf = MoveList::new();
            (moves, print) = (0, 0);
            let t = Instant::now();
            for _ in 0..12_000 / players {
                let mut s = State::new(&cfg, &mut rng);
                moves += s.playout(&mut rng, &mut buf) as u64;
                for vp in s.scores() {
                    print = print.wrapping_mul(0x100_0000_01B3) ^ vp as u64;
                }
            }
            best = best.min(t.elapsed().as_secs_f64());
        }
        println!(
            "{players} players: {:6.1} ns/move  {:7.0} games/s  fingerprint {print:016x}",
            best * 1e9 / moves as f64,
            (12_000 / players) as f64 / best
        );
    }
}
