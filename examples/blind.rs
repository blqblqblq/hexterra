//! What does a network overlook? Plays games with itself and in each takes one
//! decision: its favourite, and another option that it likes less. Both are
//! played on many times. Prints per decision what the network thought of the
//! difference, what it really was, and in what the two positions differ, so
//! that one can see which things it counts for too little or too much.
//!
//!     cargo run --release --example blind -- PLAYER.pt DECISIONS GAMES SEED [MAP]
//!
//! In half of the decisions the other option is one that prepares something: a
//! bridge, a town next turn, or spades without a building. With `ONLY=bridge` in
//! the environment always a bridge, with `ONLY=landtown` one after which the next
//! turn can found a town with the special landscape, with `ONLY=town` in another way.
//! `ONLY=grow`: the Swarmlings add buildings to a town without getting a tile for them, and
//! next turn their landscape can bring one, because the town is twice as strong as needed.
//! For that one options count however bad the network thinks they are, because it can be off
//! by over 20 points there. It also prints in how many games there was one at all.

use hexterra::ai::arena::{config, random_factions};
use hexterra::ai::big::Big;
use hexterra::ai::bot::margin;
use hexterra::ai::plan::{plans, Plan};
use hexterra::board::find_map;
use hexterra::*;

const THREADS: usize = 4;
const TABLES: usize = 3000;
/// The other option is at most so many points worse, as the network sees it.
const GAP: f32 = 15.0;
const NAMES: [&str; 20] = [
    "landtown",
    "town",
    "bridges",
    "area",
    "apart",
    "dug",
    "towns",
    "vp",
    "coins",
    "workers",
    "priests",
    "power",
    "cults",
    "ship",
    "dig",
    "landscape",
    "dwellings",
    "trading",
    "temples",
    "big",
];

/// What a position has for a player.
fn facts(s: &State, seat: usize) -> [f32; 20] {
    let p = &s.players()[seat];
    // Towns that can be founded at once if it were their turn: with the
    // landscape, and in other ways.
    let (mut land, mut town) = (0, 0);
    if let Some(now) = s.turn_of(seat) {
        let mut list = vec![];
        plans(&now, &mut list);
        for x in &list {
            let more = x.after.players()[seat].towns.saturating_sub(p.towns);
            match x.moves().iter().any(|m| matches!(m, Move::Landscape(_))) {
                true => land = land.max(more),
                false => town = town.max(more),
            }
        }
    }
    let (all, area) = (p.all.count_ones(), p.network_size());
    let home = s.land[p.def().color as usize] & !s.occupied;
    let near = board::dilate(p.all) & home;
    let big = p.has_stronghold() as u32 + p.has_sanctuary() as u32;
    [
        land as f32,
        town as f32,
        p.linked_bridges() as f32,
        area as f32,
        (all - area) as f32,
        near.count_ones() as f32,
        p.towns as f32,
        p.vp as f32,
        p.coins as f32,
        p.workers as f32,
        p.priests as f32,
        p.bowls[1] as f32 + 2.0 * p.bowls[2] as f32,
        p.cults.iter().sum::<u8>() as f32,
        p.ship as f32,
        p.dig as f32,
        p.has_landscape() as u8 as f32,
        p.dwellings().count_ones() as f32,
        p.trading.count_ones() as f32,
        p.temples.count_ones() as f32,
        big as f32,
    ]
}

/// Whether an option prepares something rather than bringing it at once.
fn prepares(before: &State, plan: &Plan, seat: usize) -> bool {
    let (a, b) = (&before.players()[seat], &plan.after.players()[seat]);
    let dug = plan.moves().iter().any(|m| matches!(m, Move::Transform { build: false, .. }));
    b.linked_bridges() > a.linked_bridges() || (dug && a.all == b.all) || {
        let f = facts(&plan.after, seat);
        b.towns == a.towns && f[0] + f[1] > 0.0
    }
}

/// Options of the kind that `ONLY` asks for; all for another word.
fn wanted(before: &State, list: &[Plan], seat: usize, only: &str) -> Vec<usize> {
    let p = &before.players()[seat];
    let lands = |x: &Plan| x.moves().iter().any(|m| matches!(m, Move::Landscape(_)));
    if only == "landtown" && !list.iter().any(lands) {
        return vec![];
    }
    let fits = |x: &Plan| {
        let q = &x.after.players()[seat];
        match only {
            "bridge" => q.linked_bridges() > p.linked_bridges(),
            "landtown" => q.towns == p.towns && facts(&x.after, seat)[0] > 0.0,
            "town" => q.towns == p.towns && facts(&x.after, seat)[1] > 0.0,
            "grow" => {
                p.def().name == "Swarmlings"
                    && q.towns == p.towns
                    && q.towned & p.all & !p.towned != 0
                    && facts(&x.after, seat)[0] > 0.0
            }
            _ => true,
        }
    };
    (0..list.len()).filter(|&k| fits(&list[k])).collect()
}

struct Table {
    of: usize,
    state: State,
    rng: Rng,
    plans: Vec<Plan>,
}
impl Table {
    fn advance(&mut self) {
        while !self.state.is_over() {
            plans(&self.state, &mut self.plans);
            if self.plans.len() > 1 {
                return;
            }
            self.state = self.plans[0].after;
        }
    }
    fn choose(&mut self, values: &[f32]) {
        let top = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let weights: Vec<f32> = values.iter().map(|v| ((v - top) / 0.3).exp()).collect();
        let unit = (self.rng.next_u64() >> 40) as f32 / (1u64 << 24) as f32;
        let mut left = unit * weights.iter().sum::<f32>();
        let k = weights.iter().position(|w| {
            left -= w;
            left < 0.0
        });
        self.state = self.plans[k.unwrap_or(0)].after;
    }
}

/// Plays all to the end; `watch` sees every table before it chooses.
fn play(net: &Big, mut left: Vec<Table>, mut watch: impl FnMut(&mut Table)) -> Vec<Table> {
    let (mut tables, mut done): (Vec<Table>, Vec<Table>) = (vec![], vec![]);
    loop {
        let room = left.len().min(TABLES - tables.len());
        tables.extend(left.drain(..room));
        if tables.is_empty() {
            return done;
        }
        let share = tables.len().div_ceil(THREADS);
        std::thread::scope(|scope| {
            for part in tables.chunks_mut(share) {
                scope.spawn(|| part.iter_mut().for_each(Table::advance));
            }
        });
        let (over, on): (Vec<_>, Vec<_>) = tables.into_iter().partition(|t| t.state.is_over());
        done.extend(over);
        tables = on;
        tables.iter_mut().for_each(&mut watch);
        let asks: Vec<_> = tables.iter().map(|t| (&t.state, &t.plans[..])).collect();
        let said = net.look(&asks, THREADS);
        tables.iter_mut().zip(&said).for_each(|(t, v)| t.choose(v));
    }
}

fn leads(net: &Big, seat: usize, positions: &[State]) -> Vec<f32> {
    let asks: Vec<_> = positions.iter().map(|s| (s, seat)).collect();
    let said: Vec<_> = asks.chunks(512).flat_map(|a| net.further(a)).collect();
    let lead = |(s, x): (&State, &[f32; 4])| {
        margin(s, seat) + x[seat] - (x.iter().sum::<f32>() - x[seat]) / 3.0
    };
    positions.iter().zip(&said).map(lead).collect()
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let number = |k: usize| a[k].parse::<usize>().unwrap();
    let (decisions, games, seed) = (number(2), number(3), number(4) as u64);
    let map = a.get(5).map_or(0, |m| find_map(m).unwrap());
    let net = Big::start(&a[1], None).unwrap();
    let only = std::env::var("ONLY").unwrap_or_default();
    let start = |k: usize| {
        let mut rng = Rng::new(seed * 1_000_003 + k as u64);
        let mut factions = random_factions(&mut rng);
        while only == "grow" && !factions.contains(&10) {
            factions = random_factions(&mut rng);
        }
        let extra = Extra::ALL;
        let cfg = Config { map, extra, landscapes: true, ..config(factions) };
        Table { of: k, state: State::new(&cfg, &mut rng), rng, plans: vec![] }
    };
    // One decision of every game, each as likely as the others.
    let mut kept: Vec<Option<State>> = vec![None; decisions];
    let mut seen = vec![0; decisions];
    play(&net, (0..decisions).map(start).collect(), |t| {
        if t.state.phase == Phase::Actions && t.state.pending().is_none() && t.plans.len() > 3 {
            // Towns take long to look for.
            if only.ends_with("town") && t.rng.below(4) > 0
                || wanted(&t.state, &t.plans, t.state.to_move(), &only).is_empty()
            {
                return;
            }
            seen[t.of] += 1;
            if t.rng.below(seen[t.of]) == 0 {
                kept[t.of] = Some(t.state);
            }
        }
    });
    eprintln!("{} of {decisions} games had one", kept.iter().flatten().count());
    let gap = if only == "grow" { f32::INFINITY } else { GAP };
    let mut pairs = vec![];
    for (k, s) in kept.into_iter().enumerate().filter_map(|(k, s)| Some((k, s?))) {
        let (seat, mut list, mut rng) = (s.to_move(), vec![], Rng::new(seed + k as u64));
        plans(&s, &mut list);
        let values = leads(&net, seat, &list.iter().map(|p| p.after).collect::<Vec<_>>());
        let best = (0..list.len()).max_by(|&a, &b| values[a].total_cmp(&values[b])).unwrap();
        let mut others: Vec<usize> = (0..list.len())
            .filter(|&i| values[best] - values[i] < gap && list[i].after != list[best].after)
            .collect();
        others.sort_by(|&a, &b| values[b].total_cmp(&values[a]));
        if only != "grow" {
            others.truncate(60);
        }
        let special: Vec<usize> =
            others.iter().copied().filter(|&i| prepares(&s, &list[i], seat)).collect();
        let asked = wanted(&s, &list, seat, &only);
        let wanted = k % 2 == 0 && !special.is_empty();
        let from = match only.is_empty() {
            false => &others.iter().copied().filter(|i| asked.contains(i)).collect(),
            true if wanted => &special,
            true => &others,
        };
        if from.is_empty() {
            continue;
        }
        let other = from[rng.below(from.len())];
        pairs.push((s, seat, wanted, values[other] - values[best], [list[other], list[best]]));
    }
    eprintln!("{} decisions", pairs.len());
    let jobs = (0..pairs.len() * 2 * games).map(|k| {
        let mut rng = Rng::new(seed * 77_777 + k as u64);
        rng.next_u64();
        let of = k % (pairs.len() * 2);
        Table { of, state: pairs[of / 2].4[of % 2].after, rng, plans: vec![] }
    });
    let mut ends = vec![vec![]; pairs.len() * 2];
    for t in play(&net, jobs.collect(), |_| ()) {
        ends[t.of].push(margin(&t.state, pairs[t.of / 2].1));
    }
    println!("round\tfaction\tprepares\tjudged\treal\terror\t{}\tother\tbest", NAMES.join("\t"));
    for (k, (s, seat, wanted, judged, plan)) in pairs.iter().enumerate() {
        let n = games as f32;
        let mean = |x: &[f32]| x.iter().sum::<f32>() / n;
        let spread =
            |x: &[f32]| x.iter().map(|v| (v - mean(x)).powi(2)).sum::<f32>() / (n - 1.0) / n;
        let (a, b) = (&ends[2 * k], &ends[2 * k + 1]);
        let facts = plan.map(|p| facts(&p.after, *seat));
        let more: Vec<String> = (0..20).map(|i| format!("{}", facts[0][i] - facts[1][i])).collect();
        let text = plan.map(|p| {
            p.moves().iter().map(|m| m.on(s.map()).to_string()).collect::<Vec<_>>().join(", ")
        });
        println!(
            "{}\t{}\t{}\t{judged:.2}\t{:.2}\t{:.2}\t{}\t{}\t{}",
            s.round,
            s.players()[*seat].def().name,
            *wanted as u8,
            mean(a) - mean(b),
            (spread(a) + spread(b)).sqrt(),
            more.join("\t"),
            text[0],
            text[1]
        );
    }
}
