//! What it costs to be forced to upgrade digging, as in the practice games with
//! `--digs`: every game is played twice by one network on one look, once with
//! and once without, from the same start.
//!
//!     cargo run --release --example spades -- PLAYER.pt GAMES [SEED]

use hexterra::ai::arena::{config, random_factions};
use hexterra::ai::big::Big;
use hexterra::ai::bot::{margin, won};
use hexterra::ai::digs::Digs;
use hexterra::ai::plan::{plans, Plan};
use hexterra::*;
use std::collections::BTreeMap;

const TABLES: usize = 2000;
const THREADS: usize = 4;

struct Table {
    game: usize,
    forced: bool,
    seat: usize,
    digs: Option<Digs>,
    /// The rounds in which that player upgraded.
    rounds: Vec<u8>,
    state: State,
    plans: Vec<Plan>,
    rng: Rng,
}

impl Table {
    /// Plays one of the plans, the best or nearly.
    fn choose(&mut self, scores: &[f32]) {
        let sways = self.digs.and_then(|d| d.sways(&self.state, &self.plans));
        let mut v = scores.to_vec();
        v.iter_mut().zip(sways.unwrap_or_default()).for_each(|(x, more)| *x += more);
        let top = v.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let weights: Vec<f32> = v.iter().map(|v| ((v - top) / 0.1).exp()).collect();
        let unit = (self.rng.next_u64() >> 40) as f32 / (1u64 << 24) as f32;
        let mut left = unit * weights.iter().sum::<f32>();
        let k = weights.iter().position(|w| {
            left -= w;
            left < 0.0
        });
        self.go(k.unwrap_or(0));
    }
    fn go(&mut self, k: usize) {
        let after = self.plans[k].after;
        let dig = |s: &State| s.players()[self.seat].dig;
        if dig(&after) > dig(&self.state) {
            self.rounds.push(self.state.round);
        }
        self.digs = self.digs.and_then(|d| d.after(&self.state, &after));
        self.state = after;
    }
    fn advance(&mut self) {
        while !self.state.is_over() {
            plans(&self.state, &mut self.plans);
            let allowed =
                self.digs.and_then(|d| d.allowed(&self.state, &self.plans, &mut self.rng));
            if let Some(some) = allowed {
                self.plans = some.iter().map(|&k| self.plans[k]).collect();
            }
            if self.plans.len() > 1 {
                return;
            }
            self.go(0);
        }
    }
}

/// How a game ended for the player it is about.
#[derive(Clone)]
struct End {
    name: &'static str,
    rounds: Vec<u8>,
    points: f32,
    lead: f32,
    win: f32,
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (games, seed): (usize, u64) =
        (a[2].parse().unwrap(), a.get(3).map_or(1, |x| x.parse().unwrap()));
    let net = Big::start(&a[1], None).unwrap();
    let deal = |job: usize| {
        let mut rng = Rng::new(seed * 1_000_003 + (job / 2) as u64);
        let extra = Extra::ALL;
        let cfg = Config { extra, landscapes: true, ..config(random_factions(&mut rng)) };
        let state = State::new(&cfg, &mut rng);
        let digs = Digs::draw(&state, 1.0, &mut rng).unwrap();
        let forced = job % 2 == 1;
        let digs_now = forced.then_some(digs);
        let (seat, rounds, plans) = (digs.seat, vec![], vec![]);
        Table { game: job / 2, forced, seat, digs: digs_now, rounds, state, plans, rng }
    };
    let mut ends: Vec<[Option<End>; 2]> = vec![[None, None]; games];
    let (mut next, mut tables) = (0, vec![]);
    loop {
        while tables.len() < TABLES && next < 2 * games {
            tables.push(deal(next));
            next += 1;
        }
        if tables.is_empty() {
            break;
        }
        let share = tables.len().div_ceil(THREADS);
        std::thread::scope(|scope| {
            for part in tables.chunks_mut(share) {
                scope.spawn(|| part.iter_mut().for_each(Table::advance));
            }
        });
        tables.retain(|t| {
            if t.state.is_over() {
                let p = &t.state.players()[t.seat];
                ends[t.game][t.forced as usize] = Some(End {
                    name: p.def().name,
                    rounds: t.rounds.clone(),
                    points: p.vp as f32,
                    lead: margin(&t.state, t.seat),
                    win: won(&t.state, t.seat),
                });
            }
            !t.state.is_over()
        });
        let asks: Vec<_> = tables.iter().map(|t| (&t.state, &t.plans[..])).collect();
        let said = net.look(&asks, THREADS);
        tables.iter_mut().zip(&said).for_each(|(t, v)| t.choose(v));
    }
    let mut groups: BTreeMap<String, Vec<[End; 2]>> = BTreeMap::new();
    for pair in ends {
        let pair = pair.map(|x| x.unwrap());
        let r = &pair[1].rounds;
        let good = ["Halflings", "Alchemists"].contains(&pair[1].name);
        let who = if good { "Halflings, Alchemists" } else { "others" };
        let when = match r[..] {
            [] => "never managed".into(),
            [a] => format!("once, round {a}"),
            [a, b, ..] => format!("twice, rounds {a} and {b}"),
        };
        groups.entry("all".into()).or_default().push(pair.clone());
        groups.entry(format!("{who}: all")).or_default().push(pair.clone());
        groups.entry(format!("{who}: {when}")).or_default().push(pair);
    }
    println!("forced against free, the same starts: games, points, lead, wins, difference in lead");
    for (name, v) in groups {
        let n = v.len() as f32;
        let mean = |f: &dyn Fn(&[End; 2]) -> f32| v.iter().map(f).sum::<f32>() / n;
        let gain = mean(&|x| x[1].lead - x[0].lead);
        let error = (mean(&|x| (x[1].lead - x[0].lead - gain).powi(2)) / n).sqrt();
        println!(
            "{name:44} {n:5} | {:5.1} {:5.1} | {:+5.1} {:+5.1} | {:3.0}% {:3.0}% | {gain:+.1} +-{error:.1} | free game had {:.2} upgrades",
            mean(&|x| x[1].points),
            mean(&|x| x[0].points),
            mean(&|x| x[1].lead),
            mean(&|x| x[0].lead),
            100.0 * mean(&|x| x[1].win),
            100.0 * mean(&|x| x[0].win),
            mean(&|x| x[0].rounds.len() as f32),
        );
    }
}
