//! Whether what a network expects climbs during a game. It plays against
//! itself; at the start of every round, and before and after every decision,
//! it is asked what everyone will end with, always in one look. How it chooses
//! may differ: `FILE` on instinct, `FILE@100` reading ahead.
//!
//!     cargo run --release --example climb -- GAMES BOT [FIRST]
//!
//! A line per game as soon as it ends: its number, the final points per player,
//! and how far those were above expected at the start of every round. FIRST is
//! the number of the first game, to share the work between programs.

use hexterra::ai::arena::{config, random_factions};
use hexterra::ai::bot::{margin, Bot, Thinker};
use hexterra::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// The points and the lead that everyone is expected to end with.
fn expected(bot: &Bot, s: &State) -> [[f32; 2]; 4] {
    let Bot::Big(net, ..) = bot else { panic!("a big network") };
    let said = net.further(&[0, 1, 2, 3].map(|i| (s, i)));
    std::array::from_fn(|i| {
        let own = said[i][i];
        let others = (said[i].iter().sum::<f32>() - own) / 3.0;
        [s.players()[i].vp as f32 + own, margin(s, i) + own - others]
    })
}

#[derive(Default)]
struct Found {
    /// Per round and game: final points minus expected, per player on average.
    points: [Vec<f32>; 7],
    /// How far off the lead was.
    lead: [Vec<f32>; 7],
    end: Vec<f32>,
    /// What a decision did to the mover's own expected points and lead.
    moves: Vec<[f32; 2]>,
}

fn mean(x: &[f32]) -> (f32, f32) {
    let n = x.len().max(1) as f32;
    let m = x.iter().sum::<f32>() / n;
    (m, (x.iter().map(|v| (v - m).powi(2)).sum::<f32>() / n / n).sqrt())
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let games: u64 = a[0].parse().expect("a number of games");
    let bot = Bot::parse(&a[1]).unwrap();
    let first: u64 = a.get(2).map_or(0, |x| x.parse().expect("a number"));
    let (next, all) = (AtomicU64::new(0), Mutex::new(Found::default()));
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let mut t = Thinker::default();
                loop {
                    let k = next.fetch_add(1, Ordering::Relaxed);
                    if k >= games {
                        break;
                    }
                    let mut rng = Rng::new(7000 + first + k);
                    let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
                    let (mut starts, mut moves) = (vec![], vec![]);
                    let mut was = expected(&bot, &s);
                    while !s.is_over() {
                        if starts.len() <= s.round as usize {
                            starts.push(was);
                        }
                        let seat = s.to_move();
                        s = t.choose(&bot, &s, &mut rng).after;
                        let now = expected(&bot, &s);
                        moves.push([now[seat][0] - was[seat][0], now[seat][1] - was[seat][1]]);
                        was = now;
                    }
                    let mut all = all.lock().unwrap();
                    let per = |x: &[[f32; 2]; 4]| x.iter().map(|x| x[0]).sum::<f32>() / 4.0;
                    let above: Vec<String> =
                        starts.iter().map(|x| format!("{:.2}", per(&was) - per(x))).collect();
                    println!("game {} {:.2} {}", first + k, per(&was), above.join(" "));
                    for (r, x) in starts.iter().enumerate() {
                        let off = |k: usize| (0..4).map(move |i| was[i][k] - x[i][k]);
                        all.points[r].push(off(0).sum::<f32>() / 4.0);
                        all.lead[r].push(off(1).map(f32::abs).sum::<f32>() / 4.0);
                    }
                    all.end.push(was.iter().map(|x| x[0]).sum::<f32>() / 4.0);
                    all.moves.extend(moves);
                }
            });
        }
    });
    let f = all.into_inner().unwrap();
    let (end, e) = mean(&f.end);
    println!("{}: {} games, everyone ends with {end:.1} ±{e:.1}", a[1], f.end.len());
    for r in 0..7 {
        let ((p, e), (l, _)) = (mean(&f.points[r]), mean(&f.lead[r]));
        println!("  from round {r}: ends {p:+.1} ±{e:.1} above expected, lead off by {l:.1}");
    }
    let one = |k: usize| f.moves.iter().map(|x| x[k]).collect::<Vec<_>>();
    let ((p, _), (l, e)) = (mean(&one(0)), mean(&one(1)));
    let over = one(1).iter().filter(|&&x| x > 3.0).count() as f32 / f.moves.len() as f32;
    println!("  own decision: points {p:+.2}, lead {l:+.3} ±{e:.3}, over 3 {:.1}%", 100.0 * over);
}
