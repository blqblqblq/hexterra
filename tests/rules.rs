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
    s.land = MAPS[0].start;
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
    MAPS[0].hex_named(name).unwrap()
}

fn put(s: &mut State, seat: usize, name: &str, kind: u8) {
    let h = hex(name);
    let bit = 1 << h;
    assert!(MAPS[0].land & bit != 0 && s.occupied & bit == 0, "{name}");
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
    put(&mut s, 0, "C1", DWELLING);
    let target = |s: &State| {
        legal(s).iter().any(|m| matches!(m, Move::Transform { hex: h, .. } if *h == hex("C2")))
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
    assert_eq!(s.pending(), Some(Pending::Leech { player: 1, amount: 5, coin: false }));
    go(&mut s, Move::Leech(true));
    assert_eq!((s.players()[1].vp, s.players()[1].bowls), (0, [9, 3, 0]));
    // The first power is free.
    assert_eq!(s.pending(), Some(Pending::Leech { player: 2, amount: 1, coin: false }));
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

/// The extra tiles are in the game only when asked for, each by itself.
#[test]
fn extra_tiles_are_optional() {
    let (mut cards, mut rounds) = (0, 0);
    for seed in 0..200 {
        for k in 0..8 {
            let extra = Extra { towns: k & 1 > 0, card: k & 2 > 0, round: k & 4 > 0 };
            let s = State::new(&Config { extra, ..Config::new(4) }, &mut Rng::new(seed));
            let more = if extra.towns { [1, 2, 1] } else { [0; 3] };
            assert_eq!((s.towns_left[..5].to_vec(), &s.towns_left[5..]), (vec![2; 5], &more[..]));
            let (card, round) = (s.bonus_free >> BONUS_SHIP_VP & 1 == 1, s.scoring.contains(&8));
            assert!((extra.card || !card) && (extra.round || !round));
            assert_eq!(s.bonus_free.count_ones(), 7);
            assert!(s.scoring[4] != 0 && s.scoring[5] != 0);
            cards += card as u32;
            rounds += round as u32;
        }
    }
    // 7 of 10 cards and 6 of 9 tiles, in half of these games.
    assert!((520..600).contains(&cards) && (490..580).contains(&rounds), "{cards} {rounds}");
}

/// A town about to be founded by building on E4, with this tile on offer.
fn town_with(faction: u8, tile: u8) -> State {
    let mut s = start(&[faction, if faction == GIANTS { WITCHES } else { GIANTS }]);
    for (h, k) in [("E1", STRONGHOLD), ("E2", TRADING), ("E3", DWELLING)] {
        put(&mut s, 0, h, k);
    }
    paint(&mut s, "E4", FACTIONS[faction as usize].color);
    s.towns_left[tile as usize] = 1;
    go(&mut s, Move::Build(hex("E4")));
    s
}

#[test]
fn extra_town_tiles() {
    // Points only.
    let mut s = town_with(AUREN, 7);
    go(&mut s, Move::TakeTown(7));
    let p = &s.players()[0];
    assert_eq!((p.vp, p.keys, p.towns, s.towns_left[7]), (31, 1, 1, 0));
    // Shipping, with its points; nothing more at the end of the track.
    for (f, ship, after, vp) in [
        (AUREN, 0, 1, 2),
        (AUREN, 2, 3, 4),
        (AUREN, 3, 3, 0),
        (MERMAIDS, 1, 2, 2),
        (DWARVES, 0, 0, 0),
    ] {
        let mut s = town_with(f, TOWN_SHIP);
        s.player_mut(0).ship = ship;
        go(&mut s, Move::TakeTown(TOWN_SHIP));
        let p = &s.players()[0];
        assert_eq!((p.ship, p.vp, p.carpet), (after, 24 + vp, 0), "{}", p.def().name);
    }
    // Fakirs fly further instead: with the stronghold over 3 hexes.
    let mut s = town_with(FAKIRS, TOWN_SHIP);
    let far = hex("A5"); // four rows up from E
    let reached = |s: &State| {
        let p = s.players()[0];
        p.network_with_one_of(1 << far) > p.network_size()
    };
    let before = reached(&s);
    go(&mut s, Move::TakeTown(TOWN_SHIP));
    let p = &s.players()[0];
    assert_eq!((p.ship, p.vp, p.carpet), (0, 24, 1));
    assert_eq!((before, reached(&s)), (false, true));
}

#[test]
fn town_tile_with_two_keys() {
    let take = |cults: [u8; 4], other: [u8; 4]| {
        let mut s = town_with(AUREN, TOWN_TWO_KEYS);
        s.player_mut(0).cults = cults;
        s.player_mut(1).cults = other;
        go(&mut s, Move::TakeTown(TOWN_TWO_KEYS));
        s
    };
    // One town, two keys: two tracks can reach the top, from 8 or from 9.
    let s = take([8, 9, 0, 3], [0; 4]);
    let p = &s.players()[0];
    assert_eq!((p.vp, p.keys, p.towns), (22, 2, 1));
    // 3 + 3 + 2 power.
    assert_eq!((p.cults, p.bowls), ([10, 10, 2, 5], [4, 8, 0]));
    // With three, the player leaves one out; it still moves up to 9.
    let mut s = take([8, 9, 8, 8], [0, 0, 0, 10]);
    let step = |c: usize| Move::CultStep(c as u8);
    assert_eq!(legal(&s), [step(FIRE), step(WATER), step(EARTH)]);
    go(&mut s, step(EARTH));
    assert_eq!(legal(&s), [step(FIRE), step(WATER)]);
    go(&mut s, step(WATER));
    assert_eq!(s.players()[0].cults, [9, 10, 10, 9]);
    assert_eq!(s.pending(), None);
}

/// The round tile for temples pays per priest on the cult board, whatever the
/// tracks say.
#[test]
fn temple_round_tile() {
    let mut s = start(&[WITCHES, GIANTS]);
    put(&mut s, 0, "E1", TRADING);
    put(&mut s, 1, "I1", DWELLING);
    s.scoring[0] = 8;
    go(&mut s, up("E1", TEMPLE));
    assert_eq!(s.players()[0].vp, 24);
    go(&mut s, Move::TakeFavor(FAVOR_POWER));
    go(&mut s, Move::SendPriest { cult: 0, steps: 3 });
    go(&mut s, Move::SendPriest { cult: 0, steps: 2 });
    go(&mut s, Move::SendPriest { cult: 0, steps: 1 }); // goes home again
    s.player_mut(1).cults = [9; 4];
    assert_eq!([0, 1].map(|i| s.next_income(i).unwrap().cult.coins), [2, 2]);
    assert_eq!([0, 1].map(|i| s.players()[i].priests_out), [1, 1]);
}

#[test]
fn shipping_bonus_card() {
    let mut s = start(&[MERMAIDS, GIANTS]);
    put(&mut s, 0, "E1", DWELLING);
    put(&mut s, 1, "I1", DWELLING);
    let p = s.player_mut(0);
    (p.bonus, p.ship) = (BONUS_SHIP_VP, 4);
    assert_eq!(p.shipping(), 4);
    let card = s.bonus_free.trailing_zeros() as u8;
    go(&mut s, Move::Pass(card));
    assert_eq!(s.players()[0].vp, 20 + 12);
    // Free for the others now, and it brings power.
    assert!(can(&s, Move::Pass(BONUS_SHIP_VP)));
    go(&mut s, Move::Pass(BONUS_SHIP_VP));
    assert_eq!((s.round, s.players()[1].bowls), (2, [9, 3, 0]));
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
    // C1 and C2 are separated by river hex R~C3.
    put(&mut s, 0, "C1", STRONGHOLD);
    put(&mut s, 0, "C2", SANCTUARY);
    put(&mut s, 0, "B3", DWELLING);
    assert_eq!(ADJ[hex("C2") as usize] >> hex("B3") & 1, 1);
    let m = Move::RiverTown(hex("R~C3"));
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
    // Two spades on two hexes, but a dwelling only on the first.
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
    assert!(can(&home, dig("E4", BLACK, false)) && can(&home, dig("E4", GREEN, false)));
    go(&mut foreign, dig("E2", BLACK, false));
    assert!(!can(&foreign, dig("E4", BLACK, false)) && can(&foreign, dig("E4", GREEN, false)));
}

/// The second hex gets what is left of the spades: no bought ones, and no
/// dwelling, whether or not the first hex got one.
#[test]
fn second_hex_gets_only_the_leftover_spade() {
    for (first, loose) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut s = start(&[WITCHES, GIANTS]);
        s.loose_spades = loose;
        put(&mut s, 0, "E3", DWELLING);
        paint(&mut s, "E2", BLUE); // 1 spade
        paint(&mut s, "E4", BROWN); // 3 spades
        s.player_mut(0).bowls = [0, 0, 6];
        go(&mut s, Move::PowerAction(5));
        // For the first hex they can be bought.
        assert!(can(&s, dig("E4", GREEN, true)));
        go(&mut s, dig("E2", GREEN, first));
        assert_eq!(can(&s, dig("E4", GREEN, false)), loose);
        assert_eq!(can(&s, dig("E4", GREEN, true)), loose && !first);
        assert!(legal(&s).iter().any(|m| matches!(m, Move::Transform { build: false, .. })));
    }
}

/// Halflings may build on any one of the hexes of their three spades. They have
/// to start with that one, which loses nothing: of the looser rule, where any
/// hex can get the dwelling, every outcome is still there that leaves at most
/// one hex in a foreign colour.
#[test]
fn halflings_build_on_their_first_hex() {
    let ends = |loose: bool| {
        let mut s = start(&[HALFLINGS, GIANTS]);
        put(&mut s, 0, "E3", TRADING);
        put(&mut s, 0, "A7", DWELLING);
        // No open home terrain, or it could be dug away and back.
        let open = s.land[BROWN as usize] & !s.occupied;
        s.land[BROWN as usize] &= !open;
        s.land[BLACK as usize] |= open;
        s.loose_spades = loose;
        let before = s.land;
        go(&mut s, up("E3", STRONGHOLD));
        let (mut todo, mut ends) = (vec![s], std::collections::HashSet::new());
        while let Some(s) = todo.pop() {
            if !matches!(s.pending(), Some(Pending::Spades { .. })) {
                let p = &s.players()[0];
                let foreign = (0..7).filter(|&c| c != BROWN as usize);
                let foreign = foreign.map(|c| (s.land[c] & !before[c]).count_ones()).sum::<u32>();
                if foreign <= 1 {
                    ends.insert((s.land, p.all, p.workers, p.coins, p.vp));
                }
                continue;
            }
            for m in legal(&s) {
                if matches!(m, Move::Transform { .. } | Move::Stop) {
                    let mut next = s;
                    next.apply(m);
                    todo.push(next);
                }
            }
        }
        ends
    };
    let (strict, loose) = (ends(false), ends(true));
    assert!(strict.len() > 100);
    assert!(strict == loose, "{} and {} outcomes", strict.len(), loose.len());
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
    // One spade there, and one more to make it home terrain.
    let one = |m: &&Move| matches!(m, Move::Transform { hex: h, color, .. } if wheel_distance(home_of(&s, *h), *color) == 1 && wheel_distance(*color, GRAY) == 1);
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
    let (u, v) = MAPS[0].bridges()[0];
    let (a, b) = (MAPS[0].hex_name(u), MAPS[0].hex_name(v));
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
            let other =
                buf.iter().find(|m| matches!(m, Move::SendPriest { .. } | Move::Upgrade { .. }));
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
    put(&mut s, 2, "I12", DWELLING);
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

// ------------------------------------------------------- special landscapes

/// Like `start`, in a game with special landscapes.
fn wild(factions: &[u8]) -> State {
    let mut s = start(factions);
    s.landscapes = true;
    s
}
/// Puts a special landscape on the map without any of its effects at once.
fn place(s: &mut State, seat: usize, name: &str) {
    if MAPS[0].river >> hex(name) & 1 == 0 {
        put(s, seat, name, LANDSCAPE);
    }
    s.occupied |= 1 << hex(name);
    let p = s.player_mut(seat);
    p.all |= 1 << hex(name);
    p.landscape = hex(name);
}
fn land(name: &str) -> Move {
    Move::Landscape(hex(name))
}
fn landscapes(s: &State) -> usize {
    legal(s).iter().filter(|m| matches!(m, Move::Landscape(_))).count()
}
/// Lets the other of two players pass, so that the first can go on.
fn alone(s: &mut State) {
    let pass = *legal(s).iter().find(|m| matches!(m, Move::Pass(_))).unwrap();
    go(s, pass);
}

#[test]
fn landscape_general_rules() {
    let mut s = start(&[AUREN, GIANTS]);
    put(&mut s, 0, "E1", DWELLING);
    assert_eq!(landscapes(&s), 0, "off unless asked for");
    s.landscapes = true;
    // 2 VP per spade.
    s.scoring[0] = 0;
    // Hexes that are green already are not transformed, so not those.
    assert!(!can(&s, land("D1")) && can(&s, land("E2")));
    go(&mut s, land("E2")); // from brown: 3 spades
    let p = &s.players()[0];
    assert_eq!((p.workers, p.vp, p.landscape), (21, 26, hex("E2")));
    assert_eq!((p.dwellings().count_ones(), p.network_size()), (1, 2));
    assert!(s.land[GREEN as usize] >> hex("E2") & 1 == 1);
    alone(&mut s);
    // Only one, and it is no dwelling that could be upgraded.
    assert_eq!(landscapes(&s), 0);
    assert!(can(&s, up("E1", TRADING)) && !can(&s, up("E2", TRADING)));
}

#[test]
fn landscape_gives_power_and_makes_towns() {
    let mut s = wild(&[AUREN, GIANTS]);
    put(&mut s, 0, "E1", STRONGHOLD);
    put(&mut s, 0, "E2", TRADING);
    put(&mut s, 0, "F1", DWELLING);
    put(&mut s, 1, "E4", TRADING);
    go(&mut s, land("E3"));
    // 3 + 2 + 1 + 1 power in 4 structures.
    assert_eq!(s.pending(), Some(Pending::Town { player: 0 }));
    go(&mut s, Move::TakeTown(0));
    assert_eq!(s.pending(), Some(Pending::Leech { player: 1, amount: 2, coin: false }));
}

#[test]
fn landscape_does_not_extend_spades() {
    let mut s = wild(&[AUREN, GIANTS]);
    put(&mut s, 0, "E1", DWELLING);
    paint(&mut s, "E2", GRAY);
    paint(&mut s, "E3", GRAY);
    s.player_mut(0).bowls = [0, 0, 6];
    go(&mut s, Move::PowerAction(5));
    let mut other = s;
    go(&mut s, land("E2"));
    // One action builds one thing, so the other hex gets no dwelling.
    let next = dig("F1", GREEN, false);
    assert!(can(&s, next) && !can(&s, dig("F1", GREEN, true)) && !can(&s, dig("E3", GREEN, false)));
    // The other way round neither.
    go(&mut other, dig("F1", GREEN, true));
    assert!(can(&other, dig("E2", GREEN, false)) && !can(&other, land("E2")));
    go(&mut s, Move::Stop);
    alone(&mut s);
    assert!(can(&s, dig("E3", GREEN, false)));
}

#[test]
fn landscape_prerequisites() {
    let open = |f: u8, kinds: &[u8]| {
        let other = if FACTIONS[f as usize].color == RED { WITCHES } else { GIANTS };
        let mut s = wild(&[f, other]);
        kinds.iter().zip(["E1", "E2", "E3"]).for_each(|(&k, h)| put(&mut s, 0, h, k));
        landscapes(&s) > 0
    };
    for f in [DWARVES, ENGINEERS, CULTISTS, FAKIRS, MERMAIDS, AUREN] {
        assert!(open(f, &[DWELLING, DWELLING, DWELLING]), "{f}");
    }
    for (f, kind, not) in [
        (ALCHEMISTS, STRONGHOLD, SANCTUARY),
        (DARKLINGS, STRONGHOLD, TEMPLE),
        (HALFLINGS, STRONGHOLD, TRADING),
        (SWARMLINGS, SANCTUARY, STRONGHOLD),
        (NOMADS, TRADING, TEMPLE),
        (GIANTS, TEMPLE, SANCTUARY),
    ] {
        assert!(open(f, &[DWELLING, kind]) && !open(f, &[DWELLING, not]), "{f}");
    }
    assert!(open(WITCHES, &[TEMPLE, TEMPLE]) && !open(WITCHES, &[TEMPLE, SANCTUARY]));
    assert!(!open(CHAOS_MAGICIANS, &[STRONGHOLD, TEMPLE, TRADING]));
}

#[test]
fn tree_of_serenity() {
    for (placed, vp) in [(true, 24), (false, 20)] {
        let mut s = wild(&[AUREN, GIANTS]);
        put(&mut s, 0, "E1", DWELLING);
        if placed {
            place(&mut s, 0, "E2");
        }
        let p = s.player_mut(0);
        (p.cults[FIRE], p.keys) = (9, 1);
        go(&mut s, Move::SendPriest { cult: FIRE as u8, steps: 1 });
        assert_eq!((s.players()[0].cults[FIRE], s.players()[0].vp), (10, vp));
    }
}

#[test]
fn ravens_blunder() {
    let mut s = town_with(WITCHES, 0);
    place(&mut s, 0, "A3");
    go(&mut s, Move::TakeTown(0));
    assert_eq!(s.pending(), Some(Pending::TownReward { player: 0 }));
    let mut t = s;
    go(&mut t, Move::TownPoints);
    go(&mut s, Move::TownCult(EARTH as u8));
    let at = |s: &State| (s.players()[0].vp, s.players()[0].cults[EARTH]);
    assert_eq!((at(&t), at(&s)), ((30, 0), (25, 3)));
}

#[test]
fn gloomy_workshop() {
    let mut s = wild(&[ALCHEMISTS, GIANTS]);
    put(&mut s, 0, "E5", STRONGHOLD);
    go(&mut s, land("E4")); // blue to black: 1 spade, which gives 2 power
    assert_eq!(s.players()[0].bowls, [10, 2, 0]);
    assert!(can(&s, Move::Burn) && can(&s, Move::Stop));
    go(&mut s, Move::AdvanceShipping);
    assert!(!can(&s, Move::AdvanceShipping));
    go(&mut s, Move::AdvanceDigging);
    let p = &s.players()[0];
    assert_eq!((p.ship, p.dig, p.priests), (1, 1, 3));
    assert_eq!((p.workers, p.coins, p.vp), (30 - 3 - 2, 50 - 4 - 5, 20 + 2 + 6));
    assert_eq!(s.to_move(), 1);
}

#[test]
fn camp() {
    let mut s = wild(&[DARKLINGS, GIANTS]);
    put(&mut s, 0, "E5", STRONGHOLD);
    s.scoring[0] = 2; // 2 VP per dwelling
    s.player_mut(0).favors = 1 << FAVOR_DWELLING_VP;
    go(&mut s, land("E4"));
    // 2 for the spade, 2 for the round tile, 2 for the favor tile.
    assert_eq!((s.players()[0].vp, s.players()[0].priests), (26, 2));
    assert_eq!(s.players()[0].dwellings(), 0);
    alone(&mut s);
    s.player_mut(0).bonus = BONUS_DWELLING;
    let pass = *legal(&s).iter().find(|m| matches!(m, Move::Pass(_))).unwrap();
    go(&mut s, pass);
    assert_eq!(s.players()[0].vp, 27);
}

#[test]
fn great_tunnel() {
    let mut s = wild(&[DWARVES, WITCHES]);
    place(&mut s, 0, "E1");
    paint(&mut s, "E4", GRAY);
    paint(&mut s, "E5", GRAY);
    let build = |h: &str| Move::Build(hex(h));
    assert!(can(&s, build("E4")) && !can(&s, build("E5")));
    let mut t = s;
    go(&mut t, build("E4"));
    let p = &t.players()[0];
    assert_eq!((p.workers, p.vp, p.network_size()), (30 - 2 - 1, 24, 2));
    // Not from any other structure.
    s.player_mut(0).landscape = NONE;
    assert!(!can(&s, build("E4")));
}

#[test]
fn great_tunnel_with_cult_spades() {
    for placed in [true, false] {
        let mut s = wild(&[DWARVES, WITCHES]);
        put(&mut s, 0, "E1", DWELLING);
        put(&mut s, 1, "I1", DWELLING);
        if placed {
            place(&mut s, 0, "A2");
        }
        s.scoring[0] = 1; // 1 spade per 4 earth
        let p = s.player_mut(0);
        (p.cults[EARTH], p.workers) = (8, 0);
        alone(&mut s);
        alone(&mut s);
        assert!(matches!(s.pending(), Some(Pending::Spades { player: 0, count: 2, .. })));
        assert_eq!(landscapes(&s), 0);
        // Red E3 is one step from gray, over E2, and costs no workers.
        assert_eq!(can(&s, dig("E3", GRAY, false)), placed);
        if placed {
            go(&mut s, dig("E3", GRAY, false));
            // Free, but without the 4 points; and only once for both spades.
            assert_eq!((s.players()[0].workers, s.players()[0].vp), (0, 20));
            let near = ADJ[hex("E1") as usize] | ADJ[hex("A2") as usize] | 1 << hex("E3");
            for m in legal(&s) {
                assert!(!matches!(m, Move::Transform { hex: h, .. } if near >> h & 1 == 0));
            }
        }
    }
}

#[test]
fn bridge_tower() {
    let bridge = |a: &str, b: &str| {
        let ends = (hex(a).min(hex(b)), hex(a).max(hex(b)));
        Move::EngineerBridge(MAPS[0].links().iter().position(|&l| l == ends).unwrap() as u8)
    };
    // Along the edge between E2 and F2, whoever owns those.
    let m = bridge("E3", "F1");
    let mut s = wild(&[ENGINEERS, WITCHES]);
    put(&mut s, 0, "E3", DWELLING);
    assert!(!can(&s, m));
    s.occupied = 0;
    s.player_mut(0).all = 0;
    place(&mut s, 0, "E3");
    put(&mut s, 1, "E2", DWELLING);
    put(&mut s, 1, "F2", DWELLING);
    assert!(can(&s, m) && !can(&s, Move::Build(hex("F1"))));
    // Six corners at most, and all of them lead away from the tower.
    let away = legal(&s).iter().filter(|m| matches!(m, Move::EngineerBridge(_))).count();
    assert!((3..=6).contains(&away), "{away}");
    go(&mut s, m);
    alone(&mut s);
    assert!(!can(&s, m) && can(&s, Move::Build(hex("F1"))));
    assert_eq!(s.players()[0].workers, 28);
    go(&mut s, Move::Build(hex("F1")));
    go(&mut s, Move::Leech(false));
    assert_eq!(s.players()[0].network_size(), 2);
    put(&mut s, 0, "A2", STRONGHOLD);
    alone(&mut s);
    assert_eq!(s.players()[0].vp, 23);
}

#[test]
fn land_bridges_are_sound() {
    for map in &MAPS {
        assert!(map.links().len() <= 255 && &map.links()[..map.bridges().len()] == map.bridges());
        for &(u, v) in &map.links()[map.bridges().len()..] {
            let between = ADJ[u as usize] & ADJ[v as usize];
            assert_eq!(between.count_ones(), 2);
            assert!(between & map.land != 0 && ADJ[u as usize] >> v & 1 == 0);
            assert!(map.land >> u & map.land >> v & 1 == 1 && !map.bridges().contains(&(u, v)));
        }
    }
}

#[test]
fn driller() {
    let mut s = wild(&[HALFLINGS, WITCHES]);
    put(&mut s, 0, "E1", STRONGHOLD);
    let after = |s: &State, h: &str, from: u8| {
        let mut t = *s;
        paint(&mut t, h, from);
        go(&mut t, dig(h, BROWN, false));
        (30 - t.players()[0].workers, t.players()[0].vp - 20)
    };
    place(&mut s, 0, "E2");
    // Next to it: 3, 2 and 1 steps for 2, 1 and 1 spades, with a point each.
    assert_eq!(after(&s, "E3", GREEN), (6, 2));
    assert_eq!(after(&s, "E3", BLUE), (3, 1));
    assert_eq!(after(&s, "E3", BLACK), (3, 1));
    // Next to the stronghold only.
    put(&mut s, 0, "E5", DWELLING);
    assert_eq!(after(&s, "E6", BLUE), (6, 2));
}

#[test]
fn cult_palace() {
    for (placed, points) in [(false, [[6, 0], [6, 0]]), (true, [[8, 0], [4, 0]])] {
        let mut s = wild(&[CULTISTS, GIANTS]);
        put(&mut s, 0, "E1", DWELLING);
        if placed {
            place(&mut s, 0, "E2");
        }
        (0..2).for_each(|i| s.player_mut(i).cults = [5, 0, 0, 0]);
        let f = s.final_scores();
        assert_eq!([0, 1].map(|i: usize| [f[i].cults[0], f[i].cults[1]]), points);
    }
}

#[test]
fn trading_camp() {
    for full in [false, true] {
        let mut s = wild(&[CULTISTS, NOMADS]);
        put(&mut s, 0, "F4", DWELLING);
        paint(&mut s, "E7", BROWN);
        place(&mut s, 1, "E8");
        if full {
            s.player_mut(1).bowls = [0, 0, 12];
        }
        go(&mut s, Move::Build(hex("E7")));
        let answers = legal(&s);
        assert_eq!(answers.contains(&Move::Leech(true)), !full);
        assert!(answers.contains(&Move::Leech(false)));
        go(&mut s, Move::LeechCoin);
        let p = &s.players()[1];
        assert_eq!((p.coins, p.vp), (51, 20));
        // The Cultists get their power as if it was declined, if it could
        // have been taken.
        assert_eq!(s.players()[0].bowls, if full { [12, 0, 0] } else { [11, 1, 0] });
    }
}

#[test]
fn trading_camp_by_sandstorm() {
    let mut s = wild(&[NOMADS, WITCHES]);
    put(&mut s, 0, "E8", STRONGHOLD);
    assert!(!can(&s, Move::SandstormCamp(hex("E7"))));
    put(&mut s, 0, "A5", TRADING);
    go(&mut s, Move::SandstormCamp(hex("E7")));
    let p = &s.players()[0];
    assert_eq!((p.landscape, p.workers, p.used), (hex("E7"), 30, USED_STRONGHOLD));
    assert!(s.land[YELLOW as usize] >> hex("E7") & 1 == 1);
}

#[test]
fn flight_school() {
    let mut s = wild(&[FAKIRS, WITCHES]);
    place(&mut s, 0, "E8");
    paint(&mut s, "E6", YELLOW);
    // The coins of the flight come after the dwelling, so they cannot pay it.
    s.player_mut(0).coins = 1;
    assert!(!can(&s, Move::Build(hex("E6"))));
    s.player_mut(0).coins = 2;
    go(&mut s, Move::Build(hex("E6")));
    let p = &s.players()[0];
    assert_eq!((p.coins, p.priests, p.vp), (2, 2, 24));
}

/// They come after the second spade of the same action.
#[test]
fn flight_coins_come_last() {
    for coins in [1, 2] {
        let mut s = wild(&[FAKIRS, WITCHES]);
        place(&mut s, 0, "E8");
        paint(&mut s, "E6", BROWN);
        paint(&mut s, "E7", BROWN);
        let p = s.player_mut(0);
        (p.coins, p.bowls) = (coins, [0, 0, 6]);
        assert_eq!(can(&s, dig("E6", YELLOW, true)), coins == 2);
        go(&mut s, Move::PowerAction(5));
        assert_eq!(can(&s, dig("E6", YELLOW, true)), coins == 2);
        go(&mut s, dig("E6", YELLOW, false));
        assert_eq!((s.players()[0].coins, s.players()[0].vp), (coins, 24));
        assert!(!can(&s, dig("E7", YELLOW, true)));
        go(&mut s, dig("E7", YELLOW, false));
        assert_eq!((s.players()[0].coins, s.pending()), (coins + 2, None));
    }
}

#[test]
fn cave_of_wisdom() {
    for (dig, after, vp) in [(0, 1, 26), (2, 2, 20)] {
        let mut s = wild(&[GIANTS, WITCHES]);
        put(&mut s, 0, "E3", TEMPLE);
        s.player_mut(0).dig = dig;
        go(&mut s, land("E2"));
        assert_eq!((s.players()[0].dig, s.players()[0].vp), (after, vp));
    }
}

#[test]
fn chaos_portal() {
    let mut s = wild(&[CHAOS_MAGICIANS, WITCHES]);
    put(&mut s, 0, "E3", TRADING);
    put(&mut s, 1, "A7", DWELLING);
    go(&mut s, up("E3", STRONGHOLD));
    assert_eq!(s.pending(), Some(Pending::Portal { player: 0 }));
    assert!(can(&s, Move::Stop) && !can(&s, land("E3")) && !can(&s, land("E4")));
    let workers = s.players()[0].workers;
    go(&mut s, land("A6"));
    let p = &s.players()[0];
    assert_eq!((p.landscape, p.workers), (hex("A6"), workers));
    assert_eq!(s.pending(), Some(Pending::Leech { player: 1, amount: 1, coin: false }));
}

#[test]
fn breeding_ground() {
    let mut s = wild(&[SWARMLINGS, GIANTS]);
    s.scoring = [1; 6]; // 5 VP per town
    put(&mut s, 0, "E1", STRONGHOLD);
    put(&mut s, 0, "E2", SANCTUARY);
    paint(&mut s, "E3", BLUE);
    go(&mut s, Move::Build(hex("E3")));
    go(&mut s, Move::TakeTown(0));
    // 5 + 5 points and the 3 workers for a new town.
    assert_eq!((s.players()[0].vp, s.players()[0].workers), (30, 30 - 2 + 3));
    alone(&mut s);
    for h in ["D1", "E4", "F1"] {
        put(&mut s, 0, h, TRADING);
    }
    // 7 + 3 * 2 + 1 = 14 power: a second tile, which counts as a new town.
    let mut early = s;
    go(&mut early, up("E3", TRADING));
    assert_eq!(early.pending(), None, "not without the Breeding Ground");
    let before = s.players()[0];
    let told = |s: &State| hexterra::ai::towns::of_player(s, 0);
    // 13 power and 6 buildings; the landscape alone brings a tile for the group.
    let x = told(&s);
    assert_eq!((&x[..4], &x[11..]), (&[13, 6, 0, 7][..], &[0, 0, 0, 1, 1][..]), "{x:?}");
    go(&mut s, land("F2")); // green to blue: 1 spade
    assert_eq!(s.pending(), Some(Pending::Growth { player: 0 }));
    go(&mut s, Move::TakeTown(2));
    let p = &s.players()[0];
    // 7 for the tile and 5 for the round; 3 workers for the spade, 2 from the
    // tile and 3 for the town.
    assert_eq!((p.vp - before.vp, p.keys, p.towns), (12, 2, 2));
    assert_eq!(p.workers, before.workers - 3 + 2 + 3);
    assert_eq!(s.pending(), None);
}

/// Towns that grow together count the tiles they already had.
#[test]
fn breeding_ground_joins_towns() {
    let mut s = wild(&[SWARMLINGS, GIANTS]);
    put(&mut s, 0, "E1", STRONGHOLD);
    put(&mut s, 0, "E2", SANCTUARY);
    paint(&mut s, "E3", BLUE);
    go(&mut s, Move::Build(hex("E3")));
    go(&mut s, Move::TakeTown(0));
    alone(&mut s);
    put(&mut s, 0, "E6", TRADING);
    put(&mut s, 0, "E7", TRADING);
    put(&mut s, 0, "E8", TEMPLE);
    go(&mut s, Move::Build(hex("D5")));
    assert_eq!(s.pending(), Some(Pending::Town { player: 0 }));
    go(&mut s, Move::TakeTown(0));
    put(&mut s, 0, "E4", TRADING);
    go(&mut s, land("E5"));
    // 7 + 7 + 2 + 1 = 17 power with two tiles: that is enough so far.
    assert_eq!((s.pending(), s.players()[0].towns), (None, 2));
    // 4 power more is needed for the next, then 1 less than one dwelling brings.
    let told = |s: &State| hexterra::ai::towns::of_player(s, 0);
    let x = told(&s);
    assert_eq!((x[4], x[5], x[11], x[13]), (17, 4, 0, 0), "{x:?}");
    put(&mut s, 0, "F3", TEMPLE);
    let x = told(&s);
    assert_eq!((x[4], x[5], x[11], x[13]), (19, 2, 0, 0), "{x:?}");
    let mut near = s;
    go(&mut near, up("D5", TRADING));
    let x = told(&near);
    assert_eq!((x[4], x[5], x[11]), (20, 1, 1), "{x:?}");
    put(&mut s, 0, "F4", TEMPLE);
    go(&mut s, up("D5", TRADING)); // 22 power
    assert_eq!(s.pending(), Some(Pending::Growth { player: 0 }));
    go(&mut s, Move::TakeTown(1));
    assert_eq!((s.pending(), s.players()[0].towns), (None, 3));
}

#[test]
fn coral_reef() {
    let mut s = wild(&[MERMAIDS, GIANTS]);
    put(&mut s, 0, "E3", STRONGHOLD);
    put(&mut s, 0, "E4", TRADING);
    put(&mut s, 0, "G1", DWELLING);
    put(&mut s, 1, "E5", DWELLING);
    // Only on a river, and right next to a building.
    assert!(can(&s, land("R~F1")) && !can(&s, land("R~C2")) && !can(&s, land("E2")));
    go(&mut s, land("R~F1"));
    // It joins the others into a town: 3 + 2 + 1 + 1.
    assert_eq!(s.pending(), Some(Pending::Town { player: 0 }));
    let p = &s.players()[0];
    assert_eq!((p.workers, p.network_size()), (27, 4));
    assert_eq!(s.land.iter().fold(0, |a, m| a | m), MAPS[0].land);
}

#[test]
fn illegal_moves_are_refused() {
    let mut s = start(&[WITCHES, GIANTS]);
    let before = s;
    assert!(s.try_apply(Move::DoubleTurn).is_err());
    assert!(s.try_apply(Move::Build(200)).is_err());
    assert_eq!(s, before);
}
