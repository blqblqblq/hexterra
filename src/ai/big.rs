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
use super::digs::Digs;
use super::features::{raw_dense, Features, DENSE};
use super::human::Human;
use super::net::*;
use super::plan::{plans, Plan};
use super::search::{pick, study, Budget, Settings};
use super::taste::Taste;
use super::towns::{can_grow, write_towns, TOWN_PLAYER};
use super::train::Play;
use crate::board::*;
use crate::data::*;
use crate::*;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// River hexes never hold anything, so only land is described.
pub const LANDS: usize = MAPS[BASE_MAP as usize].land.count_ones() as usize;
/// Per land hex three bytes, one plane after the other:
/// colour + 8 * owner (from this player's seat on; 4 for nobody);
/// building (0 for none) + 8 if in a town + 16 << owner of a bridge end;
/// who can reach it, if it is empty: 1 << player.
const PLANES: usize = 3;
/// Per player the largest area possible with one more building: anywhere in
/// reach, and on terrain that needs no spade.
const OUTLOOK: usize = 2;
/// What came with the extra tiles and the special landscapes, after everything
/// else so that older networks can leave it out. All zeros in a base game with
/// the usual turn order. Per player: holds the tenth card, extra carpet range,
/// has placed the landscape, could place it now, tiles of the town with the
/// Swarmlings' one. Shared: the round tile for temples (now, next, later); the
/// tenth card is free, and its coins; the three town tiles left; whether the
/// tiles are in play, whether the landscapes are, and the clockwise turn order.
const NEWS_PLAYER: usize = 5;
const NEWS_SHARED: usize = 11;
pub const NEWS: usize = 4 * NEWS_PLAYER + NEWS_SHARED;
/// How strong groups of buildings are and who can found a town, after the news: a byte
/// per land hex and some per player, see `towns.rs`. Older networks leave it out.
pub const fn towns_with(lands: usize) -> usize {
    lands + 4 * TOWN_PLAYER
}
/// Bits of the ground: the special landscape is here, or on a river next to it.
const HERE: u8 = 64;
const SHORE: u8 = 128;
/// The planes, every player's home colour (7 for none), the dense inputs, the
/// outlook of every player, the news, the towns.
pub const INPUT: usize = input_with(LANDS);
/// Those sizes are for the original map. Matches and boards take the others as
/// well.
pub fn input_on(map: u32) -> usize {
    if WIDE.load(Ordering::Relaxed) {
        return input_with(SLOTS) + 4;
    }
    input_with(map_of(map).land.count_ones() as usize)
}
/// Positions of games on different maps have one size when `WIDE` is set: room
/// for the most land hexes there are, those left over as empty land, and the
/// number of the map in 4 bytes after everything else.
pub static WIDE: AtomicBool = AtomicBool::new(false);
pub const SLOTS: usize = 80;
/// The same for `RECORD` and `DECISION`.
fn record_on(map: u32) -> usize {
    RECORD - INPUT + input_on(map)
}
fn decision_on(map: u32) -> usize {
    DECISION - INPUT + input_on(map)
}
/// The last of the random boards, so many, are only for games to judge by.
pub const HELD_BOARDS: usize = 2000;
/// Those for practice and the others, as numbers of maps.
pub(super) fn boards_for(judging: bool) -> std::ops::Range<usize> {
    let (from, to) = (MAPS.len(), MAPS.len() + board_count());
    let middle = to - HELD_BOARDS.min(board_count() / 2);
    if judging {
        middle..to
    } else {
        from..middle
    }
}
const fn input_with(lands: usize) -> usize {
    PLANES * lands + 4 + DENSE + 4 * OUTLOOK + NEWS + towns_with(lands)
}

/// A map and the format of positions on it, for the Python side.
pub fn layout(map: u32) -> String {
    let m = map_of(map);
    let at = |mask| Bits(mask).map(|h| [row_col(h).0, row_col(h).1]).collect::<Vec<_>>();
    let ends = m.bridges().iter().map(|&(u, v)| [m.land_index(u), m.land_index(v)]);
    let color = |h| m.start.iter().position(|c| c >> h & 1 == 1).unwrap();
    let wide = WIDE.load(Ordering::Relaxed);
    let slots = if wide { SLOTS } else { m.land.count_ones() as usize };
    format!(
        "{{\"input\":{},\"towns\":{},\"record\":{},\"option\":{OPTION},\"most\":{MOST},\"decision\":{},\"lesson\":{},\
         \"slots\":{slots},\"map\":{map},\"start\":{:?},\"land\":{:?},\"river\":{:?},\"bridges\":{:?}}}",
        input_on(map),
        towns_with(slots),
        record_on(map),
        decision_on(map),
        record_on(map) + 2 * MORE,
        Bits(m.land).map(color).collect::<Vec<_>>(),
        at(m.land),
        at(m.river),
        ends.collect::<Vec<_>>()
    )
}

/// Targets, in 16 bits each. Points further from here in 64ths: own, the
/// others' average, each of the others; the chance of winning in 10000ths.
/// Then to judge by: the playing network's guess and what really followed, own
/// and others. Last, for each player, how the game ended: points for area,
/// points for cults and the size of the largest area.
const TARGETS: usize = 22;
/// What the record of a taught position has after those, see `Taught`: twice
/// every player's further points, from this one on, and the chance of winning.
const MORE: usize = 10;
pub const RECORD: usize = INPUT + 1 + 2 * TARGETS;
const POINT: f32 = 64.0;
const UNKNOWN: i16 = i16::MIN;
/// Flags of a record.
pub(super) const JUDGE: u8 = 1;
/// The game began from a moment in one of people.
const PEOPLE: u8 = 2;
const HELD: usize = 50;

/// Like the 0.85 per own decision in `train`, but per decision of anyone.
const LAMBDA: f32 = 0.96;
const TRUST: f32 = 0.5;
const CLOSE_LOOK: f32 = 10.0;

/// The inputs for a position as `seat` sees it.
pub fn encode(s: &State, seat: usize, out: &mut [u8]) {
    let map = s.map();
    // The number of the map is no room for another hex.
    let lands = ((out.len() - input_with(0)) / (input_with(1) - input_with(0))).min(SLOTS);
    let (planes, rest) = out.split_at_mut(PLANES * lands);
    let (ground, rest2) = planes.split_at_mut(lands);
    let (built, reach) = rest2.split_at_mut(lands);
    let players: [&Player; 4] = std::array::from_fn(|k| &s.players()[(seat + k) % 4]);
    let mut at = [0u8; HEXES];
    Bits(map.land).enumerate().for_each(|(i, h)| at[h as usize] = i as u8);
    let index = |h: u8| at[h as usize] as usize;
    for (c, &m) in s.land.iter().enumerate() {
        Bits(m).for_each(|h| ground[index(h)] = c as u8 + 8 * 4);
    }
    let count = map.land.count_ones() as usize;
    ground[count..].fill(8 * 4);
    built.fill(0);
    reach.fill(0);
    for (k, p) in players.iter().enumerate() {
        rest[k] = 7;
        if p.faction == NONE {
            continue;
        }
        rest[k] = p.def().color;
        // A special landscape looks like a dwelling. One on a river is left out.
        Bits(p.all & map.land).for_each(|h| {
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
        Bits(p.towned & map.land).for_each(|h| built[index(h)] |= 8);
        Bits(p.reach() & !s.occupied).for_each(|h| reach[index(h)] |= 1 << k);
    }
    for (k, p) in players.iter().enumerate() {
        for &b in &p.bridges[..p.bridge_count as usize] {
            let (u, v) = map.links()[b as usize];
            built[index(u)] |= 16 << k;
            built[index(v)] |= 16 << k;
        }
    }
    let mut dense = [0f32; DENSE];
    raw_dense(s, seat, &mut dense);
    for (to, x) in rest[4..].iter_mut().zip(dense) {
        *to = x as u8; // saturates
    }
    let (outlook, news) = rest[4 + DENSE..].split_at_mut(4 * OUTLOOK);
    for (p, to) in players.iter().zip(outlook.chunks_mut(OUTLOOK)) {
        to.fill(0);
        if p.faction != NONE {
            let free = p.reach() & !s.occupied;
            to[0] = p.network_with_one_of(free) as u8;
            to[1] = p.network_with_one_of(free & s.land[p.def().color as usize]) as u8;
        }
    }
    for p in players.iter().filter(|p| p.has_landscape()) {
        if map.land >> p.landscape & 1 == 1 {
            ground[index(p.landscape)] |= HERE;
        } else {
            Bits(ADJ[p.landscape as usize] & map.land).for_each(|h| ground[index(h)] |= SHORE);
        }
    }
    let (news, towns) = news.split_at_mut(NEWS);
    write_news(s, seat, news);
    let (towns, number) = towns.split_at_mut(towns_with(lands));
    let (hexes, each) = towns.split_at_mut(lands);
    write_towns(s, seat, index, hexes, each);
    number.copy_from_slice(&s.map_number().to_le_bytes()[..number.len()]);
}

/// See `NEWS_PLAYER`.
fn write_news(s: &State, seat: usize, out: &mut [u8]) {
    let (each, shared) = out.split_at_mut(4 * NEWS_PLAYER);
    for (k, to) in each.chunks_mut(NEWS_PLAYER).enumerate() {
        let i = (seat + k) % 4;
        let p = &s.players()[i];
        to.copy_from_slice(&if p.faction == NONE {
            [0; NEWS_PLAYER]
        } else {
            [
                (p.bonus == BONUS_SHIP_VP) as u8,
                p.carpet,
                p.has_landscape() as u8,
                s.landscape_open(i) as u8,
                s.ground_tiles(i),
            ]
        });
    }
    let round = s.round.max(1) as usize - 1;
    let temples = |from: usize, to: usize| {
        (from..to.min(s.scoring.len())).any(|r| s.scoring[r] as usize >= BASE_SCORING) as u8
    };
    let card = BONUS_SHIP_VP as usize;
    let towns = &s.towns_left[BASE_TOWNS..];
    shared.copy_from_slice(&[
        temples(round, round + 1),
        temples(round + 1, round + 2),
        temples(round + 2, 6),
        (s.bonus_free >> card & 1) as u8,
        s.bonus_coins[card],
        towns[0],
        towns[1],
        towns[2],
        s.extra as u8,
        s.landscapes as u8,
        !s.pass_order as u8,
    ]);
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

/// Which move it is, apart from the hexes; 0 for those counted elsewhere. From
/// 120 on are those of the extra tiles and the special landscapes: `Chooser` in
/// `big/model.py` tells older networks what comes closest.
fn code(m: Move) -> u8 {
    use Move::*;
    match m {
        Burn | Convert(_) | EndTurn => 0,
        PickFaction(f) => 1 + f,
        Place(_) => 15,
        PickBonus(BONUS_SHIP_VP) => 120,
        Pass(BONUS_SHIP_VP) => 121,
        PickBonus(b) => 16 + b,
        RiverTown(_) => 25,
        Transform { build, .. } => 26 + build as u8,
        Landscape(_) => 122,
        SandstormCamp(_) => 123,
        LeechCoin => 124,
        TownPoints => 125,
        TownCult(c) => 126 + c,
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
        (b.towned & s.map().land).count_ones() as u8,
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
            x[0] = 1 + s.map().land_index(h) as u8;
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
    Bits(changed & s.map().land).for_each(|h| {
        let kind = match h {
            _ if h == b.stronghold => 4,
            _ if h == b.sanctuary => 5,
            _ if h == b.landscape => 7,
            _ if b.trading >> h & 1 == 1 => 2,
            _ if b.temples >> h & 1 == 1 => 3,
            _ => (b.all >> h & 1) as u8,
        };
        let color = plan.after.land.iter().position(|m| m >> h & 1 == 1).unwrap_or(7);
        put(h, color as u8 + 8 * kind);
    });
    for &x in &b.bridges[a.bridge_count as usize..b.bridge_count as usize] {
        let (u, v) = s.map().links()[x as usize];
        [u, v].iter().for_each(|&h| put(h, 7 + 8 * 6));
    }
    // One on a river: the land around it tells where.
    if a.landscape != b.landscape && s.map().river >> b.landscape & 1 == 1 {
        Bits(ADJ[b.landscape as usize] & s.map().land).for_each(|h| put(h, 7 + 8 * 7));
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
    /// Those it may be worth it for, all tried equally often. The networks know
    /// that it is bad for the others.
    const LIKELY: [&'static str; 6] =
        ["Swarmlings", "Witches", "Auren", "Nomads", "Giants", "Alchemists"];

    fn likely(s: &State, seat: usize) -> bool {
        let p = &s.players()[seat];
        p.faction != NONE && Opening::LIKELY.contains(&p.def().name)
    }

    /// For `share` of the games. Players must have their factions.
    fn draw(s: &State, share: f32, rng: &mut Rng) -> Option<Opening> {
        if rng.below(1000) as f32 >= 1000.0 * share || s.players().iter().any(|p| p.faction == NONE)
        {
            return None;
        }
        let some: Vec<usize> = (0..4).filter(|&i| Opening::likely(s, i)).collect();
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

/// Something new that a player must do once in a practice game, as a network
/// that does not know what it is worth would hardly try it. All else is free.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Task {
    /// Take the extra bonus card, the first time it can from this round on.
    Card(u8),
    /// Take this town tile for the next town.
    Town(u8),
    /// Place the special landscape, as soon as it can from this round on.
    Landscape(u8),
    /// The Swarmlings: get the town with their landscape one action away from another
    /// tile, which networks up to small3 did not see the use of.
    Grow(u8),
}
#[derive(Clone, Copy)]
struct Try {
    seat: usize,
    task: Task,
}

impl Try {
    /// For `share` of the games that have something new.
    fn draw(cfg: &Config, share: f32, rng: &mut Rng) -> Option<Try> {
        let swarm = cfg.factions.iter().position(|&f| f == SWARMLINGS);
        if let Some(seat) = swarm.filter(|_| cfg.landscapes && share > 0.0) {
            if rng.below(3) == 0 {
                return Some(Try { seat, task: Task::Grow(1 + rng.below(6) as u8) });
            }
        }
        let tiles = cfg.extra != Extra::default();
        if !(tiles || cfg.landscapes) || rng.below(1000) as f32 >= 1000.0 * share {
            return None;
        }
        let task = match (tiles, cfg.landscapes) {
            (true, true) => rng.below(4),
            (true, false) => rng.below(2),
            _ => 2,
        };
        let task = match task {
            0 => Task::Card(rng.below(6) as u8),
            1 => Task::Town((BASE_TOWNS + rng.below(TOWN_COUNT - BASE_TOWNS)) as u8),
            _ => Task::Landscape(1 + rng.below(5) as u8),
        };
        Some(Try { seat: rng.below(4), task })
    }

    /// Whether this plan of the player in `seat` does what must be done.
    fn done(&self, s: &State, p: &Plan) -> bool {
        match self.task {
            // Nothing that was ready before.
            Task::Grow(_) => can_grow(&p.after, self.seat) && !can_grow(s, self.seat),
            Task::Card(_) => {
                let card = [Move::PickBonus(BONUS_SHIP_VP), Move::Pass(BONUS_SHIP_VP)];
                p.moves().iter().any(|m| card.contains(m))
            }
            Task::Town(t) => p.moves().contains(&Move::TakeTown(t)),
            Task::Landscape(_) => p.after.players()[self.seat].has_landscape(),
        }
    }

    /// The plans that remain, or `None` for all of them.
    fn allowed(&self, s: &State, plans: &[Plan]) -> Option<Vec<usize>> {
        if s.to_move() != self.seat {
            return None;
        }
        if let Task::Grow(from) = self.task {
            // Looking at every plan takes a while, and without a town there is no use.
            if s.round < from || s.players()[self.seat].towned == 0 || can_grow(s, self.seat) {
                return None;
            }
        }
        if !plans.iter().any(|p| self.done(s, p)) {
            return None;
        }
        // The same kind of choice, made differently. When to pass or found a
        // town is up to the player.
        let other = |m: &Move| match self.task {
            Task::Card(_) => matches!(m, Move::PickBonus(_) | Move::Pass(_)),
            Task::Town(_) => matches!(m, Move::TakeTown(_)),
            Task::Landscape(_) | Task::Grow(_) => true,
        };
        if let Task::Card(from) | Task::Landscape(from) = self.task {
            if s.round < from {
                return None;
            }
        }
        let keep = |p: &Plan| self.done(s, p) || !p.moves().iter().any(other);
        Some((0..plans.len()).filter(|&k| keep(&plans[k])).collect())
    }
}

/// What makes a plan worth comparing always, one of each kind: something that
/// may be too new for a network to notice in one look.
const NEW_KINDS: usize = 3;
fn is_new(kind: usize, s: &State, p: &Plan) -> bool {
    let has = |f: fn(&Move) -> bool| p.moves().iter().any(f);
    match kind {
        0 => {
            s.extra
                && has(|m| matches!(m, Move::PickBonus(BONUS_SHIP_VP) | Move::Pass(BONUS_SHIP_VP)))
        }
        1 => s.extra && has(|m| matches!(m, Move::TakeTown(t) if *t as usize >= BASE_TOWNS)),
        _ => s.landscapes && has(|m| matches!(m, Move::Landscape(_) | Move::SandstormCamp(_))),
    }
}

/// The games of a mixed practice: a quarter as in the base game, 35% with the
/// extra tiles, 30% with those and the special landscapes and 10% with only
/// the landscapes. Whatever they have, 30% go clockwise.
pub fn mixed(factions: Vec<u8>, rng: &mut Rng) -> Config {
    let kind = rng.below(100);
    let extra = if (25..90).contains(&kind) { Extra::ALL } else { Extra::default() };
    let (landscapes, pass_order) = (kind >= 60, rng.below(100) >= 30);
    Config { extra, landscapes, pass_order, ..config(factions) }
}

/// Points to start with after an auction in which everyone knows how many points
/// the seats will end with if all start with 20: whoever gets a better one pays
/// the difference, and the worst is taken for 40.
pub fn auction_points(ends: [f32; 4]) -> [i16; 4] {
    let worst = ends.iter().copied().fold(f32::INFINITY, f32::min);
    ends.map(|x| (40.0 - (x - worst)).round().clamp(0.0, 40.0) as i16)
}

/// How far a player's idea of what a seat is worth may be off in the auctions of
/// practice games, in points.
const MISJUDGED: usize = 4;

/// The same for a practice game. In one of ten everyone gets as many fewer as it
/// takes for the lowest to have mostly 5 at most: then power can't be paid for,
/// which has to be learned and happens by itself in only some 2% of the games.
/// The differences stay, so it is as fair as before.
pub fn practice_points(mut ends: [f32; 4], rng: &mut Rng) -> [i16; 4] {
    for x in &mut ends {
        *x += rng.below(2 * MISJUDGED + 1) as f32 - MISJUDGED as f32;
    }
    let mut points = auction_points(ends);
    if rng.below(10) == 0 {
        let few = if rng.below(4) < 3 { rng.below(6) } else { 6 + rng.below(5) };
        let drop = (points.iter().min().unwrap() - few as i16).max(0);
        points = points.map(|x| x - drop);
    }
    points
}

/// A map for a practice game. Games to judge by are on random boards that come
/// up in practice and on others that never do, to see whether those are played
/// as well.
fn some_map(random: f32, judged: bool, rng: &mut Rng) -> u32 {
    if rng.below(1000) as f32 >= 1000.0 * random {
        return rng.below(MAPS.len()) as u32;
    }
    let boards = boards_for(judged && rng.below(2) == 0);
    (boards.start + rng.below(boards.len())) as u32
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
    out.resize(start + input_on(s.map_number()), 0);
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
    /// Share of the games in which someone must upgrade digging, see `Digs`. Only
    /// with `lessons`.
    pub digs: f32,
    /// Share of the big network's own games that begin at or before a position
    /// that turned out very different from what was expected.
    pub again: f32,
    /// Whether its own games differ in tiles, landscapes and turn order, as in
    /// `mixed`.
    pub mix: bool,
    /// Share of its own games with something new in which a player must try
    /// that once.
    pub tries: f32,
    /// How much of what is learned comes from what really followed rather than
    /// from a later guess: for each decision in between, this part is left.
    pub trace: f32,
    /// Its own games are on all maps in `MAPS`, equally often, and this share
    /// of them on random boards.
    pub maps: Option<f32>,
    /// The first rival plays everything, and network 0 only says what it thinks
    /// of some positions: now, and after the best move. See `Taught`.
    pub lessons: bool,
    /// What everyone plays for. If points count differently, that is also what
    /// it learns to expect; the chance of winning stays that of the real game.
    pub taste: Taste,
    /// Share of its own games in which players start with the points that an
    /// auction gives, as network 0 judges the seats. Not if they choose their
    /// factions.
    pub starts: f32,
}
impl Default for Practice {
    fn default() -> Self {
        let (area, keep, openings, again) = (0.0, 1, 0.0, 0.0);
        let (mix, tries, trace, digs) = (false, 0.0, LAMBDA, 0.0);
        let (maps, lessons, taste, starts) = (None, false, Taste::default(), 0.0);
        Practice {
            area,
            keep,
            openings,
            digs,
            again,
            mix,
            tries,
            trace,
            maps,
            lessons,
            taste,
            starts,
        }
    }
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
    /// Something the player had to try lies between the step before and this
    /// one, so what follows says nothing about how good that one was.
    cut: bool,
}
impl Step {
    fn new(state: State, seat: usize, forced: bool) -> Step {
        Step {
            state,
            seat,
            found: None,
            guess: None,
            forced,
            surprise: None,
            again: false,
            gap: 1,
            cut: false,
        }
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
    lambda: f32,
    taste: &Taste,
    guess_at: &mut impl FnMut(&State) -> [[f32; 2]; 4],
    mut keep: impl FnMut() -> bool,
    flags: u8,
    out: &mut Vec<u8>,
) {
    let score = |s: &State| -> [f32; 4] { std::array::from_fn(|q| taste.points(s, q)) };
    let last = score(end);
    let mut later = last;
    // Further points and the chance of winning, for every seat.
    let mut target: [[f32; 2]; 4] = std::array::from_fn(|q| [0.0, won(end, q)]);
    let mut guess = target;
    let result = target;
    let (mut cut, mut free) = (false, true);
    for step in steps.iter().rev() {
        let Step { state, seat, found, guess: said, surprise, .. } = step;
        let (now, seat) = (score(state), *seat);
        let trace = lambda.powi(step.gap);
        for q in 0..4 {
            for o in 0..1 + knows as usize {
                target[q][o] = trace * target[q][o] + (1.0 - trace) * guess[q][o];
            }
            target[q][0] += later[q] - now[q];
        }
        later = now;
        guess = said.unwrap_or_else(|| guess_at(state));
        // Nothing is learned here; those before learn from what it was worth.
        if std::mem::replace(&mut cut, step.cut) {
            (target, free) = (guess, false);
            continue;
        }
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
            truth: free.then(|| [last[seat] - now[seat], mean(&|q| last[q] - now[q])]),
            end: free.then(|| ending(end)),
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
    let keep = || rng.below(how.keep) == 0;
    teach(&steps, &s, knows, TRUST, how.trace, &how.taste, &mut guess, keep, flags, out);
    for (after, seat, x) in aside {
        write(&after, seat, &x, flags, out);
    }
    (out.len() - before) / record_on(s.map_number())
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
            if all.len() >= o.chunk * record_on(config(vec![]).map) {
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
    /// Every setup is on another random board, that never came up in practice.
    pub boards: bool,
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
                inputs.resize(at + input_on(after.map_number()), 0);
                encode(&after, seat, &mut inputs[at..]);
            }
        }
    }
}

/// Marks a question to compare all options in one look: the position, the
/// number of options per position, then their descriptions. The answer is one
/// number per option, higher for better ones.
pub const LOOK: u32 = 1 << 30;

/// All positions have the same size.
fn look_question(asks: &[(&State, &[Plan])], threads: usize) -> Vec<u8> {
    let input = input_on(asks[0].0.map_number());
    let parts: Vec<[Vec<u8>; 2]> = std::thread::scope(|scope| {
        let handles: Vec<_> = asks
            .chunks(asks.len().div_ceil(threads))
            .map(|part| {
                scope.spawn(|| {
                    let mut x = vec![0; part.len() * input];
                    let mut y = vec![0; part.iter().map(|a| a.1.len()).sum::<usize>() * OPTION];
                    let mut each = y.chunks_mut(OPTION);
                    for ((s, plans), x) in part.iter().zip(x.chunks_mut(input)) {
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

/// Lets network `who` compare the options of all these in one look.
pub(super) fn ask_options(
    asks: &[(&State, &[Plan])],
    who: u8,
    threads: usize,
    ask: &mut impl Write,
    answer: &mut impl Read,
) -> io::Result<Vec<Vec<f32>>> {
    let mut question = look_question(asks, threads);
    question[3] |= who << (WHO - 24);
    ask.write_all(&question)?;
    ask.flush()?;
    look_answer(asks, answer)
}

/// How many points every seat will end with in these games, by network `who`.
pub(super) fn ask_ends(
    all: &[State],
    who: u8,
    ask: &mut impl Write,
    answer: &mut impl Read,
) -> io::Result<Vec<[f32; 4]>> {
    if all.is_empty() {
        return Ok(vec![]);
    }
    let input = input_on(all[0].map_number());
    let mut inputs = vec![0; all.len() * input];
    all.iter().zip(inputs.chunks_mut(input)).for_each(|(s, x)| encode(s, 0, x));
    ask.write_all(&(all.len() as u32 | (who as u32) << WHO).to_le_bytes())?;
    ask.write_all(&inputs)?;
    ask.flush()?;
    let mut said = vec![0u8; 4 * ANSWER * all.len()];
    answer.read_exact(&mut said)?;
    let said: Vec<f32> = said.as_chunks().0.iter().map(|&b| f32::from_le_bytes(b)).collect();
    let end = |(s, x): (&State, &[f32])| std::array::from_fn(|q| s.players()[q].vp as f32 + x[q]);
    Ok(all.iter().zip(said.chunks(ANSWER)).map(end).collect())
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
        let mut cfg = config(random_factions(&mut rng));
        if o.boards {
            let boards = boards_for(true);
            cfg.map = (boards.start + setup % boards.len()) as u32;
        }
        let state = State::new(&cfg, &mut rng);
        Table { setup, split, state, rng, options: vec![], plans: vec![] }
    };
    let input = input_on(config(vec![]).map);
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
            let n = inputs.iter().map(|x| x[side].len()).sum::<usize>() / input;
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
    /// Network 0 only judges, and the first rival, a fast one, plays. In a
    /// fifth of the games one or two seats go to the other rivals and these.
    pub guests: Option<Vec<Arc<Net>>>,
    /// Games of people, and the share of the games that begin from a moment in
    /// one of those: another one each time, and it goes on in its own way.
    pub human: Option<(Human, f32)>,
    pub how: Practice,
    pub fade: [Duration; 2],
    pub chunk: usize,
    pub seed: u64,
    pub threads: usize,
    pub tables: usize,
}

struct Game {
    state: State,
    /// Whether an auction still has to tell with how many points everyone
    /// starts.
    auction: bool,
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
    /// Upgrades of digging that someone must still make, and the round of the
    /// last one.
    digs: Option<Digs>,
    dug: Option<u8>,
    /// Something new that someone still has to do, and whether it was done since
    /// the last step.
    task: Option<Try>,
    cut: bool,
    /// Whether it began with one.
    forced: bool,
    /// What a person did in the position it began from.
    person: Vec<Move>,
    flags: u8,
    /// Whether it is played for `Practice::lessons`. Then: what was judged so far; from which of those on
    /// everyone played well; who moved last; whether this position was judged
    /// already, or is the one a game of people was left in; and whether players
    /// always do what they think is best.
    lessons: bool,
    taught: Vec<Taught>,
    well_from: usize,
    last: usize,
    seen: bool,
    fresh: bool,
    serious: bool,
}

/// A position with what a big network thinks of it, for every seat the further
/// points and the chance of winning. A smaller one learns from a mix of those
/// and the real result.
struct Taught {
    state: State,
    /// Whose view it is: whoever moved last, as when a move is judged.
    view: usize,
    now: [[f32; 2]; 4],
    /// The same after the best move from here: judged one move later.
    later: [[f32; 2]; 4],
}

/// Marks a taught position from which on everyone played well, so that the
/// result says what it is worth.
pub(super) const WELL: u8 = 4;
/// Giving away more points than this in one look is not playing well.
const ODD: f32 = 1.5;

/// What the big network answers per position: every player's further points,
/// chance of winning and final size of the largest area.
pub(super) const ANSWER: usize = 12;

/// Where a question says which network must answer.
pub const WHO: u32 = 26;
/// From this number on a small network plays, which needs no question.
const GUEST: u8 = 64;
/// By how many points an option is worse for every one that its score in one
/// look is lower, as in `train.py`.
const SHARP: f32 = 1.0;

impl Game {
    /// Begins from a moment in a game of people. Of those with a number that
    /// `HELD` divides, only games to judge by.
    fn follow(&mut self, human: &Human, judged: bool) {
        let (state, person) = loop {
            let k = self.rng.below(human.len());
            if judged != k.is_multiple_of(HELD) || human.turns(k) == 0 {
                continue;
            }
            // Some have a last turn after the end of the game.
            let found = human.moment(k, self.rng.below(human.turns(k)));
            if let Some(x) = found.filter(|x| !x.0.is_over()) {
                break x;
            }
        };
        (self.state, self.person, self.auction) = (state, person, false);
        self.flags |= PEOPLE;
        (self.opening, self.task, self.forced) = (None, None, false);
        self.digs = None;
        // Who was the last to move matters little; what it was worth is not
        // known yet, see `decide`.
        let last = (state.to_move() + self.rng.below(4)) % 4;
        (self.last, self.fresh) = (last, true);
        if !self.lessons {
            self.steps.push(Step { again: true, ..Step::new(state, last, false) });
        }
    }

    /// Whether it still has to become clear what the position it began from is
    /// worth.
    fn unknown(&self) -> bool {
        self.fresh || self.since == 0 && self.steps.last().is_some_and(|x| x.guess.is_none())
    }

    /// Before a move is made: is it what someone had to do?
    fn tried(&mut self, k: usize) {
        let done =
            |x: &Try| x.seat == self.state.to_move() && x.done(&self.state, &self.options[k]);
        if self.task.as_ref().is_some_and(done) {
            (self.task, self.cut) = (None, true);
        }
    }

    /// What happens after every move; `kept` if it has become a step.
    fn moved(&mut self, kept: bool) {
        self.since = if kept { 0 } else { self.since + 1 };
        self.fresh = false;
        if self.opening.is_some_and(|o| o.over(&self.state)) {
            self.opening = None;
            self.steps.drain(..self.steps.len().saturating_sub(kept as usize));
        }
    }

    /// Plays one of the options that look best at once.
    fn dash(&mut self, scores: &[f32], most: usize) {
        // Someone who saves up for an upgrade likes other things.
        let mut scores = scores.to_vec();
        let sways = self.digs.and_then(|d| d.sways(&self.state, &self.options));
        scores.iter_mut().zip(sways.unwrap_or_default()).for_each(|(x, more)| *x += more / SHARP);
        let forced = self.opening.is_some() || self.digs.is_some_and(|d| d.begun(&self.state));
        let mut order = ranked(&scores);
        order.truncate(most);
        let mut t = Thinker::default();
        t.values = order.iter().map(|&k| SHARP * scores[k]).collect();
        let (temperature, any) = if self.serious { (0.1, 0.0) } else { (self.temperature, 0.02) };
        let pick = t.sample(&mut self.rng, temperature, any);
        let k = order[pick];
        self.tried(k);
        let gives = t.values[0] - t.values[pick];
        if self.lessons && (std::mem::take(&mut self.cut) || forced || gives > ODD) {
            self.well_from = self.taught.len();
        }
        self.last = self.state.to_move();
        let after = self.options[k].after;
        let left = self.digs.and_then(|d| d.after(&self.state, &after));
        if left != self.digs {
            (self.digs, self.dug) = (left, Some(self.state.round));
        }
        self.state = after;
        // Not `clear`: room for the most options it ever had, in thousands of
        // games, takes gigabytes.
        self.options = vec![];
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
        // With an auction the factions are there from the start.
        let choose = if o.how.starts > 0.0 { 12 } else { 4 };
        let factions = if rng.below(choose) == 0 { vec![] } else { random_factions(&mut rng) };
        let mut cfg = if o.how.mix { mixed(factions, &mut rng) } else { config(factions) };
        let judged = k.is_multiple_of(HELD);
        if let Some(random) = o.how.maps {
            cfg.map = some_map(random, judged, &mut rng);
        }
        let state = State::new(&cfg, &mut rng);
        let opening = Opening::draw(&state, o.how.openings, &mut rng);
        let task = if judged { None } else { Try::draw(&cfg, o.how.tries, &mut rng) };
        let digs = match o.how.lessons && opening.is_none() && task.is_none() {
            true => Digs::draw(&state, o.how.digs, &mut rng),
            false => None,
        };
        let from = o.human.as_ref().filter(|x| (rng.below(1000) as f32) < 1000.0 * x.1);
        let auction = (rng.below(1000) as f32) < 1000.0 * o.how.starts && state.at_start();
        let mut game = Game {
            state,
            auction,
            opening,
            digs,
            dug: None,
            task,
            cut: false,
            forced: opening.is_some(),
            sets: nudged(
                Settings::default(),
                o.how.area * faded(o.fade, start.elapsed()),
                &mut rng,
            ),
            temperature: [0.3, 1.0, 2.5][rng.below(3)],
            who: match &o.guests {
                Some(guests) => table_of(o.rivals, guests.len(), &mut rng),
                None => seats(o.rivals, &mut rng),
            },
            full: true,
            since: 0,
            rng,
            steps: vec![],
            options: vec![],
            person: vec![],
            flags: if judged { JUDGE } else { 0 },
            lessons: o.how.lessons,
            taught: vec![],
            well_from: 0,
            last: 0,
            seen: false,
            fresh: false,
            serious: false,
        };
        game.last = game.rng.below(4);
        game.serious = o.how.lessons && game.rng.below(2) == 0;
        if let Some((human, _)) = from {
            game.follow(human, judged);
        }
        game
    };
    let mut games: Vec<Game> = (0..o.tables).map(deal).collect();
    let (mut next, mut files, mut done) = (o.tables, [0; 3], [vec![], vec![], vec![]]);
    let mut waiting: Vec<Step> = vec![];
    // For whoever wants to know how many games there were.
    let (mut finished, mut told) = (0, Instant::now());
    loop {
        let share = games.len().div_ceil(o.threads);
        let own = start.elapsed() >= o.look_from;
        let mut new: Vec<&mut Game> = games.iter_mut().filter(|g| g.auction).collect();
        let starts: Vec<State> = new.iter().map(|g| g.state).collect();
        for (g, ends) in new.iter_mut().zip(ask_ends(&starts, 0, ask, answer)?) {
            let points = practice_points(ends, &mut g.rng);
            g.state.start_with(&points);
            g.auction = false;
        }
        std::thread::scope(|scope| {
            games.chunks_mut(share).for_each(|part| {
                scope.spawn(|| part.iter_mut().for_each(|g| list(o, g, own)));
            })
        });
        if own {
            let most = o.look + o.extra;
            for who in 0..=o.rivals as u8 {
                let waits = |g: &Game| {
                    g.options.len() > if g.full { most } else { 1 }
                        && who == if g.full { 0 } else { g.who[g.state.to_move()] }
                };
                let open: Vec<bool> = games.iter().map(waits).collect();
                let asks: Vec<_> = games.iter().zip(&open).filter(|x| *x.1).collect();
                let asks: Vec<_> = asks.iter().map(|x| (&x.0.state, &x.0.options[..])).collect();
                if asks.is_empty() {
                    continue;
                }
                let mut said = ask_options(&asks, who, o.threads, ask, answer)?.into_iter();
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
            let handles: Vec<_> =
                parts.map(|part| scope.spawn(|| ask_about(part, o.how.lessons))).collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let n = inputs.iter().map(|x| x.len()).sum::<usize>() / input_on(BASE_MAP);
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
            if !g.options.is_empty() && o.how.lessons {
                learn_from(g, &o.how.taste, &mut said, &mut done[1]);
            } else if !g.options.is_empty() {
                decide(g, &o.how.taste, &mut said, &mut done[1]);
            }
            if g.state.is_over() {
                write_taught(g, &mut done[2]);
                let keep = || g.rng.below(o.how.keep) == 0;
                let never = &mut |_: &State| unreachable!();
                teach(
                    &g.steps,
                    &g.state,
                    true,
                    0.0,
                    o.how.trace,
                    &o.how.taste,
                    never,
                    keep,
                    g.flags,
                    &mut done[0],
                );
                // Games kept apart to judge by must stay apart.
                if g.flags & JUDGE == 0 && o.how.again > 0.0 {
                    for k in
                        (0..g.steps.len()).filter(|&k| g.steps[k].jump().abs() > GREAT_SURPRISE)
                    {
                        let most = EARLIER.div_ceil(o.sparse);
                        let back = if g.rng.below(2) == 0 { 0 } else { g.rng.below(most) };
                        let start = &g.steps[k.saturating_sub(back)];
                        let step = Step {
                            surprise: None,
                            again: true,
                            forced: false,
                            cut: false,
                            gap: 1,
                            ..start.clone()
                        };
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
                    (g.state, g.opening, g.task, g.forced) = (step.state, None, None, false);
                    g.auction = false;
                    g.steps.push(step);
                }
            }
        }
        if told.elapsed().as_secs() >= 10 {
            std::fs::write(dir.join(format!("{prefix}.games")), finished.to_string())?;
            told = Instant::now();
        }
        let record = record_on(BASE_MAP);
        let sizes = [("pos", record), ("look", decision_on(BASE_MAP)), ("les", record + 2 * MORE)];
        for (k, (kind, size)) in sizes.iter().enumerate() {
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

/// The same if the first of them does most of the playing. Small networks have
/// a number from `GUEST` on.
fn table_of(rivals: usize, guests: usize, rng: &mut Rng) -> [u8; 4] {
    let (mut who, others) = ([1; 4], rivals - 1 + guests);
    if others > 0 && rng.below(5) == 0 {
        let first = rng.below(4);
        for seat in [first, (first + rng.below(4)) % 4] {
            let k = rng.below(others);
            who[seat] = if k < rivals - 1 { 2 + k as u8 } else { GUEST + (k + 1 - rivals) as u8 };
        }
    }
    who
}

/// Lists what a judge must look at or the one that plays chooses from; small
/// networks make their moves at once.
fn list_for_judge(o: &Solo, guests: &[Arc<Net>], g: &mut Game) {
    let mut t = Thinker::default();
    g.options.clear();
    while !g.state.is_over() {
        plans(&g.state, &mut t.plans);
        g.full = g.opening.is_none() && t.plans.len() > 1 && g.rng.below(o.sparse) == 0;
        let who = g.who[g.state.to_move()];
        if who >= GUEST && !g.full {
            let bot = Bot::Net(guests[(who - GUEST) as usize].clone(), Settings::default());
            t.think(&bot, &g.state, &mut g.rng);
        }
        if let Some(allowed) = g.opening.and_then(|x| x.allowed(&g.state, &t.plans)) {
            t.plans = allowed.iter().map(|&k| t.plans[k]).collect();
            if who >= GUEST {
                t.values = allowed.iter().map(|&k| t.values[k]).collect();
            }
        }
        if t.plans.len() > 1 && (g.full || who < GUEST) {
            g.options = t.plans.clone();
            return;
        }
        let k = if t.plans.len() == 1 { 0 } else { t.sample(&mut g.rng, g.temperature, 0.02) };
        g.state = t.plans[k].after;
        g.moved(false);
    }
}

/// With `Practice::lessons`: lists what the big network must look at, which
/// leaves the game as it is, or what the player chooses from.
fn list_for_lessons(o: &Solo, g: &mut Game) {
    let mut all = vec![];
    g.options.clear();
    while !g.state.is_over() {
        plans(&g.state, &mut all);
        // More of them soon after a forced stronghold or upgrade: that is what it
        // must learn to judge.
        let soon =
            g.forced && g.state.round <= 2 || g.dug.is_some_and(|round| g.state.round <= round + 1);
        let often = if soon { o.sparse.div_ceil(3) } else { o.sparse };
        let seen = std::mem::take(&mut g.seen);
        g.full = all.len() > 1 && !seen && (g.fresh || g.rng.below(often) == 0);
        if !g.full {
            let allowed = g.opening.and_then(|x| x.allowed(&g.state, &all));
            let allowed = allowed.or_else(|| g.task.and_then(|x| x.allowed(&g.state, &all)));
            let allowed =
                allowed.or_else(|| g.digs.and_then(|x| x.allowed(&g.state, &all, &mut g.rng)));
            if let Some(allowed) = allowed {
                all = allowed.iter().map(|&k| all[k]).collect();
            }
        }
        if all.len() > 1 {
            g.options = all;
            return;
        }
        // The only thing it may do can still be what it had to try.
        std::mem::swap(&mut g.options, &mut all);
        g.dash(&[0.0], 1);
    }
}

/// Lists the mover's options: all of them if the big network makes the
/// shortlist itself, otherwise the small one's.
fn list(o: &Solo, g: &mut Game, own: bool) {
    if o.how.lessons {
        return list_for_lessons(o, g);
    }
    if let (Some(guests), true) = (&o.guests, own) {
        return list_for_judge(o, guests, g);
    }
    // Often two in a row, to notice surprises, and always in a forced opening.
    g.full = !own
        || g.who[g.state.to_move()] == 0
            && (o.sparse == 1
                || g.unknown()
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
    let allowed = allowed.or_else(|| g.task.and_then(|x| x.allowed(&g.state, &t.plans)));
    let allowed = allowed.unwrap_or_else(|| (0..t.plans.len()).collect());
    g.options = allowed.iter().map(|&k| t.plans[k]).collect();
    if !own {
        let values: Vec<f32> = allowed.iter().map(|&k| t.values[k]).collect();
        shorten(g, &values, o.top, o.extra);
    }
}

/// Keeps the best options and a few others at random. In round 1 a stronghold
/// is always among them if the faction may need it then: too important to be
/// left to an old habit. So are the extra tiles and the special landscape.
fn shorten(g: &mut Game, values: &[f32], top: usize, extra: usize) {
    let mut order = ranked(values);
    for k in top..order.len().min(top + extra) {
        let other = k + g.rng.below(order.len() - k);
        order.swap(k, other);
    }
    let mut more = order.split_off(order.len().min(top + extra));
    let (s, seat) = (&g.state, g.state.to_move());
    if s.round == 1 && Opening::likely(s, seat) && !s.players()[seat].has_stronghold() {
        let builds = |k: &usize| g.options[*k].after.players()[seat].has_stronghold();
        if !order.iter().any(builds) {
            order.extend(
                more.iter()
                    .copied()
                    .filter(builds)
                    .max_by(|&a, &b| values[a].total_cmp(&values[b])),
            );
        }
    }
    // So is an upgrade that someone is working towards.
    if g.digs.is_some_and(|d| d.seat == seat && d.begun(s)) {
        let digs = |k: &usize| Digs::upgrades(&g.options[*k]);
        if !order.iter().any(digs) {
            let best = more.iter().copied().filter(digs);
            order.extend(best.max_by(|&a, &b| values[a].total_cmp(&values[b])));
        }
    }
    // What a person did there, so that it learns what those see and it does not.
    if g.unknown() && !g.person.is_empty() {
        let same = |k: &usize| same_choice(g.options[*k].moves(), &g.person);
        if !order.iter().any(same) {
            order.extend(more.iter().copied().find(same));
        }
    }
    if s.extra || s.landscapes {
        more.retain(|k| !order.contains(k));
        for kind in 0..NEW_KINDS {
            let new = |k: &usize| is_new(kind, s, &g.options[*k]);
            if !order.iter().any(new) {
                order.extend(
                    more.iter()
                        .copied()
                        .filter(new)
                        .max_by(|&a, &b| values[a].total_cmp(&values[b])),
                );
            }
        }
    }
    g.options = order.iter().map(|&k| g.options[k]).collect();
}

/// Whether moves that a person made begin with those of a plan, whatever was
/// converted for them.
fn same_choice(plan: &[Move], person: &[Move]) -> bool {
    let counts = |m: &&Move| !matches!(m, Move::Burn | Move::Convert(_));
    let mut person = person.iter().filter(counts);
    plan.iter().filter(counts).all(|m| person.next() == Some(m))
}

/// The options that the network must judge, as inputs. For `lessons` the
/// position itself comes before them.
fn ask_about(games: &[Game], lessons: bool) -> Vec<u8> {
    let mut inputs = vec![];
    for g in games {
        if lessons && !g.options.is_empty() {
            inputs.resize(inputs.len() + input_on(g.state.map_number()), 0);
            let at = inputs.len() - input_on(g.state.map_number());
            encode(&g.state, g.last, &mut inputs[at..]);
        }
        for p in g.options.iter().filter(|p| !p.after.is_over()) {
            let at = inputs.len();
            inputs.resize(at + input_on(g.state.map_number()), 0);
            encode(&p.after, g.state.to_move(), &mut inputs[at..]);
        }
    }
    inputs
}

/// What the big network thinks of a position and of the options there becomes
/// a lesson. The game stays where it is.
fn learn_from<'a>(
    g: &mut Game,
    taste: &Taste,
    said: &mut impl Iterator<Item = &'a [f32]>,
    out: &mut Vec<u8>,
) {
    let (seat, view) = (g.state.to_move(), g.last);
    let mut turned = |from: usize| -> [[f32; 2]; 4] {
        let x = said.next().unwrap();
        std::array::from_fn(|q| [x[(q + 4 - from) % 4], x[4 + (q + 4 - from) % 4]])
    };
    let now = turned(view);
    let options = std::mem::take(&mut g.options);
    let after: Vec<_> = options
        .iter()
        .map(|p| if p.after.is_over() { [[0.0; 2]; 4] } else { turned(seat) })
        .collect();
    let worth =
        |(p, x): (&Plan, &[[f32; 2]; 4])| taste.worth(&p.after, seat, x.map(|x| x[0]), x[seat][1]);
    let values: Vec<f32> = options.iter().zip(&after).map(worth).collect();
    remember(&g.state, &options, &values, g.flags, out);
    let best = ranked(&values)[0];
    let (s, x) = (&options[best].after, &after[best]);
    let vp = |s: &State, q: usize| s.players()[q].vp as f32;
    let later = std::array::from_fn(|q| {
        let win = if s.is_over() { won(s, q) } else { x[q][1] };
        [x[q][0] + vp(s, q) - vp(&g.state, q), win]
    });
    g.taught.push(Taught { state: g.state, view, now, later });
    g.seen = true;
}

/// Saves those of a finished game, first with the real result as the target.
fn write_taught(g: &Game, out: &mut Vec<u8>) {
    let end = &g.state;
    for (k, Taught { state, view, now, later }) in g.taught.iter().enumerate() {
        let flags = g.flags | if k >= g.well_from { WELL } else { 0 };
        write_judged(state, *view, end, &[*now, *later], flags, out);
    }
}

/// A position with the real result as the target, and then what was thought of
/// it: every seat's further points and chance of winning, once or more often.
pub(super) fn write_judged(
    state: &State,
    view: usize,
    end: &State,
    thoughts: &[[[f32; 2]; 4]],
    flags: u8,
    out: &mut Vec<u8>,
) {
    let seats: [usize; 4] = std::array::from_fn(|k| (view + k) % 4);
    let real = seats.map(|q| (end.players()[q].vp - state.players()[q].vp) as f32);
    let others = |x: [f32; 4]| x[1..].iter().sum::<f32>() / 3.0;
    let truth = [real[0], others(real)];
    let lesson = Lesson {
        own: truth[0],
        others: truth[1],
        win: Some(won(end, view)),
        each: Some([real[1], real[2], real[3]]),
        guess: [thoughts[0][view][0], others(seats.map(|q| thoughts[0][q][0]))],
        truth: Some(truth),
        end: Some(ending(end)),
    };
    write(state, view, &lesson, flags, out);
    for x in thoughts {
        let points = seats.map(|q| (x[q][0] * POINT).round() as i16);
        let win = [(x[view][1] * 10000.0).round() as i16];
        points.iter().chain(&win).for_each(|v| out.extend(v.to_le_bytes()));
    }
}

/// Picks one of the options, mostly a good one, and saves how they compare.
fn decide<'a>(
    g: &mut Game,
    taste: &Taste,
    said: &mut impl Iterator<Item = &'a [f32]>,
    out: &mut Vec<u8>,
) {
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
        let worth = taste.worth(after, seat, guess.map(|x| x[0]), guess[seat][1]);
        t.values.push(worth + g.sets[seat].area * size);
        guesses.push(guess);
    }
    if g.options.len() > 1 {
        remember(&g.state, &g.options, &t.values, g.flags, out);
    }
    // How good a position turns out to be is always told in points of lead.
    let fair = Taste { strong: 0.0, win: 0.0, ..*taste };
    let last = if g.since == 0 { g.steps.last_mut() } else { None };
    if let Some(Step { guess, surprise, .. }) = last {
        // Is the best option as good as this position promised?
        let lead = |s: &State, x: &[[f32; 2]; 4]| fair.worth(s, seat, x.map(|x| x[0]), 0.0);
        let leads = g.options.iter().zip(&guesses).map(|(p, x)| lead(&p.after, x));
        let best = ranked(&leads.collect::<Vec<_>>())[0];
        let (after, x) = (&g.options[best].after, &guesses[best]);
        let worth = std::array::from_fn(|q| {
            let win = if after.is_over() { won(after, q) } else { x[q][1] };
            [x[q][0] + fair.points(after, q) - fair.points(&g.state, q), win]
        });
        match guess {
            None => *guess = Some(worth),
            Some(was) if (lead(after, x) - lead(&g.state, was)).abs() > SURPRISE => {
                *surprise = Some(worth)
            }
            _ => {}
        }
    }
    let k = t.sample(&mut g.rng, g.temperature, 0.02);
    g.tried(k);
    g.state = g.options[k].after;
    if let Some(last) = g.steps.last_mut() {
        last.gap = g.since + 1;
    }
    let goes_on = !g.state.is_over();
    if goes_on {
        let cut = std::mem::take(&mut g.cut);
        g.steps.push(Step { guess: Some(guesses[k]), cut, ..Step::new(g.state, seat, g.forced) });
    }
    g.moved(goes_on);
}

/// Adds a decision to `out`, for learning to compare options in one look.
pub(super) fn remember(s: &State, options: &[Plan], values: &[f32], flags: u8, out: &mut Vec<u8>) {
    let start = out.len();
    out.resize(start + decision_on(s.map_number()), 0);
    let (x, rest) = out[start..].split_at_mut(input_on(s.map_number()));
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

/// Lets a big network tell what it would do in many different games, for a
/// smaller transformer to copy. Only a few positions are taken from each, or
/// those games would be learned by heart.
pub struct Imitate {
    /// They play the first kind of games, on the processor.
    pub helpers: Vec<Arc<Net>>,
    pub helped: usize,
    /// The copy plays the others itself, from this moment on, as network 1.
    /// So it learns what to do in positions that its own mistakes lead to.
    pub own: usize,
    pub own_from: Duration,
    /// One decision in so many is asked about, for either kind.
    pub every: [usize; 2],
    /// Options are worth what network 0 thinks of the positions they lead to,
    /// not what it thinks of them in one look. That only makes the shortlist.
    pub full: bool,
    pub openings: f32,
    pub chunk: usize,
    pub seed: u64,
    pub threads: usize,
}

struct Sketch {
    state: State,
    rng: Rng,
    /// The helper that plays; none for the copy itself.
    helper: Option<usize>,
    temperature: f32,
    opening: Option<Opening>,
    flags: u8,
    /// What there is to choose from, if it is worth a question.
    plans: Vec<Plan>,
    /// What was chosen.
    chosen: usize,
    asked: bool,
}

/// Plays until the other end stops answering. Saves decisions and positions
/// like `solo`, but with only what network 0 thinks of them: games of helpers
/// in the first folder, those of the copy in the second.
pub fn imitate(
    o: &Imitate,
    dirs: [&Path; 2],
    prefix: &str,
    ask: &mut impl Write,
    answer: &mut impl Read,
) -> io::Result<()> {
    for dir in dirs {
        std::fs::create_dir_all(dir)?;
    }
    let start = Instant::now();
    let next = AtomicU64::new(0);
    let deal = |own: bool| {
        let k = next.fetch_add(1, Ordering::Relaxed);
        let mut rng = Rng::new(o.seed.wrapping_mul(1_000_003).wrapping_add(k));
        let factions = if rng.below(4) == 0 { vec![] } else { random_factions(&mut rng) };
        let state = State::new(&config(factions), &mut rng);
        Sketch {
            opening: Opening::draw(&state, o.openings, &mut rng),
            state,
            helper: (!own).then(|| rng.below(o.helpers.len())),
            temperature: [0.3, 1.0, 2.5][rng.below(3)],
            rng,
            flags: if k.is_multiple_of(HELD as u64) { JUDGE } else { 0 },
            plans: vec![],
            chosen: 0,
            asked: false,
        }
    };
    let mut games: Vec<Sketch> = (0..o.helped).map(|_| deal(false)).collect();
    let (mut files, mut done) = ([[0; 2]; 2], [[vec![], vec![]], [vec![], vec![]]]);
    let mut told = Instant::now();
    loop {
        if games.len() == o.helped && start.elapsed() >= o.own_from {
            games.extend((0..o.own).map(|_| deal(true)));
        }
        // To the next question.
        let share = games.len().div_ceil(8 * o.threads).max(1);
        let parts = std::sync::Mutex::new(games.chunks_mut(share));
        std::thread::scope(|scope| {
            for _ in 0..o.threads {
                scope.spawn(|| {
                    let mut t = Thinker::default();
                    loop {
                        let Some(part) = parts.lock().unwrap().next() else { break };
                        for g in part {
                            while !go_on(o, g, &mut t) {
                                *g = deal(g.helper.is_none());
                            }
                        }
                    }
                });
            }
        });
        let mut look = |games: &[&mut Sketch], who: u8| -> io::Result<Vec<Vec<f32>>> {
            let asks: Vec<_> = games.iter().map(|g| (&g.state, &g.plans[..])).collect();
            if asks.is_empty() {
                return Ok(vec![]);
            }
            let mut question = look_question(&asks, o.threads);
            question[3] |= who << (WHO - 24);
            ask.write_all(&question)?;
            ask.flush()?;
            look_answer(&asks, answer)
        };
        let mut own: Vec<&mut Sketch> = games.iter_mut().filter(|g| g.helper.is_none()).collect();
        let said = look(&own, 1)?;
        for (g, scores) in own.iter_mut().zip(said) {
            let mut order = ranked(&scores);
            order.truncate(5);
            let mut t = Thinker::default();
            t.values = order.iter().map(|&k| SHARP * scores[k]).collect();
            g.chosen = order[t.sample(&mut g.rng, g.temperature, 0.02)];
        }
        let mut asked: Vec<&mut Sketch> = games.iter_mut().filter(|g| g.asked).collect();
        let said = look(&asked, 0)?;
        let mut lists = vec![];
        for (g, scores) in asked.iter_mut().zip(said) {
            // The best, and some of the others at random.
            let mut order = ranked(&scores);
            for k in 8..order.len().min(MOST) {
                let other = k + g.rng.below(order.len() - k);
                order.swap(k, other);
            }
            order.truncate(MOST);
            if o.full {
                // The one that was played as well, instead of the last.
                if !order.contains(&g.chosen) {
                    *order.last_mut().unwrap() = g.chosen;
                }
                lists.push(order);
                continue;
            }
            let some: Vec<Plan> = order.iter().map(|&k| g.plans[k]).collect();
            let values: Vec<f32> = order.iter().map(|&k| SHARP * scores[k]).collect();
            let out = &mut done[g.helper.is_none() as usize][1];
            remember(&g.state, &some, &values, g.flags, out);
        }
        if o.full && !asked.is_empty() {
            let afters = |g: &Sketch, order: &[usize]| -> Vec<State> {
                order.iter().map(|&k| g.plans[k].after).filter(|s| !s.is_over()).collect()
            };
            let mut inputs = vec![];
            for (g, order) in asked.iter().zip(&lists) {
                for s in afters(g, order) {
                    let at = inputs.len();
                    inputs.resize(at + INPUT, 0);
                    encode(&s, g.state.to_move(), &mut inputs[at..]);
                }
            }
            let mut said = vec![0u8; 4 * ANSWER * (inputs.len() / INPUT)];
            if !inputs.is_empty() {
                ask.write_all(&((inputs.len() / INPUT) as u32).to_le_bytes())?;
                ask.write_all(&inputs)?;
                ask.flush()?;
                answer.read_exact(&mut said)?;
            }
            let said: Vec<f32> =
                said.as_chunks().0.iter().map(|&b| f32::from_le_bytes(b)).collect();
            let mut said = said.chunks(ANSWER);
            for (g, order) in asked.iter().zip(&lists) {
                let seat = g.state.to_move();
                let some: Vec<Plan> = order.iter().map(|&k| g.plans[k]).collect();
                let own = g.helper.is_none() as usize;
                let mut values = vec![];
                for (&k, p) in order.iter().zip(&some) {
                    let mut grow = 0.0;
                    if !p.after.is_over() {
                        let x = said.next().unwrap();
                        grow = x[0] - (x[1] + x[2] + x[3]) / 3.0;
                        if k == g.chosen {
                            write(&p.after, seat, &judged(x), g.flags, &mut done[own][0]);
                        }
                    }
                    values.push(margin(&p.after, seat) + grow);
                }
                remember(&g.state, &some, &values, g.flags, &mut done[own][1]);
            }
            asked.clear();
        }
        // And what it thinks of the position after the move that was chosen.
        let after = |g: &Sketch| (g.plans[g.chosen].after, g.state.to_move());
        asked.retain(|g| !after(g).0.is_over());
        let mut inputs = vec![0; asked.len() * INPUT];
        for (g, x) in asked.iter().zip(inputs.chunks_mut(INPUT)) {
            let (s, seat) = after(g);
            encode(&s, seat, x);
        }
        let mut said = vec![0u8; 4 * ANSWER * asked.len()];
        if !asked.is_empty() {
            ask.write_all(&(asked.len() as u32).to_le_bytes())?;
            ask.write_all(&inputs)?;
            ask.flush()?;
            answer.read_exact(&mut said)?;
        }
        let said: Vec<f32> = said.as_chunks().0.iter().map(|&b| f32::from_le_bytes(b)).collect();
        for (g, x) in asked.iter().zip(said.chunks(ANSWER)) {
            let (s, seat) = after(g);
            write(&s, seat, &judged(x), g.flags, &mut done[g.helper.is_none() as usize][0]);
        }
        for g in &mut games {
            g.state = g.plans[g.chosen].after;
        }
        if told.elapsed().as_secs() >= 10 {
            let n = next.load(Ordering::Relaxed);
            std::fs::write(dirs[0].join(format!("{prefix}.games")), n.to_string())?;
            told = Instant::now();
        }
        for ((dir, files), done) in dirs.iter().zip(&mut files).zip(&mut done) {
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
}

/// What a network answered about a position, as something to learn.
fn judged(x: &[f32]) -> Lesson {
    let others = (x[1] + x[2] + x[3]) / 3.0;
    Lesson {
        own: x[0],
        others,
        win: Some(x[4]),
        each: Some([x[1], x[2], x[3]]),
        guess: [x[0], others],
        truth: None,
        end: None,
    }
}

/// Plays up to a decision that has a question, or returns false at the end.
fn go_on(o: &Imitate, g: &mut Sketch, t: &mut Thinker) -> bool {
    while !g.state.is_over() {
        if g.opening.is_some_and(|x| x.over(&g.state)) {
            g.opening = None;
        }
        match g.helper {
            Some(k) => {
                let bot = Bot::Net(o.helpers[k].clone(), Settings::default());
                t.think(&bot, &g.state, &mut g.rng);
            }
            None => plans(&g.state, &mut t.plans),
        }
        // Forced moves are not something to ask about: it would prefer others.
        let free = g.opening.and_then(|x| x.allowed(&g.state, &t.plans));
        let forced = free.is_some();
        if let Some(allowed) = free {
            t.plans = allowed.iter().map(|&k| t.plans[k]).collect();
            if g.helper.is_some() {
                t.values = allowed.iter().map(|&k| t.values[k]).collect();
            }
        }
        if t.plans.len() == 1 {
            g.state = t.plans[0].after;
            continue;
        }
        g.asked = !forced && g.rng.below(o.every[g.helper.is_none() as usize]) == 0;
        if g.helper.is_some() {
            g.chosen = t.sample(&mut g.rng, g.temperature, 0.02);
        }
        if g.asked || g.helper.is_none() {
            g.plans.clone_from(&t.plans);
            return true;
        }
        g.state = t.plans[g.chosen].after;
    }
    false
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
    /// Maps the other end knows about, one bit each. For another map than the
    /// original it adapts the network, see `moved` in `big/model.py`.
    told: AtomicU64,
}

/// Where the number of the map goes in the number that starts a question.
const MAP_SHIFT: u32 = 26;

impl Big {
    /// Starts `big/serve.py` with a saved network, and waits until it answers.
    pub fn start(path: &str, helper: Option<Arc<Net>>) -> Result<Big, String> {
        let problem = |e: io::Error| format!("{path}: the big network does not start: {e}");
        if !Path::new(path).exists() {
            return Err(format!("{path}: no such file"));
        }
        let mut serve = Command::new("big/.venv/Scripts/python.exe");
        // With the format of a position, so that both ends agree on it.
        serve.args(["big/serve.py", path, "--layout", &layout(BASE_MAP)]);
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
        Big { helper, ask: Mutex::new(Box::new(ask)), told: AtomicU64::new(1 << BASE_MAP) }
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
        let map = asks[0].0.map_number();
        let input = input_on(map);
        let mut question = vec![0; 4 + open.len() * input];
        question[..4].copy_from_slice(&(open.len() as u32).to_le_bytes());
        for (&k, out) in open.iter().zip(question[4..].chunks_mut(input)) {
            let (s, seat) = asks[k];
            encode(s, seat, out);
        }
        let out = self.answer(map, question, 16 * open.len());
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
        let map = asks[0].0.map_number();
        let out = self.answer(map, look_question(asks, threads), size);
        look_answer(asks, &mut &out[..]).expect("an answer of the right size")
    }

    /// A question about no positions tells what a map looks like.
    fn answer(&self, map: u32, mut question: Vec<u8>, size: usize) -> Vec<u8> {
        let mut ask = self.ask.lock().unwrap();
        assert!((map as usize) < MAPS.len());
        let mark = map << MAP_SHIFT;
        if self.told.fetch_or(1 << map, Ordering::Relaxed) >> map & 1 == 0 {
            let about = layout(map);
            let mut news = mark.to_le_bytes().to_vec();
            news.extend((about.len() as u32).to_le_bytes());
            news.extend(about.as_bytes());
            ask(&news, 4).expect("the big network stopped");
        }
        question[3] |= (mark >> 24) as u8;
        ask(&question, size).expect("the big network stopped")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What must be tried is done once and by the right player, and then the
    /// game is free again. Every kind of game comes up about as often as meant.
    #[test]
    fn new_things_are_tried() {
        let (mut rng, mut t) = (Rng::new(5), Thinker::default());
        let (mut kinds, mut tried, mut asked) = ([0; 4], [0; 4], [0; 4]);
        for _ in 0..600 {
            let cfg = mixed(random_factions(&mut rng), &mut rng);
            kinds[(cfg.extra == Extra::ALL) as usize + 2 * cfg.landscapes as usize] += 1;
            let Some(task) = Try::draw(&cfg, 1.0, &mut rng) else {
                assert!(cfg.extra != Extra::ALL && !cfg.landscapes);
                continue;
            };
            let kind = match task.task {
                Task::Card(_) => 0,
                Task::Town(_) => 1,
                Task::Landscape(_) => 2,
                Task::Grow(_) => 3,
            };
            asked[kind] += 1;
            let mut s = State::new(&cfg, &mut rng);
            while !s.is_over() {
                plans(&s, &mut t.plans);
                if let Some(some) = task.allowed(&s, &t.plans) {
                    assert!(!some.is_empty() && s.to_move() == task.seat);
                    t.plans = some.iter().map(|&k| t.plans[k]).collect();
                    // With the card or the town a choice of the other kind is
                    // all that goes.
                    assert!(kind < 2 || t.plans.iter().all(|p| task.done(&s, p)));
                }
                let plan = t.plans[rng.below(t.plans.len())];
                if task.seat == s.to_move() && task.done(&s, &plan) {
                    tried[kind] += 1;
                    break;
                }
                s = plan.after;
            }
        }
        // None, tiles, landscapes, both.
        for (n, want) in kinds.iter().zip([150, 210, 60, 180]) {
            assert!((*n as i32 - want).abs() < 50, "{kinds:?}");
        }
        assert!(
            tried[0] * 10 > asked[0] * 5 && tried[2] * 10 > asked[2] * 5 && asked[3] > 10,
            "{tried:?} {asked:?}"
        );
    }

    /// Before something that had to be tried nothing is learned from what came
    /// of it: the target is what the network thought.
    #[test]
    fn tries_are_not_blamed_on_earlier_moves() {
        let mut rng = Rng::new(2);
        let start = State::new(&config(random_factions(&mut rng)), &mut rng);
        let mut end = start;
        end.player_mut(0).vp += 40;
        let step =
            |x: f32, cut| Step { guess: Some([[x, 0.25]; 4]), cut, ..Step::new(start, 0, false) };
        let learned = |cut: bool| -> Vec<f32> {
            let steps = [step(7.0, false), step(9.0, false), step(30.0, cut)];
            let (mut out, never) = (vec![], &mut |_: &State| unreachable!());
            teach(&steps, &end, true, 0.0, 1.0, &Taste::default(), never, || true, 0, &mut out);
            let word = |r: &[u8]| i16::from_le_bytes([r[INPUT + 1], r[INPUT + 2]]) as f32 / POINT;
            out.chunks(RECORD).map(word).collect()
        };
        assert_eq!(learned(false), [40.0; 3]);
        assert_eq!(learned(true), [40.0, 9.0]);
    }
}
