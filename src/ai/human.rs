//! Rebuilds human games from terra.snellman.net.
//!
//! Its monthly files tell per player, round and turn what was done (which
//! action, how many spades, which favor tile, points gained), and where was
//! built, but not everything: which building was upgraded, where a bridge
//! went, which cult, what was converted, who gave the power. `rebuild` plays the game
//! with the engine and keeps the ways that fit what is known best: a search over
//! many ways at once, one turn after the other. Where nothing fits, the player
//! gets what he must have had (`richer`), so that the positions stay close to the
//! real ones. `Human` gives positions of rebuilt games to begin practice games from.

use super::plan::{plans, Plan};
use crate::board::*;
use crate::data::*;
use crate::*;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

/// What was done, as numbered in `big/humans.py`. Up to `HARD` it must fit.
const HARD: usize = 59;
const BUILD: usize = 16;
const UPGRADE: usize = 17;
const SEND: usize = 23;
const PASS: usize = 27;
const FAVOR: usize = 37;
const TOWN: usize = 49;
const CONNECT: usize = 57;
const BRIDGE: usize = 58;
const DOUBLE: usize = 10;
const ANY: usize = 66;
const BURN: usize = 60;
const DIG: usize = 61;
const LEECH: usize = 62;
const LEECH_POWER: usize = 63;
const DECLINE: usize = 64;
const POINTS: usize = 65;

type Count = [i8; ANY];
const NOTHING: Count = [0; ANY];

/// One game as it was written down.
pub struct Record {
    pub name: String,
    pub map: u32,
    pass_order: bool,
    extra: Extra,
    scoring: [u8; 6],
    seats: [Seat; 4],
    /// Priests sent to a cult are written down only since 2020.
    sends: bool,
}

#[derive(Default)]
struct Seat {
    faction: u8,
    /// In the order of building, and how many before each round.
    hexes: Vec<u8>,
    before: [usize; 8],
    /// By round and turn.
    did: Vec<Vec<Count>>,
}

/// Hexes there are named without counting the river.
fn hex(map: &Map, name: &str) -> Option<u8> {
    let row = map.top + (*name.as_bytes().first()? as usize).checked_sub(b'A' as usize)?;
    let nth: usize = name.get(1..)?.parse().ok()?;
    if row >= ROWS || nth == 0 {
        return None;
    }
    (0..row_len(row)).map(|c| hex_at(row, c)).filter(|&h| map.land >> h & 1 == 1).nth(nth - 1)
}

impl Record {
    /// From a line `g` and the four lines `p` after it. None if no map fits.
    pub fn parse(lines: &[&str]) -> Option<Record> {
        let head: Vec<&str> = lines[0].split(' ').collect();
        let flag = |k: usize| head[k] == "1";
        let extra = Extra { towns: flag(4), card: flag(5), round: flag(6) };
        let scoring: Vec<u8> = head[7..13].iter().map(|x| x.parse().unwrap()).collect();
        let players: Vec<Vec<&str>> = lines[1..5].iter().map(|l| l.split(' ').collect()).collect();
        // The map on which all began on their own colour, and built on land.
        let map = MAPS.iter().find(|map| {
            players.iter().all(|p| {
                let home = FACTIONS[p[1].parse::<usize>().unwrap()].color as usize;
                p[2].split('/').enumerate().all(|(r, list)| {
                    list.split(',').filter(|x| !x.is_empty()).all(|x| {
                        hex(map, x).is_some_and(|h| r > 0 || map.start[home] >> h & 1 == 1)
                    })
                })
            })
        })?;
        let seat = |p: &Vec<&str>| {
            let mut s = Seat { faction: p[1].parse().unwrap(), ..Seat::default() };
            for (r, list) in p[2].split('/').enumerate() {
                s.before[r] = s.hexes.len();
                s.hexes.extend(
                    list.split(',').filter(|x| !x.is_empty()).map(|x| hex(map, x).unwrap()),
                );
            }
            s.before[7] = s.hexes.len();
            s.did = vec![vec![]; 7];
            for x in &p[3..] {
                let (at, n) = x.split_once('=').unwrap();
                let at: Vec<usize> = at.split('.').map(|x| x.parse().unwrap()).collect();
                let turns = &mut s.did[at[0]];
                if turns.len() <= at[1] {
                    turns.resize(at[1] + 1, NOTHING);
                }
                turns[at[1]][at[2]] = n.parse::<i32>().unwrap().clamp(-100, 100) as i8;
            }
            s
        };
        let seats = [seat(&players[0]), seat(&players[1]), seat(&players[2]), seat(&players[3])];
        let mut all = seats.iter().flat_map(|s| s.did.iter().flatten());
        let sends = all.any(|c| c[SEND..PASS].iter().any(|&k| k > 0));
        Some(Record {
            sends,
            name: head[1].into(),
            map: map.number,
            pass_order: flag(3),
            extra,
            scoring: scoring.try_into().ok()?,
            seats,
        })
    }

    fn did(&self, seat: usize, round: usize, turn: usize) -> &Count {
        self.seats[seat].did[round].get(turn).unwrap_or(&NOTHING)
    }

    /// So many of something in a round, up to and with that turn.
    fn sum(&self, seat: usize, round: usize, turn: usize, what: usize) -> i32 {
        self.seats[seat].did[round].iter().take(turn + 1).map(|c| c[what] as i32).sum()
    }
    /// Points of a player after that turn, without those paid for power: when
    /// those were written down depends on who was online.
    fn points(&self, seat: usize, round: usize, turn: usize) -> i32 {
        let of = |r: usize, t: usize| {
            self.sum(seat, r, t, POINTS) + self.sum(seat, r, t, LEECH_POWER)
                - self.sum(seat, r, t, LEECH)
        };
        (0..round).map(|r| of(r, 99)).sum::<i32>() + of(round, turn)
    }

    pub fn totals(&self) -> [i32; 4] {
        std::array::from_fn(|i| (0..7).map(|r| self.sum(i, r, 99, POINTS)).sum())
    }

    /// The start: factions, tiles, first dwellings and bonus cards.
    fn start(&self) -> Option<Node> {
        let factions: Vec<u8> = self.seats.iter().map(|s| s.faction).collect();
        let cfg = Config {
            factions,
            pass_order: self.pass_order,
            extra: self.extra,
            map: self.map,
            convert_after_action: false,
            loose_spades: true,
            ..Config::new(4)
        };
        let mut s = State::new(&cfg, &mut Rng::new(1));
        s.scoring = self.scoring;
        // Cards that somebody took, and unknown ones up to seven.
        let mut cards = 0u16;
        for seat in &self.seats {
            for c in seat.did.iter().flatten() {
                (0..10).filter(|&b| c[PASS + b] > 0).for_each(|b| cards |= 1 << b);
            }
        }
        for b in 0..BASE_BONUS as u16 + self.extra.card as u16 {
            if cards.count_ones() < 7 {
                cards |= 1 << b;
            }
        }
        s.bonus_free = cards;
        let mut node = Node::new(s);
        while node.s.phase == Phase::Placement {
            let i = node.s.to_move();
            let h = *self.seats[i].hexes.get(node.built[i] as usize)?;
            node.play(Move::Place(h))?;
            node.built[i] += 1;
        }
        while node.s.phase == Phase::BonusCards {
            let i = node.s.to_move();
            let b = (0..10).find(|&b| self.did(i, 0, 0)[PASS + b] > 0)?;
            node.play(Move::PickBonus(b as u8))?;
        }
        node.rest = std::array::from_fn(|i| *self.did(i, 1, 1));
        Some(node)
    }
}

/// What a rebuilt game consists of: moves, and where the rules or what is known
/// there differ, something else.
#[derive(Clone, Copy, PartialEq)]
enum Op {
    Play(Move),
    /// Here a player decides what to do with his turn.
    Turn,
    /// One action more for this turn, and the end of it, see `Part`.
    Extra,
    End,
    /// Goods that the player must have had, some or more, and ground in some colour.
    Goods(u8),
    Ground(u8, u8),
}

fn act(s: &mut State, op: Op) -> Option<()> {
    match op {
        Op::Play(m) => s.try_apply(m).ok()?,
        Op::Turn => {}
        Op::Extra => s.actions_left += 1,
        Op::End => s.end_action(),
        Op::Goods(more) => {
            let p = s.player_mut(s.to_move());
            p.coins += [2, 6][more as usize];
            p.workers += [1, 3][more as usize];
            if more > 0 && p.priests + p.priests_out < MAX_PRIESTS {
                p.priests += 1;
            }
            for from in [1, 0] {
                let up = p.bowls[from].min([4u8, 6][more as usize].saturating_sub(p.bowls[2]));
                p.bowls[from] -= up;
                p.bowls[2] += up;
            }
        }
        Op::Ground(h, color) => {
            s.land.iter_mut().for_each(|l| *l &= !(1 << h));
            s.land[color as usize] |= 1 << h;
        }
    }
    Some(())
}

/// One way in which the game may have gone so far.
#[derive(Clone)]
struct Node {
    s: State,
    moves: Vec<Op>,
    /// How badly it fits, over all.
    cost: f32,
    built: [u8; 4],
    /// The turn as it was counted there, see `Search::advance`.
    turn: u8,
    full: bool,
    /// What each player still has to do in this turn of the table.
    rest: [Count; 4],
    /// Power taken and declined in this round, how often and how much.
    taken: [i32; 4],
    declined: [i32; 4],
    power: [i32; 4],
    /// Points paid for power in the whole game, and by how much the points
    /// without those were off after the last turn.
    paid: [i32; 4],
    off: [i32; 4],
}

impl Node {
    fn new(s: State) -> Node {
        Node {
            s,
            moves: vec![],
            cost: 0.0,
            built: [0; 4],
            turn: 1,
            full: false,
            rest: [NOTHING; 4],
            taken: [0; 4],
            declined: [0; 4],
            power: [0; 4],
            paid: [0; 4],
            off: [0; 4],
        }
    }
    fn play(&mut self, m: Move) -> Option<()> {
        self.act(Op::Play(m))
    }
    fn act(&mut self, op: Op) -> Option<()> {
        act(&mut self.s, op)?;
        self.moves.push(op);
        Some(())
    }
    /// What to go on with first: what fits best, and then who has most left, as
    /// real players could always pay for what they did, and whose next places to
    /// build are ready for it. `heavy`: how much each player counts.
    fn rank(&self, record: &Record, heavy: &[f32; 4]) -> f32 {
        // What is still to be done in this turn has to be paid for.
        const PRICE: [f32; 23] = [
            3.0, 3.0, 4.0, 4.0, 4.0, 6.0, 0.0, 0.0, 0.0, 0.0, 0.0, 4.0, 0.0, 0.0, 0.0, 0.0, 4.0,
            7.0, 9.0, 14.0, 14.0, 7.0, 12.0,
        ];
        let of = |i: usize| {
            let (p, s) = (&self.s.players()[i], &self.s);
            let power = 1.2 * p.bowls[2] as f32 + 0.6 * p.bowls[1] as f32;
            let goods = p.coins as f32 + 2.0 * p.workers as f32 + 3.0 * p.priests as f32 + power;
            let due = self.rest[i].iter().zip(PRICE).map(|(&n, x)| n as f32 * x).sum::<f32>();
            let (mut ground, mut worth) = (0.0, 1.0);
            let near = dilate(p.all);
            for &h in record.seats[i].hexes[self.built[i] as usize..].iter().take(6) {
                ground += worth * wheel_distance(s.color_of(h), p.def().color).min(3) as f32;
                ground += worth * (near >> h & 1 == 0) as u8 as f32;
                worth *= 0.8;
            }
            heavy[i] * (0.03 * (goods - due) - 0.15 * ground)
        };
        self.cost - (0..4).map(of).sum::<f32>()
    }
    /// What a player has, without the cults.
    fn own(&self, i: usize, cults: bool) -> u64 {
        let (mut h, p) = (DefaultHasher::new(), &self.s.players()[i]);
        (i, p.trading, p.temples, p.vp, p.coins, p.workers, p.priests, p.bowls, p.bridges)
            .hash(&mut h);
        if cults {
            p.cults.hash(&mut h);
        }
        h.finish()
    }
    /// Equal for ways that led to the same position.
    fn key(&self) -> u64 {
        let mut h = DefaultHasher::new();
        let s = &self.s;
        (s.land, s.power_used, s.bonus_free, s.favors_left, s.towns_left, s.cult_spaces)
            .hash(&mut h);
        for p in s.players() {
            (p.all, p.trading, p.temples, p.towned, p.vp, p.coins, p.favors).hash(&mut h);
            (p.workers, p.priests, p.bowls, p.cults, p.keys, p.bridges, p.used).hash(&mut h);
            (p.stronghold, p.sanctuary, p.ship, p.dig).hash(&mut h);
        }
        self.rest.iter().for_each(|r| r[..=DIG].hash(&mut h));
        h.finish()
    }
}

/// What a plan does, counted in the same way; None if it can't be part of a
/// real game here. Also what makes it less likely.
fn done(node: &Node, plan: &Plan, record: &Record, count: &mut Count) -> Option<f32> {
    let mut x = node.s;
    let (mut built, mut odd) = (node.built, 0.0);
    // Ground changed without building there: rather for later, never for others.
    let ground = |i: usize, built: u8, h: u8| {
        let left = |i: usize, b: u8| {
            record.seats[i].hexes[(b as usize).min(record.seats[i].hexes.len())..].contains(&h)
        };
        if left(i, built) {
            0.0
        } else if (0..4).any(|j| j != i && left(j, node.built[j])) {
            3.0
        } else {
            1.0
        }
    };
    for &m in plan.moves() {
        let i = x.to_move();
        let seat = &record.seats[i];
        let mut build = |h: u8, count: &mut Count| {
            count[BUILD] += 1;
            built[i] += 1;
            seat.hexes.get(built[i] as usize - 1) == Some(&h)
        };
        let mut fits = true;
        match m {
            Move::Build(h) => fits = build(h, count),
            Move::Transform { hex, color, build: dwelling } => {
                let free = match x.pending() {
                    Some(Pending::Spades { count, .. }) => count,
                    _ => 0,
                };
                let need = x.players()[i].spades_for(hex, x.color_of(hex), color);
                count[DIG] += need.saturating_sub(free) as i8;
                if dwelling {
                    fits = build(hex, count);
                } else {
                    odd += ground(i, built[i], hex);
                }
            }
            Move::AdvanceShipping => count[21] += 1,
            Move::AdvanceDigging => count[22] += 1,
            Move::Upgrade { to, .. } => count[UPGRADE + to as usize - 1] += 1,
            Move::SendPriest { cult, steps } => {
                count[SEND + cult as usize] += 1;
                odd += (steps == 1) as u8 as f32;
            }
            Move::PowerAction(k) => count[k as usize] += 1,
            Move::PowerBridge(_) => {
                count[0] += 1;
                count[BRIDGE] += 1;
            }
            Move::BonusSpade => count[6] += 1,
            Move::BonusCult(_) => count[7] += 1,
            Move::FavorCult(_) => count[8] += 1,
            Move::AurenCult(_) => count[9] += 1,
            Move::DoubleTurn => count[DOUBLE] += 1,
            Move::EngineerBridge(_) => {
                count[11] += 1;
                count[BRIDGE] += 1;
            }
            Move::GiantSpades => count[12] += 1,
            Move::Sandstorm { hex, build: dwelling } => {
                count[13] += 1;
                if dwelling {
                    fits = build(hex, count);
                } else {
                    odd += ground(i, built[i], hex);
                }
            }
            Move::SwarmUpgrade(_) => {
                count[14] += 1;
                count[UPGRADE] += 1;
            }
            Move::WitchRide(h) => {
                count[15] += 1;
                fits = build(h, count);
            }
            Move::Pass(PASS_FINAL) => {}
            Move::Pass(b) => count[PASS + b as usize] += 1,
            Move::TakeFavor(f) => count[FAVOR + f as usize] += 1,
            Move::TakeTown(t) => count[TOWN + t as usize] += 1,
            Move::RiverTown(_) => count[CONNECT] += 1,
            Move::Burn => count[BURN] += 1,
            Move::Stop => odd += 0.5,
            _ => {}
        }
        if !fits {
            return None;
        }
        x.apply(m);
    }
    Some(odd)
}

/// What is a turn of its own, besides what comes with it for free.
fn main_action(m: &Move) -> bool {
    use Move::*;
    !matches!(
        m,
        Burn | Convert(_)
            | RiverTown(_)
            | DoubleTurn
            | TakeFavor(_)
            | TakeTown(_)
            | CultStep(_)
            | Ordain(_)
            | Stop
            | EndTurn
            | Leech(_)
    )
}

/// On that site spades may go to one hex without making it one's own, with a
/// dwelling on another in the same action. Here that takes two.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Whole,
    Spades,
    Build,
    /// There the Mermaids may also found a town across the river after their action.
    Before,
    Town,
    /// The action is done, but not yet all that came with it.
    Rest,
}

struct Search<'a> {
    record: &'a Record,
    out: Vec<Node>,
    actor: usize,
    round: usize,
    order: [u8; 5],
    buf: Vec<Vec<Plan>>,
}

impl Search<'_> {
    /// Adds to `out` what can come of a node after one whole turn.
    fn turn(&mut self, node: Node) {
        self.actor = node.s.to_move();
        self.round = node.s.round as usize;
        self.order = node.s.order;
        self.go(node, 1, 0, Part::Whole);
    }

    /// Goes on, `mains` actions before the end of this turn.
    fn go(&mut self, node: Node, mains: u8, depth: usize, part: Part) {
        if depth > 24 || self.out.len() > 20_000 {
            return;
        }
        let mut node = node;
        let mut part = part;
        if part == Part::Rest && !self.owes(&node) {
            if !self.advance(&mut node) {
                return;
            }
            part = Part::Whole;
        }
        let (s, seat) = (&node.s, node.s.to_move());
        if s.is_over() || mains == 0 && s.pending().is_none() {
            return self.finish(node);
        }
        if let Some(Pending::Leech { player, amount, .. }) = s.pending() {
            let (i, t) = (player as usize, node.turn as usize);
            let left =
                |what: usize, had: i32, t: usize| self.record.sum(i, self.round, t, what) > had;
            // Written down by now, or else a little later.
            let mut may = [false; 2];
            let mut late = 0.0;
            for (k, t) in [t, t + 1, 99].into_iter().enumerate() {
                may = [left(LEECH, node.taken[i], t), left(DECLINE, node.declined[i], t)];
                if may != [false; 2] {
                    late = 0.3 * k as f32;
                    break;
                }
            }
            let known = may != [false; 2];
            for take in [true, false] {
                if known && !may[!take as usize] {
                    continue;
                }
                let mut n = node.clone();
                n.cost += if known { late } else { 3.0 };
                if take {
                    let gain = s.leech_gain(i, amount) as i32;
                    n.taken[i] += 1;
                    n.power[i] += gain;
                    n.paid[i] += gain - 1;
                } else {
                    n.declined[i] += 1;
                }
                if n.play(Move::Leech(take)).is_some() {
                    self.go(n, mains, depth + 1, part);
                }
            }
            return;
        }
        let mine = seat == self.actor && s.round as usize == self.round;
        let digs = |r: &Count| r[DIG] > 0 || [4, 5, 6, 12].iter().any(|&k| r[k] > 0);
        if part == Part::Whole
            && mine
            && mains > 0
            && s.pending().is_none()
            && node.rest[seat][BUILD] > 0
            && digs(&node.rest[seat])
        {
            let mut n = node.clone();
            n.act(Op::Extra);
            self.go(n, mains, depth + 1, Part::Spades);
        }
        if part == Part::Whole
            && mine
            && mains > 0
            && s.pending().is_none()
            && node.rest[seat][CONNECT] > 0
        {
            let mut n = node.clone();
            n.act(Op::Extra);
            self.go(n, mains, depth + 1, Part::Before);
        }
        if part == Part::Town && s.pending().is_none() {
            let mut list = MoveList::new();
            s.legal_moves(&mut list);
            for &m in list.iter().filter(|m| matches!(m, Move::RiverTown(_))) {
                for tile in (0..8).filter(|&k| node.rest[seat][TOWN + k] > 0) {
                    let mut n = node.clone();
                    if n.play(m).is_none() || n.play(Move::TakeTown(tile as u8)).is_none() {
                        continue;
                    }
                    n.rest[seat][CONNECT] -= 1;
                    n.rest[seat][TOWN + tile] -= 1;
                    n.act(Op::End);
                    if mains > 1 || self.advance(&mut n) {
                        self.go(n, mains - 1, depth + 1, Part::Whole);
                    }
                }
            }
            return;
        }
        let mut list = self.buf.pop().unwrap_or_default();
        plans(s, &mut list);
        if mine && mains > 0 && s.pending().is_none() && node.rest[seat][DIG] > 0 {
            self.partly(&node, seat, &mut list);
        }
        for p in &list {
            let mut count = NOTHING;
            let Some(mut odd) = done(&node, p, self.record, &mut count) else { continue };
            let sends = !self.record.sends && count[SEND..PASS].iter().any(|&k| k > 0);
            if sends {
                count[SEND..PASS].fill(0);
                odd += 0.5;
            }
            // Between the rounds nothing is written down.
            if mine && (0..HARD).chain([DIG, BURN]).any(|k| count[k] > node.rest[seat][k]) {
                continue;
            }
            let build = p.moves().iter().any(|m| matches!(m, Move::Build(_)));
            let fits = match part {
                Part::Whole => true,
                Part::Spades => {
                    count[BUILD] == 0
                        && digs(&count)
                        && p.moves().iter().all(|m| match m {
                            Move::Transform { color, .. } => {
                                *color != s.players()[seat].def().color
                            }
                            _ => true,
                        })
                }
                Part::Build => build && count[DIG] == 0,
                Part::Before => count[CONNECT] == 0 && (BUILD..=20).any(|k| count[k] > 0),
                Part::Town | Part::Rest => true,
            };
            if !fits {
                continue;
            }
            let mut n = Node { s: p.after, cost: node.cost + odd, ..node.clone() };
            n.moves.extend(p.moves().iter().map(|&m| Op::Play(m)));
            n.built[seat] += count[BUILD] as u8;
            if mine {
                (0..=DIG).for_each(|k| n.rest[seat][k] -= count[k]);
            }
            let mut mains = mains;
            if mains > 0 && s.pending().is_none() {
                if p.moves().contains(&Move::DoubleTurn) {
                    mains = 2;
                }
                if p.moves().iter().any(main_action) {
                    let (mut rest, nothing) =
                        (node.rest[seat].iter().take(HARD), (0..HARD).all(|k| count[k] == 0));
                    if sends {
                        n.cost += rest.any(|&k| k != 0) as u8 as f32;
                    } else if nothing
                        && rest.any(|&k| k != 0)
                        && !(1..=node.rest[seat][DIG]).contains(&count[DIG])
                    {
                        continue; // something else is written down
                    }
                    if part == Part::Before {
                        self.go(n, mains, depth + 1, Part::Town);
                        continue;
                    }
                    if part == Part::Spades {
                        n.cost += 0.3;
                        self.go(n, mains, depth + 1, Part::Build);
                        continue;
                    }
                    // Spades that build nothing, while a dwelling is written down.
                    if count[BUILD] == 0
                        && node.rest[seat][BUILD] > 0
                        && [4, 5, 6, 12, 13].iter().any(|&k| count[k] > 0)
                    {
                        n.cost += 1.0;
                    }
                    if (0..HARD).all(|k| count[k] == 0) && self.round < 6 && !sends {
                        n.cost += 1.0; // digging without building, or a turn that is not there
                    }
                    mains -= 1;
                    if mains == 0 {
                        self.go(n, mains, depth + 1, Part::Rest);
                        continue;
                    }
                }
            }
            let part = if part == Part::Rest { part } else { Part::Whole };
            self.go(n, mains, depth + 1, part);
        }
        self.buf.push(list);
    }

    /// Paying for a spade without reaching one's own colour: `plans` leaves that out.
    fn partly(&self, node: &Node, seat: usize, list: &mut Vec<Plan>) {
        let (s, home) = (&node.s, node.s.players()[seat].def().color);
        let later = &self.record.seats[seat].hexes[node.built[seat] as usize..];
        let mut all = MoveList::new();
        s.legal_moves(&mut all);
        for &m in all.iter() {
            let Move::Transform { hex, color, build: false } = m else { continue };
            let from = s.color_of(hex);
            let closer = wheel_distance(color, home) + wheel_distance(from, color)
                == wheel_distance(from, home);
            if color != home && closer && later.contains(&hex) {
                let mut plan = Plan::new(s);
                if plan.play(m) {
                    list.push(plan);
                }
            }
        }
    }

    /// Whether the player still has to choose something that came with his action.
    fn owes(&self, n: &Node) -> bool {
        let open = &n.s.stack[..n.s.depth as usize];
        n.s.round as usize == self.round
            && n.s.phase == Phase::Actions
            && open
                .iter()
                .any(|p| p.player() as usize == self.actor && !matches!(p, Pending::Leech { .. }))
    }

    /// The turn is over: counts turns as `maybe_advance_turn` does there. False
    /// if somebody did not do what is written down for a turn that is over.
    fn advance(&self, n: &mut Node) -> bool {
        let place = |i: usize| self.order[..4].iter().position(|&s| s as usize == i).unwrap();
        let (here, players) = (place(self.actor), n.s.players());
        let same = n.s.round as usize == self.round && !n.s.is_over();
        // The next who has not passed, the player himself last.
        let next =
            (1..=4).map(|k| (here + k) % 4).find(|&k| !players[self.order[k] as usize].passed);
        let (Some(next), true) = (next.filter(|_| n.s.n_passed < 4), same) else {
            return self.check(n, 99);
        };
        if n.full {
            if !self.check(n, n.turn as usize) {
                return false;
            }
            n.full = false;
            n.turn += 1;
            n.rest = std::array::from_fn(|i| *self.record.did(i, self.round, n.turn as usize));
            n.full = here >= next;
            return true;
        }
        n.full |= here >= next;
        // Only the first who has not passed gets another go in this turn of the
        // table; the others must have done all by now.
        (0..4).all(|k| {
            let i = self.order[k] as usize;
            let done = players[i].passed || i == self.actor && k != next;
            let again = !done
                || !players[i].passed && (0..k).all(|j| players[self.order[j] as usize].passed);
            again || n.rest[i][..HARD].iter().all(|&c| c == 0)
        })
    }

    /// Compares with what is written down up to a turn of the table.
    fn check(&self, n: &mut Node, turn: usize) -> bool {
        if n.rest.iter().any(|r| r[..HARD].iter().any(|&k| k != 0)) {
            return false;
        }
        for i in 0..4 {
            let r = &n.rest[i];
            n.cost += 0.3 * r[BURN].unsigned_abs() as f32 + 0.7 * r[DIG].unsigned_abs() as f32;
            let off =
                n.s.players()[i].vp as i32 + n.paid[i] - self.record.points(i, self.round, turn);
            n.cost += 1.5 * (off - n.off[i]).abs().min(6) as f32;
            n.off[i] = off;
        }
        true
    }

    fn finish(&mut self, mut n: Node) {
        if n.s.round as usize != self.round || n.s.is_over() {
            for i in 0..4 {
                let differs = |what: usize, ours: i32| {
                    (self.record.sum(i, self.round, 99, what) - ours).abs() as f32
                };
                n.cost += differs(LEECH, n.taken[i]) + 0.5 * differs(LEECH_POWER, n.power[i]);
            }
            (n.taken, n.declined, n.power) = ([0; 4], [0; 4], [0; 4]);
            (n.turn, n.full) = (1, false);
            if !n.s.is_over() {
                n.rest = std::array::from_fn(|i| *self.record.did(i, n.s.round as usize, 1));
            }
        }
        self.out.push(n);
    }
}

/// A rebuilt game, up to the end or to where nothing fitted any more.
pub struct Rebuilt {
    /// For `Human`: moves as numbers in the list of legal ones, and other letters
    /// for what is not a move.
    pub text: String,
    pub last: State,
    pub cost: f32,
    /// Whole turns that were played, and how often goods had to be given.
    pub turns: usize,
    pub gifts: usize,
    pub given: [usize; 4],
    pub off: [i32; 4],
    /// What the next player should have done, if it stopped.
    pub stuck: Option<(usize, Vec<(usize, i8)>)>,
}

/// What the next player must have had by now, as he did what is written down:
/// goods (unknown conversions), then also ground in his colour (unknown spades),
/// and at last a town less.
fn richer(n: &Node, record: &Record, step: usize) -> Node {
    let mut n = n.clone();
    let i = n.s.to_move();
    n.act(Op::Goods((step > 0) as u8));
    n.cost += [4.0, 8.0, 10.0, 10.0][step];
    if step > 1 {
        let home = n.s.players()[i].def().color;
        let from = n.built[i] as usize;
        // As far as the spades that are written down reach; the Nomads' sandstorm
        // needs ground of another colour.
        let r = &n.rest[i];
        let spades = r[DIG].max(0) + r[4] + 2 * r[5] + r[6] + 2 * r[12] + r[13];
        for &h in record.seats[i].hexes[from..].iter().take(n.rest[i][BUILD].max(0) as usize) {
            let far = |c: u8| wheel_distance(c, home) as i8;
            let now = n.s.color_of(h);
            if n.s.occupied >> h & 1 == 0 && far(now) != spades.min(3) {
                let color = (0..7)
                    .filter(|&c| far(c) == spades.min(3))
                    .min_by_key(|&c| wheel_distance(c, now))
                    .unwrap();
                n.act(Op::Ground(h, color));
            }
        }
    }
    if step > 2 {
        n.rest[i][TOWN..=BRIDGE].iter_mut().for_each(|k| *k = 0);
    }
    n
}

/// The best ways, but of every player everything he may have by now, as only
/// later turns show which was right.
fn choose(out: &mut Vec<Node>, record: &Record, heavy: &[f32; 4], width: usize) -> Vec<Node> {
    let mut all: Vec<(f32, Node)> = out.drain(..).map(|n| (n.rank(record, heavy), n)).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut seen, mut had, mut later) = (HashSet::new(), HashMap::new(), vec![]);
    let mut level = Vec::with_capacity(width);
    for (_, n) in all {
        if level.len() == width {
            break;
        }
        if !seen.insert(n.key()) {
            continue;
        }
        let mut new = false;
        for (i, cults) in (0..4).flat_map(|i| [(i, false), (i, true)]) {
            let times = had.entry(n.own(i, cults)).or_insert(0);
            new |= *times < 2 - cults as i32;
            *times += 1;
        }
        if new {
            level.push(n);
        } else {
            later.push(n);
        }
    }
    let room = width - level.len();
    level.extend(later.into_iter().take(room));
    level
}

pub fn rebuild(record: &Record, width: usize) -> Option<Rebuilt> {
    let first = record.start()?;
    let heavy = [1.0; 4];
    let start = first.s;
    let mut level = vec![Node { moves: vec![], ..first }];
    let (mut turns, mut given) = (0, [0; 4]);
    let mut search = Search { record, out: vec![], actor: 0, round: 0, order: [0; 5], buf: vec![] };
    let mut stuck = None;
    while !level[0].s.is_over() {
        for n in &mut level {
            n.act(Op::Turn);
            search.turn(n.clone());
        }
        if search.out.is_empty() {
            for step in 0..4 {
                level.iter().take(100).for_each(|n| search.turn(richer(n, record, step)));
                if !search.out.is_empty() {
                    given[step] += 1;
                    break;
                }
            }
        }
        if search.out.is_empty() {
            let n = &level[0];
            let i = n.s.to_move();
            let what = &n.rest[i];
            stuck = Some((i, (0..ANY).filter(|&k| what[k] != 0).map(|k| (k, what[k])).collect()));
            break;
        }
        level = choose(&mut search.out, record, &heavy, width);
        turns += 1;
    }
    let n = level.swap_remove(0);
    Some(Rebuilt {
        text: written(start, &n.moves),
        last: n.s,
        cost: n.cost,
        turns,
        gifts: given.iter().sum(),
        given,
        off: n.off,
        stuck,
    })
}

fn written(mut s: State, ops: &[Op]) -> String {
    let word = |&op: &Op| {
        let word = match op {
            Op::Play(m) => {
                let mut legal = MoveList::new();
                s.legal_moves(&mut legal);
                legal.iter().position(|&x| x == m).expect("a legal move").to_string()
            }
            Op::Turn => "t".into(),
            Op::Extra => "x".into(),
            Op::End => "e".into(),
            Op::Goods(more) => format!("g{more}"),
            Op::Ground(h, color) => format!("c{}", h as usize * 7 + color as usize),
        };
        act(&mut s, op);
        word
    };
    ops.iter().map(word).collect::<Vec<_>>().join(" ")
}

/// Rebuilt games, to go on from any moment in them.
pub struct Human {
    /// The lines of a `Record`, what happened, and how many turns that were.
    games: Vec<([&'static str; 6], usize)>,
}

impl Human {
    /// A file made by `human`: six lines per game. Stays in memory.
    pub fn load(path: &std::path::Path) -> std::io::Result<Human> {
        let text: &'static str = std::fs::read_to_string(path)?.leak();
        let lines: Vec<&str> = text.lines().collect();
        let turns = |g: &[&str; 6]| g[5].bytes().filter(|&b| b == b't').count();
        Ok(Human { games: lines.as_chunks().0.iter().map(|g| (*g, turns(g))).collect() })
    }
    pub fn len(&self) -> usize {
        self.games.len()
    }
    pub fn is_empty(&self) -> bool {
        self.games.is_empty()
    }
    pub fn turns(&self, game: usize) -> usize {
        self.games[game].1
    }

    /// The position in which a player of this game decided on a turn, and what
    /// followed until the next one.
    pub fn moment(&self, game: usize, turn: usize) -> Option<(State, Vec<Move>)> {
        let lines = &self.games[game].0;
        let mut s = Record::parse(&lines[..5])?.start()?.s;
        let (mut seen, mut from, mut then) = (0, None, vec![]);
        for word in lines[5].split(' ') {
            let number = |x: &str| x.parse::<usize>().ok();
            let op = match word.as_bytes().first()? {
                b't' => Op::Turn,
                b'x' => Op::Extra,
                b'e' => Op::End,
                b'g' => Op::Goods((word == "g1") as u8),
                b'c' => {
                    let k = number(&word[1..])?;
                    Op::Ground((k / 7) as u8, (k % 7) as u8)
                }
                _ => {
                    let mut legal = MoveList::new();
                    s.legal_moves(&mut legal);
                    Op::Play(*legal.get(number(word)?)?)
                }
            };
            if op == Op::Turn {
                if from.is_some() {
                    break;
                }
                if seen == turn {
                    from = Some(s);
                }
                seen += 1;
            }
            act(&mut s, op)?;
            if let (Some(_), Op::Play(m)) = (from, op) {
                then.push(m);
            }
        }
        // From here on our own rules.
        from.map(|mut s| {
            s.loose_spades = false;
            (s, then)
        })
    }
}
