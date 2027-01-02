//! Moves (4 bytes each) and a fixed-capacity move list.

use crate::board::*;
use crate::data::*;
use std::fmt;
use std::mem::MaybeUninit;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Conv {
    PowerToCoin,
    PowerToWorker,
    PowerToPriest,
    PriestToWorker,
    WorkerToCoin,
    /// Alchemists only.
    VpToCoin,
    /// Alchemists only: 2 coins for 1 VP.
    CoinsToVp,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Move {
    // Setup
    PickFaction(u8),
    Place(u8),
    PickBonus(u8),

    // Free, any time during your own turn
    /// Destroy one power in bowl II to move another to bowl III.
    Burn,
    Convert(Conv),
    /// Mermaids: found a town across this river hex.
    RiverTown(u8),

    // Actions
    Build(u8),
    /// Terraform `hex` to `color`; `build` adds a dwelling right away.
    /// Also used to spend spades already gained.
    Transform {
        hex: u8,
        color: u8,
        build: bool,
    },
    /// Place the special landscape here instead of plain home terrain, for the
    /// same spades. For Mermaids a river hex, for one spade; for Chaos
    /// Magicians free, with their stronghold.
    Landscape(u8),
    AdvanceShipping,
    AdvanceDigging,
    Upgrade {
        hex: u8,
        to: u8,
    },
    /// 3 or 2 steps occupy a space for good; 1 step returns the priest.
    SendPriest {
        cult: u8,
        steps: u8,
    },
    /// Shared power action, 1..=5 as in `ACT_NAMES` (0 is `PowerBridge`).
    PowerAction(u8),
    PowerBridge(u8),
    BonusSpade,
    BonusCult(u8),
    FavorCult(u8),
    /// `PASS_FINAL` in the last round, otherwise the bonus card taken.
    Pass(u8),

    // Faction actions
    EngineerBridge(u8),
    WitchRide(u8),
    Sandstorm {
        hex: u8,
        build: bool,
    },
    /// Nomads: a sandstorm that places the special landscape.
    SandstormCamp(u8),
    GiantSpades,
    SwarmUpgrade(u8),
    AurenCult(u8),
    DoubleTurn,

    // Follow-up decisions
    Leech(bool),
    /// Nomads' Trading Camp: a coin instead of the power.
    LeechCoin,
    TakeFavor(u8),
    TakeTown(u8),
    CultStep(u8),
    /// Witches' Raven's Blunder: the usual 5 VP for a new town, or 3 steps.
    TownPoints,
    TownCult(u8),
    /// Darklings' stronghold: turn this many workers into priests.
    Ordain(u8),
    /// Give up the remaining spades (or the optional dwelling).
    Stop,
    EndTurn,
}

pub const PASS_FINAL: u8 = 255;

impl Move {
    /// To write down with the names of the hexes on this map.
    pub fn on(self, map: &Map) -> OnMap<'_> {
        OnMap(self, map, false)
    }
    /// As it stands in a saved game. `old`: without `HEX_NAMES` in it, so with other
    /// names for the hexes, see `Map::old_hex_name`.
    pub fn in_game(self, map: &Map, old: bool) -> String {
        OnMap(self, map, old).to_string()
    }
}

/// On the original map.
impl fmt::Display for Move {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.on(&MAPS[BASE_MAP as usize]).fmt(f)
    }
}

/// In saved games that call the hexes as `Map::hex_name` does.
pub const HEX_NAMES: &str = "\"hexNames\":\"land\"";

/// With the old names of the hexes or not.
pub struct OnMap<'a>(Move, &'a Map, bool);

impl fmt::Display for OnMap<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        use Move::*;
        let hex_name = |h: u8| match self.2 {
            true => self.1.old_hex_name(h),
            false => self.1.hex_name(h),
        };
        let cult = |c: u8| CULT_NAMES[c as usize];
        let bridge = |b: u8| {
            let (u, v) = self.1.links()[b as usize];
            format!("{}-{}", hex_name(u), hex_name(v))
        };
        match self.0 {
            PickFaction(x) => write!(f, "faction {}", FACTIONS[x as usize].name),
            Place(h) => write!(f, "place {}", hex_name(h)),
            PickBonus(b) => write!(f, "bonus {} ({})", b + 1, BONUS_NAMES[b as usize]),
            Burn => write!(f, "burn 1 power"),
            Convert(c) => f.write_str(match c {
                Conv::PowerToCoin => "convert 1 power to 1 coin",
                Conv::PowerToWorker => "convert 3 power to 1 worker",
                Conv::PowerToPriest => "convert 5 power to 1 priest",
                Conv::PriestToWorker => "convert 1 priest to 1 worker",
                Conv::WorkerToCoin => "convert 1 worker to 1 coin",
                Conv::VpToCoin => "convert 1 vp to 1 coin",
                Conv::CoinsToVp => "convert 2 coins to 1 vp",
            }),
            RiverTown(h) => write!(f, "found town across {}", hex_name(h)),
            Build(h) => write!(f, "build {}", hex_name(h)),
            Transform { hex, color, build } => write!(
                f,
                "transform {} to {}{}",
                hex_name(hex),
                COLOR_NAMES[color as usize],
                if build { " and build" } else { "" }
            ),
            Landscape(h) => write!(f, "special landscape on {}", hex_name(h)),
            AdvanceShipping => write!(f, "advance shipping"),
            AdvanceDigging => write!(f, "advance digging"),
            Upgrade { hex, to } => {
                write!(f, "upgrade {} to {}", hex_name(hex), BUILDING_NAMES[to as usize])
            }
            SendPriest { cult: c, steps } => write!(f, "priest to {} for {}", cult(c), steps),
            PowerAction(a) => {
                write!(f, "power {}: {}", ACT_COST[a as usize], ACT_NAMES[a as usize])
            }
            PowerBridge(b) => write!(f, "power 3: bridge {}", bridge(b)),
            BonusSpade => write!(f, "bonus card spade"),
            BonusCult(c) => write!(f, "bonus card step on {}", cult(c)),
            FavorCult(c) => write!(f, "favor tile step on {}", cult(c)),
            Pass(PASS_FINAL) => write!(f, "pass"),
            Pass(b) => write!(f, "pass, take {} ({})", b + 1, BONUS_NAMES[b as usize]),
            EngineerBridge(b) => write!(f, "2 workers: bridge {}", bridge(b)),
            WitchRide(h) => write!(f, "ride to {}", hex_name(h)),
            Sandstorm { hex, build } => {
                write!(f, "sandstorm {}{}", hex_name(hex), if build { " and build" } else { "" })
            }
            SandstormCamp(h) => {
                write!(f, "sandstorm {} with special landscape", hex_name(h))
            }
            GiantSpades => write!(f, "stronghold: 2 spades"),
            SwarmUpgrade(h) => write!(f, "free trading house {}", hex_name(h)),
            AurenCult(c) => write!(f, "stronghold: 2 steps on {}", cult(c)),
            DoubleTurn => write!(f, "stronghold: two actions"),
            Leech(true) => write!(f, "accept power"),
            Leech(false) => write!(f, "decline power"),
            LeechCoin => write!(f, "take 1 coin instead of power"),
            TakeFavor(t) => write!(f, "favor {} ({})", t + 1, FAVOR_NAMES[t as usize]),
            TakeTown(t) => write!(f, "town {} ({})", t + 1, TOWN_NAMES[t as usize]),
            CultStep(c) => write!(f, "step on {}", cult(c)),
            TownPoints => write!(f, "5 vp for the new town"),
            TownCult(c) => write!(f, "3 steps on {} for the new town", cult(c)),
            Ordain(n) => write!(f, "ordain {n} workers"),
            Stop => write!(f, "stop"),
            EndTurn => write!(f, "end turn"),
        }
    }
}

/// Upper bound on legal moves: 80 land hexes (Fjords) with at most 8 terraforming
/// options each is 640; every other kind of move together stays below 500.
const CAP: usize = 1200;

/// Reusable move buffer; never allocates.
pub struct MoveList {
    len: usize,
    buf: [MaybeUninit<Move>; CAP],
}

impl Default for MoveList {
    fn default() -> Self {
        Self::new()
    }
}

impl MoveList {
    #[inline]
    pub fn new() -> Self {
        MoveList { len: 0, buf: [MaybeUninit::uninit(); CAP] }
    }
    #[inline(always)]
    pub fn clear(&mut self) {
        self.len = 0;
    }
    #[inline(always)]
    pub fn push(&mut self, m: Move) {
        self.buf[self.len] = MaybeUninit::new(m); // bounds-checked
        self.len += 1;
    }
}

impl std::ops::Deref for MoveList {
    type Target = [Move];
    #[inline(always)]
    fn deref(&self) -> &[Move] {
        // SAFETY: `push` initialised the first `len` entries, and `len <= CAP`.
        unsafe { std::slice::from_raw_parts(self.buf.as_ptr().cast(), self.len) }
    }
}
