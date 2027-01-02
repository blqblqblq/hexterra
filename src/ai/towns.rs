//! What a network gets to know about towns, which it would have to work out from who
//! is connected to whom: how strong every group of buildings is, and who can found a
//! town, or let the one with the Swarmlings' landscape grow, with one more action.

use crate::board::*;
use crate::data::*;
use crate::*;

/// Per player, after one byte per land hex: power and buildings of the strongest town
/// and power of the next one; the power a town needs; power of the group with the
/// Swarmlings' landscape and what it lacks for its next tile (0 for none); whether a
/// town can be founded by one more dwelling, one that needs no spade, a bridge, an
/// upgrade or the Mermaids' river; whether that group can grow by a dwelling, a bridge
/// or an upgrade; how many town tiles come at once with the special landscape, if it can be
/// placed, and whether one of those is for the Swarmlings' group. Costs do not count.
pub const TOWN_PLAYER: usize = 16;

/// Power up to 31, and 32 times the number of buildings up to 7.
fn pack(power: u32, buildings: u32) -> u8 {
    (power.min(31) + 32 * buildings.min(7)) as u8
}

/// Whether the group around `seed` founds a town, and whether the landscape's tile
/// comes, if it had `more` power and `count` more buildings to count.
fn brings(s: &State, i: usize, seed: Mask, more: u32, count: u32, have: u32) -> [bool; 2] {
    let (c, p) = (s.cluster(i, seed), &s.seats[i]);
    let (power, need) = (p.power_value(c) + more, p.town_threshold());
    let sanctuary = (p.has_sanctuary() && c >> p.sanctuary & 1 == 1) as u32;
    let old = c & p.towned != 0;
    let new = !old && c.count_ones() + sanctuary + count >= 4 && power >= need && s.towns_remain();
    let ground = s.landscapes && p.faction == SWARMLINGS && c & p.landscape_mask() != 0;
    [new, ground && (old || new) && (power / need).min(4) > have.max(1)]
}

/// The `TOWN_PLAYER` inputs of the player in seat `i`.
pub fn of_player(s: &State, i: usize) -> [u8; TOWN_PLAYER] {
    let (mut to, p) = ([0; TOWN_PLAYER], s.seats[i]);
    if p.faction == NONE {
        return to;
    }
    let (need, have, land) = (p.town_threshold(), s.ground_tiles(i) as u32, s.map().land);
    let (mut left, mut towns) = (p.all, [(0, 0); 2]);
    // By a dwelling, one on the own colour, a bridge, an upgrade, the river; and by a
    // dwelling, a bridge, an upgrade.
    let (mut founds, mut grows) = ([false; 5], [false; 3]);
    while left != 0 {
        let c = s.cluster(i, left.isolate_lowest_one());
        left &= !c;
        let (power, old) = (p.power_value(c), c & p.towned != 0);
        if old && power > towns[1].0 {
            towns[1] = (power, c.count_ones());
            if power > towns[0].0 {
                towns.swap(0, 1);
            }
        }
        if p.faction == SWARMLINGS && c & p.landscape_mask() != 0 {
            let next = (have + 1).max(if old { 2 } else { 1 });
            to[4] = power as u8;
            to[5] = if next > 4 { 0 } else { (next * need).saturating_sub(power) as u8 };
        }
        // An upgrade brings at most 1 power, and a sanctuary counts as two buildings.
        let sanctuary = c & p.temples != 0 && !p.has_sanctuary();
        let strong = c & p.trading != 0 && !p.has_stronghold();
        if sanctuary || strong || c & p.dwellings() != 0 {
            let [a, b] = brings(s, i, c, 1, sanctuary as u32, have);
            (founds[3], grows[2]) = (founds[3] | a, grows[2] | b);
        }
    }
    (to[0], to[1], to[2], to[3]) =
        (towns[0].0 as u8, towns[0].1 as u8, towns[1].0 as u8, need as u8);
    // A copy to try things on.
    let mut t = *s;
    let (home, free) = (s.land[p.def().color as usize], p.reach() & !s.occupied & land);
    for h in Bits(free) {
        t.seats[i].all = p.all | 1 << h;
        let [a, b] = brings(&t, i, 1 << h, 0, 0, have);
        (founds[0], grows[0]) = (founds[0] | a, grows[0] | b);
        founds[1] |= a && home >> h & 1 == 1;
    }
    if s.landscape_open(i) {
        for h in Bits(free & !home) {
            (t.seats[i].all, t.seats[i].landscape) = (p.all | 1 << h, h);
            let [new, _] = brings(&t, i, 1 << h, 0, 0, 0);
            let (c, have) = (t.cluster(i, 1 << h), t.ground_tiles(i) as u32);
            let mut more = 0;
            if p.faction == SWARMLINGS && (new || c & p.towned != 0) {
                let most = (t.seats[i].power_value(c) / need).min(4);
                more = most.saturating_sub(have + new as u32);
            }
            to[14] = to[14].max((new as u32 + more) as u8);
            to[15] |= (more > 0) as u8;
        }
        t.seats[i].landscape = NONE;
    }
    t.seats[i].all = p.all;
    let n = p.bridge_count as usize;
    if n < p.bridges.len() {
        let taken = s.bridges_taken();
        t.seats[i].bridge_count += 1;
        for (b, &(u, v)) in s.map().bridges().iter().enumerate() {
            if p.all >> u & p.all >> v & 1 == 1 && taken >> b & 1 == 0 {
                t.seats[i].bridges[n] = b as u8;
                let [x, y] = brings(&t, i, 1 << u, 0, 0, have);
                (founds[2], grows[1]) = (founds[2] | x, grows[1] | y);
            }
        }
    }
    founds[4] = s.river_sites(i) != 0;
    to[6..11].copy_from_slice(&founds.map(|x| x as u8));
    to[11..14].copy_from_slice(&grows.map(|x| x as u8));
    to
}

/// The inputs: for every land hex what the group there is (empty hexes: what it would
/// be with a dwelling of the player in `seat`, if they can reach it), then
/// `TOWN_PLAYER` for every player. `index` is where a hex goes in `hexes`.
pub(super) fn write_towns(
    s: &State,
    seat: usize,
    index: impl Fn(u8) -> usize,
    hexes: &mut [u8],
    each: &mut [u8],
) {
    hexes.fill(0);
    let land = s.map().land;
    for (k, to) in each.chunks_mut(TOWN_PLAYER).enumerate() {
        let i = (seat + k) % 4;
        let p = &s.seats[i];
        to.copy_from_slice(&of_player(s, i));
        let mut left = p.all;
        while left != 0 {
            let c = s.cluster(i, left.isolate_lowest_one());
            left &= !c;
            let what = pack(p.power_value(c), c.count_ones());
            Bits(c & land).for_each(|h| hexes[index(h)] = what);
        }
    }
    let (mut t, p) = (*s, &s.seats[seat]);
    if p.faction != NONE {
        for h in Bits(p.reach() & !s.occupied & land) {
            t.seats[seat].all = p.all | 1 << h;
            let c = t.cluster(seat, 1 << h);
            hexes[index(h)] = pack(t.seats[seat].power_value(c), c.count_ones());
        }
    }
}

/// Whether the Swarmlings in `seat` can get a tile for the town with their landscape.
pub(super) fn can_grow(s: &State, seat: usize) -> bool {
    let x = of_player(s, seat);
    x[11..14].iter().any(|&x| x > 0) || x[15] > 0
}
