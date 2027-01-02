//! Who is right where a person and a network disagree. In saved games of the
//! board it finds the person's decisions where the first judge likes another
//! option better, by more than MIN points of lead. From both positions the
//! player then plays the rest of the game many times, all four seats on one
//! look, with a little chance in its choices. The real results decide.
//!
//!     cargo run --release --example disagree -- GAMES MIN PLAYER.pt JUDGE.pt[,JUDGE.pt] SAVED.json...
//!
//! A line per disagreement, with tabs: file, round, points of lead the person's
//! move brings more than the judge's favourite in the played games, the
//! standard error of that, the same as a share of wins, then what every judge
//! thinks of that difference, the person's move and the favourite. More judges
//! are only asked about the same moments, so that networks can be compared.
//! With `ONLY="advance digging"` in the environment only moves with that text count.
//! With `AGAINST="power 3: 1 priest"` the other option is the best one with that text,
//! also where the judge does not like it better.
//! With `TRACE=1` also what the player expects after each of its next decisions.

use hexterra::ai::arena::random_factions;
use hexterra::ai::big::Big;
use hexterra::ai::bot::{margin, won};
use hexterra::ai::plan::{plans, Plan};
use hexterra::auction::Dealt;
use hexterra::board::{find_map, BASE_MAP};
use hexterra::*;

/// Games under way at the same time, and threads that prepare questions.
const TABLES: usize = 3000;
const THREADS: usize = 4;
/// Points of lead that a choice may easily give away in the played games.
const CHANCE: f32 = 0.3;
/// Own decisions that `TRACE` follows.
const TRACED: usize = 9;

/// A decision of the person: the position before, the one after, and the moves.
struct Decision {
    file: usize,
    before: State,
    after: State,
    played: String,
}

/// The steps of a saved game: the position before and the moves. As
/// `Game::open` in `src/bin/board.rs`.
fn saved(text: &str) -> Option<(usize, Vec<(State, State, String)>)> {
    let number = |text: &str, key: &str| -> Option<usize> {
        let rest = &text[text.find(&format!("\"{key}\":"))? + key.len() + 3..];
        rest[..rest.find(|c: char| !c.is_ascii_digit())?].parse().ok()
    };
    let (seed, human) = (number(text, "seed")? as u64, number(text, "human")?);
    // With an auction: who is at which seat, and with how many points. Games that
    // were copied from elsewhere also bring their tiles, and without an auction their
    // factions and points too.
    let numbers = |text: &str, key: &str| -> Option<Vec<i16>> {
        let rest = text.split_once(&format!("\"{key}\":["))?.1;
        rest.split(']').next()?.split(',').map(|n| n.trim().parse().ok()).collect()
    };
    let sold = text.split_once("\"auction\":{").map(|x| x.1);
    let dealt = match sold {
        Some(sold) => Some(Dealt::find(sold.split('"').nth(3)?)?),
        None => None,
    };
    let auction = match sold {
        Some(sold) => {
            let held = sold.split_once("\"held\":[[")?.1.split("]]").next()?;
            let points = held.split("],[").map(|h| h.split(',').nth(2)?.trim().parse().ok());
            Some((numbers(sold, "factions")?, points.collect::<Option<Vec<i16>>>()?))
        }
        None => match text.split_once("\"mirror\":{") {
            Some((_, m)) => Some((numbers(m, "factions")?, numbers(m, "points")?)),
            None => None,
        },
    };
    let log = &text[text.find("\"log\":[")? + 7..];
    let log: Vec<&str> = log[..log.find("\"]]")?].split("\"],").collect();
    let log: Vec<&str> = log.iter().filter_map(|l| Some(l.split_once(",\"")?.1)).collect();
    let steps = text[text.find("\"steps\":[")?..].split("\"from\":").skip(1);
    let steps: Vec<(usize, usize)> = steps
        .filter_map(|s| Some((number(&format!("\"a\":{s}"), "a")?, number(s, "to")?)))
        .collect();
    let pass_order = text.contains("\"passOrder\":true");
    let old = !text.contains(HEX_NAMES);
    let landscapes = text.contains("\"landscapes\":true");
    let extra = if text.contains("\"extraTiles\":true") { Extra::ALL } else { Extra::default() };
    let map = match text.split_once("\"map\":\"") {
        Some((_, rest)) => find_map(rest.split('"').next()?)?,
        None => BASE_MAP,
    };
    'way: for (loose_spades, choose) in [(false, false), (false, true), (true, false), (true, true)]
    {
        let mut rng = Rng::new(seed);
        let factions = match dealt {
            Some(how) => how.factions(&mut rng),
            None if auction.is_some() => {
                auction.iter().flat_map(|a| &a.0).map(|&f| f as u8).collect()
            }
            None if choose => vec![],
            None => random_factions(&mut rng),
        };
        let cfg =
            Config { factions, pass_order, extra, landscapes, map, loose_spades, ..Config::new(4) };
        let mut s = State::new(&cfg, &mut rng);
        if let Some((_, tiles)) = text.split_once("\"mirror\":{") {
            let rounds: Vec<u8> = numbers(tiles, "rounds")?.iter().map(|&t| t as u8).collect();
            s.scoring = rounds.try_into().ok()?;
            s.bonus_free = numbers(tiles, "cards")?.iter().fold(0, |all, c| all | 1 << c);
        }
        if let Some((factions, points)) = &auction {
            if dealt == Some(Dealt::Picked) {
                factions.iter().for_each(|&f| s.apply(Move::PickFaction(f as u8)));
            }
            s.start_with(points);
        }
        let mut all = vec![];
        for &(from, to) in steps.iter().filter(|s| s.0 < s.1) {
            let Some(moves) = log.get(from..to) else { continue 'way };
            let before = s;
            for played in moves {
                let mut legal = MoveList::new();
                s.legal_moves(&mut legal);
                let Some(&m) = legal.iter().find(|m| m.in_game(s.map(), old) == **played) else {
                    continue 'way;
                };
                s.apply(m);
            }
            all.push((before, s, moves.join(", ")));
        }
        return Some((human, all));
    }
    None
}

/// The person's complete decisions, as `judge` in `src/bin/board.rs` sees them:
/// one can take several steps, such as converting first.
fn decisions(file: usize, human: usize, steps: &[(State, State, String)]) -> Vec<Decision> {
    let (mut out, mut list) = (vec![], vec![]);
    let mut start: Option<(State, Vec<&str>)> = None;
    for (before, s, text) in steps.iter().filter(|x| x.0.to_move() == human) {
        let (from, moves) = start.get_or_insert((*before, vec![]));
        moves.push(text);
        plans(from, &mut list);
        let next_round = s.round != from.round && s.pending().is_none();
        let elsewhere = s.is_over() || s.to_move() != human || next_round;
        if !elsewhere && !list.iter().any(|p| p.after == *s) {
            continue;
        }
        if list.len() > 1 && from.players().iter().all(|p| p.faction != NONE) {
            out.push(Decision { file, before: *from, after: *s, played: moves.join(", ") });
        }
        start = None;
    }
    out
}

/// The lead every position is expected to end with, for one seat.
fn leads(net: &Big, seat: usize, positions: &[State]) -> Vec<f32> {
    let asks: Vec<_> = positions.iter().map(|s| (s, seat)).collect();
    let said = net.further(&asks);
    let lead = |(s, x): (&State, &[f32; 4])| {
        margin(s, seat) + x[seat] - (x.iter().sum::<f32>() - x[seat]) / 3.0
    };
    positions.iter().zip(&said).map(lead).collect()
}

/// One game that was played on: the positions right after the player's own
/// decisions with what was done, and the end.
#[derive(Clone)]
struct Played {
    seen: Vec<(State, String)>,
    end: State,
}

struct Table {
    seat: usize,
    seen: Vec<(State, String)>,
    /// Which pair, and which side of it.
    of: (usize, usize),
    state: State,
    rng: Rng,
    plans: Vec<Plan>,
}
impl Table {
    /// On to the next real choice, or the end.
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
        let weights: Vec<f32> = values.iter().map(|v| ((v - top) / CHANCE).exp()).collect();
        let unit = (self.rng.next_u64() >> 40) as f32 / (1u64 << 24) as f32;
        let mut left = unit * weights.iter().sum::<f32>();
        let k = weights.iter().position(|w| {
            left -= w;
            left < 0.0
        });
        let k = k.unwrap_or_else(|| values.iter().position(|&v| v == top).unwrap());
        if self.state.to_move() == self.seat && self.seen.len() < TRACED {
            let moves = self.plans[k].moves().iter().map(|m| m.on(self.state.map()).to_string());
            self.seen.push((self.plans[k].after, moves.collect::<Vec<_>>().join(", ")));
        }
        self.state = self.plans[k].after;
    }
}

/// The lead and the share of the win of a seat at the end of many games, from
/// both positions of every pair, all on one map.
fn play(net: &Big, pairs: &[(usize, [State; 2])], games: usize) -> Vec<[Vec<Played>; 2]> {
    let mut results = vec![[vec![], vec![]]; pairs.len()];
    let jobs = pairs.len() * 2 * games;
    let deal = |job: usize| {
        let (pair, side) = (job / 2 % pairs.len(), job % 2);
        let mut rng = Rng::new(777 + job as u64);
        rng.next_u64();
        let (seat, state) = (pairs[pair].0, pairs[pair].1[side]);
        Table { of: (pair, side), seat, seen: vec![], state, rng, plans: vec![] }
    };
    let (mut next, mut tables) = (0, vec![]);
    let started = std::time::Instant::now();
    let (mut told, mut asked) = (0, (0, 0, 0.0));
    loop {
        while tables.len() < TABLES && next < jobs {
            tables.push(deal(next));
            next += 1;
        }
        if tables.is_empty() {
            return results;
        }
        let share = tables.len().div_ceil(THREADS);
        std::thread::scope(|scope| {
            for part in tables.chunks_mut(share) {
                scope.spawn(|| part.iter_mut().for_each(Table::advance));
            }
        });
        tables.retain_mut(|t| {
            if t.state.is_over() {
                let seen = std::mem::take(&mut t.seen);
                results[t.of.0][t.of.1].push(Played { seen, end: t.state });
            }
            !t.state.is_over()
        });
        let asks: Vec<_> = tables.iter().map(|t| (&t.state, &t.plans[..])).collect();
        let q = std::time::Instant::now();
        let said = net.look(&asks, THREADS);
        asked.0 += asks.len();
        asked.1 += asks.iter().map(|a| a.1.len()).sum::<usize>();
        asked.2 += q.elapsed().as_secs_f32();
        tables.iter_mut().zip(&said).for_each(|(t, v)| t.choose(v));
        let done = next - tables.len();
        if started.elapsed().as_secs() / 30 > told {
            told = started.elapsed().as_secs() / 30;
            let s = started.elapsed().as_secs();
            let (n, options, waited) = asked;
            eprintln!("  {done} of {jobs} games after {s} s; {n} choices, {options} options, {waited:.0} s of waiting");
        }
    }
}

/// What a network expects after each of the player's own decisions, averaged over
/// the games, and how those ended. Where that climbs, it sees something it missed.
fn trace(net: &Big, seat: usize, start: &State, games: &[Played]) {
    let mean = |x: &[f32]| x.iter().sum::<f32>() / x.len() as f32;
    let ends = |all: &[State]| -> Vec<[f32; 4]> {
        let asks: Vec<_> = all.iter().map(|s| (s, seat)).collect();
        let said: Vec<[f32; 4]> = asks.chunks(512).flat_map(|a| net.further(a)).collect();
        let total = |(s, x): (&State, &[f32; 4])| {
            std::array::from_fn(|k| s.players()[(seat + k) % 4].vp as f32 + x[(seat + k) % 4])
        };
        all.iter().zip(&said).map(total).collect()
    };
    let show = |what: &str, all: &[[f32; 4]]| {
        let m: [f32; 4] =
            std::array::from_fn(|k| mean(&all.iter().map(|x| x[k]).collect::<Vec<_>>()));
        let lead = m[0] - (m[1] + m[2] + m[3]) / 3.0;
        println!(
            "    lead {lead:+6.1}  own {:5.1}  others {:5.1} {:5.1} {:5.1}  {what}",
            m[0], m[1], m[2], m[3]
        );
    };
    show("at once", &ends(&[*start]));
    for k in 0..TRACED {
        let here: Vec<_> = games.iter().filter_map(|g| g.seen.get(k)).collect();
        if here.len() * 2 < games.len() {
            break;
        }
        let mut count = std::collections::HashMap::new();
        here.iter().for_each(|x| *count.entry(x.1.as_str()).or_insert(0) += 1);
        let mut count: Vec<_> = count.into_iter().collect();
        count.sort_by_key(|c| std::cmp::Reverse(c.1));
        let most: Vec<_> =
            count.iter().take(3).map(|(t, n)| format!("{}% {t}", n * 100 / here.len())).collect();
        show(
            &format!("r{} {}", here[0].0.round, most.join(" | ")),
            &ends(&here.iter().map(|x| x.0).collect::<Vec<_>>()),
        );
    }
    let end: Vec<[f32; 4]> = games
        .iter()
        .map(|g| std::array::from_fn(|k| g.end.players()[(seat + k) % 4].vp as f32))
        .collect();
    show("really", &end);
    let part =
        |f: &dyn Fn(&State) -> f32| mean(&games.iter().map(|g| f(&g.end)).collect::<Vec<_>>());
    println!(
        "    at the end: towns {:.2}, area {:.1}, points for area {:.1}, for cults {:.1}",
        part(&|s| s.players()[seat].towns as f32),
        part(&|s| s.players()[seat].network_size() as f32),
        part(&|s| s.final_scores()[seat].network as f32),
        part(&|s| s.final_scores()[seat].cults.iter().sum::<i16>() as f32),
    );
}

fn mean(x: &[[f32; 2]], k: usize) -> (f64, f64) {
    let n = x.len() as f64;
    let mean = x.iter().map(|v| v[k] as f64).sum::<f64>() / n;
    let spread = x.iter().map(|v| (v[k] as f64 - mean).powi(2)).sum::<f64>() / (n - 1.0);
    (mean, spread / n)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (games, min): (usize, f32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let judges: Vec<Big> = a[4].split(',').map(|n| Big::start(n, None).unwrap()).collect();
    let player = Big::start(&a[3], None).unwrap();
    let only = std::env::var("ONLY").unwrap_or_default();
    let against = std::env::var("AGAINST").ok();
    let mut found: Vec<(Decision, State, String, Vec<f32>)> = vec![];
    for (file, name) in a[5..].iter().enumerate() {
        let (human, steps) = saved(&std::fs::read_to_string(name).unwrap()).expect("a saved game");
        let all = decisions(file, human, &steps);
        let (count, before) = (all.len(), found.len());
        for d in all {
            let mut list = vec![];
            plans(&d.before, &mut list);
            if let Some(text) = &against {
                let map = d.before.map();
                list.retain(|p| p.moves().iter().any(|m| m.on(map).to_string().contains(text)));
                if list.is_empty() {
                    continue;
                }
            }
            let after: Vec<State> = list.iter().map(|p| p.after).collect();
            let v = leads(&judges[0], human, &after);
            let best = (0..v.len()).max_by(|&a, &b| v[a].total_cmp(&v[b])).unwrap();
            let both = [d.after, after[best]];
            let gain: Vec<f32> =
                judges.iter().map(|j| leads(j, human, &both)).map(|v| v[0] - v[1]).collect();
            if (gain[0] < -min || against.is_some())
                && both[0] != both[1]
                && d.played.contains(&only)
            {
                let moves = list[best].moves().iter().map(|m| m.on(d.before.map()).to_string());
                let moves = moves.collect::<Vec<_>>().join(", ");
                found.push((d, after[best], moves, gain));
            }
        }
        eprintln!("{name}: {count} decisions, {} disagreements", found.len() - before);
    }
    drop(judges);
    // Questions are about one map at a time.
    let mut maps: Vec<u32> = found.iter().map(|f| f.0.before.map_number()).collect();
    maps.sort();
    maps.dedup();
    for map in maps {
        let here: Vec<_> = found.iter().filter(|f| f.0.before.map_number() == map).collect();
        let pairs: Vec<_> = here.iter().map(|f| (f.0.before.to_move(), [f.0.after, f.1])).collect();
        for (f, r) in here.iter().zip(play(&player, &pairs, games)) {
            let seat = f.0.before.to_move();
            let ended = |side: usize| -> Vec<[f32; 2]> {
                r[side].iter().map(|g| [margin(&g.end, seat), won(&g.end, seat)]).collect()
            };
            let [mine, other] = [0, 1].map(|side| [0, 1].map(|k| mean(&ended(side), k)));
            let judged: Vec<String> = f.3.iter().map(|g| format!("{g:.2}")).collect();
            println!(
                "{}\t{}\t{:.2}\t{:.2}\t{:.3}\t{}\t{}\t{}",
                a[5 + f.0.file],
                f.0.before.round,
                mine[0].0 - other[0].0,
                (mine[0].1 + other[0].1).sqrt(),
                mine[1].0 - other[1].0,
                judged.join("\t"),
                f.0.played,
                f.2
            );
            if std::env::var("TRACE").is_ok() {
                for (side, start) in [f.0.after, f.1].iter().enumerate() {
                    println!("  {}", [&f.0.played, &f.2][side]);
                    trace(&player, seat, start, &r[side]);
                }
            }
        }
    }
}
