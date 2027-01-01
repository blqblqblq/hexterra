//! The auction before a game of four: who plays which faction, in which seat of
//! the turn order, and with how many points they start.
//!
//! It knows nothing of the game that follows. What comes out of it, the factions
//! in seat order and the points for every seat, is what `Config::factions` and
//! `State::start_with` take.
//!
//! In here a *player* is someone at the table, in the order in which they take
//! turns in the auction. An *offer* is a faction with its seat: offer 0 starts.

use crate::ai::arena::random_factions;
use crate::board::wheel_distance;
use crate::data::*;
use crate::rng::Rng;

/// Players, and so offers too.
pub const TABLE: usize = 4;
/// Points to start with for whoever bids first on an offer.
pub const MOST: i16 = 40;

/// How the factions get on offer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dealt {
    /// Every player picks one, which gets the seat of whoever picked it.
    Picked,
    Random,
    /// At random, but of their four colours exactly two are next to each other
    /// on the wheel. Fewer is not possible with seven colours.
    OnePair,
}

impl Dealt {
    pub const ALL: [Dealt; 3] = [Dealt::Picked, Dealt::Random, Dealt::OnePair];

    /// Its name in saved games and for the board program.
    pub fn key(self) -> &'static str {
        match self {
            Dealt::Picked => "pick",
            Dealt::Random => "random",
            Dealt::OnePair => "pair",
        }
    }
    pub fn find(key: &str) -> Option<Dealt> {
        Dealt::ALL.into_iter().find(|d| d.key() == key)
    }

    /// The factions on offer, none if they are still to be picked.
    pub fn factions(self, rng: &mut Rng) -> Vec<u8> {
        match self {
            Dealt::Picked => vec![],
            Dealt::Random => random_factions(rng),
            Dealt::OnePair => loop {
                let all = random_factions(rng);
                if neighbours(&all) == 1 {
                    return all;
                }
            },
        }
    }
}

/// How many pairs of these factions have colours next to each other on the wheel.
pub fn neighbours(factions: &[u8]) -> usize {
    let color = |f: u8| FACTIONS[f as usize].color;
    let near = |&(a, b): &(u8, u8)| wheel_distance(color(a), color(b)) == 1;
    let pairs = (0..factions.len()).flat_map(|i| (0..i).map(move |k| (i, k)));
    pairs.map(|(i, k)| (factions[i], factions[k])).filter(near).count()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bid {
    pub player: usize,
    pub offer: usize,
    /// What the player starts with.
    pub points: i16,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Auction {
    factions: Vec<u8>,
    bids: Vec<Bid>,
}

impl Auction {
    /// With all four factions, or none if the players pick them.
    pub fn new(factions: Vec<u8>) -> Auction {
        assert!(factions.is_empty() || factions.len() == TABLE, "four factions or none");
        Auction { factions, bids: vec![] }
    }
    /// In the order of their seats.
    pub fn factions(&self) -> &[u8] {
        &self.factions
    }
    /// All bids so far, the first one first.
    pub fn bids(&self) -> &[Bid] {
        &self.bids
    }
    /// Whether factions are still being picked.
    pub fn picking(&self) -> bool {
        self.factions.len() < TABLE
    }
    /// The best bid on an offer. Nobody can leave an offer, so that is the last.
    pub fn held(&self, offer: usize) -> Option<Bid> {
        self.bids.iter().rev().find(|b| b.offer == offer).copied()
    }
    /// The offer on which this player has the best bid.
    pub fn offer_of(&self, player: usize) -> Option<usize> {
        (0..TABLE).find(|&k| self.held(k).is_some_and(|b| b.player == player))
    }
    /// Who must pick or bid now: the next one around the table without an offer.
    /// None once everyone has one.
    pub fn turn(&self) -> Option<usize> {
        if self.picking() {
            return Some(self.factions.len());
        }
        let first = self.bids.last().map_or(0, |b| b.player + 1);
        (first..first + TABLE).map(|p| p % TABLE).find(|&p| self.offer_of(p).is_none())
    }
    /// The most points with which the next one can take this offer, if anyone
    /// still can. Nobody starts with less than 0.
    pub fn most(&self, offer: usize) -> Option<i16> {
        if self.turn().is_none() || self.picking() || offer >= TABLE {
            return None;
        }
        let most = self.held(offer).map_or(MOST, |b| b.points - 1);
        (most >= 0).then_some(most)
    }

    /// Whoever's turn it is picks a faction. False if that is not possible.
    pub fn pick(&mut self, faction: u8) -> bool {
        let color = |f: u8| FACTIONS[f as usize].color;
        let ok = self.picking()
            && (faction as usize) < FACTION_COUNT
            && self.factions.iter().all(|&f| color(f) != color(faction));
        if ok {
            self.factions.push(faction);
        }
        ok
    }
    /// Whoever's turn it is bids. False if that is not allowed.
    pub fn bid(&mut self, offer: usize, points: i16) -> bool {
        let Some(player) = self.turn() else { return false };
        let ok = self.most(offer).is_some_and(|most| (0..=most).contains(&points));
        if ok {
            self.bids.push(Bid { player, offer, points });
        }
        ok
    }

    /// What a bot bids: the offer with which it ends up with the most points, one
    /// point below whoever holds it. `ends` is what it thinks every seat ends
    /// with if all start with the same number of points.
    ///
    /// An offer that is more than 40 points better than the worst one is taken for 0
    /// at once (the user): with 0 it is still better than the worst with 40, so the
    /// bids would go down to 0 anyway, and then whoever is there first has it.
    pub fn choice(&self, ends: [f32; TABLE]) -> Option<(usize, i16)> {
        let worst = ends.iter().copied().fold(f32::INFINITY, f32::min);
        let great = (0..TABLE).filter(|&k| ends[k] - worst > MOST as f32 && self.most(k).is_some());
        if let Some(k) = great.max_by(|&a, &b| ends[a].total_cmp(&ends[b])) {
            return Some((k, 0));
        }
        let all = (0..TABLE).filter_map(|k| Some((k, self.most(k)?)));
        // Between equals a free one, then the earliest seat.
        let worth = |&(k, most): &(usize, i16)| (ends[k] + most as f32, self.held(k).is_none());
        let better = |a: (f32, bool), b: (f32, bool)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        all.reduce(|a, b| if better(worth(&b), worth(&a)).is_gt() { b } else { a })
    }

    /// With how many points every seat starts, once everyone has one.
    pub fn points(&self) -> Option<[i16; TABLE]> {
        let held: [Option<Bid>; TABLE] = std::array::from_fn(|k| self.held(k));
        held.iter().all(|b| b.is_some()).then(|| held.map(|b| b.unwrap().points))
    }
}
