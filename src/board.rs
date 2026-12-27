//! Hex board as 128-bit masks.
//!
//! 9 rows alternate 13 and 12 hexes, numbered consecutively (113 in total).
//! With that numbering every neighbour sits at an offset of 1, 12 or 13, so
//! "all neighbours of a set" is six shifts, whatever the size of the set.

pub type Mask = u128;
pub const HEXES: usize = 113;
pub const ROWS: usize = 9;
pub const ALL: Mask = (1 << HEXES) - 1;

/// Terrain colours in terraforming-wheel order.
pub const YELLOW: u8 = 0;
pub const BROWN: u8 = 1;
pub const BLACK: u8 = 2;
pub const BLUE: u8 = 3;
pub const GREEN: u8 = 4;
pub const GRAY: u8 = 5;
pub const RED: u8 = 6;
pub const COLOR_NAMES: [&str; 7] = ["yellow", "brown", "black", "blue", "green", "gray", "red"];

/// y=yellow n=brown k=black b=blue g=green s=gray r=red .=river
const LAYOUT: [&[u8]; ROWS] = [
    b"nsgbyrnkrgbrk",
    b"y..nk..yk..y",
    b"..k.s.g.g.s..",
    b"gby..rb.r.rn",
    b"knrbknsy..gkb",
    b"sg..yg...nsn",
    b"...s.r.g.ykby",
    b"ybn...bk.sns",
    b"rksbrgyns.bgr",
];

pub const fn row_len(r: usize) -> usize {
    13 - r % 2
}
pub const fn row_start(r: usize) -> usize {
    25 * (r / 2) + 13 * (r % 2)
}
pub const fn hex_at(row: usize, col: usize) -> u8 {
    (row_start(row) + col) as u8
}
/// (row, column), both from 0.
pub const fn row_col(h: u8) -> (usize, usize) {
    let (k, m) = (h as usize / 25, h as usize % 25);
    if m < 13 {
        (2 * k, m)
    } else {
        (2 * k + 1, m - 13)
    }
}

const fn edge_masks() -> (Mask, Mask, Mask, Mask) {
    let (mut first, mut last, mut even_first, mut even_last) = (0, 0, 0, 0);
    let mut r = 0;
    while r < ROWS {
        let f = 1u128 << row_start(r);
        let l = 1u128 << (row_start(r) + row_len(r) - 1);
        first |= f;
        last |= l;
        if r % 2 == 0 {
            even_first |= f;
            even_last |= l;
        }
        r += 1;
    }
    (first, last, even_first, even_last)
}
const EDGES: (Mask, Mask, Mask, Mask) = edge_masks();
const NOT_FIRST: Mask = !EDGES.0;
const NOT_LAST: Mask = !EDGES.1;
const NOT_EVEN_FIRST: Mask = !EDGES.2;
const NOT_EVEN_LAST: Mask = !EDGES.3;

/// Union of the neighbours of every hex in `m` (may include hexes of `m`).
#[inline(always)]
pub const fn dilate(m: Mask) -> Mask {
    let nf = m & NOT_EVEN_FIRST;
    let nl = m & NOT_EVEN_LAST;
    (((m & NOT_LAST) << 1)
        | ((m & NOT_FIRST) >> 1)
        | (nf << 12)
        | (nl << 13)
        | (nl >> 12)
        | (nf >> 13))
        & ALL
}

const fn adjacency() -> [Mask; HEXES] {
    let mut a = [0; HEXES];
    let mut h = 0;
    while h < HEXES {
        a[h] = dilate(1 << h);
        h += 1;
    }
    a
}
pub static ADJ: [Mask; HEXES] = adjacency();

const fn letter_mask(letter: u8) -> Mask {
    let mut m = 0;
    let mut r = 0;
    while r < ROWS {
        let mut c = 0;
        while c < row_len(r) {
            if LAYOUT[r][c] == letter {
                m |= 1u128 << (row_start(r) + c);
            }
            c += 1;
        }
        r += 1;
    }
    m
}
pub const RIVER: Mask = letter_mask(b'.');
pub const LAND: Mask = ALL & !RIVER;
/// Starting terrain, one mask per colour.
pub const START_LAND: [Mask; 7] = [
    letter_mask(b'y'),
    letter_mask(b'n'),
    letter_mask(b'k'),
    letter_mask(b'b'),
    letter_mask(b'g'),
    letter_mask(b's'),
    letter_mask(b'r'),
];

/// Spades needed between two colours on the wheel.
#[inline(always)]
pub const fn wheel_distance(a: u8, b: u8) -> u8 {
    let d = a.abs_diff(b);
    if d > 3 {
        7 - d
    } else {
        d
    }
}

/// A bridge joins two land hexes two steps apart with only river between them.
/// For a vertical bridge at the board's edge one side may be off the board.
const fn find_bridges() -> ([(u8, u8); 128], usize) {
    let mut out = [(0, 0); 128];
    let mut n = 0;
    let mut u = 0;
    while u < HEXES {
        let (r, c) = row_col(u as u8);
        // Candidates below `u`: straight down, down-right, down-left.
        let (right, left) =
            if r % 2 == 0 { (c + 1, c as isize - 2) } else { (c + 2, c as isize - 1) };
        let cands =
            [(r + 2, c as isize, false), (r + 1, right as isize, true), (r + 1, left, true)];
        let mut i = 0;
        while i < 3 {
            let (vr, vc, diagonal) = cands[i];
            if vr < ROWS && vc >= 0 && (vc as usize) < row_len(vr) {
                let v = hex_at(vr, vc as usize);
                let common = dilate(1 << u) & dilate(1 << v);
                let ok = common != 0
                    && common & LAND == 0
                    && (!diagonal || common.count_ones() == 2)
                    && LAND >> u & 1 == 1
                    && LAND >> v & 1 == 1;
                if ok {
                    out[n] = (u as u8, v);
                    n += 1;
                }
            }
            i += 1;
        }
        u += 1;
    }
    (out, n)
}
const FOUND: ([(u8, u8); 128], usize) = find_bridges();
pub const BRIDGE_COUNT: usize = FOUND.1;
/// Every legal bridge site, as (lower hex, higher hex).
pub static BRIDGES: [(u8, u8); BRIDGE_COUNT] = {
    let mut b = [(0, 0); BRIDGE_COUNT];
    let mut i = 0;
    while i < BRIDGE_COUNT {
        b[i] = FOUND.0[i];
        i += 1;
    }
    b
};

/// Iterates over the hexes in a mask.
#[derive(Clone, Copy)]
pub struct Bits(pub Mask);
impl Iterator for Bits {
    type Item = u8;
    #[inline(always)]
    fn next(&mut self) -> Option<u8> {
        if self.0 == 0 {
            return None;
        }
        let h = self.0.trailing_zeros() as u8;
        self.0 &= self.0 - 1;
        Some(h)
    }
}

/// "E7": row letter, then column counted from 1, rivers included.
pub fn hex_name(h: u8) -> String {
    let (r, c) = row_col(h);
    format!("{}{}", (b'A' + r as u8) as char, c + 1)
}
