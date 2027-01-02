//! Hex board as 128-bit masks.
//!
//! 10 rows alternate 13 and 12 hexes, numbered consecutively (125 in total); a
//! map takes up 9 of them.
//! With that numbering every neighbour sits at an offset of 1, 12 or 13, so
//! "all neighbours of a set" is six shifts, whatever the size of the set.

pub type Mask = u128;
pub const HEXES: usize = 125;
pub const ROWS: usize = 10;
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

/// The grid has room for maps whose first row has 13 hexes and for those that
/// start with 12: the latter leave out row 0, the former the last one. Hexes
/// that are not on a map are neither land nor river.
pub const MAP_ROWS: usize = 9;

/// One map to play on.
pub struct Map {
    /// Its place in `MAPS`, or for a random board that in the file it came from,
    /// counted on from there.
    pub number: u32,
    /// For options and saved games, and for people.
    pub key: &'static str,
    pub name: &'static str,
    /// Its first row in the grid: 0, or 1 if that has 12 hexes.
    pub top: usize,
    pub river: Mask,
    pub land: Mask,
    /// Starting terrain, one mask per colour.
    pub start: [Mask; 7],
    ends: [(u8, u8); 255],
    link_count: usize,
    site_count: usize,
}

impl Map {
    /// y=yellow n=brown k=black b=blue g=green s=gray r=red .=river
    const fn new(
        number: u32,
        key: &'static str,
        name: &'static str,
        rows: [&[u8]; MAP_ROWS],
    ) -> Map {
        let top = 13 - rows[0].len();
        let river = letter_mask(&rows, top, b'.');
        let start = [
            letter_mask(&rows, top, b'y'),
            letter_mask(&rows, top, b'n'),
            letter_mask(&rows, top, b'k'),
            letter_mask(&rows, top, b'b'),
            letter_mask(&rows, top, b'g'),
            letter_mask(&rows, top, b's'),
            letter_mask(&rows, top, b'r'),
        ];
        let mut map = Map::of(key, name, top, river, start);
        map.number = number;
        map
    }

    /// From masks instead of letters; `river` and `start` fill nine rows.
    pub(crate) const fn of(
        key: &'static str,
        name: &'static str,
        top: usize,
        river: Mask,
        start: [Mask; 7],
    ) -> Map {
        let (mut land, mut c) = (0, 0);
        while c < 7 {
            land |= start[c];
            c += 1;
        }
        let site_count = find_bridges(land, river).1;
        let (ends, link_count) = find_links(land, river);
        Map { number: BASE_MAP, key, name, top, river, land, start, ends, link_count, site_count }
    }
    /// Every legal bridge site, as (lower hex, higher hex).
    #[inline(always)]
    pub fn bridges(&self) -> &[(u8, u8)] {
        &self.ends[..self.site_count]
    }
    /// The ends of every bridge by its number: `bridges`, then the land bridges.
    #[inline(always)]
    pub fn links(&self) -> &[(u8, u8)] {
        &self.ends[..self.link_count]
    }
    /// "E7", the seventh land hex of row E, as Board Game Arena and
    /// terra.snellman.net have it. "R~B3" is the third river hex of row B.
    pub fn hex_name(&self, h: u8) -> String {
        let (r, _) = row_col(h);
        let (kind, river) = match self.river >> h & 1 == 1 {
            true => (self.river, "R~"),
            false => (self.land, ""),
        };
        // This hex counts too, whatever it is.
        let nth =
            1 + (kind >> row_start(r) & ((1 << (h as usize - row_start(r))) - 1)).count_ones();
        format!("{river}{}{nth}", (b'A' + (r - self.top) as u8) as char)
    }
    /// The hex that `hex_name` calls so.
    pub fn hex_named(&self, name: &str) -> Option<u8> {
        let (kind, name) = match name.strip_prefix("R~") {
            Some(rest) => (self.river, rest),
            None => (self.land, name),
        };
        let row = self.top + (*name.as_bytes().first()? as usize).checked_sub(b'A' as usize)?;
        let nth: usize = name.get(1..)?.parse().ok()?;
        if row >= ROWS || nth == 0 {
            return None;
        }
        (0..row_len(row)).map(|c| hex_at(row, c)).filter(|&h| kind >> h & 1 == 1).nth(nth - 1)
    }
    /// How hexes were called before 2 January 2027: by column, rivers included.
    /// For games that were saved like that.
    pub fn old_hex_name(&self, h: u8) -> String {
        let (r, c) = row_col(h);
        format!("{}{}", (b'A' + (r - self.top) as u8) as char, c + 1)
    }
    /// How many land hexes come before this one.
    #[inline(always)]
    pub fn land_index(&self, h: u8) -> usize {
        (self.land & ((1 << h) - 1)).count_ones() as usize
    }
}

/// The map of the base game, on which all networks have trained so far.
pub const BASE_MAP: u32 = 0;
/// The maps that are played online, as on terra.snellman.net.
pub static MAPS: [Map; 5] = [
    Map::new(
        0,
        "original",
        "Original",
        [
            b"nsgbyrnkrgbrk",
            b"y..nk..yk..y",
            b"..k.s.g.g.s..",
            b"gby..rb.r.rn",
            b"knrbknsy..gkb",
            b"sg..yg...nsn",
            b"...s.r.g.ykby",
            b"ybn...bk.sns",
            b"rksbrgyns.bgr",
        ],
    ),
    Map::new(
        1,
        "fire-ice-1",
        "Fire & Ice, side 1",
        [
            b"n.nky.sgrbyb",
            b"ry.bsr...ynks",
            b"gk...ngy....",
            b"ysgyk.brn.gbg",
            b"..n..rkgs.nk",
            b"gr..g...nb.sr",
            b"s.ysbrg.rs.k",
            b"kb.knsb.yk.rb",
            b"sg.ryky.bn.n",
        ],
    ),
    Map::new(
        2,
        "fire-ice-2",
        "Fire & Ice, side 2",
        [
            b"nsgbnrnkrbgrk",
            b"y..yk..yg..y",
            b"..k.s.g.k.r..",
            b"gby..rb.r.sn",
            b"knrbyngy..gkr",
            b"sg..ks...nsy",
            b"...s.r.g.ykbn",
            b"ybn...bk.snr",
            b"bksbrgyns.bgs",
        ],
    ),
    Map::new(
        3,
        "loon-lakes",
        "Loon Lakes",
        [
            b"sbrnybyr..gb",
            b"ykg..kn.gs.nk",
            b"n..grs.kbr.y",
            b"brs.yng..y.kr",
            b"gy.kb..r.sgn",
            b"s.ns.y.s.nkbr",
            b"r...rgnky..s",
            b"ybk.bsb..sg.b",
            b"kn.g...grnyk",
        ],
    ),
    Map::new(
        4,
        "fjords",
        "Fjords",
        [
            b"gk.nysksyrkby",
            b"bn.bgr.....n",
            b"sgr..n.ksny.s",
            b"...s..grbgr.",
            b"rsy.br.nysn.k",
            b"kn.gyg.sbg.s",
            b"yb.kskb.nk.gr",
            b"g.nrnyr...rb",
            b"k..gbsb.gykny",
        ],
    ),
];
pub fn find_map(key: &str) -> Option<u32> {
    MAPS.iter().position(|m| m.key == key).map(|m| m as u32)
}

/// Which map something is on. As easy to copy as a number, but the map is at
/// hand.
#[derive(Clone, Copy)]
pub struct On(pub &'static Map);
impl PartialEq for On {
    fn eq(&self, other: &On) -> bool {
        self.0.number == other.0.number
    }
}
impl Eq for On {}
impl std::fmt::Debug for On {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} {}", self.0.key, self.0.number)
    }
}

/// Random boards to play on besides `MAPS`, from `load_boards`.
static BOARDS: std::sync::OnceLock<Vec<Map>> = std::sync::OnceLock::new();

/// The map with this number.
///
/// # Panics
/// If there is none.
pub fn map_of(number: u32) -> &'static Map {
    match MAPS.get(number as usize) {
        Some(m) => m,
        None => &BOARDS.get().expect("random boards are not loaded")[number as usize - MAPS.len()],
    }
}
/// How many random boards there are; their numbers follow those of `MAPS`.
pub fn board_count() -> usize {
    BOARDS.get().map_or(0, |b| b.len())
}

/// A board in a file: the river and the starting terrain of every colour.
const BOARD_BYTES: usize = 16 * 8;

pub fn board_bytes(m: &Map) -> [u8; BOARD_BYTES] {
    let mut out = [0; BOARD_BYTES];
    let masks = std::iter::once(&m.river).chain(&m.start);
    out.chunks_mut(16).zip(masks).for_each(|(to, x)| to.copy_from_slice(&x.to_le_bytes()));
    out
}

/// Reads boards that `big boards` wrote, once per program, and returns how many.
pub fn load_boards(path: &std::path::Path) -> std::io::Result<usize> {
    let bytes = std::fs::read(path)?;
    let read = |(k, b): (usize, &[u8])| {
        let x: Vec<Mask> =
            b.chunks(16).map(|x| Mask::from_le_bytes(x.try_into().unwrap())).collect();
        let start: [Mask; 7] = x[1..].try_into().unwrap();
        let whole = start.iter().fold(x[0], |a, m| a | m);
        let top = (whole & ((1 << row_len(0)) - 1) == 0) as usize;
        let number = (MAPS.len() + k) as u32;
        Map { number, ..Map::of("random", "Random", top, x[0], start) }
    };
    let boards: Vec<Map> = bytes.chunks_exact(BOARD_BYTES).enumerate().map(read).collect();
    if boards.is_empty() || bytes.len() % BOARD_BYTES != 0 || BOARDS.set(boards).is_err() {
        return Err(std::io::Error::other("no random boards, or for the second time"));
    }
    Ok(board_count())
}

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

const fn letter_mask(rows: &[&[u8]; MAP_ROWS], top: usize, letter: u8) -> Mask {
    let mut m = 0;
    let mut r = 0;
    while r < MAP_ROWS {
        assert!(rows[r].len() == row_len(r + top));
        let mut c = 0;
        while c < rows[r].len() {
            if rows[r][c] == letter {
                m |= 1u128 << (row_start(r + top) + c);
            }
            c += 1;
        }
        r += 1;
    }
    m
}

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
const fn find_bridges(land: Mask, river: Mask) -> ([(u8, u8); 64], usize) {
    let mut out = [(0, 0); 64];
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
                let both = dilate(1 << u) & dilate(1 << v);
                // What is not on the map does not count.
                let common = both & (land | river);
                let ok = common != 0
                    && common & land == 0
                    && (!diagonal || common.count_ones() == 2)
                    && land >> u & 1 == 1
                    && land >> v & 1 == 1;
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

/// Land bridges, for the Engineers' Bridge Tower only: they run along the edge
/// between two hexes of which at least one is land.
const fn find_links(land: Mask, river: Mask) -> ([(u8, u8); 255], usize) {
    let (sites, site_count) = find_bridges(land, river);
    let mut out = [(0, 0); 255];
    let mut n = 0;
    while n < site_count {
        out[n] = sites[n];
        n += 1;
    }
    let mut u = 0;
    while u < HEXES {
        let (r, c) = row_col(u as u8);
        let (right, left) =
            if r % 2 == 0 { (c + 1, c as isize - 2) } else { (c + 2, c as isize - 1) };
        let cands = [(r + 2, c as isize), (r + 1, right as isize), (r + 1, left)];
        let mut i = 0;
        while i < 3 {
            let (vr, vc) = cands[i];
            if vr < ROWS && vc >= 0 && (vc as usize) < row_len(vr) {
                let v = hex_at(vr, vc as usize);
                let common = dilate(1 << u) & dilate(1 << v) & (land | river);
                let ends: Mask = 1 << u | 1 << v;
                if common.count_ones() == 2 && common & land != 0 && ends & !land == 0 {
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
