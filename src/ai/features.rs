//! Turns a position into network inputs, always seen from one player's seat.
//!
//! Sparse inputs mark what stands on each hex. Terrain is given as spades
//! needed for that player's home colour, so all factions share one view.
//! Dense inputs describe the four players and the shared supplies.

use super::greedy::best_group;
use crate::board::*;
use crate::data::*;
use crate::*;

const PER_HEX: usize = 12;
/// Hexes from the first row of the map on. For another map than the original
/// the small networks have learned nothing about them.
const ON_MAP: usize = 113;
pub const SPARSE: usize = ON_MAP * PER_HEX;
pub const PER_PLAYER: usize = 87;
pub const SHARED: usize = 88;
pub const DENSE: usize = 4 * PER_PLAYER + SHARED;
pub const INPUTS: usize = SPARSE + DENSE;

#[derive(Clone)]
pub struct Features {
    pub sparse: [u16; 96],
    pub n_sparse: usize,
    pub dense: [f32; DENSE],
}
impl Default for Features {
    fn default() -> Self {
        Features { sparse: [0; 96], n_sparse: 0, dense: [0.0; DENSE] }
    }
}

/// With `RAW`, counts are written as they are instead of scaled to about 1.
struct Writer<'a, const RAW: bool> {
    out: &'a mut [f32; DENSE],
    at: usize,
}
impl<const RAW: bool> Writer<'_, RAW> {
    #[inline(always)]
    fn put(&mut self, x: f32) {
        self.out[self.at] = x;
        self.at += 1;
    }
    #[inline(always)]
    fn num(&mut self, x: impl Into<f32>, scale: f32) {
        self.put(if RAW { x.into() } else { x.into() * scale });
    }
    #[inline(always)]
    fn flag(&mut self, b: bool) {
        self.put(b as u8 as f32);
    }
    #[inline(always)]
    fn bits(&mut self, m: u32, n: usize) {
        (0..n).for_each(|k| self.flag(m >> k & 1 == 1));
    }
}

/// What a player must give up right now does not show in the resources, so
/// decisions that are still open are inputs too.
#[derive(Default, Clone, Copy)]
struct Open {
    leech: u8,
    spades: u8,
    favors: u8,
    towns: u8,
}

pub fn extract(s: &State, seat: usize, f: &mut Features) {
    hexes(s, seat, f);
    fill::<false>(s, seat, &mut f.dense);
}

/// The dense inputs as whole numbers, for the big network.
pub fn raw_dense(s: &State, seat: usize, out: &mut [f32; DENSE]) {
    fill::<true>(s, seat, out);
}

fn fill<const RAW: bool>(s: &State, seat: usize, out: &mut [f32; DENSE]) {
    debug_assert_eq!(s.players().len(), 4);
    let mut open = [Open::default(); 4];
    for p in &s.stack[..s.depth as usize] {
        let o = &mut open[p.player() as usize];
        match *p {
            Pending::Leech { player, amount, .. } => {
                o.leech += s.leech_gain(player as usize, amount)
            }
            Pending::Spades { count, .. } => o.spades += count,
            Pending::Favor { .. } => o.favors += 1,
            Pending::Town { .. } | Pending::Growth { .. } => o.towns += 1,
            _ => {}
        }
    }
    let finals = s.final_scores();
    let to_move = s.to_move();
    let mut w = Writer::<RAW> { out, at: 0 };
    for k in 0..4 {
        let q = (seat + k) % 4;
        player(s, q, &open[q], &finals[q], q == to_move, &mut w);
        debug_assert_eq!(w.at, (k + 1) * PER_PLAYER);
    }
    shared(s, seat, &mut w);
    debug_assert_eq!(w.at, DENSE);
}

fn hexes(s: &State, seat: usize, f: &mut Features) {
    let me = &s.players()[seat];
    f.n_sparse = 0;
    let first = row_start(s.map().top);
    let mut add = |m: Mask, plane: usize| {
        for h in Bits(m) {
            f.sparse[f.n_sparse] = ((h as usize - first) * PER_HEX + plane) as u16;
            f.n_sparse += 1;
        }
    };
    // Special landscapes look like dwellings; networks know nothing closer.
    let huts = |p: &Player| p.dwellings() | p.landscape_mask() & p.map().land;
    add(huts(me), 0);
    add(me.trading, 1);
    add(me.temples, 2);
    if me.has_stronghold() {
        add(1 << me.stronghold, 3);
    }
    if me.has_sanctuary() {
        add(1 << me.sanctuary, 4);
    }
    let (mut small, mut medium, mut big) = (0, 0, 0);
    for (i, q) in s.players().iter().enumerate() {
        if i != seat {
            small |= huts(q);
            medium |= q.trading | q.temples;
            big |= q.big_mask();
        }
    }
    add(small, 5);
    add(medium, 6);
    add(big, 7);
    if me.faction == NONE {
        return;
    }
    for c in 0..7 {
        let d = wheel_distance(c, me.def().color);
        add(s.land[c as usize] & !s.occupied, 8 + d as usize);
    }
}

/// Which of the extra tiles are held or left is no input here or in `shared`,
/// as networks were trained without them; see `NEWS_PLAYER` in `big.rs`.
fn player<const RAW: bool>(
    s: &State,
    i: usize,
    open: &Open,
    last: &FinalScore,
    moving: bool,
    w: &mut Writer<RAW>,
) {
    let p = &s.players()[i];
    let end = w.at + PER_PLAYER;
    if p.faction == NONE {
        while w.at < end {
            w.put(0.0);
        }
        return;
    }
    (0..FACTION_COUNT).for_each(|f| w.flag(p.faction as usize == f)); // 14
    w.num(p.vp, 0.01);
    w.num(p.coins, 0.05);
    w.num(p.workers, 0.1);
    w.num(p.priests, 0.2);
    w.num(p.priests_out, 0.2);
    p.bowls.iter().for_each(|&b| w.num(b, 1.0 / 12.0)); // 22
    w.num(p.ship, 0.3);
    w.num(p.shipping(), 0.3);
    w.num(p.dig, 0.5);
    p.cults.iter().for_each(|&c| w.num(c, 0.1)); // 29
    w.num(p.keys, 0.4);
    w.num(p.free_keys(), 0.5);
    let dwellings = p.dwellings().count_ones() as u8;
    w.num(dwellings, 0.125);
    w.flag(dwellings == 8);
    w.num(p.trading.count_ones() as u8, 0.25);
    w.num(p.temples.count_ones() as u8, 0.33);
    w.flag(p.has_stronghold());
    w.flag(p.has_sanctuary()); // 37
    w.bits(p.favors as u32, FAVOR_COUNT); // 49
    (0..BASE_BONUS).for_each(|b| w.flag(p.bonus as usize == b)); // 58
                                                                 // The big network also gets to know in which order: 2 for the first.
    match s.passed_after(i) {
        Some(k) if RAW && p.passed => w.put(2.0 + k as f32),
        _ => w.flag(p.passed),
    }
    w.bits(p.used as u32, 3); // 62
    let inc = p.income();
    w.num(inc.coins, 0.05);
    w.num(inc.workers, 0.1);
    w.num(inc.priests, 0.25);
    w.num(inc.power, 0.08); // 66
    w.num(last.network_size as u8, 0.07);
    w.num(last.network, 1.0 / 18.0);
    w.num(last.cults.iter().sum::<i16>(), 0.05); // 69
    let free = p.reach() & !s.occupied;
    let mut near = [0u8; 4];
    for c in 0..7 {
        let d = wheel_distance(c, p.def().color) as usize;
        near[d] += (free & s.land[c as usize]).count_ones() as u8;
    }
    near.iter().for_each(|&k| w.num(k, 0.1)); // 73
    let (count, power) = best_group(s, i);
    w.num(count as u8, 0.25);
    w.num(power as u8, 1.0 / 7.0);
    w.num(p.bridge_count, 0.33);
    w.num(p.pass_vp(), 0.1); // 77
    w.num(open.leech, 0.2);
    w.num(open.spades, 0.33);
    w.num(open.favors, 1.0);
    w.num(open.towns, 1.0); // 81
    w.flag(moving);
    let at = s.order[..4].iter().position(|&o| o as usize == i).unwrap_or(0);
    (0..4).for_each(|k| w.flag(at == k)); // 86
    w.flag(p.towned != 0 && best_group(s, i).0 == 0);
}

fn shared<const RAW: bool>(s: &State, seat: usize, w: &mut Writer<RAW>) {
    (0..=ROUNDS).for_each(|r| w.flag(s.round == r)); // 7
                                                     // Tiles: this round's, the next one's, and any later.
    let round = s.round.max(1) as usize - 1;
    let tile = |r: usize| s.scoring.get(r).map_or(0, |&t| 1u32 << t);
    w.bits(tile(round), 8);
    w.bits(tile(round + 1), 8);
    w.bits((round + 2..6).fold(0, |m, r| m | tile(r)), 8); // 31
    w.bits(s.bonus_free as u32, BASE_BONUS);
    s.bonus_coins[..BASE_BONUS].iter().for_each(|&c| w.num(c, 0.2)); // 49
    w.bits(s.power_used as u32, 6); // 55
    s.cult_spaces.iter().for_each(|[a, b]| {
        w.num(*a, 1.0);
        w.num(*b, 0.33);
    }); // 63
    s.favors_left.iter().for_each(|&k| w.num(k, 0.33)); // 75
    s.towns_left[..BASE_TOWNS].iter().for_each(|&k| w.num(k, 0.5)); // 80
    w.num(s.n_passed, 0.25);
    w.num(s.actions_left, 0.5);
    w.flag(s.phase == Phase::Placement);
    w.flag(s.phase == Phase::BonusCards);
    w.flag(s.phase == Phase::CultSpades); // 85
    let p = &s.players()[seat];
    // Rounds in which this player's cults still pay out.
    let (mut now, mut later) = (0u8, 0u8);
    for r in round..5 {
        let t = &SCORING[s.scoring[r] as usize];
        let gain = p.rewards(t);
        if r == round {
            now = gain;
        } else {
            later += gain;
        }
    }
    w.num(now, 0.2);
    w.num(later, 0.1);
    w.num(s.occupied.count_ones() as u8, 0.02); // 88
}
