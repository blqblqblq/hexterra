//! Matches between two bots, two seats each.
//!
//! Every setup (tiles, cards, factions by seat) is played six times, once for
//! each way to split the four seats, so neither side gains from luck.

use super::bot::*;
use crate::board::*;
use crate::data::*;
use crate::*;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

pub const SPLITS: [u8; 6] = [0b0011, 0b0101, 0b0110, 0b1001, 0b1010, 0b1100];

#[derive(Clone, Copy, Debug, Default)]
pub struct Report {
    pub setups: usize,
    /// Share of wins by the first bot; ties are split. 0.5 is even.
    pub wins: f64,
    /// Standard error of `wins`, over setups.
    pub error: f64,
    /// Average points of each side.
    pub points: [f64; 2],
    /// Average points of the best player at the table.
    pub winner_points: f64,
}

impl Report {
    /// From the outcomes of all setups.
    pub fn new(results: &[Outcome]) -> Report {
        let n = results.len() as f64;
        let mean = |f: &dyn Fn(&Outcome) -> f64| results.iter().map(f).sum::<f64>() / n;
        let wins = mean(&|r| r.0);
        let var = mean(&|r| (r.0 - wins).powi(2));
        Report {
            setups: results.len(),
            wins,
            error: (var / (n - 1.0).max(1.0)).sqrt(),
            points: [mean(&|r| r.1[0]), mean(&|r| r.1[1])],
            winner_points: mean(&|r| r.2),
        }
    }
}

/// Four random factions of different colours, one per seat.
pub fn random_factions(rng: &mut Rng) -> Vec<u8> {
    let mut all: [u8; FACTION_COUNT] = std::array::from_fn(|f| f as u8);
    rng.shuffle(&mut all);
    let mut out: Vec<u8> = vec![];
    for f in all {
        let color = |f: u8| FACTIONS[f as usize].color;
        if out.len() < 4 && out.iter().all(|&g| color(g) != color(f)) {
            out.push(f);
        }
    }
    out
}

/// Set before anything is played, for games in the old turn order.
pub static CLOCKWISE: AtomicBool = AtomicBool::new(false);

/// Likewise, the map for all games.
pub static MAP: AtomicU32 = AtomicU32::new(BASE_MAP);

/// Likewise, whether all games have the extra tiles, and the special
/// landscapes.
pub static EXTRA: AtomicBool = AtomicBool::new(false);
pub static LANDSCAPES: AtomicBool = AtomicBool::new(false);

pub fn config(factions: Vec<u8>) -> Config {
    let pass_order = !CLOCKWISE.load(Ordering::Relaxed);
    let map = MAP.load(Ordering::Relaxed);
    let extra = if EXTRA.load(Ordering::Relaxed) { Extra::ALL } else { Extra::default() };
    let landscapes = LANDSCAPES.load(Ordering::Relaxed);
    let convert_after_action = false;
    Config { factions, pass_order, map, extra, landscapes, convert_after_action, ..Config::new(4) }
}

pub fn play_out(mut s: State, seats: [&Bot; 4], rng: &mut Rng, t: &mut Thinker) -> State {
    while !s.is_over() {
        s = t.choose(seats[s.to_move()], &s, rng).after;
    }
    s
}

/// Win share of the first bot, points of each side, points of the winner.
pub type Outcome = (f64, [f64; 2], f64);

/// Plays one setup in all six splits.
fn setup(a: &Bot, b: &Bot, seed: u64, t: &mut Thinker) -> Outcome {
    let mut rng = Rng::new(seed);
    let start = State::new(&config(random_factions(&mut rng)), &mut rng);
    let (mut wins, mut points, mut top) = (0.0, [0.0; 2], 0.0);
    for split in SPLITS {
        let first = |seat: usize| split >> seat & 1 == 1;
        let seats = std::array::from_fn(|i| if first(i) { a } else { b });
        let end = play_out(start, seats, &mut rng, t);
        let vp = end.scores();
        let best = *vp[..4].iter().max().unwrap();
        let winners = (0..4).filter(|&i| vp[i] == best).count() as f64;
        for i in 0..4 {
            points[!first(i) as usize] += vp[i] as f64 / 12.0;
            if first(i) && vp[i] == best {
                wins += 1.0 / winners / 6.0;
            }
        }
        top += best as f64 / 6.0;
    }
    (wins, points, top)
}

pub fn compete(a: &Bot, b: &Bot, setups: usize, seed: u64, threads: usize) -> Report {
    let next = AtomicUsize::new(0);
    let results: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut t = Thinker::default();
                    let mut out = vec![];
                    loop {
                        let k = next.fetch_add(1, Ordering::Relaxed);
                        if k >= setups {
                            return out;
                        }
                        out.push(setup(a, b, seed.wrapping_add(k as u64), &mut t));
                    }
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    Report::new(&results)
}
