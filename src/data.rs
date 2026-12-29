//! Numbers of the base game: factions, tiles, tracks and power actions.

use crate::board::*;

pub const FIRE: usize = 0;
pub const WATER: usize = 1;
pub const EARTH: usize = 2;
pub const AIR: usize = 3;
pub const CULT_NAMES: [&str; 4] = ["fire", "water", "earth", "air"];

/// Structure kinds, also indices into `FactionDef::cost`.
pub const DWELLING: u8 = 0;
pub const TRADING: u8 = 1;
pub const TEMPLE: u8 = 2;
pub const STRONGHOLD: u8 = 3;
pub const SANCTUARY: u8 = 4;
pub const BUILDING_NAMES: [&str; 5] =
    ["dwelling", "trading house", "temple", "stronghold", "sanctuary"];
/// A special landscape. Not a building that can be built or upgraded, so it
/// has no cost of its own.
pub const LANDSCAPE: u8 = 5;
pub const MAX_DWELLINGS: u32 = 8;
pub const MAX_TRADING: u32 = 4;
pub const MAX_TEMPLES: u32 = 3;

pub const ALCHEMISTS: u8 = 0;
pub const DARKLINGS: u8 = 1;
pub const DWARVES: u8 = 2;
pub const ENGINEERS: u8 = 3;
pub const HALFLINGS: u8 = 4;
pub const CULTISTS: u8 = 5;
pub const NOMADS: u8 = 6;
pub const FAKIRS: u8 = 7;
pub const GIANTS: u8 = 8;
pub const CHAOS_MAGICIANS: u8 = 9;
pub const SWARMLINGS: u8 = 10;
pub const MERMAIDS: u8 = 11;
pub const WITCHES: u8 = 12;
pub const AUREN: u8 = 13;
pub const FACTION_COUNT: usize = 14;

/// Every faction's special landscape, if the game is played with them.
pub const LANDSCAPE_NAMES: [&str; FACTION_COUNT] = [
    "Gloomy Workshop",
    "Camp",
    "Great Tunnel",
    "Bridge Tower",
    "Driller",
    "Cult Palace",
    "Trading Camp",
    "Flight School",
    "Cave of Wisdom",
    "Chaos Portal",
    "Breeding Ground",
    "Coral Reef",
    "Raven's Blunder",
    "Tree of Serenity",
];

#[derive(Clone, Copy, Debug)]
pub struct Income {
    pub coins: u8,
    pub workers: u8,
    pub priests: u8,
    pub power: u8,
}
const fn inc(coins: u8, workers: u8, priests: u8, power: u8) -> Income {
    Income { coins, workers, priests, power }
}

pub struct FactionDef {
    pub name: &'static str,
    pub color: u8,
    pub coins: u8,
    pub workers: u8,
    pub priests: u8,
    /// Power in bowls I and II.
    pub bowls: [u8; 2],
    pub cults: [u8; 4],
    pub ship: u8,
    pub max_ship: u8,
    pub max_dig: u8,
    /// Coins per digging upgrade (always with 2 workers and 1 priest).
    pub dig_coins: u8,
    /// (workers, coins) per structure. A trading house without an opponent
    /// next to it costs twice the coins.
    pub cost: [(u8, u8); 5],
    /// Income below is cumulative, indexed by the number of structures built.
    pub dwelling_workers: [u8; 9],
    pub trading_coins: [u8; 5],
    pub trading_power: [u8; 5],
    pub temple_priests: [u8; 4],
    pub temple_power: [u8; 4],
    pub stronghold: Income,
    pub sanctuary_priests: u8,
}

const BASE: FactionDef = FactionDef {
    name: "",
    color: 0,
    coins: 15,
    workers: 3,
    priests: 0,
    bowls: [5, 7],
    cults: [0; 4],
    ship: 0,
    max_ship: 3,
    max_dig: 2,
    dig_coins: 5,
    cost: [(1, 2), (2, 3), (2, 5), (4, 6), (4, 6)],
    dwelling_workers: [1, 2, 3, 4, 5, 6, 7, 8, 8],
    trading_coins: [0, 2, 4, 6, 8],
    trading_power: [0, 1, 2, 4, 6],
    temple_priests: [0, 1, 2, 3],
    temple_power: [0; 4],
    stronghold: inc(0, 0, 0, 2),
    sanctuary_priests: 1,
};

pub static FACTIONS: [FactionDef; FACTION_COUNT] = [
    FactionDef {
        name: "Alchemists",
        color: BLACK,
        cults: [1, 1, 0, 0],
        trading_coins: [0, 2, 4, 7, 11],
        trading_power: [0, 1, 2, 3, 4],
        stronghold: inc(6, 0, 0, 0),
        ..BASE
    },
    FactionDef {
        name: "Darklings",
        color: BLACK,
        workers: 1,
        priests: 1,
        cults: [0, 1, 1, 0],
        max_dig: 0,
        cost: [(1, 2), (2, 3), (2, 5), (4, 6), (4, 10)],
        sanctuary_priests: 2,
        ..BASE
    },
    FactionDef {
        name: "Dwarves",
        color: GRAY,
        cults: [0, 0, 2, 0],
        max_ship: 0,
        trading_coins: [0, 3, 5, 7, 10],
        ..BASE
    },
    FactionDef {
        name: "Engineers",
        color: GRAY,
        coins: 10,
        workers: 2,
        bowls: [3, 9],
        cost: [(1, 1), (1, 2), (1, 4), (3, 6), (3, 6)],
        dwelling_workers: [0, 1, 2, 2, 3, 4, 4, 5, 6],
        temple_priests: [0, 1, 1, 2],
        temple_power: [0, 0, 5, 5],
        ..BASE
    },
    FactionDef {
        name: "Halflings",
        color: BROWN,
        bowls: [3, 9],
        cults: [0, 0, 1, 1],
        dig_coins: 1,
        cost: [(1, 2), (2, 3), (2, 5), (4, 8), (4, 6)],
        ..BASE
    },
    FactionDef {
        name: "Cultists",
        color: BROWN,
        cults: [1, 0, 1, 0],
        cost: [(1, 2), (2, 3), (2, 5), (4, 8), (4, 8)],
        ..BASE
    },
    FactionDef {
        name: "Nomads",
        color: YELLOW,
        workers: 2,
        cults: [1, 0, 1, 0],
        cost: [(1, 2), (2, 3), (2, 5), (4, 8), (4, 6)],
        trading_coins: [0, 2, 4, 7, 11],
        trading_power: [0, 1, 2, 3, 4],
        ..BASE
    },
    FactionDef {
        name: "Fakirs",
        color: YELLOW,
        bowls: [7, 5],
        cults: [1, 0, 0, 1],
        max_ship: 0,
        max_dig: 1,
        cost: [(1, 2), (2, 3), (2, 5), (4, 10), (4, 6)],
        stronghold: inc(0, 0, 1, 0),
        ..BASE
    },
    FactionDef {
        name: "Giants",
        color: RED,
        cults: [1, 0, 0, 1],
        stronghold: inc(0, 0, 0, 4),
        ..BASE
    },
    FactionDef {
        name: "Chaos Magicians",
        color: RED,
        workers: 4,
        cults: [2, 0, 0, 0],
        cost: [(1, 2), (2, 3), (2, 5), (4, 4), (4, 8)],
        stronghold: inc(0, 2, 0, 0),
        ..BASE
    },
    FactionDef {
        name: "Swarmlings",
        color: BLUE,
        coins: 20,
        workers: 8,
        bowls: [3, 9],
        cults: [1, 1, 1, 1],
        cost: [(2, 3), (3, 4), (3, 6), (5, 8), (5, 8)],
        dwelling_workers: [2, 3, 4, 5, 6, 7, 8, 9, 9],
        trading_coins: [0, 2, 4, 6, 9],
        trading_power: [0, 2, 4, 6, 8],
        stronghold: inc(0, 0, 0, 4),
        sanctuary_priests: 2,
        ..BASE
    },
    FactionDef {
        name: "Mermaids",
        color: BLUE,
        bowls: [3, 9],
        cults: [0, 2, 0, 0],
        ship: 1,
        max_ship: 5,
        cost: [(1, 2), (2, 3), (2, 5), (4, 6), (4, 8)],
        stronghold: inc(0, 0, 0, 4),
        ..BASE
    },
    FactionDef { name: "Witches", color: GREEN, cults: [0, 0, 0, 2], ..BASE },
    FactionDef {
        name: "Auren",
        color: GREEN,
        cults: [0, 1, 0, 1],
        cost: [(1, 2), (2, 3), (2, 5), (4, 6), (4, 8)],
        ..BASE
    },
];

/// Round scoring tile: VP during the round, cult reward after it.
pub struct ScoringTile {
    pub name: &'static str,
    pub spade: u8,
    pub town: u8,
    pub dwelling: u8,
    pub trading: u8,
    pub temple: u8,
    /// Stronghold or sanctuary.
    pub big: u8,
    pub cult: usize,
    /// One reward per this many steps on `cult`; 0 for one per priest left on
    /// the cult board.
    pub per: u8,
    pub reward: Income,
    pub reward_spades: u8,
}
const ST: ScoringTile = ScoringTile {
    name: "",
    spade: 0,
    town: 0,
    dwelling: 0,
    trading: 0,
    temple: 0,
    big: 0,
    cult: 0,
    per: 4,
    reward: inc(0, 0, 0, 0),
    reward_spades: 0,
};
/// Of the tiles, cards and town keys below, the first are the base game's and
/// the rest extra: see `Extra` in `state.rs`.
pub const BASE_SCORING: usize = 8;
pub const BASE_BONUS: usize = 9;
pub const BASE_TOWNS: usize = 5;

/// Tile 0 (spades) may not be used in rounds 5 and 6.
pub static SCORING: [ScoringTile; 9] = [
    ScoringTile {
        name: "2 VP per spade; 1 coin per 1 earth",
        spade: 2,
        cult: EARTH,
        per: 1,
        reward: inc(1, 0, 0, 0),
        ..ST
    },
    ScoringTile {
        name: "5 VP per town; 1 spade per 4 earth",
        town: 5,
        cult: EARTH,
        reward_spades: 1,
        ..ST
    },
    ScoringTile {
        name: "2 VP per dwelling; 1 priest per 4 water",
        dwelling: 2,
        cult: WATER,
        reward: inc(0, 0, 1, 0),
        ..ST
    },
    ScoringTile {
        name: "5 VP per stronghold/sanctuary; 1 worker per 2 fire",
        big: 5,
        cult: FIRE,
        per: 2,
        reward: inc(0, 1, 0, 0),
        ..ST
    },
    ScoringTile {
        name: "2 VP per dwelling; 4 power per 4 fire",
        dwelling: 2,
        cult: FIRE,
        reward: inc(0, 0, 0, 4),
        ..ST
    },
    ScoringTile {
        name: "3 VP per trading house; 1 spade per 4 water",
        trading: 3,
        cult: WATER,
        reward_spades: 1,
        ..ST
    },
    ScoringTile {
        name: "5 VP per stronghold/sanctuary; 1 worker per 2 air",
        big: 5,
        cult: AIR,
        per: 2,
        reward: inc(0, 1, 0, 0),
        ..ST
    },
    ScoringTile {
        name: "3 VP per trading house; 1 spade per 4 air",
        trading: 3,
        cult: AIR,
        reward_spades: 1,
        ..ST
    },
    ScoringTile {
        name: "4 VP per temple; 2 coins per priest on the cult board",
        temple: 4,
        per: 0,
        reward: inc(2, 0, 0, 0),
        ..ST
    },
];

pub const BONUS_COUNT: usize = 10;
pub const BONUS_SPADE: u8 = 0;
pub const BONUS_CULT: u8 = 1;
pub const BONUS_SHIP: u8 = 3;
pub const BONUS_BIG: u8 = 5;
pub const BONUS_TRADING: u8 = 6;
pub const BONUS_DWELLING: u8 = 8;
pub const BONUS_SHIP_VP: u8 = 9;
pub static BONUS_INCOME: [Income; BONUS_COUNT] = [
    inc(2, 0, 0, 0),
    inc(4, 0, 0, 0),
    inc(6, 0, 0, 0),
    inc(0, 0, 0, 3),
    inc(0, 1, 0, 3),
    inc(0, 2, 0, 0),
    inc(0, 1, 0, 0),
    inc(0, 0, 1, 0),
    inc(2, 0, 0, 0),
    inc(0, 0, 0, 3),
];
pub const BONUS_NAMES: [&str; BONUS_COUNT] = [
    "2 coins + spade action",
    "4 coins + cult step action",
    "6 coins",
    "3 power + shipping",
    "1 worker 3 power",
    "2 workers; pass: 4 VP per stronghold/sanctuary",
    "1 worker; pass: 2 VP per trading house",
    "1 priest",
    "2 coins; pass: 1 VP per dwelling",
    "3 power; pass: 3 VP per shipping level",
];

pub const FAVOR_COUNT: usize = 12;
/// (cult, steps, copies)
pub static FAVORS: [(usize, u8, u8); FAVOR_COUNT] = [
    (FIRE, 3, 1),
    (WATER, 3, 1),
    (EARTH, 3, 1),
    (AIR, 3, 1),
    (FIRE, 2, 3),
    (WATER, 2, 3),
    (EARTH, 2, 3),
    (AIR, 2, 3),
    (FIRE, 1, 3),
    (WATER, 1, 3),
    (EARTH, 1, 3),
    (AIR, 1, 3),
];
pub const FAVOR_TOWN6: u8 = 4;
pub const FAVOR_CULT_ACTION: u8 = 5;
pub const FAVOR_WORKER_POWER: u8 = 6;
pub const FAVOR_POWER: u8 = 7;
pub const FAVOR_COINS: u8 = 8;
pub const FAVOR_TRADING_VP: u8 = 9;
pub const FAVOR_DWELLING_VP: u8 = 10;
pub const FAVOR_PASS_VP: u8 = 11;
pub const FAVOR_NAMES: [&str; FAVOR_COUNT] = [
    "3 fire",
    "3 water",
    "3 earth",
    "3 air",
    "2 fire; towns need 6 power",
    "2 water; cult step action",
    "2 earth; income 1 worker 1 power",
    "2 air; income 4 power",
    "1 fire; income 3 coins",
    "1 water; 3 VP per trading house built",
    "1 earth; 2 VP per dwelling built",
    "1 air; VP for trading houses when passing",
];
pub const FAVOR_PASS_TABLE: [u8; 5] = [0, 2, 3, 3, 4];

pub const TOWN_COUNT: usize = 8;
pub const TOWN_CULTS: u8 = 3;
pub const TOWN_TWO_KEYS: u8 = 5;
pub const TOWN_SHIP: u8 = 6;
pub const TOWN_COPIES: [u8; TOWN_COUNT] = [2, 2, 2, 2, 2, 1, 2, 1];
pub const TOWN_VP: [u8; TOWN_COUNT] = [5, 6, 7, 8, 9, 2, 4, 11];
pub const TOWN_NAMES: [&str; TOWN_COUNT] = [
    "5 VP, 6 coins",
    "6 VP, 8 power",
    "7 VP, 2 workers",
    "8 VP, 1 step on every cult",
    "9 VP, 1 priest",
    "2 VP, 2 keys, 2 steps on every cult",
    "4 VP, 1 step of shipping (Fakirs: carpet)",
    "11 VP",
];

/// Power cost of the six shared actions.
pub const ACT_COST: [u8; 6] = [3, 3, 4, 4, 4, 6];
pub const ACT_NAMES: [&str; 6] =
    ["bridge", "1 priest", "2 workers", "7 coins", "1 spade", "2 spades"];

pub const START_VP: i16 = 20;
pub const ROUNDS: u8 = 6;
pub const MAX_PRIESTS: u8 = 7;
pub const MAX_BRIDGES: usize = 3;
