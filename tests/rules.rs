//! One small position per rule.

use hexterra::board::*;
use hexterra::data::*;
use hexterra::*;

/// A game past setup, in round 1, with an emptied board.
fn start(factions: &[u8]) -> State {
    let mut cfg = Config::new(factions.len());
    cfg.factions = factions.to_vec();
    cfg.convert_after_action = false;
    let mut s = State::new(&cfg, &mut Rng::new(3));
    let mut buf = MoveList::new();
    while s.phase != Phase::Actions {
        s.legal_moves(&mut buf);
        s.apply(buf[0]);
    }
    s.occupied = 0;
    s.land = START_LAND;
    s.scoring = [3; 6]; // only strongholds and sanctuaries score
    for i in 0..factions.len() {
        let p = s.player_mut(i);
        p.all = 0;
        p.vp = 20;
        p.coins = 50;
        p.workers = 30;
        p.priests = 3;
        p.bowls = [12, 0, 0];
        p.bonus = 2; // plain coins, no action or scoring
    }
    s
}

fn hex(name: &str) -> u8 {
    let row = (name.as_bytes()[0] - b'A') as usize;
    hex_at(row, name[1..].parse::<usize>().unwrap() - 1)
}

fn put(s: &mut State, seat: usize, name: &str, kind: u8) {
    let h = hex(name);
    let bit = 1 << h;
    assert!(LAND & bit != 0 && s.occupied & bit == 0, "{name}");
    let home = s.players()[seat].def().color as usize;
    s.land.iter_mut().for_each(|m| *m &= !bit);
    s.land[home] |= bit;
    s.occupied |= bit;
    let p = s.player_mut(seat);
    p.all |= bit;
    match kind {
        TRADING => p.trading |= bit,
        TEMPLE => p.temples |= bit,
        STRONGHOLD => p.stronghold = h,
        SANCTUARY => p.sanctuary = h,
        _ => {}
    }
}

fn paint(s: &mut State, name: &str, color: u8) {
    let bit = 1 << hex(name);
    s.land.iter_mut().for_each(|m| *m &= !bit);
    s.land[color as usize] |= bit;
}

fn legal(s: &State) -> Vec<Move> {
    let mut buf = MoveList::new();
    s.legal_moves(&mut buf);
    buf.to_vec()
}
fn can(s: &State, m: Move) -> bool {
    legal(s).contains(&m)
}
fn go(s: &mut State, m: Move) {
    s.try_apply(m).unwrap_or_else(|e| panic!("{e}\nlegal: {:?}", legal(s)));
}
fn up(name: &str, to: u8) -> Move {
    Move::Upgrade { hex: hex(name), to }
}
fn dig(name: &str, color: u8, build: bool) -> Move {
    Move::Transform { hex: hex(name), color, build }
}

#[test]
fn placement_order() {
    // Chaos Magicians place one dwelling, last; Nomads a third before that.
    let mut cfg = Config::new(3);
    cfg.factions = vec![CHAOS_MAGICIANS, NOMADS, WITCHES];
    let mut s = State::new(&cfg, &mut Rng::new(1));
    let mut seats = vec![];
    while s.phase == Phase::Placement {
        seats.push(s.to_move());
        s.apply(legal(&s)[0]);
    }
    assert_eq!(seats, [1, 2, 2, 1, 1, 0]);
    let mut picks = vec![];
    while s.phase == Phase::BonusCards {
        picks.push(s.to_move());
        s.apply(legal(&s)[0]);
    }
    assert_eq!(picks, [2, 1, 0]);
    assert_eq!((s.round, s.to_move()), (1, 0));
    // The three cards left over carry a coin each.
    assert_eq!(s.bonus_coins.iter().sum::<u8>(), 3);
}

#[test]
fn spade_scoring_never_late() {
    for seed in 0..500 {
        let s = State::new(&Config::new(2), &mut Rng::new(seed));
        assert!(s.scoring[4] != 0 && s.scoring[5] != 0);
    }
}

#[test]
fn terraform_cost_and_shipping() {
    let mut s = start(&[WITCHES, GIANTS]);
    put(&mut s, 0, "E1", DWELLING);
    paint(&mut s, "E2", BLUE); // one step from green
    let mut t = s;
    go(&mut t, dig("E2", GREEN, true));
    let p = &t.players()[0];
    assert_eq!((p.workers, p.coins), (30 - 3 - 1, 48));
    assert_eq!(p.all.count_ones(), 2);
    // Across one river hex only with shipping.
    let far = Move::Build(hex("D1"));
    assert!(can(&s, far)); // D1 is green and adjacent
    let mut s = start(&[WITCHES, GIANTS]);
    put(&mut s, 0, "C3", DWELLING);
    let target = |s: &State| {
        legal(s).iter().any(|m| matches!(m, Move::Transform { hex: h, .. } if *h == hex("C5")))
    };
    assert!(!target(&s));
    s.player_mut(0).ship = 1;
    assert!(target(&s));
}

#[test]
fn faction_spades() {
    // Giants: always two spades.
    let mut s = start(&[GIANTS, WITCHES]);
    put(&mut s, 0, "E3", DWELLING);
    paint(&mut s, "E2", GRAY);
    go(&mut s, dig("E2", RED, false));
    assert_eq!(s.players()[0].workers, 24);
    // Darklings: a priest and 2 VP per spade.
    let mut s = start(&[DARKLINGS, WITCHES]);
    put(&mut s, 0, "E1", DWELLING);
    paint(&mut s, "E2", GREEN);
    go(&mut s, dig("E2", BLACK, false));
    let p = &s.players()[0];
    assert_eq!((p.priests, p.workers, p.vp), (1, 30, 24));
    // Halflings: 1 VP per spade, on top of the round tile.
    let mut s = start(&[HALFLINGS, WITCHES]);
    s.scoring = [0; 6];
    put(&mut s, 0, "E1", DWELLING);
    paint(&mut s, "E2", BLUE);
    go(&mut s, dig("E2", BROWN, false));
    assert_eq!(s.players()[0].vp, 20 + 2 * (2 + 1));
    // Alchemists' stronghold: 2 power per spade, usable before building.
    let mut s = start(&[ALCHEMISTS, WITCHES]);
    put(&mut s, 0, "E1", STRONGHOLD);
    paint(&mut s, "E2", BLUE);
    s.player_mut(0).bowls = [0, 2, 0];
    s.player_mut(0).coins = 0;
    go(&mut s, dig("E2", BLACK, false));
    go(&mut s, Move::Convert(Conv::PowerToCoin));
    go(&mut s, Move::Convert(Conv::PowerToCoin));
    go(&mut s, Move::Build(hex("E2")));
    assert_eq!(s.players()[0].all.count_ones(), 2);
}

#[test]
fn tunnel_and_carpet() {
    for (f, stronghold) in [(DWARVES, false), (DWARVES, true), (FAKIRS, false), (FAKIRS, true)] {
        let mut s = start(&[f, WITCHES]);
        put(&mut s, 0, "E1", if stronghold { STRONGHOLD } else { DWELLING });
        let home = s.players()[0].def().color;
        for h in ["E3", "E4"] {
            paint(&mut s, h, home);
        }
        // Only the Fakirs' stronghold reaches past two hexes.
        assert_eq!(can(&s, Move::Build(hex("E4"))), f == FAKIRS && stronghold);
        let before = s.players()[0];
        go(&mut s, Move::Build(hex("E3")));
        let p = &s.players()[0];
        let workers = if f == FAKIRS { 0 } else { 2 - stronghold as u8 };
        assert_eq!(before.workers - p.workers, 1 + workers);
        assert_eq!(before.priests - p.priests, (f == FAKIRS) as u8);
        assert_eq!(p.vp, 24);
    }
}

#[test]
fn trading_house_price() {
    let mut s = start(&[WITCHES, GIANTS]);
    put(&mut s, 0, "E1", DWELLING);
    let mut t = s;
    go(&mut t, up("E1", TRADING));
    assert_eq!(t.players()[0].coins, 44);
    put(&mut s, 1, "E2", DWELLING);
    go(&mut s, up("E1", TRADING));
    assert_eq!(s.players()[0].coins, 47);
}

#[test]
fn leeching() {
    let mut s = start(&[WITCHES, GIANTS, MERMAIDS]);
    put(&mut s, 0, "E3", DWELLING);
    put(&mut s, 1, "E2", TEMPLE);
    put(&mut s, 1, "E4", STRONGHOLD);
    put(&mut s, 2, "D3", DWELLING);
    s.player_mut(1).vp = 2;
    go(&mut s, up("E3", TRADING));
    // 5 power on offer, but 2 VP only pay for 3.
    assert_eq!(s.pending(), Some(Pending::Leech { player: 1, amount: 5 }));
    go(&mut s, Move::Leech(true));
    assert_eq!((s.players()[1].vp, s.players()[1].bowls), (0, [9, 3, 0]));
    // The first power is free.
    assert_eq!(s.pending(), Some(Pending::Leech { player: 2, amount: 1 }));
    go(&mut s, Move::Leech(true));
    assert_eq!((s.players()[2].vp, s.players()[2].bowls), (20, [11, 1, 0]));
    assert_eq!((s.pending(), s.to_move()), (None, 1));
    // Nobody is asked when their bowls are full.
    let mut s = start(&[WITCHES, GIANTS]);
    put(&mut s, 0, "E3", DWELLING);
    put(&mut s, 1, "E2", DWELLING);
    s.player_mut(1).bowls = [0, 0, 12];
    go(&mut s, up("E3", TRADING));
    assert_eq!(s.pending(), None);
}

#[test]
fn cultists_reward() {
    let mut s = start(&[CULTISTS, WITCHES, GIANTS]);
    put(&mut s, 0, "E3", DWELLING);
    put(&mut s, 1, "E2", DWELLING);
    put(&mut s, 2, "E4", DWELLING);
    go(&mut s, up("E3", TRADING));
    go(&mut s, Move::Leech(false));
    let mut t = s;
    go(&mut t, Move::Leech(false));
    assert_eq!((t.pending(), t.players()[0].bowls), (None, [11, 1, 0]));
    go(&mut s, Move::Leech(true));
    assert_eq!(s.pending(), Some(Pending::CultStep { player: 0 }));
    go(&mut s, Move::CultStep(AIR as u8));
    assert_eq!(s.players()[0].cults[AIR], 1);
}

#[test]
fn towns() {
    // Four structures worth 7 power found a town.
    let mut s = start(&[WITCHES, GIANTS]);
    for (h, k) in [("E1", STRONGHOLD), ("E2", TRADING), ("E3", DWELLING)] {
        put(&mut s, 0, h, k);
    }
    paint(&mut s, "E4", GREEN);
    let mut t = s;
    go(&mut t, Move::Build(hex("E4")));
    assert_eq!(t.pending(), Some(Pending::Town { player: 0 }));
    go(&mut t, Move::TakeTown(0));
    let p = &t.players()[0];
    assert_eq!((p.vp, p.keys, p.coins), (20 + 5 + 5, 1, 50 - 2 + 6)); // +5: Witches
    assert_eq!(p.towned, p.all);
    // Six power is one short, unless the favor tile is held.
    s.player_mut(0).trading = 0;
    let mut t = s;
    go(&mut t, Move::Build(hex("E4")));
    assert_eq!(t.pending(), None);
    s.player_mut(0).favors = 1 << FAVOR_TOWN6;
    go(&mut s, Move::Build(hex("E4")));
    assert_eq!(s.pending(), Some(Pending::Town { player: 0 }));
    // With a sanctuary, three structures are enough.
    let mut s = start(&[WITCHES, GIANTS]);
    for (h, k) in [("E1", SANCTUARY), ("E2", TEMPLE), ("E3", DWELLING)] {
        put(&mut s, 0, h, k);
    }
    go(&mut s, up("E3", TRADING));
    assert_eq!(s.pending(), Some(Pending::Town { player: 0 }));
}

#[test]
fn favor_tile_completes_a_town() {
    let mut s = start(&[WITCHES, GIANTS]);
    for (h, k) in [("E1", TRADING), ("E2", TRADING), ("E3", DWELLING), ("E4", DWELLING)] {
        put(&mut s, 0, h, k);
    }
    go(&mut s, up("E1", TEMPLE));
    assert_eq!(s.pending(), Some(Pending::Favor { player: 0 }));
    go(&mut s, Move::TakeFavor(FAVOR_TOWN6));
    assert_eq!(s.pending(), Some(Pending::Town { player: 0 }));
}

#[test]
fn river_town() {
    let mut s = start(&[MERMAIDS, GIANTS]);
    // C3 and C5 are separated by river hex C4.
    put(&mut s, 0, "C3", STRONGHOLD);
    put(&mut s, 0, "C5", SANCTUARY);
    put(&mut s, 0, "B5", DWELLING);
    assert_eq!(ADJ[hex("C5") as usize] >> hex("B5") & 1, 1);
    let m = Move::RiverTown(hex("C4"));
    go(&mut s, m);
    go(&mut s, Move::TakeTown(4));
    assert_eq!(s.players()[0].towned, s.players()[0].all);
    assert_eq!(s.to_move(), 0, "founding is not an action");
    assert!(!legal(&s).iter().any(|m| matches!(m, Move::RiverTown(_))));
}

#[test]
fn cult_track_top_needs_a_key() {
    let mut s = start(&[WITCHES, GIANTS]);
    put(&mut s, 0, "E1", DWELLING);
    let send = Move::SendPriest { cult: 0, steps: 3 };
    s.player_mut(0).cults = [8, 0, 0, 0];
    let mut t = s;
    go(&mut t, send);
    assert_eq!((t.players()[0].cults[0], t.players()[0].bowls), (9, [12, 0, 0]));
    s.player_mut(0).keys = 1;
    let mut t = s;
    go(&mut t, send);
    assert_eq!((t.players()[0].cults[0], t.players()[0].bowls), (10, [9, 3, 0]));
    assert_eq!((t.players()[0].priests, t.players()[0].priests_out), (2, 1));
    assert_eq!(t.cult_spaces[0], [1, 0]);
    // Only one player may stand at the top.
    s.player_mut(1).cults[0] = 10;
    go(&mut s, send);
    assert_eq!(s.players()[0].cults[0], 9);
    // Power on the way: 1 at three, 2 at five, 2 at seven.
    let mut s = start(&[AUREN, GIANTS]);
    put(&mut s, 0, "E1", DWELLING);
    s.player_mut(0).cults = [4, 0, 0, 0];
    go(&mut s, send);
    assert_eq!(s.players()[0].bowls, [8, 4, 0]);
}

#[test]
fn choosing_a_track_for_the_key() {
    let mut s = start(&[AUREN, GIANTS]);
    for (h, k) in [("E1", STRONGHOLD), ("E2", TRADING), ("E3", DWELLING)] {
        put(&mut s, 0, h, k);
    }
    paint(&mut s, "E4", GREEN);
    s.player_mut(0).cults = [9, 2, 9, 0];
    go(&mut s, Move::Build(hex("E4")));
    go(&mut s, Move::TakeTown(3));
    let steps = [Move::CultStep(FIRE as u8), Move::CultStep(EARTH as u8)];
    assert_eq!(legal(&s), steps);
    go(&mut s, steps[1]);
    assert_eq!(s.players()[0].cults, [9, 3, 10, 1]);
}

#[test]
fn power_actions_once_per_round() {
    let mut s = start(&[WITCHES, GIANTS]);
    put(&mut s, 0, "E1", DWELLING);
    put(&mut s, 1, "I1", DWELLING);
    for i in 0..2 {
        s.player_mut(i).bowls = [0, 0, 12];
    }
    go(&mut s, Move::PowerAction(3));
    let p = &s.players()[0];
    assert_eq!((p.coins, p.bowls), (57, [4, 0, 8]));
    assert_eq!(s.to_move(), 1);
    assert!(!can(&s, Move::PowerAction(3)) && can(&s, Move::PowerAction(2)));
    // Two spades on two hexes, but only one dwelling.
    let mut s = start(&[WITCHES, GIANTS]);
    put(&mut s, 0, "E3", DWELLING);
    paint(&mut s, "E2", BLUE);
    paint(&mut s, "E4", BLUE);
    s.player_mut(0).bowls = [0, 0, 6];
    go(&mut s, Move::PowerAction(5));
    go(&mut s, dig("E2", GREEN, true));
    assert!(!can(&s, dig("E4", GREEN, true)));
    go(&mut s, dig("E4", GREEN, false));
    assert_eq!((s.players()[0].workers, s.to_move()), (29, 1));
}

/// All terraforming comes before building, so the second spade cannot start
/// from the dwelling built with the first.
#[test]
fn new_dwelling_does_not_extend_spades() {
    for color in [GREEN, BLUE] {
        let mut s = start(&[WITCHES, GIANTS]);
        put(&mut s, 0, "E3", DWELLING);
        paint(&mut s, "E2", BLUE);
        paint(&mut s, "E1", BLUE);
        paint(&mut s, "E4", BLUE);
        s.player_mut(0).bowls = [0, 0, 6];
        go(&mut s, Move::PowerAction(5));
        assert!(!can(&s, dig("E1", GREEN, false)));
        go(&mut s, dig("E2", GREEN, true));
        assert!(can(&s, dig("E4", GREEN, false)) && !can(&s, dig("E1", color, false)));
    }
}

/// A leftover spade may go elsewhere only if the first hex became home
/// terrain, or if it makes home terrain itself.
#[test]
fn one_foreign_hex_per_action() {
    let mut s = start(&[WITCHES, GIANTS]);
    put(&mut s, 0, "E3", DWELLING);
    paint(&mut s, "E2", BLUE);
    paint(&mut s, "E4", BLUE);
    s.player_mut(0).bowls = [0, 0, 6];
    go(&mut s, Move::PowerAction(5));
    let (mut home, mut foreign) = (s, s);
    go(&mut home, dig("E2", GREEN, false));
    assert!(can(&home, dig("E4", BLACK, false)) && can(&home, dig("E4", GREEN, true)));
    go(&mut foreign, dig("E2", BLACK, false));
    assert!(!can(&foreign, dig("E4", BLACK, false)) && can(&foreign, dig("E4", GREEN, true)));
}

/// Only one tunnel per action, but the hex it led to stays in reach.
#[test]
fn one_tunnel_per_action() {
    let mut s = start(&[DWARVES, WITCHES]);
    put(&mut s, 0, "E3", DWELLING);
    let far = |s: &State| {
        let near = ADJ[hex("E3") as usize];
        let m = legal(s);
        let away = |m: &&Move| matches!(m, Move::Transform { hex: h, .. } if near >> *h & 1 == 0);
        m.iter().filter(away).copied().collect::<Vec<_>>()
    };
    s.player_mut(0).bowls = [0, 0, 6];
    go(&mut s, Move::PowerAction(5));
    let one = |m: &&Move| matches!(m, Move::Transform { hex: h, color, .. } if wheel_distance(home_of(&s, *h), *color) == 1);
    let first = *far(&s).iter().find(one).unwrap();
    let Move::Transform { hex: h, .. } = first else { unreachable!() };
    let before = s.players()[0].workers;
    go(&mut s, first);
    assert_eq!((s.players()[0].workers, s.players()[0].vp), (before - 2, 24));
    let next = far(&s);
    assert!(
        !next.is_empty()
            && next.iter().all(|m| matches!(m, Move::Transform { hex, .. } if *hex == h))
    );
}

fn home_of(s: &State, h: u8) -> u8 {
    s.land.iter().position(|m| m >> h & 1 == 1).unwrap() as u8
}

/// The shipping card counts during the action phase only.
#[test]
fn shipping_card_in_cult_phase() {
    let mut s = start(&[WITCHES, GIANTS]);
    put(&mut s, 0, "E1", DWELLING);
    put(&mut s, 1, "I1", DWELLING);
    s.scoring[0] = 1; // 1 spade per 4 earth
    s.player_mut(0).cults[EARTH] = 4;
    s.bonus_free |= 1 << BONUS_SHIP;
    let near = |s: &State| legal(s).iter().filter(|m| matches!(m, Move::Transform { .. })).count();
    go(&mut s, Move::Pass(BONUS_SHIP));
    let other = *legal(&s).iter().find(|m| matches!(m, Move::Pass(_))).unwrap();
    go(&mut s, other);
    assert_eq!((s.phase, s.players()[0].shipping()), (Phase::CultSpades, 1));
    for m in legal(&s) {
        if let Move::Transform { hex: h, .. } = m {
            assert!(ADJ[hex("E1") as usize] >> h & 1 == 1, "{m} needs the card");
        }
    }
    assert!(near(&s) > 0);
}

#[test]
fn bridges_connect() {
    let (u, v) = BRIDGES[0];
    let (a, b) = (hex_name(u), hex_name(v));
    let mut s = start(&[ENGINEERS, GIANTS]);
    put(&mut s, 0, &a, STRONGHOLD);
    put(&mut s, 0, &b, DWELLING);
    assert_eq!(s.players()[0].network_size(), 1);
    go(&mut s, Move::EngineerBridge(0));
    assert_eq!((s.players()[0].network_size(), s.players()[0].workers), (2, 28));
    // 3 VP per linked bridge when passing.
    s.apply(*legal(&s).iter().find(|m| matches!(m, Move::Pass(_))).unwrap());
    let pass = *legal(&s).iter().find(|m| matches!(m, Move::Pass(_))).unwrap();
    go(&mut s, pass);
    assert_eq!(s.players()[0].vp, 23);
    // A bridge to an empty hex adds nothing to the network.
    let mut s = start(&[ENGINEERS, GIANTS]);
    put(&mut s, 0, &a, DWELLING);
    go(&mut s, Move::EngineerBridge(0));
    assert_eq!(s.players()[0].network_size(), 1);
}

#[test]
fn stronghold_effects() {
    let build = |f: u8| {
        let mut s = start(&[f, if FACTIONS[f as usize].color == GREEN { GIANTS } else { WITCHES }]);
        put(&mut s, 0, "E2", TRADING);
        go(&mut s, up("E2", STRONGHOLD));
        s
    };
    let vp = 20 + 5; // the round tile
    assert_eq!(build(CULTISTS).players()[0].vp, vp + 7);
    assert_eq!(build(ALCHEMISTS).players()[0].bowls, [0, 12, 0]);
    let s = build(MERMAIDS);
    assert_eq!((s.players()[0].ship, s.players()[0].vp), (2, vp + 2));
    assert_eq!(build(AUREN).pending(), Some(Pending::Favor { player: 0 }));

    let mut s = build(DARKLINGS);
    assert_eq!(legal(&s).len(), 4);
    go(&mut s, Move::Ordain(3));
    assert_eq!((s.players()[0].priests, s.players()[0].workers), (6, 23));

    let mut s = build(HALFLINGS);
    assert!(matches!(s.pending(), Some(Pending::Spades { count: 3, build: true, .. })));
    go(&mut s, Move::Stop);
    assert_eq!(s.to_move(), 1);

    // Actions that become available, once per round.
    let again = |mut s: State, m: Move| {
        s.apply(*legal(&s).iter().find(|m| matches!(m, Move::Pass(_))).unwrap());
        go(&mut s, m);
        assert!(!s.is_over());
        s
    };
    let s = again(build(CHAOS_MAGICIANS), Move::DoubleTurn);
    let mut s = s;
    for left in [true, false] {
        assert_eq!(s.to_move(), 0);
        assert!(!can(&s, Move::DoubleTurn));
        go(&mut s, Move::SendPriest { cult: 0, steps: if left { 3 } else { 2 } });
    }
    assert_eq!(s.players()[0].cults[0], 7);
    let s = again(build(GIANTS), Move::GiantSpades);
    assert!(matches!(s.pending(), Some(Pending::Spades { count: 2, .. })));
    let s = again(build(WITCHES), Move::WitchRide(hex("A3")));
    assert_eq!((s.players()[0].all.count_ones(), s.players()[0].workers), (2, 26));
    assert!(!legal(&s).iter().any(|m| matches!(m, Move::WitchRide(_))));
    let s = again(build(NOMADS), Move::Sandstorm { hex: hex("E1"), build: true });
    assert_eq!((s.players()[0].all.count_ones(), s.players()[0].workers), (2, 25));
    let mut s = build(AUREN);
    go(&mut s, Move::TakeFavor(8));
    let s = again(s, Move::AurenCult(0));
    assert_eq!(s.players()[0].cults[0], 1 + 2);
    let mut s = build(SWARMLINGS);
    put(&mut s, 0, "E3", DWELLING);
    let s = again(s, Move::SwarmUpgrade(hex("E3")));
    assert_eq!((s.players()[0].trading, s.players()[0].coins), (1 << hex("E3"), 42));
}

#[test]
fn two_favors_for_chaos_magicians() {
    let mut s = start(&[CHAOS_MAGICIANS, WITCHES]);
    put(&mut s, 0, "E2", TRADING);
    go(&mut s, up("E2", TEMPLE));
    go(&mut s, Move::TakeFavor(0));
    assert!(!can(&s, Move::TakeFavor(0)));
    go(&mut s, Move::TakeFavor(8));
    assert_eq!(s.players()[0].cults[FIRE], 2 + 3 + 1);
    assert_eq!(s.to_move(), 1);
}

#[test]
fn round_end() {
    let mut s = start(&[WITCHES, GIANTS, MERMAIDS]);
    for (i, h) in ["E1", "E3", "I1"].iter().enumerate() {
        put(&mut s, i, h, DWELLING);
    }
    s.scoring[0] = 1; // 1 spade per 4 earth
    s.player_mut(0).cults[EARTH] = 8;
    s.player_mut(1).cults[EARTH] = 4;
    go(&mut s, Move::AdvanceDigging);
    assert_eq!(s.players()[0].vp, 26);
    for _ in 0..3 {
        let pass = *legal(&s).iter().find(|m| matches!(m, Move::Pass(_))).unwrap();
        go(&mut s, pass);
    }
    // P2 passed first. One spade is useless to Giants, so P1 digs at once.
    assert_eq!(s.order[..3], [1, 2, 0]);
    assert_eq!(s.phase, Phase::CultSpades);
    assert!(matches!(
        s.pending(),
        Some(Pending::Spades { player: 0, count: 2, build: false, extra: false, .. })
    ));
    assert!(!legal(&s).iter().any(|m| matches!(m, Move::Transform { build: true, .. })));
    go(&mut s, Move::Stop);
    assert_eq!((s.round, s.to_move(), s.phase), (2, 1, Phase::Actions));
}

#[test]
fn passing_sets_the_order() {
    for pass_order in [true, false] {
        let cfg = Config { pass_order, convert_after_action: false, ..Config::new(4) };
        let mut s = State::new(&cfg, &mut Rng::new(5));
        let mut buf = MoveList::new();
        while s.phase != Phase::Actions {
            s.legal_moves(&mut buf);
            s.apply(buf[0]);
        }
        // Players 0 and 2 do something first, 1 and 3 pass at once.
        let mut waits = [true, false, true, false];
        let mut passed = vec![];
        while passed.len() < 4 {
            let i = s.to_move();
            s.legal_moves(&mut buf);
            let pass = *buf.iter().find(|m| matches!(m, Move::Pass(_))).unwrap_or(&buf[0]);
            let other = buf.iter().find(|m| matches!(m, Move::SendPriest { .. } | Move::Upgrade { .. }));
            if waits[i] && matches!(pass, Move::Pass(_)) {
                waits[i] = false;
                s.apply(*other.expect("something to do"));
                continue;
            }
            s.apply(pass);
            if matches!(pass, Move::Pass(_)) {
                passed.push(i);
                assert!(passed.len() == 4 || s.passed_after(i) == Some(passed.len() - 1));
            }
        }
        assert_eq!(passed, [1, 3, 0, 2]);
        assert_eq!(s.order[..4], if pass_order { [1, 3, 0, 2] } else { [1, 2, 3, 0] });
    }
}

#[test]
fn final_scoring() {
    let mut s = start(&[WITCHES, GIANTS, ALCHEMISTS]);
    put(&mut s, 0, "E1", DWELLING);
    put(&mut s, 0, "E2", DWELLING);
    put(&mut s, 1, "I1", DWELLING);
    put(&mut s, 2, "I13", DWELLING);
    for (i, c) in [[5, 0, 3, 1], [5, 0, 3, 2], [2, 0, 3, 0]].iter().enumerate() {
        let p = s.player_mut(i);
        p.cults = *c;
        (p.coins, p.workers, p.priests, p.bowls) = (5, 2, 1, [0, 5, 1]);
    }
    let f = s.final_scores();
    assert_eq!([f[0].network, f[1].network, f[2].network], [18, 9, 9]);
    assert_eq!(f[0].cults, [6, 0, 4, 4]);
    assert_eq!(f[1].cults, [6, 0, 4, 8]);
    assert_eq!(f[2].cults, [2, 0, 4, 0]);
    // 5 + 2 + 1 + 1 + 5/2 = 11 coins.
    assert_eq!([f[0].resources, f[1].resources, f[2].resources], [3, 3, 5]);
}

#[test]
fn illegal_moves_are_refused() {
    let mut s = start(&[WITCHES, GIANTS]);
    let before = s;
    assert!(s.try_apply(Move::DoubleTurn).is_err());
    assert!(s.try_apply(Move::Build(200)).is_err());
    assert_eq!(s, before);
}
