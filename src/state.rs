//! Game state, move generation and rules.

use crate::board::*;
use crate::data::*;
use crate::moves::*;
use crate::rng::Rng;

/// "No hex", "no card", "no faction".
pub const NONE: u8 = 255;
const MAX_PLAYERS: usize = 5;
const STACK: usize = 24;

// Bits in `Player::used`: actions this player already took this round.
pub const USED_STRONGHOLD: u8 = 1;
pub const USED_BONUS: u8 = 2;
pub const USED_FAVOR: u8 = 4;

/// Tiles from the small expansions, mixed in with the others. Off in the base
/// game; most competitive games online use all of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extra {
    /// The last three town tiles.
    pub towns: bool,
    /// The bonus card that scores shipping.
    pub card: bool,
    /// The round tile that scores temples.
    pub round: bool,
}
impl Extra {
    pub const ALL: Extra = Extra { towns: true, card: true, round: true };
}

#[derive(Clone, Debug)]
pub struct Config {
    pub players: usize,
    /// Factions in seat order. Empty: players choose at the start.
    pub factions: Vec<u8>,
    /// Next round's order follows the order of passing, as in competitive
    /// games. Off: the first to pass starts, then clockwise.
    pub pass_order: bool,
    /// Let players burn and convert after their action, before the next
    /// player's turn. Allowed by the rules; turning it off saves one decision
    /// per turn, which is useful in simulations.
    pub convert_after_action: bool,
    pub extra: Extra,
    /// Every faction can place its special landscape once: a small expansion
    /// with rules that players made and the publisher printed.
    pub landscapes: bool,
    /// The number of the map, for `map_of`.
    pub map: u32,
    /// As on Snellman's site, and here before 30 December 2026: with two
    /// spades, the second hex may also get bought ones and a dwelling. The
    /// rulebook allows neither. Only for games that were played like that.
    pub loose_spades: bool,
}

impl Config {
    pub fn new(players: usize) -> Self {
        Config {
            players,
            factions: vec![],
            pass_order: true,
            convert_after_action: true,
            extra: Extra::default(),
            landscapes: false,
            map: BASE_MAP,
            loose_spades: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Phase {
    Factions,
    Placement,
    BonusCards,
    Actions,
    /// Spending spades from the cult reward between rounds.
    CultSpades,
    Over,
}

/// A decision that must be made before play goes on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pending {
    /// Accept power from a neighbour's building?
    Leech {
        player: u8,
        amount: u8,
        /// Nomads may take a coin instead, next to their Trading Camp.
        coin: bool,
    },
    /// Resolved automatically once all opponents answered.
    CultistReward {
        player: u8,
    },
    CultStep {
        player: u8,
    },
    /// Several tracks could reach the top, but there are only `keys` keys.
    Keys {
        player: u8,
        tracks: u8,
        keys: u8,
    },
    Favor {
        player: u8,
    },
    Town {
        player: u8,
    },
    /// Another tile for a town that grew: Swarmlings' Breeding Ground.
    Growth {
        player: u8,
    },
    /// Witches' Raven's Blunder: points or cult steps for a new town.
    TownReward {
        player: u8,
    },
    /// Alchemists' Gloomy Workshop: which tracks can still be advanced
    /// without a priest.
    Workshop {
        player: u8,
        ship: bool,
        dig: bool,
    },
    /// Chaos Magicians may place their Chaos Portal.
    Portal {
        player: u8,
    },
    /// Coins of the Fakirs' Flight School. They wait underneath the rest of
    /// the action, so they cannot pay for it; resolved automatically.
    FlightCoins {
        player: u8,
    },
    Spades {
        player: u8,
        count: u8,
        /// Whether a dwelling may still be built with these spades. Not on the
        /// second hex of an action, nor after placing the special landscape.
        build: bool,
        /// In an action, so more spades can be bought, but only for the first
        /// hex: as long as `build` holds.
        extra: bool,
        /// Dwelling already built with these spades, or `NONE`. Terraforming
        /// comes before building, so it does not extend their reach.
        fresh: u8,
        /// Hex reached by tunnel or carpet with these spades, or `NONE`; only
        /// one per action.
        tunnel: u8,
        /// A hex became foreign terrain, so the rest must make home terrain.
        home: bool,
    },
    /// Alchemists may convert power from spades before building here.
    MayBuild {
        player: u8,
        hex: u8,
    },
    Ordain {
        player: u8,
    },
}

impl Pending {
    pub fn player(self) -> u8 {
        use Pending::*;
        match self {
            Leech { player, .. }
            | CultistReward { player }
            | CultStep { player }
            | Keys { player, .. }
            | Favor { player }
            | Town { player }
            | Growth { player }
            | TownReward { player }
            | Workshop { player, .. }
            | Portal { player }
            | FlightCoins { player }
            | Spades { player, .. }
            | MayBuild { player, .. }
            | Ordain { player } => player,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Player {
    /// Every structure, the special landscape included; dwellings are those in
    /// none of the fields below.
    pub all: Mask,
    pub trading: Mask,
    pub temples: Mask,
    /// Structures that belong to a town.
    pub towned: Mask,
    pub vp: i16,
    pub coins: u16,
    /// Favor tiles owned, one bit each.
    pub favors: u16,
    pub faction: u8,
    pub workers: u8,
    pub priests: u8,
    /// Priests left on the cult board for good.
    pub priests_out: u8,
    pub bowls: [u8; 3],
    pub ship: u8,
    pub dig: u8,
    pub cults: [u8; 4],
    /// Keys gained from towns: one each, or two with one of the extra tiles.
    pub keys: u8,
    pub towns: u8,
    /// Extra carpet range from town tiles; Fakirs only.
    pub carpet: u8,
    pub stronghold: u8,
    pub sanctuary: u8,
    /// Hex of the special landscape, or `NONE`. On a river for Mermaids.
    pub landscape: u8,
    pub bonus: u8,
    pub bridges: [u8; MAX_BRIDGES],
    pub bridge_count: u8,
    pub passed: bool,
    pub used: u8,
    pub(crate) on: On,
}

impl Player {
    const EMPTY: Player = Player {
        all: 0,
        trading: 0,
        temples: 0,
        towned: 0,
        vp: START_VP,
        coins: 0,
        favors: 0,
        faction: NONE,
        workers: 0,
        priests: 0,
        priests_out: 0,
        bowls: [0; 3],
        ship: 0,
        dig: 0,
        cults: [0; 4],
        keys: 0,
        towns: 0,
        carpet: 0,
        stronghold: NONE,
        sanctuary: NONE,
        landscape: NONE,
        bonus: NONE,
        bridges: [NONE; MAX_BRIDGES],
        bridge_count: 0,
        passed: false,
        used: 0,
        on: On(&MAPS[BASE_MAP as usize]),
    };

    /// The map this player is on.
    #[inline(always)]
    pub fn map(&self) -> &'static Map {
        self.on.0
    }

    #[inline(always)]
    pub fn def(&self) -> &'static FactionDef {
        &FACTIONS[self.faction as usize]
    }
    #[inline(always)]
    fn is(&self, faction: u8) -> bool {
        self.faction == faction
    }
    #[inline(always)]
    pub fn has_stronghold(&self) -> bool {
        self.stronghold != NONE
    }
    #[inline(always)]
    pub fn has_sanctuary(&self) -> bool {
        self.sanctuary != NONE
    }
    #[inline(always)]
    pub fn has_favor(&self, f: u8) -> bool {
        self.favors >> f & 1 == 1
    }
    #[inline(always)]
    pub fn big_mask(&self) -> Mask {
        let mut m = 0;
        if self.has_stronghold() {
            m |= 1 << self.stronghold;
        }
        if self.has_sanctuary() {
            m |= 1 << self.sanctuary;
        }
        m
    }
    #[inline(always)]
    pub fn has_landscape(&self) -> bool {
        self.landscape != NONE
    }
    #[inline(always)]
    pub fn landscape_mask(&self) -> Mask {
        if self.has_landscape() {
            1 << self.landscape
        } else {
            0
        }
    }
    #[inline(always)]
    pub fn dwellings(&self) -> Mask {
        self.all & !(self.trading | self.temples | self.big_mask() | self.landscape_mask())
    }
    /// Dwellings for tiles that score them; the Darklings' Camp is one too.
    #[inline(always)]
    fn scoring_dwellings(&self) -> u32 {
        self.dwellings().count_ones() + (self.is(DARKLINGS) && self.has_landscape()) as u32
    }
    /// Combined power value of the structures in `m`.
    #[inline(always)]
    pub(crate) fn power_value(&self, m: Mask) -> u32 {
        let m = m & self.all;
        m.count_ones()
            + (m & (self.trading | self.temples)).count_ones()
            + 2 * (m & self.big_mask()).count_ones()
    }
    #[inline(always)]
    pub(crate) fn power_room(&self) -> u8 {
        2 * self.bowls[0] + self.bowls[1]
    }
    #[inline(always)]
    fn gain_power(&mut self, n: u8) {
        let a = n.min(self.bowls[0]);
        self.bowls[0] -= a;
        self.bowls[1] += a;
        let b = (n - a).min(self.bowls[1]);
        self.bowls[1] -= b;
        self.bowls[2] += b;
    }
    #[inline(always)]
    fn spend_power(&mut self, n: u8) {
        self.bowls[2] -= n;
        self.bowls[0] += n;
    }
    /// Each player has 7 priests in total; any beyond that are lost.
    #[inline(always)]
    fn gain_priests(&mut self, n: u8) {
        self.priests = (self.priests + n).min(MAX_PRIESTS - self.priests_out);
    }
    #[inline(always)]
    fn gain(&mut self, i: &Income, times: u8) {
        self.coins += i.coins as u16 * times as u16;
        self.workers += i.workers * times;
        if i.priests > 0 {
            self.gain_priests(i.priests * times);
        }
        self.gain_power(i.power * times);
    }
    #[inline(always)]
    fn can_pay(&self, (w, c): (u8, u8)) -> bool {
        self.workers >= w && self.coins >= c as u16
    }
    #[inline(always)]
    fn pay(&mut self, (w, c): (u8, u8)) {
        self.workers -= w;
        self.coins -= c as u16;
    }
    #[inline(always)]
    fn can_build_dwelling(&self) -> bool {
        self.dwellings().count_ones() < MAX_DWELLINGS && self.can_pay(self.def().cost[0])
    }
    /// Shipping range, with the shipping bonus card if held.
    #[inline(always)]
    pub fn shipping(&self) -> u8 {
        self.ship + (self.bonus == BONUS_SHIP && self.def().max_ship > 0) as u8
    }
    /// Hexes a tunnel or carpet can skip; 0 for most factions.
    #[inline(always)]
    pub(crate) fn skip_range(&self) -> u8 {
        match self.faction {
            DWARVES => 1,
            FAKIRS => 1 + self.has_stronghold() as u8 + self.carpet,
            _ => 0,
        }
    }
    /// (workers, priests) for one tunnel or carpet flight.
    #[inline(always)]
    fn skip_cost(&self) -> (u8, u8) {
        match self.faction {
            DWARVES => (2 - self.has_stronghold() as u8, 0),
            _ => (0, 1),
        }
    }
    /// Coins from every flight, once the Flight School is there.
    #[inline(always)]
    fn flight_coins(&self) -> u8 {
        2 * (self.is(FAKIRS) && self.has_landscape()) as u8
    }
    /// What the Dwarves' Great Tunnel connects to: it skips two hexes, not one.
    #[inline(always)]
    fn great_tunnel(&self) -> Mask {
        if self.is(DWARVES) && self.has_landscape() {
            dilate(dilate(dilate(self.landscape_mask())))
        } else {
            0
        }
    }
    /// Hexes the Halflings' Driller makes one spade cheaper.
    #[inline(always)]
    pub(crate) fn drilled(&self) -> Mask {
        if self.is(HALFLINGS) && self.has_landscape() {
            let m = self.landscape_mask();
            dilate(m) | self.across_bridges(m)
        } else {
            0
        }
    }
    /// Spades this player needs to turn `hex` from one colour into another.
    #[inline(always)]
    pub(crate) fn spades_for(&self, hex: u8, from: u8, to: u8) -> u8 {
        if self.is(GIANTS) {
            return 2;
        }
        let d = wheel_distance(from, to);
        d - (d > 1 && self.drilled() >> hex & 1 == 1) as u8
    }
    /// Hexes joined to `m` by this player's own bridges.
    #[inline(always)]
    fn across_bridges(&self, m: Mask) -> Mask {
        let mut out = 0;
        for &b in &self.bridges[..self.bridge_count as usize] {
            let (u, v) = self.map().links()[b as usize];
            out |= (m >> u & 1) << v | (m >> v & 1) << u;
        }
        out
    }
    /// Bridges with own structures on both ends.
    pub fn linked_bridges(&self) -> u8 {
        self.bridges[..self.bridge_count as usize]
            .iter()
            .filter(|&&b| {
                let (u, v) = self.map().links()[b as usize];
                self.all >> u & self.all >> v & 1 == 1
            })
            .count() as u8
    }
    #[inline(always)]
    pub(crate) fn town_threshold(&self) -> u32 {
        7 - self.has_favor(FAVOR_TOWN6) as u32
    }
    #[inline(always)]
    pub(crate) fn free_keys(&self) -> u8 {
        self.keys - self.cults.iter().filter(|&&c| c == 10).count() as u8
    }
    /// Land reachable directly, by own bridge or by ship.
    #[inline(always)]
    pub(crate) fn reach(&self) -> Mask {
        let near = dilate(self.all);
        let mut r = near | self.across_bridges(self.all);
        let ship = self.shipping();
        if ship > 0 {
            let river = self.map().river;
            let mut water = near & river;
            for _ in 1..ship {
                water |= dilate(water) & river;
            }
            r |= dilate(water);
        }
        r & self.map().land
    }
    /// Land reachable only by tunnel or carpet.
    #[inline(always)]
    fn skip_reach(&self, direct: Mask) -> Mask {
        let mut m = self.all;
        for _ in 0..=self.skip_range() {
            m |= dilate(m);
        }
        (m | self.great_tunnel()) & self.map().land & !direct & !self.all
    }
    /// Structures in the largest network under end-of-game connection rules.
    pub fn network_size(&self) -> u32 {
        let (mut left, mut best) = (self.all, 0);
        while left.count_ones() > best {
            let net = self.area_from(left.isolate_lowest_one());
            best = best.max(net.count_ones());
            left &= !net;
        }
        best
    }
    /// What counts as next to these hexes at the end of the game.
    fn linked(&self, net: Mask) -> Mask {
        let mut near = dilate(net);
        let skip = self.skip_range();
        if skip > 0 {
            for _ in 0..skip {
                near |= dilate(near);
            }
            let far = self.great_tunnel();
            if net & self.landscape_mask() != 0 {
                near |= far;
            } else if net & far != 0 {
                near |= self.landscape_mask();
            }
        } else if self.ship > 0 {
            let river = self.map().river;
            let mut water = near & river;
            for _ in 1..self.ship {
                water |= dilate(water) & river;
            }
            near |= dilate(water);
        }
        near | self.across_bridges(net)
    }
    /// The structures connected to these, themselves included.
    fn area_from(&self, mut net: Mask) -> Mask {
        loop {
            let next = net | self.linked(net) & self.all;
            if next == net {
                return net;
            }
            net = next;
        }
    }
    /// The largest network this player could have after one more building on
    /// any of these hexes; what they have now if there are none.
    pub fn network_with_one_of(&self, hexes: Mask) -> u32 {
        let mut areas = [0 as Mask; 20];
        let (mut left, mut n, mut best) = (self.all, 0, 0);
        while left != 0 {
            areas[n] = self.area_from(left.isolate_lowest_one());
            best = best.max(areas[n].count_ones());
            left &= !areas[n];
            n += 1;
        }
        for h in Bits(hexes) {
            let near = self.linked(1 << h);
            let joined = areas[..n].iter().filter(|&&a| a & near != 0);
            best = best.max(1 + joined.map(|a| a.count_ones()).sum::<u32>());
        }
        best
    }
    pub(crate) fn income(&self) -> Income {
        let d = self.def();
        let tp = self.trading.count_ones() as usize;
        let te = self.temples.count_ones() as usize;
        let mut i = Income {
            coins: d.trading_coins[tp],
            workers: d.dwelling_workers[self.dwellings().count_ones() as usize],
            priests: d.temple_priests[te],
            power: d.trading_power[tp] + d.temple_power[te],
        };
        let mut add = |x: &Income| {
            i.coins += x.coins;
            i.workers += x.workers;
            i.priests += x.priests;
            i.power += x.power;
        };
        if self.has_stronghold() {
            add(&d.stronghold);
        }
        if self.bonus != NONE {
            add(&BONUS_INCOME[self.bonus as usize]);
        }
        i.priests += self.has_sanctuary() as u8 * d.sanctuary_priests;
        i.workers += self.has_favor(FAVOR_WORKER_POWER) as u8;
        i.power += self.has_favor(FAVOR_WORKER_POWER) as u8 + 4 * self.has_favor(FAVOR_POWER) as u8;
        i.coins += 3 * self.has_favor(FAVOR_COINS) as u8;
        i
    }
    /// How many times the reward of a round tile comes to this player.
    pub(crate) fn rewards(&self, tile: &ScoringTile) -> u8 {
        match tile.per {
            0 => self.priests_out,
            per => self.cults[tile.cult] / per,
        }
    }
    pub(crate) fn pass_vp(&self) -> i16 {
        let tp = self.trading.count_ones();
        let mut vp = match self.bonus {
            BONUS_BIG => 4 * self.big_mask().count_ones(),
            BONUS_TRADING => 2 * tp,
            BONUS_DWELLING => self.scoring_dwellings(),
            BONUS_SHIP_VP => 3 * self.ship as u32,
            _ => 0,
        };
        if self.has_favor(FAVOR_PASS_VP) {
            vp += FAVOR_PASS_TABLE[tp as usize] as u32;
        }
        if self.is(ENGINEERS) && self.has_stronghold() {
            vp += 3 * self.linked_bridges() as u32;
        }
        vp as i16
    }
}

/// What a player receives before the next round, as things stand now.
#[derive(Clone, Copy, Debug)]
pub struct NextIncome {
    /// Buildings, favor tiles and, once it is certain, the bonus card.
    pub regular: Income,
    /// Whether `regular` includes the bonus card for the next round.
    pub card_known: bool,
    /// Reward for cult steps at the end of this round.
    pub cult: Income,
    pub cult_spades: u8,
}

/// End-of-game points on top of those scored during play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FinalScore {
    pub network_size: u32,
    pub network: i16,
    pub cults: [i16; 4],
    pub resources: i16,
}
impl FinalScore {
    pub fn total(&self) -> i16 {
        self.network + self.cults.iter().sum::<i16>() + self.resources
    }
}

/// Resources a move costs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Price {
    pub workers: u8,
    pub coins: u8,
    pub priests: u8,
    pub power: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct IllegalMove(pub Move);
impl std::fmt::Display for IllegalMove {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "illegal move: {}", self.0)
    }
}
impl std::error::Error for IllegalMove {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    /// Current terrain, one mask per colour.
    pub land: [Mask; 7],
    on: On,
    pub occupied: Mask,
    /// River hexes the Mermaids founded a town across.
    pub river_towns: Mask,
    pub(crate) seats: [Player; MAX_PLAYERS],
    n: u8,
    pub phase: Phase,
    /// 1..=6 once play has started.
    pub round: u8,
    cur: u8,
    setup_step: u8,
    pub(crate) actions_left: u8,
    turn_done: bool,
    leech_yes: bool,
    leech_no: bool,
    pub(crate) pass_order: bool,
    convert_after: bool,
    /// Whether tiles of the small expansions are in play.
    pub extra: bool,
    pub landscapes: bool,
    pub loose_spades: bool,
    /// A special landscape was placed in this turn: leftover spades of the
    /// same action cannot start from it.
    landed: bool,
    /// One hex in a town for every town tile it has; Swarmlings only.
    town_marks: [u8; 4],
    pub order: [u8; MAX_PLAYERS],
    passes: [u8; MAX_PLAYERS],
    pub(crate) n_passed: u8,
    pub(crate) stack: [Pending; STACK],
    pub(crate) depth: u8,
    pub scoring: [u8; ROUNDS as usize],
    /// Bonus cards nobody holds, one bit each, and the coins on them.
    pub bonus_free: u16,
    pub bonus_coins: [u8; BONUS_COUNT],
    pub favors_left: [u8; FAVOR_COUNT],
    pub towns_left: [u8; TOWN_COUNT],
    /// Shared power actions taken this round, one bit each.
    pub power_used: u8,
    /// Priests on each cult's 3-step space (0 or 1) and 2-step spaces (0..=3).
    pub cult_spaces: [[u8; 2]; 4],
}

impl State {
    /// Shuffles scoring tiles and bonus cards and starts the setup.
    ///
    /// # Panics
    /// If the player count is not 2 to 5, or `factions` is neither empty nor
    /// one faction per player, all of different colours.
    pub fn new(cfg: &Config, rng: &mut Rng) -> State {
        assert!((2..=MAX_PLAYERS).contains(&cfg.players), "2 to 5 players");
        let Extra { towns, card, round } = cfg.extra;
        let mut tiles: [u8; SCORING.len()] = std::array::from_fn(|k| k as u8);
        let tiles = &mut tiles[..BASE_SCORING + round as usize];
        loop {
            rng.shuffle(tiles);
            if tiles[4] != 0 && tiles[5] != 0 {
                break;
            }
        }
        let mut cards: [u8; BONUS_COUNT] = std::array::from_fn(|k| k as u8);
        let cards = &mut cards[..BASE_BONUS + card as usize];
        rng.shuffle(cards);

        let map = map_of(cfg.map);
        let mut s = State {
            land: map.start,
            on: On(map),
            occupied: 0,
            river_towns: 0,
            seats: [Player { on: On(map), ..Player::EMPTY }; MAX_PLAYERS],
            n: cfg.players as u8,
            phase: Phase::Factions,
            round: 0,
            cur: 0,
            setup_step: 0,
            actions_left: 0,
            turn_done: false,
            leech_yes: false,
            leech_no: false,
            pass_order: cfg.pass_order,
            convert_after: cfg.convert_after_action,
            extra: towns || card || round,
            landscapes: cfg.landscapes,
            loose_spades: cfg.loose_spades,
            landed: false,
            town_marks: [NONE; 4],
            order: [0, 1, 2, 3, 4],
            passes: [0; MAX_PLAYERS],
            n_passed: 0,
            stack: [Pending::Town { player: 0 }; STACK],
            depth: 0,
            scoring: tiles[..6].try_into().unwrap(),
            bonus_free: cards[..cfg.players + 3].iter().fold(0, |m, &c| m | 1 << c),
            bonus_coins: [0; BONUS_COUNT],
            favors_left: FAVORS.each_ref().map(|f| f.2),
            towns_left: std::array::from_fn(|t| (t < BASE_TOWNS || towns) as u8 * TOWN_COPIES[t]),
            power_used: 0,
            cult_spaces: [[0; 2]; 4],
        };
        if !cfg.factions.is_empty() {
            assert_eq!(cfg.factions.len(), cfg.players, "one faction per player");
            for &f in &cfg.factions {
                s.try_apply(Move::PickFaction(f))
                    .expect("factions must exist and differ in colour");
            }
        }
        s
    }

    /// Lets every seat start with other points than 20, as after an auction.
    /// Before anyone has done anything, and with all factions chosen.
    pub fn start_with(&mut self, points: &[i16]) {
        assert_eq!(points.len(), self.n as usize, "points for every seat");
        assert!(self.at_start(), "the game has begun");
        self.seats.iter_mut().zip(points).for_each(|(p, &vp)| p.vp = vp);
    }
    /// Whether all factions are known and nothing was built yet.
    pub fn at_start(&self) -> bool {
        self.players().iter().all(|p| p.faction != NONE && p.all == 0)
    }

    /// The map this game is played on, and its number for `map_of`.
    #[inline(always)]
    pub fn map(&self) -> &'static Map {
        self.on.0
    }
    #[inline(always)]
    pub fn map_number(&self) -> u32 {
        self.on.0.number
    }
    pub fn players(&self) -> &[Player] {
        &self.seats[..self.n as usize]
    }
    /// Direct access for setting up positions; keeping them legal is on you.
    pub fn player_mut(&mut self, seat: usize) -> &mut Player {
        &mut self.seats[seat]
    }
    #[inline(always)]
    pub fn is_over(&self) -> bool {
        self.phase == Phase::Over
    }
    /// Victory points by seat; final once the game is over.
    pub fn scores(&self) -> [i16; MAX_PLAYERS] {
        std::array::from_fn(|i| if i < self.n as usize { self.seats[i].vp } else { 0 })
    }
    #[inline(always)]
    pub fn pending(&self) -> Option<Pending> {
        (self.depth > 0).then(|| self.stack[self.depth as usize - 1])
    }
    /// Seat that has to move next.
    #[inline(always)]
    pub fn to_move(&self) -> usize {
        self.pending().map_or(self.cur, |p| p.player()) as usize
    }

    /// This position as if it were a player's turn now, to see what is ready for
    /// them. None while someone has to choose something, or if they have passed.
    pub fn turn_of(&self, seat: usize) -> Option<State> {
        if self.phase != Phase::Actions || self.pending().is_some() || self.seats[seat].passed {
            return None;
        }
        Some(State { cur: seat as u8, actions_left: 1, turn_done: false, landed: false, ..*self })
    }

    // ---------------------------------------------------------------- helpers

    #[inline(always)]
    fn push(&mut self, p: Pending) {
        self.stack[self.depth as usize] = p;
        self.depth += 1;
    }
    #[inline(always)]
    fn pop(&mut self) {
        self.depth -= 1;
    }
    #[inline(always)]
    fn tile(&self) -> &'static ScoringTile {
        &SCORING[self.scoring[self.round as usize - 1] as usize]
    }
    #[inline(always)]
    pub fn color_of(&self, h: u8) -> u8 {
        let mut c = 0;
        while self.land[c] >> h & 1 == 0 {
            c += 1;
        }
        c as u8
    }
    /// Bridge sites already built on.
    pub(crate) fn bridges_taken(&self) -> u128 {
        let mut m = 0;
        for p in self.players() {
            // Land bridges are nobody else's business.
            for &b in &p.bridges[..p.bridge_count as usize] {
                if (b as usize) < self.map().bridges().len() {
                    m |= 1u128 << b;
                }
            }
        }
        m
    }
    /// How many passed before this player in this round, if they have passed.
    pub fn passed_after(&self, seat: usize) -> Option<usize> {
        self.passes[..self.n_passed as usize].iter().position(|&s| s as usize == seat)
    }
    /// Direct neighbours of `h`, including across anyone's bridge.
    #[inline(always)]
    fn neighbours(&self, h: u8) -> Mask {
        let bit = 1 << h;
        self.players().iter().fold(ADJ[h as usize], |m, p| m | p.across_bridges(bit))
    }
    #[inline(always)]
    pub(crate) fn towns_remain(&self) -> bool {
        self.towns_left.iter().any(|&t| t > 0)
    }

    /// Own structures connected to `seed` by adjacency or own bridges.
    #[inline(always)]
    pub(crate) fn cluster(&self, i: usize, seed: Mask) -> Mask {
        let p = &self.seats[i];
        let river = if p.is(MERMAIDS) { self.river_towns } else { 0 };
        let mut c = seed;
        loop {
            let near = dilate(c);
            let next = c | (near | dilate(near & river) | p.across_bridges(c)) & p.all;
            if next == c {
                return c;
            }
            c = next;
        }
    }
    #[inline(always)]
    fn is_town(&self, i: usize, cluster: Mask) -> bool {
        let p = &self.seats[i];
        let count =
            cluster.count_ones() + (p.has_sanctuary() && cluster >> p.sanctuary & 1 == 1) as u32;
        count >= 4 && p.power_value(cluster) >= p.town_threshold()
    }
    /// Founds or extends a town around `seed` if the rules call for it.
    #[inline(always)]
    fn check_town(&mut self, i: usize, seed: Mask) {
        let c = self.cluster(i, seed);
        if c & self.seats[i].towned != 0 {
            self.seats[i].towned |= c;
            self.grow_town(i, c);
        } else if self.is_town(i, c) && self.towns_remain() {
            self.found_town(i, c);
            self.grow_town(i, c);
        }
    }
    fn found_town(&mut self, i: usize, cluster: Mask) {
        self.seats[i].towned |= cluster;
        self.mark_town(i, cluster);
        self.push(Pending::Town { player: i as u8 });
    }
    /// Remembers that this town has one more tile, so that towns that grow
    /// together keep count of what they had.
    fn mark_town(&mut self, i: usize, cluster: Mask) {
        if !self.landscapes || !self.seats[i].is(SWARMLINGS) {
            return;
        }
        let marks = self.town_marks;
        let free = Bits(cluster).find(|h| !marks.contains(h));
        // Four towns take 24 of the 29 power there is, so there is always room.
        if let (Some(k), Some(h)) = (marks.iter().position(|&m| m == NONE), free) {
            self.town_marks[k] = h;
        }
    }
    /// A town with the Breeding Ground gets a tile at two, three and four times
    /// the power of a town.
    fn grow_town(&mut self, i: usize, cluster: Mask) {
        let p = self.seats[i];
        if !p.is(SWARMLINGS) || cluster & p.landscape_mask() == 0 {
            return;
        }
        let here = |m: &&u8| **m != NONE && cluster >> **m & 1 == 1;
        let have = self.town_marks.iter().filter(here).count() as u32;
        let most = (p.power_value(cluster) / p.town_threshold()).min(4);
        for _ in have..most {
            self.mark_town(i, cluster);
            self.push(Pending::Growth { player: i as u8 });
        }
    }
    /// How many tiles the town with the Swarmlings' Breeding Ground has.
    pub(crate) fn ground_tiles(&self, i: usize) -> u8 {
        let p = &self.seats[i];
        if !p.is(SWARMLINGS) || !p.has_landscape() {
            return 0;
        }
        let cluster = self.cluster(i, p.landscape_mask());
        self.town_marks.iter().filter(|&&m| m != NONE && cluster >> m & 1 == 1).count() as u8
    }
    /// The cluster Mermaids could turn into a town by skipping river hex `r`.
    fn river_cluster(&self, i: usize, r: u8) -> Option<Mask> {
        let p = &self.seats[i];
        let shore = ADJ[r as usize] & p.all;
        if shore == 0 || shore & p.towned != 0 {
            return None;
        }
        let c = self.cluster(i, shore);
        (c & p.towned == 0 && self.is_town(i, c)).then_some(c)
    }
    pub(crate) fn river_sites(&self, i: usize) -> Mask {
        let p = &self.seats[i];
        if !p.is(MERMAIDS) || p.all.count_ones() < 3 || !self.towns_remain() {
            return 0;
        }
        let near = dilate(p.all & !p.towned) & self.map().river & !self.river_towns & !p.all;
        Bits(near).filter(|&r| self.river_cluster(i, r).is_some()).fold(0, |m, r| m | 1 << r)
    }

    /// Whether some other player already holds the top of the track.
    #[inline(always)]
    fn top_taken(&self, track: usize) -> bool {
        self.players().iter().any(|p| p.cults[track] == 10)
    }
    /// Moves up a cult track. The top needs a key and holds one player.
    #[inline(always)]
    fn advance_cult(&mut self, i: usize, track: usize, steps: u8) {
        let from = self.seats[i].cults[track];
        let mut to = (from + steps).min(10);
        if to == 10 && from < 10 && (self.seats[i].free_keys() == 0 || self.top_taken(track)) {
            to = 9;
        }
        let crossed = |at: u8, power: u8| if from < at && to >= at { power } else { 0 };
        let power = crossed(3, 1) + crossed(5, 2) + crossed(7, 2) + crossed(10, 3);
        let p = &mut self.seats[i];
        p.cults[track] = to;
        p.gain_power(power);
        if to == 10 && from < 10 && p.is(AUREN) && p.has_landscape() {
            p.vp += 4;
        }
    }

    /// Scoring and special effects for `n` spades, `paid` of them bought.
    #[inline(always)]
    fn score_spades(&mut self, i: usize, n: u8, paid: u8) {
        let vp = self.tile().spade * n;
        let p = &mut self.seats[i];
        p.vp += vp as i16;
        match p.faction {
            HALFLINGS => p.vp += n as i16,
            DARKLINGS => p.vp += 2 * paid as i16,
            ALCHEMISTS if p.has_stronghold() => p.gain_power(2 * n),
            _ => {}
        }
    }

    /// The player as far as the reach of spades in hand is concerned: without
    /// what was just built with them, and without the shipping card outside the
    /// action phase.
    #[inline(always)]
    fn digger(&self, i: usize, fresh: u8) -> Player {
        let mut p = self.seats[i];
        if fresh != NONE {
            p.all &= !(1 << fresh);
        }
        if self.landed {
            p.all &= !p.landscape_mask();
            p.landscape = NONE;
        }
        if self.phase == Phase::CultSpades {
            p.bonus = NONE;
        }
        p
    }

    /// Land that spades in hand reach freely, and by a tunnel or carpet.
    #[inline(always)]
    fn spade_reach(&self, i: usize, extra: bool, fresh: u8, tunnel: u8) -> (Mask, Mask) {
        let p = self.digger(i, fresh);
        let reach = p.reach();
        if tunnel != NONE {
            (reach | 1 << tunnel, 0)
        } else if (extra || self.tunnels_free(i)) && p.skip_range() > 0 {
            (reach, p.skip_reach(reach))
        } else {
            (reach, 0)
        }
    }

    /// The Great Tunnel lets Dwarves tunnel with spades from cults, for free.
    #[inline(always)]
    fn tunnels_free(&self, i: usize) -> bool {
        let p = &self.seats[i];
        self.phase == Phase::CultSpades && p.is(DWARVES) && p.has_landscape()
    }
    /// (workers, priests) for one tunnel or carpet flight at this moment.
    #[inline(always)]
    fn skip_cost(&self, i: usize) -> (u8, u8) {
        if self.tunnels_free(i) {
            (0, 0)
        } else {
            self.seats[i].skip_cost()
        }
    }

    /// Whether the player to move only reaches `h` by a tunnel or carpet, with an
    /// ordinary action.
    pub fn skips(&self, h: u8) -> bool {
        let i = self.to_move();
        self.pending().is_none()
            && self.seats[i].skip_range() > 0
            && self.spade_reach(i, true, NONE, NONE).0 >> h & 1 == 0
    }

    /// Pays for a tunnel or carpet if `h` cannot be reached otherwise.
    #[inline(always)]
    fn pay_skip(&mut self, i: usize, h: u8, fresh: u8, tunnel: u8) -> bool {
        let pays = self.seats[i].skip_range() > 0
            && self.spade_reach(i, true, fresh, tunnel).0 >> h & 1 == 0;
        if pays {
            let (w, pr) = self.skip_cost(i);
            // The free tunnel with spades from cults gives no points.
            let vp = if self.tunnels_free(i) { 0 } else { 4 };
            let p = &mut self.seats[i];
            p.workers -= w;
            p.priests -= pr;
            p.vp += vp;
            if p.flight_coins() > 0 {
                self.push(Pending::FlightCoins { player: i as u8 });
            }
        }
        pays
    }

    /// Everything that follows from a structure appearing or changing at `h`.
    /// Later pushes are resolved first: town, favor tile, then leeching.
    fn structure_changed(&mut self, i: usize, h: u8, kind: u8) {
        let tile = self.tile();
        let p = &mut self.seats[i];
        let vp = match kind {
            LANDSCAPE if !p.is(DARKLINGS) => 0,
            DWELLING | LANDSCAPE => tile.dwelling + 2 * p.has_favor(FAVOR_DWELLING_VP) as u8,
            TRADING => tile.trading + 3 * p.has_favor(FAVOR_TRADING_VP) as u8,
            TEMPLE => tile.temple,
            _ => tile.big,
        };
        p.vp += vp as i16;

        let near = self.neighbours(h);
        if near & self.occupied & !self.seats[i].all != 0 {
            self.leech_yes = false;
            self.leech_no = false;
            if self.seats[i].is(CULTISTS) {
                self.push(Pending::CultistReward { player: i as u8 });
            }
            let n = self.n as usize;
            let at = self.order[..n].iter().position(|&s| s as usize == i).unwrap();
            // Reversed, so the next player in turn order decides first.
            for k in (1..n).rev() {
                let q = self.order[if at + k >= n { at + k - n } else { at + k }] as usize;
                let p = &self.seats[q];
                let amount = p.power_value(near) as u8;
                if amount > 0 {
                    let coin = p.is(NOMADS) && near & p.landscape_mask() != 0;
                    self.push(Pending::Leech { player: q as u8, amount, coin });
                }
            }
        }
        if kind == TEMPLE || kind == SANCTUARY {
            self.push(Pending::Favor { player: i as u8 });
            if self.seats[i].is(CHAOS_MAGICIANS) {
                self.push(Pending::Favor { player: i as u8 });
            }
        }
        self.check_town(i, 1 << h);
    }

    fn add_dwelling(&mut self, i: usize, h: u8, free: bool) {
        let p = &mut self.seats[i];
        if !free {
            p.pay(p.def().cost[0]);
        }
        p.all |= 1 << h;
        self.occupied |= 1 << h;
        self.structure_changed(i, h, DWELLING);
    }

    /// Whether this player can place the special landscape in this turn, as far
    /// as buildings go. What must be there first has to be there now: a temple
    /// that became a sanctuary no longer counts.
    #[inline(always)]
    pub(crate) fn landscape_open(&self, i: usize) -> bool {
        let p = &self.seats[i];
        self.landscapes
            && !p.has_landscape()
            && self.phase == Phase::Actions
            && match p.faction {
                ALCHEMISTS | DARKLINGS | HALFLINGS => p.has_stronghold(),
                SWARMLINGS => p.has_sanctuary(),
                NOMADS => p.trading != 0,
                GIANTS => p.temples != 0,
                WITCHES => p.temples.count_ones() >= 2,
                // Only when they build their stronghold.
                CHAOS_MAGICIANS => false,
                _ => true,
            }
    }
    /// River hexes for the Mermaids' Coral Reef.
    #[inline(always)]
    fn reef_sites(&self, i: usize, fresh: u8) -> Mask {
        let place = fresh == NONE || self.loose_spades;
        if self.seats[i].is(MERMAIDS) && place && self.landscape_open(i) {
            dilate(self.digger(i, fresh).all) & self.map().river & !self.occupied
        } else {
            0
        }
    }
    /// Spades for the special landscape on this hex.
    fn landscape_spades(&self, i: usize, h: u8) -> u8 {
        if self.map().river >> h & 1 == 1 {
            return 1;
        }
        let p = &self.seats[i];
        p.spades_for(h, self.color_of(h), p.def().color)
    }
    /// Places the special landscape with spades, up to `free` of them in hand.
    fn dig_landscape(&mut self, i: usize, h: u8, free: u8) {
        let need = self.landscape_spades(i, h);
        let bought = need.saturating_sub(free);
        self.buy_spades(i, bought);
        if self.map().land >> h & 1 == 1 {
            self.recolor(h, self.seats[i].def().color);
        }
        self.score_spades(i, need, bought);
        self.landed = true;
        self.add_landscape(i, h);
    }
    fn add_landscape(&mut self, i: usize, h: u8) {
        let p = &mut self.seats[i];
        p.landscape = h;
        p.all |= 1 << h;
        self.occupied |= 1 << h;
        match p.faction {
            GIANTS if p.dig < p.def().max_dig => {
                p.dig += 1;
                p.vp += 6;
            }
            ALCHEMISTS => self.push(Pending::Workshop { player: i as u8, ship: true, dig: true }),
            _ => {}
        }
        self.structure_changed(i, h, LANDSCAPE);
    }

    fn upgrade(&mut self, i: usize, h: u8, to: u8) {
        let bit = 1 << h;
        let p = &mut self.seats[i];
        match to {
            TRADING => p.trading |= bit,
            TEMPLE => {
                p.trading &= !bit;
                p.temples |= bit;
            }
            STRONGHOLD => {
                p.trading &= !bit;
                p.stronghold = h;
                match p.faction {
                    ALCHEMISTS => p.gain_power(12),
                    CULTISTS => p.vp += 7,
                    MERMAIDS => self.advance_shipping(i),
                    DARKLINGS => self.push(Pending::Ordain { player: i as u8 }),
                    AUREN => self.push(Pending::Favor { player: i as u8 }),
                    CHAOS_MAGICIANS if self.landscapes => {
                        self.push(Pending::Portal { player: i as u8 });
                    }
                    HALFLINGS => self.push(Pending::Spades {
                        player: i as u8,
                        count: 3,
                        build: true,
                        extra: false,
                        fresh: NONE,
                        tunnel: NONE,
                        home: false,
                    }),
                    _ => {}
                }
            }
            _ => {
                p.temples &= !bit;
                p.sanctuary = h;
            }
        }
        self.structure_changed(i, h, to);
    }

    fn advance_shipping(&mut self, i: usize) {
        let p = &mut self.seats[i];
        if p.ship < p.def().max_ship {
            p.ship += 1;
            p.vp += p.ship as i16 + !p.is(MERMAIDS) as i16;
        }
    }

    fn add_bridge(&mut self, i: usize, b: u8) {
        let (u, v) = self.map().links()[b as usize];
        let p = &mut self.seats[i];
        p.bridges[p.bridge_count as usize] = b;
        p.bridge_count += 1;
        // Only a bridge between two own structures can join clusters.
        if p.all >> u & p.all >> v & 1 == 1 {
            self.check_town(i, 1 << u);
        }
    }

    /// What the player to move pays for `m`, before any gains. Follow-up
    /// moves that spend spades in hand are only charged for the extra ones.
    pub fn price(&self, m: Move) -> Price {
        let p = &self.seats[self.to_move()];
        let d = p.def();
        let of = |(w, c): (u8, u8)| Price { workers: w, coins: c, priests: 0, power: 0 };
        let none = of((0, 0));
        let (free, extra, fresh, tunnel) = match self.pending() {
            Some(Pending::Spades { count, extra, fresh, tunnel, .. }) => {
                (count, extra, fresh, tunnel)
            }
            _ => (0, true, NONE, NONE),
        };
        let skip = |hex: u8, mut price: Price| {
            if extra
                && p.skip_range() > 0
                && self.spade_reach(self.to_move(), true, fresh, tunnel).0 >> hex & 1 == 0
            {
                let (w, pr) = p.skip_cost();
                price.workers += w;
                price.priests += pr;
            }
            price
        };
        let spades = |need: u8, price: &mut Price| {
            let bought = need.saturating_sub(free);
            if p.is(DARKLINGS) {
                price.priests += bought;
            } else {
                price.workers += bought * (3 - p.dig);
            }
        };
        let priest = !matches!(self.pending(), Some(Pending::Workshop { .. })) as u8;
        match m {
            Move::Build(h) => skip(h, of(d.cost[0])),
            Move::Transform { hex, color, build } => {
                let mut price = of(if build { d.cost[0] } else { (0, 0) });
                spades(p.spades_for(hex, self.color_of(hex), color), &mut price);
                skip(hex, price)
            }
            Move::Landscape(_) if matches!(self.pending(), Some(Pending::Portal { .. })) => none,
            Move::Landscape(h) => {
                let mut price = none;
                spades(self.landscape_spades(self.to_move(), h), &mut price);
                if self.map().land >> h & 1 == 1 {
                    price = skip(h, price);
                }
                price
            }
            Move::AdvanceShipping => Price { priests: priest, ..of((0, 4)) },
            Move::AdvanceDigging => Price { priests: priest, ..of((2, d.dig_coins)) },
            Move::Upgrade { hex, to } => {
                let (w, c) = d.cost[to as usize];
                let alone = to == TRADING && self.neighbours(hex) & self.occupied & !p.all == 0;
                of((w, if alone { 2 * c } else { c }))
            }
            Move::SendPriest { .. } => Price { priests: 1, ..none },
            Move::PowerBridge(_) => Price { power: ACT_COST[0], ..none },
            Move::PowerAction(a) => Price { power: ACT_COST[a as usize], ..none },
            Move::EngineerBridge(_) => of((2, 0)),
            Move::Sandstorm { build: true, .. } => of(d.cost[0]),
            Move::Ordain(k) => of((k, 0)),
            _ => none,
        }
    }

    // -------------------------------------------------------- move generation

    /// Fills `out` with every legal move. Never empty unless the game is over.
    pub fn legal_moves(&self, out: &mut MoveList) {
        out.clear();
        if let Some(p) = self.pending() {
            return self.gen_pending(p, out);
        }
        let i = self.cur as usize;
        match self.phase {
            Phase::Factions => {
                let taken = self.players().iter().filter(|p| p.faction != NONE);
                let colors = taken.fold(0u8, |m, p| m | 1 << p.def().color);
                for (f, d) in FACTIONS.iter().enumerate() {
                    if colors >> d.color & 1 == 0 {
                        out.push(Move::PickFaction(f as u8));
                    }
                }
            }
            Phase::Placement => {
                let home = self.land[self.seats[i].def().color as usize];
                Bits(home & !self.occupied).for_each(|h| out.push(Move::Place(h)));
            }
            Phase::BonusCards => {
                Bits(self.bonus_free as Mask).for_each(|b| out.push(Move::PickBonus(b)));
            }
            Phase::Actions => {
                if self.actions_left > 0 {
                    self.gen_actions(i, out);
                } else {
                    out.push(Move::EndTurn);
                }
                self.gen_free(i, out);
            }
            Phase::CultSpades | Phase::Over => {}
        }
    }

    /// Burning, converting and the Mermaids' river towns.
    fn gen_free(&self, i: usize, out: &mut MoveList) {
        let p = &self.seats[i];
        if p.bowls[1] >= 2 {
            out.push(Move::Burn);
        }
        let room = p.priests + p.priests_out < MAX_PRIESTS;
        let mut conv = |ok: bool, c: Conv| {
            if ok {
                out.push(Move::Convert(c));
            }
        };
        conv(p.bowls[2] >= 1, Conv::PowerToCoin);
        conv(p.bowls[2] >= 3, Conv::PowerToWorker);
        conv(p.bowls[2] >= 5 && room, Conv::PowerToPriest);
        conv(p.priests >= 1, Conv::PriestToWorker);
        conv(p.workers >= 1, Conv::WorkerToCoin);
        if p.is(ALCHEMISTS) {
            conv(p.vp >= 1, Conv::VpToCoin);
            conv(p.coins >= 2, Conv::CoinsToVp);
        }
        Bits(self.river_sites(i)).for_each(|r| out.push(Move::RiverTown(r)));
    }

    fn has_free_moves(&self, i: usize) -> bool {
        let p = &self.seats[i];
        p.bowls[1] >= 2
            || p.bowls[2] >= 1
            || p.priests >= 1
            || p.workers >= 1
            || p.is(ALCHEMISTS) && (p.vp >= 1 || p.coins >= 2)
            || self.river_sites(i) != 0
    }

    fn gen_pending(&self, pending: Pending, out: &mut MoveList) {
        match pending {
            Pending::Leech { player, amount, coin } => {
                if !coin || self.leech_gain(player as usize, amount) > 0 {
                    out.push(Move::Leech(true));
                }
                out.push(Move::Leech(false));
                if coin {
                    out.push(Move::LeechCoin);
                }
            }
            Pending::CultistReward { .. } => unreachable!("resolved by settle"),
            Pending::CultStep { .. } => (0..4).for_each(|c| out.push(Move::CultStep(c))),
            Pending::Keys { tracks, .. } => {
                Bits(tracks as Mask).for_each(|c| out.push(Move::CultStep(c)));
            }
            Pending::Favor { player } => {
                Bits(self.favors_open(player as usize) as Mask)
                    .for_each(|f| out.push(Move::TakeFavor(f)));
            }
            Pending::TownReward { .. } => {
                out.push(Move::TownPoints);
                (0..4).for_each(|c| out.push(Move::TownCult(c)));
            }
            Pending::Portal { player } => {
                let home = self.land[self.seats[player as usize].def().color as usize];
                Bits(home & !self.occupied).for_each(|h| out.push(Move::Landscape(h)));
                out.push(Move::Stop);
            }
            Pending::Workshop { player, ship, dig } => {
                let i = player as usize;
                let p = &self.seats[i];
                if ship && p.ship < p.def().max_ship && p.coins >= 4 {
                    out.push(Move::AdvanceShipping);
                }
                if dig && p.dig < p.def().max_dig && p.can_pay((2, p.def().dig_coins)) {
                    out.push(Move::AdvanceDigging);
                }
                out.push(Move::Stop);
                self.gen_free(i, out);
            }
            Pending::Town { .. } | Pending::Growth { .. } => {
                for (t, &left) in self.towns_left.iter().enumerate() {
                    if left > 0 {
                        out.push(Move::TakeTown(t as u8));
                    }
                }
            }
            Pending::Spades { player, count, build, extra, fresh, tunnel, home } => {
                let i = player as usize;
                let (reach, skip) = self.spade_reach(i, extra, fresh, tunnel);
                self.gen_transforms(i, reach, skip, count, build, extra, home, out);
                self.gen_reef(i, count, extra, fresh, out);
                out.push(Move::Stop);
                if self.phase == Phase::Actions {
                    self.gen_free(i, out);
                }
            }
            Pending::MayBuild { player, hex } => {
                let i = player as usize;
                if self.seats[i].can_build_dwelling() {
                    out.push(Move::Build(hex));
                }
                out.push(Move::Stop);
                self.gen_free(i, out);
            }
            Pending::Ordain { player } => {
                let p = &self.seats[player as usize];
                let room = MAX_PRIESTS - p.priests - p.priests_out;
                (0..=3.min(p.workers).min(room)).for_each(|k| out.push(Move::Ordain(k)));
            }
            Pending::FlightCoins { .. } => unreachable!("resolved in settle"),
        }
    }

    fn favors_open(&self, i: usize) -> u16 {
        let mut m = 0;
        for (f, &left) in self.favors_left.iter().enumerate() {
            m |= ((left > 0) as u16) << f;
        }
        m & !self.seats[i].favors
    }

    /// The Mermaids' Coral Reef, for one spade.
    #[inline(always)]
    fn gen_reef(&self, i: usize, free: u8, extra: bool, fresh: u8, out: &mut MoveList) {
        let p = &self.seats[i];
        if free > 0 || extra && p.workers >= 3 - p.dig {
            Bits(self.reef_sites(i, fresh)).for_each(|h| out.push(Move::Landscape(h)));
        }
    }

    /// Terraforming options with `free` spades in hand; `extra` allows buying
    /// more. `skip` holds hexes that also need a tunnel or carpet.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn gen_transforms(
        &self,
        i: usize,
        reach: Mask,
        skip: Mask,
        free: u8,
        build: bool,
        extra: bool,
        home_only: bool,
        out: &mut MoveList,
    ) {
        let p = &self.seats[i];
        let def = p.def();
        let home = def.color;
        let extra = extra && (build || self.loose_spades);
        let build = build && p.dwellings().count_ones() < MAX_DWELLINGS;
        let (dw, dc) = def.cost[0];
        let darkling = p.is(DARKLINGS);
        let unit = 3 - p.dig;
        // One action builds one thing: a dwelling or the special landscape.
        let built = matches!(self.pending(), Some(Pending::Spades { fresh, .. }) if fresh != NONE);
        let place = !p.is(MERMAIDS) && (!built || self.loose_spades) && self.landscape_open(i);

        // `off`: a spade less from two on, next to the Halflings' Driller.
        let mut emit = |hexes: Mask, workers: u8, priests: u8, coins: u16, off: u8| {
            let hexes = hexes & !self.occupied;
            if hexes == 0 {
                return;
            }
            let max_extra = match (extra, darkling) {
                (false, _) => 0,
                (true, true) => priests,
                (true, false) => workers / unit,
            };
            if free + max_extra == 0 {
                return;
            }
            for from in 0..7u8 {
                let here = hexes & self.land[from as usize];
                if here == 0 {
                    continue;
                }
                for color in 0..7u8 {
                    if color == from || home_only && color != home {
                        continue;
                    }
                    let need = if p.is(GIANTS) { 2 } else { wheel_distance(from, color) };
                    let need = if need > 1 { need - off } else { need };
                    let bought = need.saturating_sub(free);
                    if bought > max_extra {
                        continue;
                    }
                    let left = if darkling { workers } else { workers - bought * unit };
                    let with_build = build && color == home && left >= dw && coins >= dc as u16;
                    for hex in Bits(here) {
                        out.push(Move::Transform { hex, color, build: false });
                        if with_build {
                            out.push(Move::Transform { hex, color, build: true });
                        }
                        if place && color == home {
                            out.push(Move::Landscape(hex));
                        }
                    }
                }
            }
        };
        let drilled = p.drilled();
        if drilled != 0 {
            emit(reach & drilled, p.workers, p.priests, p.coins, 1);
        }
        emit(reach & !drilled, p.workers, p.priests, p.coins, 0);
        if skip != 0 {
            let (w, pr) = self.skip_cost(i);
            if p.workers >= w && p.priests >= pr {
                emit(skip, p.workers - w, p.priests - pr, p.coins, 0);
            }
        }
    }

    /// Whether spades in hand can change any hex at all.
    pub(crate) fn spades_usable(
        &self,
        i: usize,
        count: u8,
        extra: bool,
        fresh: u8,
        tunnel: u8,
    ) -> bool {
        let p = &self.seats[i];
        if p.is(GIANTS) && count < 2 && !(extra && p.workers >= 3 - p.dig) {
            return false;
        }
        let (reach, skip) = self.spade_reach(i, extra, fresh, tunnel);
        let (w, pr) = self.skip_cost(i);
        reach & !self.occupied != 0
            || self.reef_sites(i, fresh) != 0
            || skip & !self.occupied != 0 && p.workers >= w && p.priests >= pr
    }

    fn gen_actions(&self, i: usize, out: &mut MoveList) {
        let p = &self.seats[i];
        let def = p.def();
        let home = self.land[def.color as usize];
        let open = !self.occupied;

        // Passing
        if self.round == ROUNDS {
            out.push(Move::Pass(PASS_FINAL));
        } else {
            Bits(self.bonus_free as Mask).for_each(|b| out.push(Move::Pass(b)));
        }

        // Terraform and build
        let reach = p.reach();
        let skip = if p.skip_range() > 0 { p.skip_reach(reach) } else { 0 };
        if p.can_build_dwelling() {
            Bits(reach & home & open).for_each(|h| out.push(Move::Build(h)));
        }
        if skip != 0 && p.dwellings().count_ones() < MAX_DWELLINGS {
            let ((w, pr), (dw, dc)) = (p.skip_cost(), def.cost[0]);
            if p.workers >= w + dw && p.priests >= pr && p.coins >= dc as u16 {
                Bits(skip & home & open).for_each(|h| out.push(Move::Build(h)));
            }
        }
        self.gen_transforms(i, reach, skip, 0, true, true, false, out);
        self.gen_reef(i, 0, true, NONE, out);

        // Tracks
        if p.priests >= 1 {
            if p.ship < def.max_ship && p.coins >= 4 {
                out.push(Move::AdvanceShipping);
            }
            if p.dig < def.max_dig && p.can_pay((2, def.dig_coins)) {
                out.push(Move::AdvanceDigging);
            }
            for cult in 0..4u8 {
                let [three, twos] = self.cult_spaces[cult as usize];
                if three == 0 {
                    out.push(Move::SendPriest { cult, steps: 3 });
                }
                if twos < 3 {
                    out.push(Move::SendPriest { cult, steps: 2 });
                }
                out.push(Move::SendPriest { cult, steps: 1 });
            }
        }

        // Upgrades
        let dwellings = p.dwellings();
        let trading_room = p.trading.count_ones() < MAX_TRADING;
        let (tw, tc) = def.cost[TRADING as usize];
        if trading_room && p.can_pay((tw, tc)) {
            let mut sites = dwellings;
            if !p.can_pay((tw, 2 * tc)) {
                // Only the ones next to an opponent, who may be across a bridge.
                let others = self.occupied & !p.all;
                let bridged = self.players().iter().fold(0, |m, q| m | q.across_bridges(others));
                sites &= dilate(others) | bridged;
            }
            Bits(sites).for_each(|hex| out.push(Move::Upgrade { hex, to: TRADING }));
        }
        if p.trading != 0 {
            if p.temples.count_ones() < MAX_TEMPLES && p.can_pay(def.cost[TEMPLE as usize]) {
                Bits(p.trading).for_each(|hex| out.push(Move::Upgrade { hex, to: TEMPLE }));
            }
            if !p.has_stronghold() && p.can_pay(def.cost[STRONGHOLD as usize]) {
                Bits(p.trading).for_each(|hex| out.push(Move::Upgrade { hex, to: STRONGHOLD }));
            }
        }
        if p.temples != 0 && !p.has_sanctuary() && p.can_pay(def.cost[SANCTUARY as usize]) {
            Bits(p.temples).for_each(|hex| out.push(Move::Upgrade { hex, to: SANCTUARY }));
        }

        // Shared power actions
        let ready = |a: u8| p.bowls[2] >= ACT_COST[a as usize] && self.power_used >> a & 1 == 0;
        let power_bridge = ready(0);
        let engineer_bridge = p.is(ENGINEERS) && p.workers >= 2;
        if (power_bridge || engineer_bridge) && (p.bridge_count as usize) < MAX_BRIDGES {
            let taken = self.bridges_taken();
            for (b, &(u, v)) in self.map().bridges().iter().enumerate() {
                if (p.all >> u | p.all >> v) & 1 == 1 && taken >> b & 1 == 0 {
                    if power_bridge {
                        out.push(Move::PowerBridge(b as u8));
                    }
                    if engineer_bridge {
                        out.push(Move::EngineerBridge(b as u8));
                    }
                }
            }
            if p.is(ENGINEERS) && p.has_landscape() {
                let own = &p.bridges[..p.bridge_count as usize];
                for (b, &(u, v)) in
                    self.map().links().iter().enumerate().skip(self.map().bridges().len())
                {
                    let b = b as u8;
                    if (u == p.landscape || v == p.landscape) && !own.contains(&b) {
                        if power_bridge {
                            out.push(Move::PowerBridge(b));
                        }
                        if engineer_bridge {
                            out.push(Move::EngineerBridge(b));
                        }
                    }
                }
            }
        }
        if ready(1) && p.priests + p.priests_out < MAX_PRIESTS {
            out.push(Move::PowerAction(1));
        }
        for a in [2, 3] {
            if ready(a) {
                out.push(Move::PowerAction(a));
            }
        }
        for a in [4, 5] {
            if ready(a) && self.spades_usable(i, a - 3, true, NONE, NONE) {
                out.push(Move::PowerAction(a));
            }
        }

        // Card, tile and stronghold actions
        if p.used & USED_BONUS == 0 {
            if p.bonus == BONUS_SPADE && self.spades_usable(i, 1, true, NONE, NONE) {
                out.push(Move::BonusSpade);
            } else if p.bonus == BONUS_CULT {
                (0..4).for_each(|c| out.push(Move::BonusCult(c)));
            }
        }
        if p.has_favor(FAVOR_CULT_ACTION) && p.used & USED_FAVOR == 0 {
            (0..4).for_each(|c| out.push(Move::FavorCult(c)));
        }
        if p.has_stronghold() && p.used & USED_STRONGHOLD == 0 {
            match p.faction {
                WITCHES if dwellings.count_ones() < MAX_DWELLINGS => {
                    Bits(home & open).for_each(|h| out.push(Move::WitchRide(h)));
                }
                NOMADS => {
                    let build = p.can_build_dwelling();
                    let place = self.landscape_open(i);
                    for hex in Bits(dilate(p.all) & self.map().land & open & !home) {
                        out.push(Move::Sandstorm { hex, build: false });
                        if build {
                            out.push(Move::Sandstorm { hex, build: true });
                        }
                        if place {
                            out.push(Move::SandstormCamp(hex));
                        }
                    }
                }
                GIANTS if reach & open != 0 => out.push(Move::GiantSpades),
                SWARMLINGS if trading_room => {
                    Bits(dwellings).for_each(|h| out.push(Move::SwarmUpgrade(h)));
                }
                AUREN => (0..4).for_each(|c| out.push(Move::AurenCult(c))),
                CHAOS_MAGICIANS => out.push(Move::DoubleTurn),
                _ => {}
            }
        }
    }

    // ---------------------------------------------------------- playing moves

    /// Applies `m` after checking that it is legal.
    pub fn try_apply(&mut self, m: Move) -> Result<(), IllegalMove> {
        let mut legal = MoveList::new();
        self.legal_moves(&mut legal);
        if !legal.contains(&m) {
            return Err(IllegalMove(m));
        }
        self.apply(m);
        Ok(())
    }

    /// Applies a move that came from `legal_moves`. For any other move the
    /// result is unspecified (a panic or a nonsensical state, never undefined
    /// behaviour); use `try_apply` for untrusted input.
    pub fn apply(&mut self, m: Move) {
        let i = self.to_move();
        match m {
            Move::Burn => {
                let p = &mut self.seats[i];
                p.bowls[1] -= 2;
                p.bowls[2] += 1;
                return;
            }
            Move::Convert(c) => return self.convert(i, c),
            Move::RiverTown(r) => {
                let c = self.river_cluster(i, r).expect("legal river town");
                self.river_towns |= 1 << r;
                self.found_town(i, c);
                return;
            }
            _ => {}
        }
        if let Some(p) = self.pending() {
            self.pop();
            self.apply_pending(i, p, m);
        } else if self.phase == Phase::Actions {
            if m == Move::EndTurn {
                self.turn_done = true;
            } else {
                self.actions_left -= 1;
                self.apply_action(i, m);
            }
        } else {
            self.apply_setup(i, m);
        }
        self.settle();
    }

    fn convert(&mut self, i: usize, c: Conv) {
        let p = &mut self.seats[i];
        match c {
            Conv::PowerToCoin => {
                p.spend_power(1);
                p.coins += 1;
            }
            Conv::PowerToWorker => {
                p.spend_power(3);
                p.workers += 1;
            }
            Conv::PowerToPriest => {
                p.spend_power(5);
                p.priests += 1;
            }
            Conv::PriestToWorker => {
                p.priests -= 1;
                p.workers += 1;
            }
            Conv::WorkerToCoin => {
                p.workers -= 1;
                p.coins += 1;
            }
            Conv::VpToCoin => {
                p.vp -= 1;
                p.coins += 1;
            }
            Conv::CoinsToVp => {
                p.coins -= 2;
                p.vp += 1;
            }
        }
    }

    fn apply_setup(&mut self, i: usize, m: Move) {
        match m {
            Move::PickFaction(f) => {
                let d = &FACTIONS[f as usize];
                self.seats[i] = Player {
                    faction: f,
                    coins: d.coins as u16,
                    workers: d.workers,
                    priests: d.priests,
                    bowls: [d.bowls[0], d.bowls[1], 0],
                    ship: d.ship,
                    cults: d.cults,
                    on: self.on,
                    ..Player::EMPTY
                };
                self.cur += 1;
                if self.cur == self.n {
                    self.phase = Phase::Placement;
                    self.setup_step = 0;
                    self.next_placement();
                }
            }
            Move::Place(h) => {
                self.seats[i].all |= 1 << h;
                self.occupied |= 1 << h;
                self.setup_step += 1;
                self.next_placement();
            }
            Move::PickBonus(b) => {
                self.seats[i].bonus = b;
                self.bonus_free &= !(1 << b);
                if self.cur == 0 {
                    self.start_round();
                } else {
                    self.cur -= 1;
                }
            }
            _ => panic!("not a setup move: {m}"),
        }
    }

    /// One dwelling each clockwise, one each back, then the Nomads' third and
    /// finally the Chaos Magicians' only one.
    fn next_placement(&mut self) {
        let n = self.n;
        while self.setup_step < 2 * n + 2 {
            let s = self.setup_step;
            let seat = match s {
                _ if s < n => Some(s),
                _ if s < 2 * n => Some(2 * n - 1 - s),
                _ => {
                    let f = if s == 2 * n { NOMADS } else { CHAOS_MAGICIANS };
                    self.players().iter().position(|p| p.is(f)).map(|k| k as u8)
                }
            };
            if let Some(k) = seat {
                if s > 2 * n || !self.seats[k as usize].is(CHAOS_MAGICIANS) {
                    self.cur = k;
                    return;
                }
            }
            self.setup_step += 1;
        }
        self.phase = Phase::BonusCards;
        self.cur = n - 1;
    }

    fn apply_action(&mut self, i: usize, m: Move) {
        let me = i as u8;
        match m {
            Move::Build(h) => {
                self.pay_skip(i, h, NONE, NONE);
                self.add_dwelling(i, h, false);
            }
            Move::Transform { hex, color, build } => {
                self.pay_skip(i, hex, NONE, NONE);
                self.transform(i, hex, color, build, 0, true);
            }
            Move::Landscape(h) => {
                if self.map().land >> h & 1 == 1 {
                    self.pay_skip(i, h, NONE, NONE);
                }
                self.dig_landscape(i, h, 0);
            }
            Move::AdvanceShipping => {
                self.seats[i].priests -= 1;
                self.seats[i].coins -= 4;
                self.advance_shipping(i);
            }
            Move::AdvanceDigging => {
                let p = &mut self.seats[i];
                p.priests -= 1;
                p.pay((2, p.def().dig_coins));
                p.dig += 1;
                p.vp += 6;
            }
            Move::Upgrade { hex, to } => {
                let near_opponent =
                    to != TRADING || self.neighbours(hex) & self.occupied & !self.seats[i].all != 0;
                let p = &mut self.seats[i];
                let (w, c) = p.def().cost[to as usize];
                p.pay((w, if near_opponent { c } else { 2 * c }));
                self.upgrade(i, hex, to);
            }
            Move::SendPriest { cult, steps } => {
                let p = &mut self.seats[i];
                p.priests -= 1;
                if steps > 1 {
                    p.priests_out += 1;
                    self.cult_spaces[cult as usize][3 - steps as usize] += 1;
                }
                self.advance_cult(i, cult as usize, steps);
            }
            Move::PowerBridge(b) => {
                self.use_power_action(i, 0);
                self.add_bridge(i, b);
            }
            Move::EngineerBridge(b) => {
                self.seats[i].workers -= 2;
                self.add_bridge(i, b);
            }
            Move::PowerAction(a) => {
                self.use_power_action(i, a);
                match a {
                    1 => self.seats[i].gain_priests(1),
                    2 => self.seats[i].workers += 2,
                    3 => self.seats[i].coins += 7,
                    _ => self.push_spades(me, a - 3),
                }
            }
            Move::BonusSpade => {
                self.seats[i].used |= USED_BONUS;
                self.push_spades(me, 1);
            }
            Move::BonusCult(c) => {
                self.seats[i].used |= USED_BONUS;
                self.advance_cult(i, c as usize, 1);
            }
            Move::FavorCult(c) => {
                self.seats[i].used |= USED_FAVOR;
                self.advance_cult(i, c as usize, 1);
            }
            Move::Pass(card) => self.pass(i, card),
            Move::WitchRide(h) => {
                self.seats[i].used |= USED_STRONGHOLD;
                self.add_dwelling(i, h, true);
            }
            Move::Sandstorm { hex, build } => {
                self.seats[i].used |= USED_STRONGHOLD;
                self.recolor(hex, self.seats[i].def().color);
                if build {
                    self.add_dwelling(i, hex, false);
                }
            }
            Move::SandstormCamp(h) => {
                self.seats[i].used |= USED_STRONGHOLD;
                self.recolor(h, self.seats[i].def().color);
                self.add_landscape(i, h);
            }
            Move::GiantSpades => {
                self.seats[i].used |= USED_STRONGHOLD;
                self.push_spades(me, 2);
            }
            Move::SwarmUpgrade(h) => {
                self.seats[i].used |= USED_STRONGHOLD;
                self.upgrade(i, h, TRADING);
            }
            Move::AurenCult(c) => {
                self.seats[i].used |= USED_STRONGHOLD;
                self.advance_cult(i, c as usize, 2);
            }
            Move::DoubleTurn => {
                self.seats[i].used |= USED_STRONGHOLD;
                self.actions_left += 2;
            }
            _ => panic!("not an action: {m}"),
        }
    }

    fn push_spades(&mut self, player: u8, count: u8) {
        self.push(Pending::Spades {
            player,
            count,
            build: true,
            extra: true,
            fresh: NONE,
            tunnel: NONE,
            home: false,
        });
    }

    #[inline(always)]
    fn use_power_action(&mut self, i: usize, a: u8) {
        self.power_used |= 1 << a;
        self.seats[i].spend_power(ACT_COST[a as usize]);
    }

    #[inline(always)]
    fn recolor(&mut self, h: u8, color: u8) {
        let from = self.color_of(h);
        self.land[from as usize] &= !(1 << h);
        self.land[color as usize] |= 1 << h;
    }

    #[inline(always)]
    fn buy_spades(&mut self, i: usize, n: u8) {
        let p = &mut self.seats[i];
        if p.is(DARKLINGS) {
            p.priests -= n;
        } else {
            p.workers -= n * (3 - p.dig);
        }
    }

    /// Terraforms `h`, using up to `free` spades in hand and buying the rest.
    /// Returns how many of the free ones were used.
    fn transform(&mut self, i: usize, h: u8, color: u8, build: bool, free: u8, action: bool) -> u8 {
        let from = self.land.iter().position(|m| m >> h & 1 == 1).unwrap() as u8;
        let need = self.seats[i].spades_for(h, from, color);
        let used = need.min(free);
        let bought = need - used;
        self.buy_spades(i, bought);
        self.recolor(h, color);
        self.score_spades(i, need, bought);
        if build {
            self.add_dwelling(i, h, false);
        } else if action {
            // In an action, Alchemists may turn the new power into coins first.
            let p = &self.seats[i];
            if p.is(ALCHEMISTS) && p.has_stronghold() && color == p.def().color {
                self.push(Pending::MayBuild { player: i as u8, hex: h });
            }
        }
        used
    }

    fn apply_pending(&mut self, i: usize, pending: Pending, m: Move) {
        match (pending, m) {
            (Pending::Leech { amount, coin, .. }, Move::Leech(yes)) => {
                if yes {
                    let g = self.leech_gain(i, amount);
                    let p = &mut self.seats[i];
                    p.gain_power(g);
                    p.vp -= g as i16 - 1;
                    self.leech_yes = true;
                } else if !coin || self.leech_gain(i, amount) > 0 {
                    self.leech_no = true;
                }
            }
            (Pending::Leech { amount, .. }, Move::LeechCoin) => {
                // For the Cultists this is a refusal: nobody took their power.
                self.leech_no |= self.leech_gain(i, amount) > 0;
                self.seats[i].coins += 1;
            }
            (Pending::TownReward { .. }, Move::TownPoints) => self.seats[i].vp += 5,
            (Pending::TownReward { .. }, Move::TownCult(c)) => self.advance_cult(i, c as usize, 3),
            (Pending::Portal { .. }, Move::Landscape(h)) => self.add_landscape(i, h),
            (Pending::Workshop { player, dig, .. }, Move::AdvanceShipping) => {
                self.seats[i].coins -= 4;
                self.advance_shipping(i);
                self.push(Pending::Workshop { player, ship: false, dig });
            }
            (Pending::Workshop { player, ship, .. }, Move::AdvanceDigging) => {
                let p = &mut self.seats[i];
                p.pay((2, p.def().dig_coins));
                p.dig += 1;
                p.vp += 6;
                self.push(Pending::Workshop { player, ship, dig: false });
            }
            (Pending::CultStep { .. }, Move::CultStep(c)) => self.advance_cult(i, c as usize, 1),
            (Pending::Keys { player, tracks, keys }, Move::CultStep(c)) => {
                self.advance_cult(i, c as usize, 1);
                if keys > 1 {
                    let tracks = tracks & !(1 << c);
                    self.push(Pending::Keys { player, tracks, keys: keys - 1 });
                }
            }
            (Pending::Favor { .. }, Move::TakeFavor(f)) => {
                self.favors_left[f as usize] -= 1;
                self.seats[i].favors |= 1 << f;
                let (cult, steps, _) = FAVORS[f as usize];
                self.advance_cult(i, cult, steps);
                if f == FAVOR_TOWN6 {
                    // The lower threshold may complete existing groups, or give
                    // the Swarmlings' town another tile.
                    let mut left = self.seats[i].all & !self.seats[i].towned;
                    while left != 0 {
                        let seed = left.isolate_lowest_one();
                        left &= !self.cluster(i, seed);
                        self.check_town(i, seed);
                    }
                    let ground = self.seats[i].landscape_mask() & self.seats[i].towned;
                    if ground != 0 {
                        self.check_town(i, ground);
                    }
                }
            }
            (Pending::Town { .. } | Pending::Growth { .. }, Move::TakeTown(t)) => {
                self.take_town(i, t)
            }
            (
                Pending::Spades { player, count, build, extra, fresh, tunnel, .. },
                Move::Transform { hex, color, build: now },
            ) => {
                // Remaining spades wait underneath whatever this triggers.
                let need = self.seats[i].spades_for(hex, self.color_of(hex), color);
                let paid = (extra || self.tunnels_free(i)) && self.pay_skip(i, hex, fresh, tunnel);
                if count > need {
                    // Only the first hex can get a dwelling.
                    let build = build && !now && self.loose_spades;
                    let count = count - need;
                    let fresh = if now { hex } else { fresh };
                    let tunnel = if paid { hex } else { tunnel };
                    let home = self.phase == Phase::Actions && color != self.seats[i].def().color;
                    self.push(Pending::Spades { player, count, build, extra, fresh, tunnel, home });
                }
                let depth = self.depth;
                self.transform(i, hex, color, now, count, extra);
                if self.depth > depth && !build {
                    // The one dwelling of this action is already built.
                    if let Some(Pending::MayBuild { .. }) = self.pending() {
                        self.pop();
                    }
                }
            }
            (
                Pending::Spades { player, count, build, extra, fresh, tunnel, home },
                Move::Landscape(h),
            ) => {
                let need = self.landscape_spades(i, h);
                let on_land = self.map().land >> h & 1 == 1;
                let paid = extra && on_land && self.pay_skip(i, h, fresh, tunnel);
                if count > need {
                    let (count, build) = (count - need, build && self.loose_spades);
                    let tunnel = if paid { h } else { tunnel };
                    self.push(Pending::Spades { player, count, build, extra, fresh, tunnel, home });
                }
                self.dig_landscape(i, h, count);
            }
            (Pending::MayBuild { hex, .. }, Move::Build(h)) if h == hex => {
                if let Some(Pending::Spades { build, fresh, .. }) = self.top_mut() {
                    *build = false;
                    *fresh = h;
                }
                self.add_dwelling(i, h, false);
            }
            (
                Pending::Spades { .. }
                | Pending::MayBuild { .. }
                | Pending::Workshop { .. }
                | Pending::Portal { .. },
                Move::Stop,
            ) => {}
            (Pending::Ordain { .. }, Move::Ordain(k)) => {
                self.seats[i].workers -= k;
                self.seats[i].priests += k;
            }
            _ => panic!("move {m} does not answer {pending:?}"),
        }
    }

    fn top_mut(&mut self) -> Option<&mut Pending> {
        (self.depth > 0).then(|| &mut self.stack[self.depth as usize - 1])
    }

    /// A tile for a town just founded, or for one that grew, which counts as a
    /// new town in every way.
    fn take_town(&mut self, i: usize, t: u8) {
        self.towns_left[t as usize] -= 1;
        let vp = TOWN_VP[t as usize] + self.tile().town;
        let p = &mut self.seats[i];
        p.vp += vp as i16;
        p.keys += 1 + (t == TOWN_TWO_KEYS) as u8;
        p.towns += 1;
        match p.faction {
            WITCHES if p.has_landscape() => {
                self.push(Pending::TownReward { player: i as u8 });
            }
            WITCHES => p.vp += 5,
            SWARMLINGS => p.workers += 3,
            _ => {}
        }
        match t {
            0 => self.seats[i].coins += 6,
            1 => self.seats[i].gain_power(8),
            2 => self.seats[i].workers += 2,
            4 => self.seats[i].gain_priests(1),
            TOWN_SHIP if self.seats[i].is(FAKIRS) => self.seats[i].carpet += 1,
            TOWN_SHIP => self.advance_shipping(i),
            TOWN_CULTS | TOWN_TWO_KEYS => {
                let steps = 1 + (t == TOWN_TWO_KEYS) as u8;
                let mut top = 0u8;
                for c in 0..4 {
                    let at = self.seats[i].cults[c];
                    if at < 10 && at + steps >= 10 && !self.top_taken(c) {
                        // The last step needs a key, so it waits.
                        self.advance_cult(i, c, 9 - at);
                        top |= 1 << c;
                    } else {
                        self.advance_cult(i, c, steps);
                    }
                }
                let keys = self.seats[i].free_keys();
                if top.count_ones() <= keys as u32 {
                    Bits(top as Mask).for_each(|c| self.advance_cult(i, c as usize, 1));
                } else if keys > 0 {
                    self.push(Pending::Keys { player: i as u8, tracks: top, keys });
                }
            }
            _ => {}
        }
    }

    fn pass(&mut self, i: usize, card: u8) {
        let p = &mut self.seats[i];
        p.vp += p.pass_vp();
        p.passed = true;
        let old = p.bonus;
        if card != PASS_FINAL {
            p.bonus = card;
            p.coins += self.bonus_coins[card as usize] as u16;
            self.bonus_coins[card as usize] = 0;
            self.bonus_free &= !(1 << card);
        } else {
            p.bonus = NONE;
        }
        self.bonus_free |= 1 << old;
        self.passes[self.n_passed as usize] = i as u8;
        self.n_passed += 1;
        self.actions_left = 0;
    }

    /// Power this player would really get: limited by the bowls, and by the
    /// VP to pay for it (one less than the power gained).
    #[inline(always)]
    pub fn leech_gain(&self, i: usize, amount: u8) -> u8 {
        let p = &self.seats[i];
        let by_vp = (p.vp.max(0) + 1).min(255) as u8;
        amount.min(p.power_room()).min(by_vp)
    }

    // ------------------------------------------------------------- game flow

    /// Resolves everything that needs no decision until someone has to move.
    fn settle(&mut self) {
        loop {
            if let Some(top) = self.pending() {
                let i = top.player() as usize;
                let skip = match top {
                    Pending::Leech { amount, coin, .. } => !coin && self.leech_gain(i, amount) == 0,
                    Pending::CultistReward { .. } => {
                        self.pop();
                        if self.leech_yes {
                            self.push(Pending::CultStep { player: i as u8 });
                        } else if self.leech_no {
                            self.seats[i].gain_power(1);
                        }
                        continue;
                    }
                    Pending::FlightCoins { .. } => {
                        let p = &mut self.seats[i];
                        p.coins += p.flight_coins() as u16;
                        true
                    }
                    Pending::Favor { .. } => self.favors_open(i) == 0,
                    Pending::Town { .. } | Pending::Growth { .. } => !self.towns_remain(),
                    Pending::Workshop { ship, dig, .. } => {
                        let (p, d) = (&self.seats[i], self.seats[i].def());
                        !(ship && p.ship < d.max_ship || dig && p.dig < d.max_dig)
                    }
                    Pending::Portal { .. } => {
                        self.land[self.seats[i].def().color as usize] & !self.occupied == 0
                    }
                    Pending::Spades { count, extra, fresh, tunnel, .. } => {
                        !self.spades_usable(i, count, extra, fresh, tunnel)
                    }
                    Pending::Ordain { .. } => self.seats[i].workers == 0,
                    _ => false,
                };
                if !skip {
                    return;
                }
                self.pop();
                continue;
            }
            match self.phase {
                Phase::Actions => {
                    let i = self.cur as usize;
                    if !self.seats[i].passed
                        && !self.turn_done
                        && (self.actions_left > 0 || self.convert_after && self.has_free_moves(i))
                    {
                        return;
                    }
                    if self.n_passed == self.n {
                        self.end_round();
                    } else {
                        self.next_turn();
                        return;
                    }
                }
                Phase::CultSpades => {
                    self.start_round();
                    return;
                }
                _ => return,
            }
        }
    }

    /// Ends the turn of a player who had one more action than the rules give:
    /// for games from elsewhere, see `ai::human`.
    pub(crate) fn end_action(&mut self) {
        self.actions_left -= 1;
        self.settle();
    }

    fn next_turn(&mut self) {
        let n = self.n as usize;
        let mut k = self.order[..n].iter().position(|&s| s == self.cur).unwrap();
        loop {
            k = if k + 1 == n { 0 } else { k + 1 };
            let seat = self.order[k];
            if !self.seats[seat as usize].passed {
                self.cur = seat;
                self.actions_left = 1;
                self.turn_done = false;
                self.landed = false;
                return;
            }
        }
    }

    fn start_round(&mut self) {
        self.round += 1;
        self.phase = Phase::Actions;
        self.power_used = 0;
        self.n_passed = 0;
        for b in Bits(self.bonus_free as Mask) {
            self.bonus_coins[b as usize] += 1;
        }
        for p in &mut self.seats[..self.n as usize] {
            p.passed = false;
            p.used = 0;
            let i = p.income();
            p.gain(&i, 1);
        }
        self.cur = self.order[0];
        self.actions_left = 1;
        self.turn_done = false;
        self.landed = false;
    }

    fn end_round(&mut self) {
        let n = self.n as usize;
        if self.round == ROUNDS {
            let bonus = self.final_scores();
            for (p, f) in self.seats[..n].iter_mut().zip(&bonus) {
                p.vp += f.total();
            }
            self.phase = Phase::Over;
            return;
        }
        if self.pass_order {
            self.order = self.passes;
        } else {
            for k in 0..n {
                self.order[k] = ((self.passes[0] as usize + k) % n) as u8;
            }
        }
        self.phase = Phase::CultSpades;
        self.landed = false;
        let tile = self.tile();
        for k in (0..n).rev() {
            let player = self.order[k];
            let p = &mut self.seats[player as usize];
            let times = p.rewards(tile);
            p.gain(&tile.reward, times);
            let count = times * tile.reward_spades;
            if count > 0 {
                self.push(Pending::Spades {
                    player,
                    count,
                    build: false,
                    extra: false,
                    fresh: NONE,
                    tunnel: NONE,
                    home: false,
                });
            }
        }
    }

    /// Income before the next round; none after the last one.
    pub fn next_income(&self, seat: usize) -> Option<NextIncome> {
        let mut p = self.seats[seat];
        if p.faction == NONE || self.round == ROUNDS || self.is_over() {
            return None;
        }
        // Until a player passes, their card goes back; before round 1 they keep it.
        let card_known = p.bonus != NONE && (p.passed || self.round == 0);
        if !card_known {
            p.bonus = NONE;
        }
        let mut next = NextIncome {
            regular: p.income(),
            card_known,
            cult: Income { coins: 0, workers: 0, priests: 0, power: 0 },
            cult_spades: 0,
        };
        // Once spades from cults are being used, the rest was already paid.
        if self.round > 0 && self.phase == Phase::Actions {
            let tile = self.tile();
            let times = p.rewards(tile);
            let r = &tile.reward;
            next.cult = Income {
                coins: r.coins * times,
                workers: r.workers * times,
                priests: r.priests * times,
                power: r.power * times,
            };
            next.cult_spades = tile.reward_spades * times;
        }
        Some(next)
    }

    /// Network, cult and resource points as if the game ended now.
    pub fn final_scores(&self) -> [FinalScore; MAX_PLAYERS] {
        let n = self.n as usize;
        let mut out = [FinalScore::default(); MAX_PLAYERS];
        for (p, f) in self.players().iter().zip(&mut out) {
            f.network_size = p.network_size();
            let coins = p.coins
                + p.workers as u16
                + p.priests as u16
                + p.bowls[2] as u16
                + p.bowls[1] as u16 / 2;
            f.resources = (coins / if p.is(ALCHEMISTS) { 2 } else { 3 }) as i16;
        }
        let rank = |value: &dyn Fn(usize) -> u32, prizes: [i16; 3]| -> [i16; MAX_PLAYERS] {
            std::array::from_fn(|i| {
                if i >= n || value(i) == 0 {
                    return 0;
                }
                let ahead = (0..n).filter(|&j| value(j) > value(i)).count();
                let tied = (0..n).filter(|&j| value(j) == value(i)).count();
                let pot: i16 = (ahead..ahead + tied).filter_map(|k| prizes.get(k)).sum();
                pot / tied as i16
            })
        };
        let sizes: [u32; MAX_PLAYERS] = std::array::from_fn(|i| out[i].network_size);
        let network = rank(&|i| sizes[i], [18, 12, 6]);
        for i in 0..n {
            out[i].network = network[i];
        }
        for c in 0..4 {
            // The Cultists' Cult Palace puts them half a step ahead.
            let steps = |i: usize| {
                let (p, at) = (&self.seats[i], self.seats[i].cults[c] as u32);
                2 * at + (at > 0 && p.is(CULTISTS) && p.has_landscape()) as u32
            };
            let points = rank(&steps, [8, 4, 2]);
            for i in 0..n {
                out[i].cults[c] = points[i];
            }
        }
        out
    }

    /// Plays random moves to the end and returns how many were made.
    pub fn playout(&mut self, rng: &mut Rng, buf: &mut MoveList) -> u32 {
        let mut count = 0;
        while !self.is_over() {
            self.legal_moves(buf);
            self.apply(buf[rng.below(buf.len())]);
            count += 1;
        }
        count
    }
}
