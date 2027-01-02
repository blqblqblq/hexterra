//! What it is worth to dig a hex halfway with workers, or out of an opponent's
//! colour: the bots may when digging is upgraded twice. Every game is played by one network at
//! all seats. Where that player would dig halfway for the first time, the game
//! splits in two: one goes on with such moves, the other without.
//!
//!     cargo run --release --example halves -- PLAYER.pt GAMES FACTION LOOK [SEED]
//!
//! FACTION is a name or `any`. LOOK is the length of the network's own shortlist, from which it takes what it
//! judges best; 1 for its one look alone. With `4+` the best halfway dig is always
//! among those judged, also if the first look does not like it.

use hexterra::ai::arena::{config, random_factions};
use hexterra::ai::big::Big;
use hexterra::ai::bot::{margin, won};
use hexterra::ai::plan::{plans, Plan};
use hexterra::*;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const TABLES: usize = 1500;
const THREADS: usize = 4;
/// Decisions with such digs, those digs, all options in them, and all decisions.
static COUNT: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];

#[derive(Clone)]
struct Table {
    game: usize,
    seat: usize,
    /// Of the two games after a split: the one with halfway digs.
    with: bool,
    split: bool,
    digs: u32,
    state: State,
    plans: Vec<Plan>,
    half: Vec<bool>,
}
impl Table {
    fn advance(&mut self) {
        while !self.state.is_over() {
            plans(&self.state, &mut self.plans);
            // How much longer the list gets, for everyone who has such digs.
            let half = self.plans.iter().filter(|p| p.digs_halfway(&self.state)).count();
            if half > 0 {
                COUNT[0].fetch_add(1, Relaxed);
                COUNT[1].fetch_add(half, Relaxed);
                COUNT[2].fetch_add(self.plans.len(), Relaxed);
            }
            COUNT[3].fetch_add((self.plans.len() > 1) as usize, Relaxed);
            // Others never do it, so that only one thing differs.
            if self.state.to_move() != self.seat || self.split && !self.with {
                let s = self.state;
                self.plans.retain(|p| !p.digs_halfway(&s));
            }
            if self.plans.len() > 1 {
                self.half = self.plans.iter().map(|p| p.digs_halfway(&self.state)).collect();
                return;
            }
            self.state = self.plans[0].after;
        }
    }
}

/// How a game ended for that player: points, lead, won.
type End = [f32; 3];

fn mean(x: &[f32]) -> (f32, f32) {
    let n = x.len().max(1) as f32;
    let m = x.iter().sum::<f32>() / n;
    (m, (x.iter().map(|v| (v - m).powi(2)).sum::<f32>() / n / n).sqrt())
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (games, look): (usize, usize) =
        (a[2].parse().unwrap(), a[4].trim_end_matches('+').parse().unwrap());
    let always = a[4].ends_with('+');
    let seed: u64 = a.get(5).map_or(1, |x| x.parse().unwrap());
    let net = Big::start(&a[1], None).unwrap();
    let deal = |game: usize| {
        let mut rng = Rng::new(seed * 1_000_003 + game as u64);
        loop {
            let cfg =
                Config { extra: Extra::ALL, landscapes: true, ..config(random_factions(&mut rng)) };
            let state = State::new(&cfg, &mut rng);
            let who = |p: &Player| p.def().name == a[3];
            let any = (a[3] == "any").then(|| rng.below(4));
            if let Some(seat) = any.or_else(|| state.players().iter().position(who)) {
                let (plans, half) = (vec![], vec![]);
                return Table {
                    game,
                    seat,
                    with: false,
                    split: false,
                    digs: 0,
                    state,
                    plans,
                    half,
                };
            }
        }
    };
    let mut ends: Vec<[Option<End>; 2]> = vec![[None; 2]; games];
    let (mut rounds, mut digs) = ([0u32; 7], 0);
    let (mut next, mut tables) = (0, vec![]);
    loop {
        while tables.len() < TABLES && next < games {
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
                let end = [p.vp as f32, margin(&t.state, t.seat), won(&t.state, t.seat)];
                ends[t.game][t.with as usize] = Some(end);
                digs += t.digs;
            }
            !t.state.is_over()
        });
        let asks: Vec<_> = tables.iter().map(|t| (&t.state, &t.plans[..])).collect();
        let said = net.look(&asks, THREADS);
        // What is judged: the best of the first look, apart for both kinds of games.
        let mut asked: Vec<(State, usize)> = vec![];
        let lists: Vec<Vec<usize>> = tables
            .iter()
            .zip(&said)
            .map(|(t, v)| {
                let mut order: Vec<usize> = (0..v.len()).collect();
                order.sort_by(|&x, &y| v[y].total_cmp(&v[x]));
                let mut list: Vec<usize> = order.iter().take(look).copied().collect();
                // Also what it would be without halfway digs.
                list.extend(order.iter().filter(|&&k| !t.half[k]).take(look));
                list.extend(order.iter().find(|&&k| t.half[k] && always));
                list.sort();
                list.dedup();
                if look > 1 {
                    asked.extend(list.iter().map(|&k| (t.plans[k].after, t.state.to_move())));
                }
                list
            })
            .collect();
        let asks: Vec<_> = asked.iter().map(|(s, seat)| (s, *seat)).collect();
        let judged: Vec<[f32; 4]> = asks.chunks(8192).flat_map(|c| net.further(c)).collect();
        let mut worth = asked.iter().zip(&judged).map(|((s, seat), x)| {
            let of = |i: usize| s.players()[i].vp as f32 + x[i];
            of(*seat) - (0..4).filter(|i| i != seat).map(of).sum::<f32>() / 3.0
        });
        let mut born = vec![];
        for ((t, v), list) in tables.iter_mut().zip(&said).zip(&lists) {
            let value: Vec<f32> = match look {
                1 => list.iter().map(|&k| v[k]).collect(),
                _ => list.iter().map(|_| worth.next().unwrap()).collect(),
            };
            let pick = |half: bool| {
                let fits = |x: &usize| half || !t.half[list[*x]];
                let best =
                    (0..list.len()).filter(fits).max_by(|&x, &y| value[x].total_cmp(&value[y]));
                list[best.unwrap()]
            };
            let (any, usual) = (pick(true), pick(false));
            if t.half[any] && !t.split {
                rounds[t.state.round as usize] += 1;
                let state = t.plans[any].after;
                born.push(Table {
                    with: true,
                    split: true,
                    digs: 1,
                    state,
                    plans: vec![],
                    ..t.clone()
                });
                (t.split, t.state) = (true, t.plans[usual].after);
            } else {
                t.digs += t.half[any] as u32;
                t.state = t.plans[any].after;
            }
        }
        tables.extend(born);
    }
    let pairs: Vec<[End; 2]> = ends.iter().filter_map(|e| Some([e[0]?, e[1]?])).collect();
    let n = pairs.len();
    println!(
        "{} games with {}, shortlist {}: {n} with a halfway dig ({:.1}%)",
        games,
        a[3],
        a[4],
        100.0 * n as f32 / games as f32
    );
    println!(
        "  first one in round 1 to 6: {:?}; {:.2} per such game",
        &rounds[1..],
        digs as f32 / n.max(1) as f32
    );
    let [some, half, all, every] = COUNT.each_ref().map(|c| c.load(Relaxed) as f32);
    println!(
        "  offered in {:.1}% of all decisions, {:.0} of {:.0} options there",
        100.0 * some / every,
        half / some.max(1.0),
        all / some.max(1.0)
    );
    for (k, what) in ["points", "lead", "wins"].into_iter().enumerate() {
        let (m, e) = mean(&pairs.iter().map(|p| p[1][k] - p[0][k]).collect::<Vec<_>>());
        let share = n as f32 / games as f32;
        println!(
            "  {what}: {m:+.3} +-{e:.3} in those games, {:+.4} +-{:.4} over all",
            m * share,
            e * share
        );
    }
}
