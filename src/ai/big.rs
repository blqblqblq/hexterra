//! Games and inputs for the big network, which lives on the graphics card.
//!
//! That network is trained and run by `big/train.py`; this side plays the
//! games. It gives a fuller view of the board than `features`: who owns every
//! building, where bridges are and what each player can reach. Inputs are
//! whole numbers in one byte each, so millions of positions fit in the card's
//! memory.

use super::arena::{config, random_factions, Report, SPLITS};
use super::bot::*;
use super::dataset;
use super::features::{raw_dense, Features, DENSE};
use super::net::*;
use super::plan::{plans, Plan};
use super::search::{pick, study, Budget, Settings};
use super::train::Play;
use crate::board::*;
use crate::*;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// River hexes never hold anything, so only land is described.
pub const LANDS: usize = LAND.count_ones() as usize;
/// Per land hex three bytes, one plane after the other:
/// colour + 8 * owner (from this player's seat on; 4 for nobody);
/// building (0 for none) + 8 if in a town + 16 << owner of a bridge end;
/// who can reach it, if it is empty: 1 << player.
const PLANES: usize = 3;
/// Per player the largest area possible with one more building: anywhere in
/// reach, and on terrain that needs no spade.
const OUTLOOK: usize = 2;
/// The planes, every player's home colour (7 for none), the dense inputs, the
/// outlook of every player.
pub const INPUT: usize = PLANES * LANDS + 4 + DENSE + 4 * OUTLOOK;

/// Targets, in 16 bits each. Points further from here in 64ths: own, the
/// others' average, each of the others; the chance of winning in 10000ths.
/// Then to judge by: the playing network's guess and what really followed, own
/// and others. Last, for each player, how the game ended: points for area,
/// points for cults and the size of the largest area.
const TARGETS: usize = 22;
pub const RECORD: usize = INPUT + 1 + 2 * TARGETS;
const POINT: f32 = 64.0;
const UNKNOWN: i16 = i16::MIN;
/// Flags of a record.
const JUDGE: u8 = 1;
const HELD: usize = 50;

/// Like the 0.85 per own decision in `train`, but per decision of anyone.
const LAMBDA: f32 = 0.96;
const TRUST: f32 = 0.5;
const CLOSE_LOOK: f32 = 10.0;

/// The inputs for a position as `seat` sees it.
pub fn encode(s: &State, seat: usize, out: &mut [u8]) {
    let (planes, rest) = out[..INPUT].split_at_mut(PLANES * LANDS);
    let (ground, rest2) = planes.split_at_mut(LANDS);
    let (built, reach) = rest2.split_at_mut(LANDS);
    let players: [&Player; 4] = std::array::from_fn(|k| &s.players()[(seat + k) % 4]);
    let mut at = [0u8; HEXES];
    Bits(LAND).enumerate().for_each(|(i, h)| at[h as usize] = i as u8);
    let index = |h: u8| at[h as usize] as usize;
    for (c, &m) in s.land.iter().enumerate() {
        Bits(m).for_each(|h| ground[index(h)] = c as u8 + 8 * 4);
    }
    built.fill(0);
    reach.fill(0);
    for (k, p) in players.iter().enumerate() {
        rest[k] = 7;
        if p.faction == NONE {
            continue;
        }
        rest[k] = p.def().color;
        Bits(p.all).for_each(|h| {
            ground[index(h)] = (ground[index(h)] & 7) + 8 * k as u8;
            built[index(h)] = 1;
        });
        Bits(p.trading).for_each(|h| built[index(h)] = 2);
        Bits(p.temples).for_each(|h| built[index(h)] = 3);
        if p.has_stronghold() {
            built[index(p.stronghold)] = 4;
        }
        if p.has_sanctuary() {
            built[index(p.sanctuary)] = 5;
        }
        Bits(p.towned & LAND).for_each(|h| built[index(h)] |= 8);
        Bits(p.reach() & !s.occupied).for_each(|h| reach[index(h)] |= 1 << k);
    }
    for (k, p) in players.iter().enumerate() {
        for &b in &p.bridges[..p.bridge_count as usize] {
            let (u, v) = BRIDGES[b as usize];
            built[index(u)] |= 16 << k;
            built[index(v)] |= 16 << k;
        }
    }
    let mut dense = [0f32; DENSE];
    raw_dense(s, seat, &mut dense);
    for (to, x) in rest[4..].iter_mut().zip(dense) {
        *to = x as u8; // saturates
    }
    for (p, to) in players.iter().zip(rest[4 + DENSE..].chunks_mut(OUTLOOK)) {
        to.fill(0);
        if p.faction != NONE {
            let free = p.reach() & !s.occupied;
            to[0] = p.network_with_one_of(free) as u8;
            to[1] = p.network_with_one_of(free & s.land[p.def().color as usize]) as u8;
        }
    }
}

/// An option in a decision, for the network to compare all of them in one
/// look at the position: codes of the moves, how much is converted, what the
/// player has afterwards and how that differs, and the hexes that change.
pub const OPTION: usize = CODES + 4 + FACTS + 4 + 2 * SPOTS;
const CODES: usize = 8;
const FACTS: usize = 18;
const SPOTS: usize = 4;
/// Options per saved decision, and the size of that: the position, flags, the
/// number of options, their descriptions and what the network thought the lead
/// at the end would be, in 64ths of a point.
pub const MOST: usize = 12;
pub const DECISION: usize = INPUT + 2 + MOST * (OPTION + 2);

/// Which move it is, apart from the hexes; 0 for those counted elsewhere.
fn code(m: Move) -> u8 {
    use Move::*;
    match m {
        Burn | Convert(_) | EndTurn => 0,
        PickFaction(f) => 1 + f,
        Place(_) => 15,
        PickBonus(b) => 16 + b,
        RiverTown(_) => 25,
        Transform { build, .. } => 26 + build as u8,
        AdvanceShipping => 28,
        AdvanceDigging => 29,
        Upgrade { to, .. } => 30 + to,
        SendPriest { cult, steps } => 36 + 3 * cult + (steps - 1),
        PowerAction(a) => 48 + a,
        PowerBridge(_) => 48,
        BonusSpade => 54,
        BonusCult(c) => 55 + c,
        FavorCult(c) => 59 + c,
        Pass(PASS_FINAL) => 63,
        Pass(b) => 64 + b,
        EngineerBridge(_) => 73,
        WitchRide(_) => 74,
        Sandstorm { build, .. } => 75 + build as u8,
        GiantSpades => 77,
        SwarmUpgrade(_) => 78,
        AurenCult(c) => 79 + c,
        DoubleTurn => 83,
        Leech(yes) => 84 + yes as u8,
        TakeFavor(f) => 86 + f,
        TakeTown(t) => 98 + t,
        CultStep(c) => 106 + c,
        Ordain(n) => 110 + n.min(7),
        Stop => 118,
        Build(_) => 119,
    }
}

/// Describes a plan of the player to move in `s`.
pub fn describe(s: &State, plan: &Plan, out: &mut [u8]) {
    let seat = s.to_move();
    let (a, b) = (&s.players()[seat], &plan.after.players()[seat]);
    out.fill(0);
    let mut at = 0;
    for &m in plan.moves() {
        match m {
            Move::Convert(Conv::PowerToCoin) => out[CODES] += 1,
            Move::Convert(Conv::PowerToWorker) => out[CODES + 1] += 1,
            Move::Convert(Conv::VpToCoin) => out[CODES + 2] += 1,
            Move::Burn => out[CODES + 3] += 1,
            _ if at < CODES && code(m) > 0 => {
                out[at] = code(m);
                at += 1;
            }
            _ => {}
        }
    }
    let coins = |p: &Player| p.coins.min(250) as i16;
    let differ = |x: i16| (x + 128).clamp(0, 255) as u8;
    let [one, two, three] = b.bowls;
    let facts = [
        b.workers,
        coins(b) as u8,
        b.priests,
        one,
        two,
        three,
        b.priests_out,
        b.ship,
        b.dig,
        b.keys,
        if b.faction == NONE { 0 } else { b.network_size() as u8 },
        (b.towned & LAND).count_ones() as u8,
        b.passed as u8,
        (plan.after.round != s.round) as u8,
        b.cults[0],
        b.cults[1],
        b.cults[2],
        b.cults[3],
    ];
    let rest = &mut out[CODES + 4..];
    rest[..FACTS].copy_from_slice(&facts);
    rest[FACTS] = differ(b.vp - a.vp);
    rest[FACTS + 1] = differ(coins(b) - coins(a));
    rest[FACTS + 2] = differ(b.workers as i16 - a.workers as i16);
    rest[FACTS + 3] = differ(b.bowls[2] as i16 - a.bowls[2] as i16);

    // Hexes: number from 1 on, then colour + 8 * building.
    let mut spots = rest[FACTS + 4..].chunks_mut(2);
    let mut put = |h: u8, what: u8| {
        if let Some(x) = spots.next() {
            x[0] = 1 + (LAND & ((1 << h) - 1)).count_ones() as u8;
            x[1] = what;
        }
    };
    let mut changed = (a.all ^ b.all) | (a.trading ^ b.trading) | (a.temples ^ b.temples);
    for (x, y) in s.land.iter().zip(&plan.after.land) {
        changed |= x ^ y;
    }
    for (x, y) in [(a.stronghold, b.stronghold), (a.sanctuary, b.sanctuary)] {
        if x != y {
            changed |= 1 << y;
        }
    }
    Bits(changed & LAND).for_each(|h| {
        let kind = match h {
            _ if h == b.stronghold => 4,
            _ if h == b.sanctuary => 5,
            _ if b.trading >> h & 1 == 1 => 2,
            _ if b.temples >> h & 1 == 1 => 3,
            _ => (b.all >> h & 1) as u8,
        };
        let color = plan.after.land.iter().position(|m| m >> h & 1 == 1).unwrap_or(7);
        put(h, color as u8 + 8 * kind);
    });
    for &x in &b.bridges[a.bridge_count as usize..b.bridge_count as usize] {
        let (u, v) = BRIDGES[x as usize];
        [u, v].iter().for_each(|&h| put(h, 7 + 8 * 6));
    }
}

/// A practice game in which one player must build the stronghold in round 1,
/// or must not: something the network would rarely try by itself.
#[derive(Clone, Copy)]
struct Opening {
    seat: usize,
    build: bool,
}

impl Opening {
    /// Those it may be worth it for, and how often to try. The network already
    /// knows it is good for Giants and Alchemists, and bad for all the others.
    const LIKELY: [(&'static str, usize); 6] = [
        ("Swarmlings", 3),
        ("Witches", 3),
        ("Auren", 2),
        ("Nomads", 2),
        ("Giants", 1),
        ("Alchemists", 1),
    ];

    /// For `share` of the games. Players must have their factions.
    fn draw(s: &State, share: f32, rng: &mut Rng) -> Option<Opening> {
        if rng.below(1000) as f32 >= 1000.0 * share || s.players().iter().any(|p| p.faction == NONE)
        {
            return None;
        }
        let times = |i: usize| {
            let name = s.players()[i].def().name;
            Opening::LIKELY.iter().find(|x| x.0 == name).map_or(0, |x| x.1)
        };
        let some: Vec<usize> = (0..4).flat_map(|i| vec![i; times(i)]).collect();
        if some.is_empty() {
            return None;
        }
        let seat = some[rng.below(some.len())];
        Some(Opening { seat, build: rng.below(5) < 3 })
    }

    /// The plans that remain, or `None` for all of them.
    fn allowed(&self, s: &State, plans: &[Plan]) -> Option<Vec<usize>> {
        if s.round != 1 || s.phase != Phase::Actions || s.to_move() != self.seat {
            return None;
        }
        let me = |k: usize| &plans[k].after.players()[self.seat];
        let some = |f: &dyn Fn(usize) -> bool| {
            let v: Vec<usize> = (0..plans.len()).filter(|&k| f(k)).collect();
            (!v.is_empty()).then_some(v)
        };
        if !self.build {
            return some(&|k| !me(k).has_stronghold());
        }
        let now = &s.players()[self.seat];
        if now.has_stronghold() {
            return None;
        }
        // Build it, or save up for it.
        let saves = |k: usize| {
            let p = me(k);
            !p.passed && p.workers >= now.workers && p.coins >= now.coins
        };
        some(&|k| me(k).has_stronghold())
            .or_else(|| some(&|k| me(k).trading != 0 && (now.trading == 0 || saves(k))))
            .or_else(|| some(&saves))
    }

    /// Whether the game goes on freely from here. What came before was not
    /// played to win, so nothing is learned from it.
    fn over(&self, s: &State) -> bool {
        s.round > 1 || self.build && s.players()[self.seat].has_stronghold()
    }
}

/// Everything the network learns from one position.
struct Lesson {
    own: f32,
    others: f32,
    /// Unknown when only a network without an idea of winning could tell.
    win: Option<f32>,
    each: Option<[f32; 3]>,
    guess: [f32; 2],
    truth: Option<[f32; 2]>,
    /// Every seat's points for area and cults, and the size of the area.
    end: Option<[[f32; 3]; 4]>,
}

fn write(s: &State, seat: usize, x: &Lesson, flags: u8, out: &mut Vec<u8>) {
    let start = out.len();
    out.resize(start + INPUT, 0);
    encode(s, seat, &mut out[start..]);
    out.push(flags);
    let points = |x: f32| ((x * POINT).round() as i16).max(UNKNOWN + 1);
    let each = x.each.map_or([UNKNOWN; 3], |e| e.map(points));
    let truth = x.truth.map_or([UNKNOWN; 2], |t| t.map(points));
    let head = [points(x.own), points(x.others)];
    let win = [x.win.map_or(UNKNOWN, |w| (w * 10000.0).round() as i16)];
    for v in head.iter().chain(&each).chain(&win).chain(&x.guess.map(points)).chain(&truth) {
        out.extend(v.to_le_bytes());
    }
    for o in 0..3 {
        (0..4).for_each(|k| {
            out.extend(x.end.map_or(UNKNOWN, |e| points(e[(seat + k) % 4][o])).to_le_bytes())
        });
    }
}

/// How a game ended, for `Lesson::end`.
fn ending(s: &State) -> [[f32; 3]; 4] {
    let f = s.final_scores();
    std::array::from_fn(|q| {
        let cults = f[q].cults.iter().sum::<i16>();
        [f[q].network as f32, cults as f32, f[q].network_size as f32]
    })
}

/// How practice games differ from serious ones.
#[derive(Clone, Copy)]
pub struct Practice {
    /// Every player imagines up to this many extra points per building in
    /// their largest area; how many is drawn per player and game.
    pub area: f32,
    /// One position in so many is kept. Those of one game are much alike, and
    /// a large network learns them by heart.
    pub keep: usize,
    /// Share of the games in which someone must or must not build the
    /// stronghold in round 1.
    pub openings: f32,
    /// Share of the big network's own games that begin at or before a position
    /// that turned out very different from what was expected.
    pub again: f32,
}

/// A position after a move, on the way to becoming a lesson.
#[derive(Clone)]
struct Step {
    state: State,
    seat: usize,
    /// Own and others' further points and the chance of winning, by search.
    found: Option<[f32; OUT]>,
    /// Further points and the chance of winning for every seat, if the network
    /// that plays has said so.
    guess: Option<[[f32; 2]; 4]>,
    /// Whether it follows from a forced opening. The network's own guesses are
    /// not to be trusted then: it is learning how such games go.
    forced: bool,
    /// The same as `guess` but for after the best move from here, if that
    /// came as a surprise.
    surprise: Option<[[f32; 2]; 4]>,
    /// Whether a game was started again from here.
    again: bool,
    /// Moves until the next step.
    gap: i32,
}
impl Step {
    fn new(state: State, seat: usize, forced: bool) -> Step {
        Step { state, seat, found: None, guess: None, forced, surprise: None, again: false, gap: 1 }
    }
    /// Learns only from how the game ended.
    fn real(&self) -> bool {
        self.again || self.forced && self.state.round <= REAL_ROUNDS
    }
    /// By how much the best move changed the lead that its player expected.
    fn jump(&self) -> f32 {
        let (Some(was), Some(is)) = (&self.guess, &self.surprise) else { return 0.0 };
        let seat = self.state.to_move();
        let change = |q: usize| is[q][0] - was[q][0];
        change(seat) - (0..4).filter(|&q| q != seat).map(change).sum::<f32>() / 3.0
    }
}

/// In so many first rounds of a game with a forced opening.
const REAL_ROUNDS: u8 = 3;
/// A jump in the expected lead that counts as a surprise, and how much what
/// caused it then counts in what is learned.
const SURPRISE: f32 = 3.0;
const HINDSIGHT: f32 = 0.5;
/// A jump that is worth starting games from; half of them so many moves
/// earlier at most, because what caused it was often there before.
const GREAT_SURPRISE: f32 = 5.0;
const EARLIER: usize = 60;
/// How many such positions wait for their turn.
const WAITING: usize = 2000;

fn nudged(set: Settings, area: f32, rng: &mut Rng) -> [Settings; 4] {
    let mut draw = || area * (rng.below(1001) as f32 / 1000.0);
    std::array::from_fn(|_| Settings { area: draw(), ..set })
}

/// Turns the positions of a finished game into records, keeping some. What
/// followed is mixed with later guesses, which are less a matter of luck.
fn teach(
    steps: &[Step],
    end: &State,
    knows: bool,
    trust: f32,
    guess_at: &mut impl FnMut(&State) -> [[f32; 2]; 4],
    mut keep: impl FnMut() -> bool,
    flags: u8,
    out: &mut Vec<u8>,
) {
    let score = |s: &State| -> [f32; 4] { std::array::from_fn(|q| s.players()[q].vp as f32) };
    let last = score(end);
    let mut later = last;
    // Further points and the chance of winning, for every seat.
    let mut target: [[f32; 2]; 4] = std::array::from_fn(|q| [0.0, won(end, q)]);
    let mut guess = target;
    let result = target;
    for step in steps.iter().rev() {
        let Step { state, seat, found, guess: said, surprise, .. } = step;
        let (now, seat) = (score(state), *seat);
        let trace = LAMBDA.powi(step.gap);
        for q in 0..4 {
            for o in 0..1 + knows as usize {
                target[q][o] = trace * target[q][o] + (1.0 - trace) * guess[q][o];
            }
            target[q][0] += later[q] - now[q];
        }
        later = now;
        guess = said.unwrap_or_else(|| guess_at(state));
        let rest: [usize; 3] = std::array::from_fn(|k| (seat + k + 1) % 4);
        let mean = |x: &dyn Fn(usize) -> f32| rest.iter().map(|&q| x(q)).sum::<f32>() / 3.0;
        let mut goal = target;
        if step.real() {
            goal = std::array::from_fn(|q| [last[q] - now[q], result[q][1]]);
        } else if let Some(best) = surprise {
            for (g, b) in goal.iter_mut().flatten().zip(best.iter().flatten()) {
                *g += HINDSIGHT * (b - *g);
            }
        }
        let mut x = Lesson {
            own: goal[seat][0],
            others: mean(&|q| goal[q][0]),
            win: Some(goal[seat][1]),
            each: Some(rest.map(|q| goal[q][0])),
            guess: [guess[seat][0], mean(&|q| guess[q][0])],
            truth: Some([last[seat] - now[seat], mean(&|q| last[q] - now[q])]),
            end: Some(ending(end)),
        };
        if let Some([own, theirs, win]) = *found {
            x.own += trust * (own - x.own);
            x.others += trust * (theirs - x.others);
            if knows {
                x.win = x.win.map(|w| w + trust * (win - w));
            }
            guess[seat] = [own, win];
        }
        // Of both kinds there are few, so all of them are kept.
        if keep() || surprise.is_some() || step.again || step.real() && state.round <= 2 {
            write(state, seat, &x, flags, out);
        }
    }
}

/// Plays one game of the small network, as in `train::self_play`, and adds a
/// record for every position to `out`. Returns how many.
pub fn play_game(
    net: &Arc<Net>,
    play: &Play,
    how: &Practice,
    rng: &mut Rng,
    t: &mut Thinker,
    flags: u8,
    out: &mut Vec<u8>,
) -> usize {
    let before = out.len();
    let knows = net.knows_wins();
    let sets = nudged(play.set, how.area, rng);
    let bots = sets.map(|set| Bot::Net(net.clone(), set));
    let factions = if rng.below(4) == 0 { vec![] } else { random_factions(rng) };
    let mut s = State::new(&config(factions), rng);
    let temperature = [0.3, 1.0, 2.5][rng.below(3)];
    let (mut steps, mut aside): (Vec<Step>, Vec<(State, usize, Lesson)>) = (vec![], vec![]);
    let mut opening = Opening::draw(&s, how.openings, rng);
    let forced = opening.is_some();
    while !s.is_over() {
        let seat = s.to_move();
        t.think(&bots[seat], &s, rng);
        if let Some(some) = opening.and_then(|o| o.allowed(&s, &t.plans)) {
            t.plans = some.iter().map(|&k| t.plans[k]).collect();
            t.values = some.iter().map(|&k| t.values[k]).collect();
            t.outputs = some.iter().map(|&k| t.outputs[k]).collect();
        }
        let mut seen = vec![];
        let free = opening.is_none();
        if play.search > 0 && free && t.plans.len() > 1 && rng.below(play.every) == 0 {
            seen = study(net, &s, Budget::Nodes(play.search), sets[seat]);
            let best = pick(&seen).plan;
            seen.retain(|v| v.exact || v.visits >= CLOSE_LOOK || v.plan == best);
            t.values.fill(f32::NEG_INFINITY);
            seen.iter().for_each(|v| t.values[v.plan] = v.value.worth);
        }
        let k = t.sample(rng, temperature, 0.02);
        let mut found = None;
        for v in &seen {
            let after = &t.plans[v.plan].after;
            let own = v.value.own - after.players()[seat].vp as f32;
            let theirs = v.value.own - v.value.lead - others(after, seat);
            if v.plan == k {
                found = Some([own, theirs, v.value.win]);
            } else if !after.is_over() && rng.below(how.keep) == 0 {
                let [a, b, _] = t.outputs[v.plan];
                let (guess, win) = ([a, b], knows.then_some(v.value.win));
                let (each, truth, end) = (None, None, None);
                aside.push((
                    *after,
                    seat,
                    Lesson { own, others: theirs, win, each, guess, truth, end },
                ));
            }
        }
        s = t.plans[k].after;
        if !s.is_over() {
            steps.push(Step { found, ..Step::new(s, seat, forced) });
        }
        if opening.is_some_and(|o| o.over(&s)) {
            opening = None;
            steps.drain(..steps.len().saturating_sub(1));
        }
    }
    let mut f = Features::default();
    let mut guess = |s: &State| {
        std::array::from_fn(|q| {
            let [own, _, win] = net.predict(s, q, &mut f);
            [own, win]
        })
    };
    teach(&steps, &s, knows, TRUST, &mut guess, || rng.below(how.keep) == 0, flags, out);
    for (after, seat, x) in aside {
        write(&after, seat, &x, flags, out);
    }
    (out.len() - before) / RECORD
}

/// 1 before the first moment, 0 after the second.
fn faded([from, to]: [Duration; 2], now: Duration) -> f32 {
    let (from, to, now) = (from.as_secs_f32(), to.as_secs_f32(), now.as_secs_f32());
    ((to - now) / (to - from).max(1.0)).clamp(0.0, 1.0)
}

pub struct Collect {
    pub net: Arc<Net>,
    pub play: Play,
    pub how: Practice,
    /// From when until when the nudge towards area fades out.
    pub fade: [Duration; 2],
    pub time: Duration,
    /// Stops after about this many positions.
    pub positions: usize,
    /// Positions per file.
    pub chunk: usize,
    pub threads: usize,
    pub seed: u64,
}

/// Plays games until the time is up and writes their positions to numbered
/// files in `dir`; each appears under its name once it is complete.
pub fn collect(o: &Collect, dir: &Path, prefix: &str) -> io::Result<(usize, usize)> {
    std::fs::create_dir_all(dir)?;
    let start = Instant::now();
    let (next, files) = (AtomicU64::new(0), AtomicUsize::new(0));
    let (games, positions) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let shared: Mutex<Vec<u8>> = Mutex::new(vec![]);
    let save = |bytes: &[u8]| -> io::Result<()> {
        let k = files.fetch_add(1, Ordering::Relaxed);
        let part = dir.join(format!("{prefix}-{k:05}.part"));
        std::fs::write(&part, bytes)?;
        std::fs::rename(part, dir.join(format!("{prefix}-{k:05}.pos")))
    };
    let work = || -> io::Result<()> {
        let mut t = Thinker::default();
        let mut own = vec![];
        while start.elapsed() < o.time && positions.load(Ordering::Relaxed) < o.positions {
            let k = next.fetch_add(1, Ordering::Relaxed);
            let mut rng = Rng::new(o.seed.wrapping_mul(1_000_003).wrapping_add(k));
            own.clear();
            let flags = if k.is_multiple_of(HELD as u64) { JUDGE } else { 0 };
            let how = Practice { area: o.how.area * faded(o.fade, start.elapsed()), ..o.how };
            let n = play_game(&o.net, &o.play, &how, &mut rng, &mut t, flags, &mut own);
            games.fetch_add(1, Ordering::Relaxed);
            positions.fetch_add(n, Ordering::Relaxed);
            let mut all = shared.lock().unwrap();
            all.extend(&own);
            if all.len() >= o.chunk * RECORD {
                let full = std::mem::take(&mut *all);
                drop(all);
                save(&full)?;
            }
        }
        Ok(())
    };
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..o.threads).map(|_| scope.spawn(work)).collect();
        handles.into_iter().try_for_each(|h| h.join().unwrap())
    })?;
    let rest = shared.into_inner().unwrap();
    if !rest.is_empty() {
        save(&rest)?;
    }
    Ok((games.into_inner(), positions.into_inner()))
}

pub struct Contest {
    /// Makes the shortlist for the big network.
    pub helper: Arc<Net>,
    /// The rival is another big network, which answers as well. Its questions
    /// have the highest bit of their number set.
    pub duel: bool,
    /// Options on that list; 0 for all of them.
    pub top: usize,
    /// The network and its rival make their own shortlists in one look, this
    /// long; 1 to play what comes first. 0 to use the helper.
    pub look: [usize; 2],
    pub rival: Bot,
    pub setups: usize,
    pub seed: u64,
    pub threads: usize,
    /// Games under way at the same time.
    pub tables: usize,
}

struct Table {
    setup: usize,
    split: u8,
    state: State,
    rng: Rng,
    /// Options waiting for an answer, with the lead in points so far.
    options: Vec<(State, f32)>,
    /// Or all of them, waiting for a shortlist.
    plans: Vec<Plan>,
}

impl Table {
    /// Whose turn it is: 0 for the network, 1 for its rival.
    fn side(&self) -> usize {
        (self.split >> self.state.to_move() & 1 == 0) as usize
    }
    /// Asks for what is on the shortlist, as inputs.
    fn compare(&mut self, list: &[Plan], order: &[usize], inputs: &mut Vec<u8>) {
        let seat = self.state.to_move();
        for &k in order {
            let after = list[k].after;
            self.options.push((after, margin(&after, seat)));
            if !after.is_over() {
                let at = inputs.len();
                inputs.resize(at + INPUT, 0);
                encode(&after, seat, &mut inputs[at..]);
            }
        }
    }
}

/// Marks a question to compare all options in one look: the position, the
/// number of options per position, then their descriptions. The answer is one
/// number per option, higher for better ones.
pub const LOOK: u32 = 1 << 30;

fn look_question(asks: &[(&State, &[Plan])], threads: usize) -> Vec<u8> {
    let parts: Vec<[Vec<u8>; 2]> = std::thread::scope(|scope| {
        let handles: Vec<_> = asks
            .chunks(asks.len().div_ceil(threads))
            .map(|part| {
                scope.spawn(|| {
                    let mut x = vec![0; part.len() * INPUT];
                    let mut y = vec![0; part.iter().map(|a| a.1.len()).sum::<usize>() * OPTION];
                    let mut each = y.chunks_mut(OPTION);
                    for ((s, plans), x) in part.iter().zip(x.chunks_mut(INPUT)) {
                        encode(s, s.to_move(), x);
                        plans.iter().zip(&mut each).for_each(|(p, y)| describe(s, p, y));
                    }
                    [x, y]
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut out = (asks.len() as u32 | LOOK).to_le_bytes().to_vec();
    parts.iter().for_each(|p| out.extend(&p[0]));
    asks.iter().for_each(|a| out.extend((a.1.len() as u32).to_le_bytes()));
    parts.iter().for_each(|p| out.extend(&p[1]));
    out
}

fn look_answer(asks: &[(&State, &[Plan])], answer: &mut impl Read) -> io::Result<Vec<Vec<f32>>> {
    let each = |a: &(&State, &[Plan])| -> io::Result<Vec<f32>> {
        let mut said = vec![0u8; 4 * a.1.len()];
        answer.read_exact(&mut said)?;
        Ok(said.as_chunks().0.iter().map(|&b| f32::from_le_bytes(b)).collect())
    };
    asks.iter().map(each).collect()
}

/// Numbers of the options, best first.
pub(super) fn ranked(values: &[f32]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|&a, &b| values[b].total_cmp(&values[a]));
    order
}

/// Plays the big network, two seats each, against a bot. The network answers
/// at the other end of `ask` and `answer`: it gets a number of positions and
/// their inputs, and returns how much each lead will still grow. All six
/// splits of every setup are played, as in `arena`.
pub fn contest(
    o: &Contest,
    ask: &mut impl Write,
    answer: &mut impl Read,
) -> io::Result<(Report, [f64; 2])> {
    let deal = |job: usize| {
        let (setup, split) = (job / SPLITS.len(), SPLITS[job % SPLITS.len()]);
        let mut rng = Rng::new(o.seed.wrapping_add(setup as u64));
        let state = State::new(&config(random_factions(&mut rng)), &mut rng);
        Table { setup, split, state, rng, options: vec![], plans: vec![] }
    };
    let jobs = o.setups * SPLITS.len();
    let mut next = o.tables.min(jobs);
    let mut tables: Vec<Table> = (0..next).map(deal).collect();
    let mut results = vec![(0.0f64, [0.0f64; 2], 0.0f64); o.setups];
    let mut areas = [0.0; 2];
    while !tables.is_empty() {
        // Up to the next decision of the big network, or to the end.
        let share = tables.len().div_ceil(o.threads);
        let mut inputs: Vec<[Vec<u8>; 2]> = std::thread::scope(|scope| {
            let parts = tables.chunks_mut(share);
            let handles: Vec<_> = parts.map(|part| scope.spawn(|| advance(o, part))).collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for (side, &look) in o.look.iter().enumerate() {
            let waits = |t: &Table| !t.plans.is_empty() && t.side() == side;
            let asks: Vec<_> =
                tables.iter().filter(|t| waits(t)).map(|t| (&t.state, &t.plans[..])).collect();
            if asks.is_empty() {
                continue;
            }
            let mut question = look_question(&asks, o.threads);
            question[3] |= (side as u8) << 7;
            ask.write_all(&question)?;
            ask.flush()?;
            let mut said = look_answer(&asks, answer)?.into_iter();
            for (part, inputs) in tables.chunks_mut(share).zip(&mut inputs) {
                for t in part.iter_mut().filter(|t| waits(t)) {
                    let order = ranked(&said.next().unwrap());
                    let list = std::mem::take(&mut t.plans);
                    if look == 1 {
                        t.state = list[order[0]].after;
                    } else {
                        t.compare(&list, &order[..look.min(order.len())], &mut inputs[side]);
                    }
                }
            }
        }
        let mut grows = [vec![], vec![]];
        for (side, grows) in grows.iter_mut().enumerate() {
            let n = inputs.iter().map(|x| x[side].len()).sum::<usize>() / INPUT;
            grows.resize(4 * n, 0u8);
            if n > 0 {
                ask.write_all(&(n as u32 | (side as u32) << 31).to_le_bytes())?;
                inputs.iter().try_for_each(|x| ask.write_all(&x[side]))?;
                ask.flush()?;
                answer.read_exact(grows)?;
            }
        }
        let number = |&b: &[u8; 4]| f32::from_le_bytes(b);
        let mut grows = grows.each_ref().map(|g| g.as_chunks().0.iter().map(number));
        tables.retain_mut(|t| {
            let side = if t.state.is_over() { 0 } else { t.side() };
            let grows = &mut grows[side];
            let mut best = (f32::NEG_INFINITY, t.state);
            for (after, lead) in t.options.drain(..) {
                let worth = lead + if after.is_over() { 0.0 } else { grows.next().unwrap() };
                if worth > best.0 {
                    best = (worth, after);
                }
            }
            t.state = best.1;
            if t.state.is_over() {
                let r = &mut results[t.setup];
                let vp = t.state.scores();
                for i in 0..4 {
                    let first = t.split >> i & 1 == 1;
                    r.1[!first as usize] += vp[i] as f64 / 12.0;
                    r.0 += if first { won(&t.state, i) as f64 / 6.0 } else { 0.0 };
                }
                r.2 += *vp[..4].iter().max().unwrap() as f64 / 6.0;
                for (i, e) in ending(&t.state).iter().enumerate() {
                    areas[(t.split >> i & 1 == 0) as usize] += e[2] as f64 / (2 * jobs) as f64;
                }
            }
            !t.state.is_over()
        });
        while tables.len() < o.tables && next < jobs {
            tables.push(deal(next));
            next += 1;
        }
    }
    Ok((Report::new(&results), areas))
}

fn advance(o: &Contest, tables: &mut [Table]) -> [Vec<u8>; 2] {
    let mut t = Thinker::default();
    let helper = Bot::Net(o.helper.clone(), Default::default());
    let mut both = [vec![], vec![]];
    for table in tables {
        while !table.state.is_over() {
            let side = table.side();
            if side == 1 && !o.duel {
                table.state = t.choose(&o.rival, &table.state, &mut table.rng).after;
                continue;
            }
            let looks = o.look[side] > 0;
            if looks {
                plans(&table.state, &mut t.plans);
            } else {
                t.think(&helper, &table.state, &mut table.rng);
            }
            if t.plans.len() == 1 {
                table.state = t.plans[0].after;
                continue;
            }
            if looks {
                table.plans = t.plans.clone();
                break;
            }
            let mut order: Vec<usize> = (0..t.plans.len()).collect();
            if o.top > 0 {
                order = ranked(&t.values);
                order.truncate(o.top);
            }
            table.compare(&t.plans, &order, &mut both[side]);
            break;
        }
    }
    both
}

/// Lets the big network play itself.
pub struct Solo {
    /// Makes the shortlists at first.
    pub helper: Arc<Net>,
    pub top: usize,
    /// From then on the big network makes them itself in one look, this long.
    pub look_from: Duration,
    pub look: usize,
    /// Options besides those, drawn from the rest.
    pub extra: usize,
    /// Only about one move in so many is judged like that and learned from.
    /// The others are played after one look, which gives far more games. 1 for
    /// every move.
    pub sparse: usize,
    /// So many other networks answer as well, with their number in the
    /// question (see `WHO`). They have two seats in half of the games, and
    /// play after one look.
    pub rivals: usize,
    pub how: Practice,
    pub fade: [Duration; 2],
    pub chunk: usize,
    pub seed: u64,
    pub threads: usize,
    pub tables: usize,
}

struct Game {
    state: State,
    rng: Rng,
    sets: [Settings; 4],
    temperature: f32,
    steps: Vec<Step>,
    /// What it chooses from; first everything, then the shortlist. Empty when
    /// a move was made after one look.
    options: Vec<Plan>,
    /// The network in every seat; 0 is the one that learns.
    who: [u8; 4],
    /// Whether this move is judged in full.
    full: bool,
    /// Moves made since the last step.
    since: i32,
    opening: Option<Opening>,
    /// Whether it began with one.
    forced: bool,
    flags: u8,
}

/// What the big network answers per position: every player's further points,
/// chance of winning and final size of the largest area.
const ANSWER: usize = 12;

/// Where a question says which network must answer.
pub const WHO: u32 = 26;
/// By how many points an option is worse for every one that its score in one
/// look is lower, as in `train.py`.
const SHARP: f32 = 1.0;

impl Game {
    /// What happens after every move; `kept` if it has become a step.
    fn moved(&mut self, kept: bool) {
        self.since = if kept { 0 } else { self.since + 1 };
        if self.opening.is_some_and(|o| o.over(&self.state)) {
            self.opening = None;
            self.steps.drain(..self.steps.len().saturating_sub(kept as usize));
        }
    }

    /// Plays one of the options that look best at once.
    fn dash(&mut self, scores: &[f32], most: usize) {
        let mut order = ranked(scores);
        order.truncate(most);
        let mut t = Thinker::default();
        t.values = order.iter().map(|&k| SHARP * scores[k]).collect();
        let k = order[t.sample(&mut self.rng, self.temperature, 0.02)];
        self.state = self.options[k].after;
        self.options.clear();
        self.moved(false);
    }
}

/// Plays until the other end stops answering, and saves positions like
/// `collect`.
pub fn solo(
    o: &Solo,
    dir: &Path,
    prefix: &str,
    ask: &mut impl Write,
    answer: &mut impl Read,
) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let start = Instant::now();
    let deal = |k: usize| {
        let mut rng = Rng::new(o.seed.wrapping_mul(1_000_003).wrapping_add(k as u64));
        let factions = if rng.below(4) == 0 { vec![] } else { random_factions(&mut rng) };
        let state = State::new(&config(factions), &mut rng);
        let opening = Opening::draw(&state, o.how.openings, &mut rng);
        Game {
            state,
            opening,
            forced: opening.is_some(),
            sets: nudged(
                Settings::default(),
                o.how.area * faded(o.fade, start.elapsed()),
                &mut rng,
            ),
            temperature: [0.3, 1.0, 2.5][rng.below(3)],
            who: seats(o.rivals, &mut rng),
            full: true,
            since: 0,
            rng,
            steps: vec![],
            options: vec![],
            flags: if k.is_multiple_of(HELD) { JUDGE } else { 0 },
        }
    };
    let mut games: Vec<Game> = (0..o.tables).map(deal).collect();
    let (mut next, mut files, mut done) = (o.tables, [0; 2], [vec![], vec![]]);
    let mut waiting: Vec<Step> = vec![];
    // For whoever wants to know how many games there were.
    let (mut finished, mut told) = (0, Instant::now());
    loop {
        let share = games.len().div_ceil(o.threads);
        let own = start.elapsed() >= o.look_from;
        std::thread::scope(|scope| {
            games.chunks_mut(share).for_each(|part| {
                scope.spawn(|| part.iter_mut().for_each(|g| list(o, g, own)));
            })
        });
        if own {
            let most = o.look + o.extra;
            for who in 0..=o.rivals as u8 {
                let waits = |g: &Game| {
                    g.who[g.state.to_move()] == who
                        && g.options.len() > if g.full { most } else { 1 }
                };
                let open: Vec<bool> = games.iter().map(waits).collect();
                let asks: Vec<_> = games.iter().zip(&open).filter(|x| *x.1).collect();
                let asks: Vec<_> = asks.iter().map(|x| (&x.0.state, &x.0.options[..])).collect();
                if asks.is_empty() {
                    continue;
                }
                let mut question = look_question(&asks, o.threads);
                question[3] |= who << (WHO - 24);
                ask.write_all(&question)?;
                ask.flush()?;
                let mut said = look_answer(&asks, answer)?.into_iter();
                for (g, _) in games.iter_mut().zip(open).filter(|x| x.1) {
                    let scores = said.next().unwrap();
                    if g.full {
                        shorten(g, &scores, o.look, o.extra);
                    } else {
                        g.dash(&scores, most);
                    }
                }
            }
            // Nothing to choose.
            for g in games.iter_mut().filter(|g| !g.full && g.options.len() == 1) {
                g.dash(&[0.0], 1);
            }
        }
        let inputs: Vec<Vec<u8>> = std::thread::scope(|scope| {
            let parts = games.chunks(share);
            let handles: Vec<_> = parts.map(|part| scope.spawn(|| ask_about(part))).collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let n = inputs.iter().map(|x| x.len()).sum::<usize>() / INPUT;
        let mut said = vec![0u8; 4 * ANSWER * n];
        if n > 0 {
            ask.write_all(&(n as u32).to_le_bytes())?;
            inputs.iter().try_for_each(|x| ask.write_all(x))?;
            ask.flush()?;
            answer.read_exact(&mut said)?;
        }
        let said: Vec<f32> = said.as_chunks().0.iter().map(|&b| f32::from_le_bytes(b)).collect();
        let mut said = said.chunks(ANSWER);
        for g in &mut games {
            if !g.options.is_empty() {
                decide(g, &mut said, &mut done[1]);
            }
            if g.state.is_over() {
                let keep = || g.rng.below(o.how.keep) == 0;
                let never = &mut |_: &State| unreachable!();
                teach(&g.steps, &g.state, true, 0.0, never, keep, g.flags, &mut done[0]);
                // Games kept apart to judge by must stay apart.
                if g.flags & JUDGE == 0 && o.how.again > 0.0 {
                    for k in
                        (0..g.steps.len()).filter(|&k| g.steps[k].jump().abs() > GREAT_SURPRISE)
                    {
                        let most = EARLIER.div_ceil(o.sparse);
                        let back = if g.rng.below(2) == 0 { 0 } else { g.rng.below(most) };
                        let start = &g.steps[k.saturating_sub(back)];
                        let step =
                            Step { surprise: None, again: true, forced: false, gap: 1, ..start.clone() };
                        if waiting.len() < WAITING {
                            waiting.push(step);
                        } else {
                            waiting[g.rng.below(WAITING)] = step;
                        }
                    }
                }
                *g = deal(next);
                next += 1;
                finished += 1;
                let again = (g.rng.below(1000) as f32) < 1000.0 * o.how.again;
                if g.flags & JUDGE == 0 && again && !waiting.is_empty() {
                    let step = waiting.swap_remove(g.rng.below(waiting.len()));
                    (g.state, g.opening, g.forced) = (step.state, None, false);
                    g.steps.push(step);
                }
            }
        }
        if told.elapsed().as_secs() >= 10 {
            std::fs::write(dir.join(format!("{prefix}.games")), finished.to_string())?;
            told = Instant::now();
        }
        for (k, (kind, size)) in [("pos", RECORD), ("look", DECISION)].iter().enumerate() {
            if done[k].len() >= o.chunk * size {
                let name = format!("{prefix}-{:05}.{kind}", files[k]);
                let part = dir.join(format!("{name}.part"));
                std::fs::write(&part, &done[k])?;
                std::fs::rename(part, dir.join(name))?;
                done[k].clear();
                files[k] += 1;
            }
        }
    }
}

/// Which network plays where: in half of the games two seats go to others.
fn seats(rivals: usize, rng: &mut Rng) -> [u8; 4] {
    let mut who = [0; 4];
    if rivals > 0 && rng.below(2) == 0 {
        let first = rng.below(4);
        for seat in [first, (first + 1 + rng.below(3)) % 4] {
            who[seat] = 1 + rng.below(rivals) as u8;
        }
    }
    who
}

/// Lists the mover's options: all of them if the big network makes the
/// shortlist itself, otherwise the small one's.
fn list(o: &Solo, g: &mut Game, own: bool) {
    // Often two in a row, to notice surprises, and always in a forced opening.
    g.full = !own
        || g.who[g.state.to_move()] == 0
            && (o.sparse == 1
                || g.opening.is_some()
                || !g.steps.is_empty() && g.since == 0 && g.rng.below(2) == 0
                || g.rng.below(o.sparse) == 0);
    let mut t = Thinker::default();
    if own {
        plans(&g.state, &mut t.plans);
    } else {
        let seat = g.state.to_move();
        t.think(&Bot::Net(o.helper.clone(), g.sets[seat]), &g.state, &mut g.rng);
    }
    let allowed = g.opening.and_then(|x| x.allowed(&g.state, &t.plans));
    let allowed = allowed.unwrap_or_else(|| (0..t.plans.len()).collect());
    g.options = allowed.iter().map(|&k| t.plans[k]).collect();
    if !own {
        let values: Vec<f32> = allowed.iter().map(|&k| t.values[k]).collect();
        shorten(g, &values, o.top, o.extra);
    }
}

/// Keeps the best options and a few others at random. In round 1 a stronghold
/// is always among them: too important to be left to an old habit.
fn shorten(g: &mut Game, values: &[f32], top: usize, extra: usize) {
    let mut order = ranked(values);
    for k in top..order.len().min(top + extra) {
        let other = k + g.rng.below(order.len() - k);
        order.swap(k, other);
    }
    let more = order.split_off(order.len().min(top + extra));
    let (s, seat) = (&g.state, g.state.to_move());
    if s.round == 1 && s.players()[seat].faction != NONE && !s.players()[seat].has_stronghold() {
        let builds = |k: &usize| g.options[*k].after.players()[seat].has_stronghold();
        if !order.iter().any(builds) {
            order.extend(
                more.into_iter().filter(builds).max_by(|&a, &b| values[a].total_cmp(&values[b])),
            );
        }
    }
    g.options = order.iter().map(|&k| g.options[k]).collect();
}

/// The options that the network must judge, as inputs.
fn ask_about(games: &[Game]) -> Vec<u8> {
    let mut inputs = vec![];
    for g in games {
        for p in g.options.iter().filter(|p| !p.after.is_over()) {
            let at = inputs.len();
            inputs.resize(at + INPUT, 0);
            encode(&p.after, g.state.to_move(), &mut inputs[at..]);
        }
    }
    inputs
}

/// Picks one of the options, mostly a good one, and saves how they compare.
fn decide<'a>(g: &mut Game, said: &mut impl Iterator<Item = &'a [f32]>, out: &mut Vec<u8>) {
    let seat = g.state.to_move();
    let mut t = Thinker::default();
    let mut guesses = vec![];
    for after in g.options.iter().map(|p| &p.after) {
        let mut guess = [[0.0; 2]; 4];
        let mut size = after.players()[seat].network_size() as f32;
        if !after.is_over() {
            let x = said.next().unwrap();
            for k in 0..4 {
                guess[(seat + k) % 4] = [x[k], x[4 + k]];
            }
            size = x[8];
        }
        let theirs = (0..4).filter(|&q| q != seat).map(|q| guess[q][0]).sum::<f32>() / 3.0;
        t.values.push(margin(after, seat) + guess[seat][0] - theirs + g.sets[seat].area * size);
        guesses.push(guess);
    }
    if g.options.len() > 1 {
        remember(&g.state, &g.options, &t.values, g.flags, out);
    }
    let vp = |s: &State, q: usize| s.players()[q].vp as f32;
    let last = if g.since == 0 { g.steps.last_mut() } else { None };
    if let Some(Step { guess: Some(was), surprise, .. }) = last {
        // Is the best option as good as this position promised?
        let lead = |s: &State, x: &[[f32; 2]; 4]| {
            margin(s, seat) + x[seat][0]
                - (0..4).filter(|&q| q != seat).map(|q| x[q][0]).sum::<f32>() / 3.0
        };
        let leads = g.options.iter().zip(&guesses).map(|(p, x)| lead(&p.after, x));
        let best = ranked(&leads.collect::<Vec<_>>())[0];
        let (after, x) = (&g.options[best].after, &guesses[best]);
        if (lead(after, x) - lead(&g.state, was)).abs() > SURPRISE {
            *surprise = Some(std::array::from_fn(|q| {
                let win = if after.is_over() { won(after, q) } else { x[q][1] };
                [x[q][0] + vp(after, q) - vp(&g.state, q), win]
            }));
        }
    }
    let k = t.sample(&mut g.rng, g.temperature, 0.02);
    g.state = g.options[k].after;
    if let Some(last) = g.steps.last_mut() {
        last.gap = g.since + 1;
    }
    let goes_on = !g.state.is_over();
    if goes_on {
        g.steps.push(Step { guess: Some(guesses[k]), ..Step::new(g.state, seat, g.forced) });
    }
    g.moved(goes_on);
}

/// Adds a decision to `out`, for learning to compare options in one look.
fn remember(s: &State, options: &[Plan], values: &[f32], flags: u8, out: &mut Vec<u8>) {
    let start = out.len();
    out.resize(start + DECISION, 0);
    let (x, rest) = out[start..].split_at_mut(INPUT);
    encode(s, s.to_move(), x);
    let n = options.len().min(MOST);
    rest[0] = flags;
    rest[1] = n as u8;
    let (about, worth) = rest[2..].split_at_mut(MOST * OPTION);
    options.iter().zip(about.chunks_mut(OPTION)).for_each(|(p, y)| describe(s, p, y));
    for (k, to) in worth.chunks_mut(2).enumerate() {
        let v = if k < n { ((values[k] * POINT).round() as i16).max(UNKNOWN + 1) } else { UNKNOWN };
        to.copy_from_slice(&v.to_le_bytes());
    }
}

/// Lets the big network judge positions for a small one to copy, in a file for
/// `ai fit`: what small networks play on instinct, and options they did not
/// take, so that the copy learns to compare those as well.
pub struct Label {
    /// They play; a mix makes the positions more varied.
    pub players: Vec<Arc<Net>>,
    pub positions: usize,
    pub threads: usize,
    pub seed: u64,
    /// Games under way at the same time.
    pub tables: usize,
}

/// Questions and answers are as in `solo`. Returns how many positions.
pub fn label(
    o: &Label,
    path: &Path,
    ask: &mut impl Write,
    answer: &mut impl Read,
) -> io::Result<usize> {
    let mut file = io::BufWriter::new(std::fs::File::create(path)?);
    file.write_all(dataset::MAGIC)?;
    file.write_all(&(super::features::INPUTS as u32).to_le_bytes())?;
    let (mut done, mut game) = (0, 0u64);
    let next = AtomicU64::new(0);
    while done < o.positions {
        // Whole games, so that the ones kept apart stay apart.
        let last = game + o.tables as u64;
        next.store(game, Ordering::Relaxed);
        game = last;
        let work = || {
            let (mut t, mut found) = (Thinker::default(), vec![]);
            loop {
                let k = next.fetch_add(1, Ordering::Relaxed);
                if k >= last {
                    return found;
                }
                let mut rng = Rng::new(o.seed.wrapping_mul(1_000_003).wrapping_add(k));
                let flags = if k.is_multiple_of(dataset::HELD as u64) { dataset::JUDGE } else { 0 };
                sketch(o, flags, &mut rng, &mut t, &mut found);
            }
        };
        let found: Vec<Vec<(State, u8, u16)>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..o.threads).map(|_| scope.spawn(work)).collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let found: Vec<(State, u8, u16)> = found.concat();
        for part in found.chunks(8192) {
            let mut inputs = vec![0; part.len() * INPUT];
            for ((s, seat, _), x) in part.iter().zip(inputs.chunks_mut(INPUT)) {
                encode(s, *seat as usize, x);
            }
            ask.write_all(&(part.len() as u32).to_le_bytes())?;
            ask.write_all(&inputs)?;
            ask.flush()?;
            let mut said = vec![0u8; 4 * ANSWER * part.len()];
            answer.read_exact(&mut said)?;
            let said: Vec<f32> =
                said.as_chunks().0.iter().map(|&b| f32::from_le_bytes(b)).collect();
            let (mut f, mut words) = (Features::default(), vec![]);
            for ((s, seat, flags), x) in part.iter().zip(said.chunks(ANSWER)) {
                super::features::extract(s, *seat as usize, &mut f);
                let theirs = (x[1] + x[2] + x[3]) / 3.0;
                dataset::encode(&f, [x[0] / SCALE, theirs / SCALE, x[4]], *flags, &mut words);
            }
            let bytes: Vec<u8> = words.iter().flat_map(|w: &u16| w.to_le_bytes()).collect();
            file.write_all(&bytes)?;
            done += part.len();
        }
    }
    file.into_inner()?.sync_all()?;
    Ok(done)
}

/// Plays a game and lists some of its positions, and of the options besides.
fn sketch(o: &Label, flags: u16, rng: &mut Rng, t: &mut Thinker, out: &mut Vec<(State, u8, u16)>) {
    let bot = Bot::Net(o.players[rng.below(o.players.len())].clone(), Settings::default());
    let factions = if rng.below(4) == 0 { vec![] } else { random_factions(rng) };
    let mut s = State::new(&config(factions), rng);
    let temperature = [0.3, 1.0, 2.5][rng.below(3)];
    while !s.is_over() {
        let seat = s.to_move();
        t.think(&bot, &s, rng);
        let k = t.sample(rng, temperature, 0.02);
        for (chosen, plan) in [(true, k), (false, t.sample(rng, 5.0, 0.2))] {
            let after = t.plans[plan].after;
            if !after.is_over() && (chosen || plan != k) && rng.below(6) == 0 {
                let played = if chosen { dataset::PLAYED } else { 0 };
                out.push((after, seat as u8, flags | played));
            }
        }
        s = t.plans[k].after;
    }
}

/// Passes on a question and returns the answer, which has so many bytes.
type Ask = Box<dyn FnMut(&[u8], usize) -> io::Result<Vec<u8>> + Send>;

/// The big network at play. Its shortlists come from a small one, or without
/// that from its own look at all options at once.
pub struct Big {
    pub helper: Option<Arc<Net>>,
    ask: Mutex<Ask>,
}

impl Big {
    /// Starts `big/serve.py` with a saved network, and waits until it answers.
    pub fn start(path: &str, helper: Option<Arc<Net>>) -> Result<Big, String> {
        let problem = |e: io::Error| format!("{path}: the big network does not start: {e}");
        if !Path::new(path).exists() {
            return Err(format!("{path}: no such file"));
        }
        let mut serve = Command::new("big/.venv/Scripts/python.exe");
        serve.args(["big/serve.py", path]);
        if helper.is_none() {
            serve.arg("--own");
        }
        serve.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = serve.spawn().map_err(problem)?;
        let (mut to, mut from) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let big = Big::new(helper, move |question, size| {
            to.write_all(question)?;
            to.flush()?;
            let mut out = vec![0u8; size];
            from.read_exact(&mut out)?;
            Ok(out)
        });
        let mut first = 1u32.to_le_bytes().to_vec();
        first.resize(4 + INPUT, 0);
        (big.ask.lock().unwrap())(&first, 16).map_err(problem)?;
        Ok(big)
    }

    /// With anything that answers questions: how many positions, then those
    /// encoded; or what `look_question` writes.
    pub fn new(
        helper: Option<Arc<Net>>,
        ask: impl FnMut(&[u8], usize) -> io::Result<Vec<u8>> + Send + 'static,
    ) -> Big {
        Big { helper, ask: Mutex::new(Box::new(ask)) }
    }

    /// The points every seat still gets after each position, as the network
    /// thinks when it looks from the given seat. Nothing follows the end of
    /// the game; the network never saw one and would make something up.
    pub fn further(&self, asks: &[(&State, usize)]) -> Vec<[f32; 4]> {
        let mut all = vec![[0.0; 4]; asks.len()];
        let open: Vec<usize> = (0..asks.len()).filter(|&k| !asks[k].0.is_over()).collect();
        if open.is_empty() {
            return all;
        }
        let mut question = vec![0; 4 + open.len() * INPUT];
        question[..4].copy_from_slice(&(open.len() as u32).to_le_bytes());
        for (&k, out) in open.iter().zip(question[4..].chunks_mut(INPUT)) {
            let (s, seat) = asks[k];
            encode(s, seat, out);
        }
        let out = self.answer(&question, 16 * open.len());
        for (o, k) in out.as_chunks::<16>().0.iter().zip(open) {
            let o = o.as_chunks().0;
            all[k] = std::array::from_fn(|i| f32::from_le_bytes(o[(i + 4 - asks[k].1) % 4]));
        }
        all
    }

    /// How good every option looks at once, before judging what it leads to;
    /// higher is better, and one point of lead is about 1. For every position
    /// its plans, of which there must be some.
    pub fn look(&self, asks: &[(&State, &[Plan])], threads: usize) -> Vec<Vec<f32>> {
        if asks.is_empty() {
            return vec![];
        }
        let size = 4 * asks.iter().map(|a| a.1.len()).sum::<usize>();
        let out = self.answer(&look_question(asks, threads), size);
        look_answer(asks, &mut &out[..]).expect("an answer of the right size")
    }

    fn answer(&self, question: &[u8], size: usize) -> Vec<u8> {
        (self.ask.lock().unwrap())(question, size).expect("the big network stopped")
    }
}
