//! Builds random boards that could be real ones.
//!
//! The rules come from what the five boards in `MAPS` have in common, and from
//! the user: `flaw` holds them all, and passes those five. A board has rivers
//! or lakes, never both.

use crate::board::*;
use crate::Rng;

/// Land hexes: 77 is 11 of each colour, Fjords has 80.
pub const LAND: std::ops::RangeInclusive<u32> = 77..=80;
/// Sites for a bridge; the real boards have 22 to 33.
pub const BRIDGES: std::ops::RangeInclusive<usize> = 20..=35;
/// At most so many percent of the land hexes have one of their own colour on
/// the other side of a single river hex. Colours at random give 25 to 34.
pub const OWN_NEAR: u32 = 21;

/// The smallest river, and the smallest piece of land between rivers.
const RIVER: u32 = 14;
const PIECE: u32 = 7;
/// More is quicker (0: 20 ms per board, 3: 5, 60: 1.5), but fills boards with
/// short bits of river, which the real ones have less.
const FAILS: u32 = 3;

/// The nine rows from `top` on.
fn whole(top: usize) -> Mask {
    (top..top + MAP_ROWS).fold(0, |m, r| m | ((1 << row_len(r)) - 1) << row_start(r))
}

/// The hexes along the edge of the board.
fn edge(whole: Mask) -> Mask {
    Bits(whole).filter(|&h| (ADJ[h as usize] & whole).count_ones() < 6).fold(0, |m, h| m | 1 << h)
}

/// The connected pieces of `m`.
fn pieces(mut m: Mask) -> Vec<Mask> {
    let mut out = vec![];
    while m != 0 {
        let (mut all, mut last) = (m & m.wrapping_neg(), 0);
        while all != last {
            last = all;
            all |= dilate(all) & m;
        }
        out.push(all);
        m &= !all;
    }
    out
}

fn touching(h: u8, m: Mask) -> u32 {
    (ADJ[h as usize] & m).count_ones()
}

/// Spots where three hexes of `m` touch each other, and how many closed loops
/// it makes besides those.
fn spots_and_loops(m: Mask) -> (u32, u32) {
    let (mut pairs, mut spots) = (0, 0);
    for a in Bits(m) {
        let later = |h: u8| ADJ[h as usize] & m & !((2 << h) - 1);
        for b in Bits(later(a)) {
            pairs += 1;
            spots += (later(b) & ADJ[a as usize]).count_ones();
        }
    }
    (spots, pairs + pieces(m).len() as u32 - m.count_ones() - spots)
}

/// Whether the water of a board is lakes, going by the number of pieces.
pub fn has_lakes(river: Mask) -> bool {
    pieces(river).len() > 2
}

/// How many land hexes have one of their own colour across a single river hex.
pub fn own_near(river: Mask, start: &[Mask; 7]) -> u32 {
    let near = |c: &Mask| Bits(*c).filter(|&h| across(h, river) & c != 0).count() as u32;
    start.iter().map(near).sum()
}

fn across(h: u8, river: Mask) -> Mask {
    dilate(ADJ[h as usize] & river) & !(1 << h)
}

/// The first rule that the water breaks. The quick ones come first, as most
/// attempts at a river end here.
fn water_flaw(whole: Mask, river: Mask) -> Option<&'static str> {
    let (land, edge) = (whole & !river, edge(whole));
    let need = |ok: bool, flaw| if ok { None } else { Some(flaw) };
    need(LAND.contains(&land.count_ones()), "not 77 to 80 land hexes")
        .or_else(|| need(land & !dilate(land) == 0, "a land hex on its own"))
        .or_else(|| {
            let fits = Bits(river).all(|h| (1..=4).contains(&touching(h, river)));
            need(fits, "a blob or a dot of water")
        })
        .or_else(|| need(spots_and_loops(river).0 <= 4, "too many wide spots"))
        .or_else(|| {
            let (waters, lands) = (pieces(river), pieces(land));
            let loops = spots_and_loops(river).1;
            if waters.len() > 2 {
                let sizes = waters.iter().all(|w| (3..=9).contains(&w.count_ones()));
                return need((5..=8).contains(&waters.len()), "not 5 to 8 lakes")
                    .or(need(sizes, "a lake not of 3 to 9"))
                    .or(need(lands.len() == 1, "land in pieces between lakes"))
                    .or(need(loops == 0, "a lake with an island"));
            }
            let long = waters.iter().all(|w| w.count_ones() >= RIVER);
            let ends = Bits(river & !edge).all(|h| touching(h, river) > 1);
            let mouths: Vec<_> = waters.iter().map(|w| pieces(w & edge)).collect();
            let short = mouths.iter().flatten().all(|m| m.count_ones() <= 2);
            need(long, "a river shorter than 14")
                .or(need(lands.iter().all(|l| l.count_ones() >= PIECE), "a piece of land under 7"))
                .or(need(ends, "a river that ends inland"))
                .or(need(mouths.iter().all(|m| m.len() >= 3), "a river with under 3 mouths"))
                .or(need(short, "a river along the edge"))
                .or(need(loops <= 1, "a river with more than one loop"))
        })
}

/// The first rule that a board breaks; none for the real ones.
pub fn flaw(m: &Map) -> Option<&'static str> {
    let need = |ok: bool, flaw| if ok { None } else { Some(flaw) };
    let all = m.land | m.river == whole(m.top) && m.land & m.river == 0;
    let counts = m.start.iter().all(|c| (11..=12).contains(&c.count_ones()));
    let near = own_near(m.river, &m.start) * 100 <= OWN_NEAR * m.land.count_ones();
    need(all, "not the whole board")
        .or_else(|| water_flaw(whole(m.top), m.river))
        .or(need(BRIDGES.contains(&m.bridges().len()), "not 20 to 35 bridges"))
        .or(need(counts, "not 11 or 12 of a colour"))
        .or(need(m.start.iter().all(|&c| dilate(c) & c == 0), "equal neighbours"))
        .or(need(near, "too much of one colour close together"))
}

fn pick(m: Mask, rng: &mut Rng) -> Option<u8> {
    (m != 0).then(|| Bits(m).nth(rng.below(m.count_ones() as usize)).unwrap())
}

/// Mostly a hex that leaves the water one hex wide, sometimes one that makes a
/// wide spot. `water` is all there is, `last` what the new hex must touch.
fn next(last: Mask, water: Mask, free: Mask, rng: &mut Rng) -> Option<u8> {
    let (mut thin, mut wide): (Mask, Mask) = (0, 0);
    for h in Bits(dilate(last) & free & !water) {
        match touching(h, water) {
            1 => thin |= 1 << h,
            2 => wide |= 1 << h,
            _ => {}
        }
    }
    if rng.below(12) == 0 && wide != 0 {
        thin = wide;
    }
    pick(thin, rng)
}

/// One or two rivers: walks from the edge that go on to the edge or into the
/// water that is there already. Now and then one goes from water to water. A
/// walk that breaks a rule is tried again, `FAILS` times per board.
fn rivers(whole: Mask, edge: Mask, size: u32, rng: &mut Rng) -> Option<Mask> {
    let (mut water, mut failed): (Mask, u32) = (0, 0);
    while water.count_ones() < size {
        if failed > FAILS {
            return None;
        }
        // Until it turns out to fit.
        failed += 1;
        let Some(walk) = river(whole, edge, water, size, rng) else { continue };
        // Whatever is wrong here does not get right by adding more water.
        let (new, land) = (water | walk, whole & !(water | walk));
        let waters = pieces(new);
        let short: u32 = waters.iter().map(|w| RIVER.saturating_sub(w.count_ones())).sum();
        if waters.len() <= 2
            && new.count_ones() + short <= size
            && pieces(land).iter().all(|l| l.count_ones() >= PIECE)
            && Bits(new).all(|h| touching(h, new) <= 4)
            && spots_and_loops(new).0 <= 4
        {
            water = new;
            failed -= 1;
        }
    }
    Some(water)
}

/// One walk, if there is room for it.
fn river(whole: Mask, edge: Mask, water: Mask, size: u32, rng: &mut Rng) -> Option<Mask> {
    let inner = water != 0 && rng.below(6) == 0;
    let from = if inner { dilate(water) & !edge } else { edge & !dilate(water) };
    let mut h = pick(from & whole & !water, rng)?;
    let mut walk: Mask = 1 << h;
    loop {
        let old = if walk.count_ones() < 3 && inner { 0 } else { water };
        let reached = dilate(1 << h) & old;
        if walk.count_ones() > 1 && (reached != 0 || edge >> h & 1 == 1) {
            return Some(walk);
        }
        // Along the walk itself; what it does to the old water is judged later.
        h = next(1 << h, walk, whole & !water, rng)?;
        walk |= 1 << h;
        if water.count_ones() + walk.count_ones() > size {
            return None;
        }
    }
}

/// Five to eight lakes, long and thin.
fn lakes(whole: Mask, size: u32, rng: &mut Rng) -> Option<Mask> {
    let sizes: Vec<usize> = (0..5 + rng.below(4)).map(|_| 3 + rng.below(7)).collect();
    if sizes.iter().sum::<usize>() != size as usize {
        return None;
    }
    let mut water: Mask = 0;
    for size in sizes {
        let free = whole & !water & !dilate(water);
        let mut h = pick(free, rng)?;
        let mut lake: Mask = 1 << h;
        for _ in 1..size {
            let from = if rng.below(4) == 0 { lake } else { 1 << h };
            h = next(from, lake, free, rng).or_else(|| next(lake, lake, free, rng))?;
            lake |= 1 << h;
        }
        water |= lake;
    }
    Some(water)
}

/// Colours at random, then swapped until no equal ones touch and few lie
/// across a single river hex; how few differs per board, as on the real ones.
fn colours(land: Mask, river: Mask, rng: &mut Rng) -> Option<[Mask; 7]> {
    let hexes: Vec<u8> = Bits(land).collect();
    let mut extra = [0, 1, 2, 3, 4, 5, 6];
    rng.shuffle(&mut extra);
    let mut bag: Vec<usize> = (0..77).map(|k| k % 7).collect();
    bag.extend(&extra[..hexes.len() - 77]);
    rng.shuffle(&mut bag);
    let mut start = [0; 7];
    hexes.iter().zip(&bag).for_each(|(&h, &c)| start[c] |= 1 << h);
    let most = hexes.len() as u32 * (5 + rng.below(OWN_NEAR as usize - 4) as u32) / 100;
    let cost = |s: &[Mask; 7]| {
        let equal: u32 = s.iter().map(|&c| (dilate(c) & c).count_ones()).sum();
        100 * equal + own_near(river, s).saturating_sub(most)
    };
    let mut now = cost(&start);
    for _ in 0..20_000 {
        if now == 0 {
            return Some(start);
        }
        let (i, j) = (rng.below(bag.len()), rng.below(bag.len()));
        let mut new = start;
        let both: Mask = 1 << hexes[i] | 1 << hexes[j];
        if bag[i] == bag[j] {
            continue;
        }
        new[bag[i]] ^= both;
        new[bag[j]] ^= both;
        let then = cost(&new);
        if then <= now {
            (start, now) = (new, then);
            bag.swap(i, j);
        }
    }
    None
}

/// A random board. One in four has lakes, the others rivers.
pub fn random_map(rng: &mut Rng) -> Map {
    let wet = rng.below(4) == 0;
    let top = rng.below(2);
    let whole = whole(top);
    let edge = edge(whole);
    let size = whole.count_ones() - LAND.start() - rng.below(4) as u32;
    loop {
        let water = if wet { lakes(whole, size, rng) } else { rivers(whole, edge, size, rng) };
        let Some(river) = water else { continue };
        if has_lakes(river) != wet || water_flaw(whole, river).is_some() {
            continue;
        }
        // Before the colours, as those take longer.
        let mut land = [0; 7];
        land[0] = whole & !river;
        if !BRIDGES.contains(&Map::of("", "", top, river, land).bridges().len()) {
            continue;
        }
        if let Some(start) = colours(whole & !river, river, rng) {
            let map = Map::of("random", "Random", top, river, start);
            if flaw(&map).is_none() {
                return map;
            }
        }
    }
}
