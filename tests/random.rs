//! Random full games, checking after every move that nothing impossible
//! happened. Each player count is its own test, so they run in parallel.

use hexterra::board::*;
use hexterra::data::*;
use hexterra::*;
use std::collections::HashSet;

fn check(s: &State) {
    let mut seen = 0;
    for p in s.players().iter().filter(|p| p.faction != NONE) {
        let d = p.def();
        assert_eq!(p.all & seen, 0, "two players on one hex");
        seen |= p.all;
        assert_eq!(p.all & !s.land[d.color as usize], 0, "structure off home terrain");
        for part in [p.trading, p.temples, p.big_mask(), p.towned] {
            assert_eq!(part & !p.all, 0);
        }
        assert_eq!(p.trading & p.temples | (p.trading | p.temples) & p.big_mask(), 0);
        assert!(p.dwellings().count_ones() <= MAX_DWELLINGS);
        assert!(p.trading.count_ones() <= MAX_TRADING);
        assert!(p.temples.count_ones() <= MAX_TEMPLES);
        assert!(p.priests + p.priests_out <= MAX_PRIESTS);
        assert!(p.bowls.iter().sum::<u8>() <= 12);
        assert!(p.workers < 200 && p.coins < 1000, "resource underflow");
        assert!(p.vp >= 0);
        assert!(p.ship <= d.max_ship && p.dig <= d.max_dig);
        assert!(p.cults.iter().filter(|&&c| c == 10).count() <= p.keys as usize);
    }
    assert_eq!(seen, s.occupied);
    assert_eq!(s.land.iter().map(|m| m.count_ones()).sum::<u32>(), 77);
    assert_eq!(s.land.iter().fold(0, |a, m| a | m), LAND);
    for c in 0..4 {
        assert!(s.players().iter().filter(|p| p.cults[c] == 10).count() <= 1);
        let out: u8 = s.cult_spaces.iter().map(|x| x[0] + x[1]).sum();
        assert_eq!(out, s.players().iter().map(|p| p.priests_out).sum::<u8>());
        assert!(s.cult_spaces[c][0] <= 1 && s.cult_spaces[c][1] <= 3);
    }
    let towns: u8 = s.players().iter().map(|p| p.keys).sum();
    assert_eq!(towns, 2 * 5 - s.towns_left.iter().sum::<u8>());
    let favors: u32 = s.players().iter().map(|p| p.favors.count_ones()).sum();
    assert_eq!(favors, 28 - s.favors_left.iter().sum::<u8>() as u32);
    let held = s.players().iter().filter(|p| p.bonus != NONE).count();
    assert_eq!(held as u32 + s.bonus_free.count_ones(), s.players().len() as u32 + 3);
}

/// Largest network, by a pairwise search that shares no code with the engine.
fn slow_network(p: &Player) -> u32 {
    let hexes: Vec<u8> = Bits(p.all).collect();
    let steps = |from: u8, through: Mask, limit: usize| {
        let mut m: Mask = 1 << from;
        for _ in 0..limit {
            m |= Bits(m & (through | 1 << from)).fold(0, |a, h| a | ADJ[h as usize]);
        }
        m
    };
    let linked = |a: u8, b: u8| {
        let near = match p.faction {
            DWARVES => steps(a, ALL, 2),
            FAKIRS => steps(a, ALL, 2 + p.has_stronghold() as usize),
            _ => steps(a, RIVER, 1 + p.ship as usize),
        };
        let bridge = p.bridges[..p.bridge_count as usize]
            .iter()
            .any(|&x| BRIDGES[x as usize] == (a.min(b), a.max(b)));
        near >> b & 1 == 1 || bridge
    };
    let mut group: Vec<usize> = (0..hexes.len()).collect();
    for i in 0..hexes.len() {
        for j in 0..i {
            if linked(hexes[i], hexes[j]) {
                let (a, b) = (group[i], group[j]);
                group.iter_mut().filter(|g| **g == a).for_each(|g| *g = b);
            }
        }
    }
    (0..hexes.len()).map(|g| group.iter().filter(|&&x| x == g).count()).max().unwrap() as u32
}

/// Random, but reluctant to pass, convert or stop so that games fill up.
fn pick(rng: &mut Rng, moves: &[Move]) -> Move {
    let mut m = moves[rng.below(moves.len())];
    for _ in 0..12 {
        let dull = matches!(m, Move::Pass(_) | Move::Convert(_) | Move::Burn | Move::Stop)
            || matches!(m, Move::Transform { build: false, .. });
        if !dull {
            break;
        }
        m = moves[rng.below(moves.len())];
    }
    m
}

fn run(players: usize, games: u64) {
    let mut rng = Rng::new(players as u64);
    let mut buf = MoveList::new();
    let mut kinds = HashSet::new();
    let mut factions = HashSet::new();
    for g in 0..games {
        let mut cfg = Config::new(players);
        cfg.pass_order = g % 2 == 0;
        cfg.convert_after_action = g % 3 != 0;
        let mut s = State::new(&cfg, &mut rng);
        while !s.is_over() {
            s.legal_moves(&mut buf);
            assert!(!buf.is_empty(), "stuck in {:?} {:?}", s.phase, s.pending());
            if g % 16 == 0 {
                let unique: HashSet<_> = buf.iter().collect();
                assert_eq!(unique.len(), buf.len(), "duplicate moves");
            }
            // Every legal move must be playable, not only the chosen one.
            if g % 64 == 0 {
                for &m in buf.iter() {
                    let mut t = s;
                    t.apply(m);
                    assert_ne!(t, s, "{m} changed nothing");
                    check(&t);
                }
            }
            let m = pick(&mut rng, &buf);
            kinds.insert(std::mem::discriminant(&m));
            s.apply(m);
            check(&s);
        }
        for (p, f) in s.players().iter().zip(s.final_scores()) {
            factions.insert(p.faction);
            assert_eq!(f.network_size, slow_network(p), "{}", p.def().name);
        }
    }
    assert_eq!(factions.len(), 14);
    println!("{players} players: {} kinds of move seen", kinds.len());
    assert!(kinds.len() >= 32, "only {} kinds of move seen", kinds.len());
}

#[test]
fn two_players() {
    run(2, 15000);
}
#[test]
fn three_players() {
    run(3, 10000);
}
#[test]
fn four_players() {
    run(4, 8000);
}
#[test]
fn five_players() {
    run(5, 6000);
}

#[test]
fn same_seed_same_game() {
    let game = |seed| {
        let mut rng = Rng::new(seed);
        let mut s = State::new(&Config::new(4), &mut rng);
        s.playout(&mut rng, &mut MoveList::new());
        s
    };
    assert_eq!(game(7), game(7));
    assert_ne!(game(7), game(8));
}

/// The income shown to players in advance is what they really receive.
#[test]
fn next_income_comes_true() {
    let mut buf = MoveList::new();
    let (mut rounds, mut cults) = (0, 0);
    for seed in 0..400 {
        let mut rng = Rng::new(seed);
        let mut s = State::new(&Config::new(4), &mut rng);
        while !s.is_over() {
            s.legal_moves(&mut buf);
            let m = buf[rng.below(buf.len())];
            let before = s;
            s.apply(m);
            // Straight from the last pass, or the last card, into a new round.
            if s.round == before.round || before.phase == Phase::CultSpades {
                continue;
            }
            for i in 0..4 {
                let (p, q) = (&before.players()[i], &s.players()[i]);
                let next = before.next_income(i).unwrap();
                if !next.card_known {
                    assert_eq!(i, before.to_move());
                    continue;
                }
                let (r, c) = (next.regular, next.cult);
                assert_eq!(q.coins, p.coins + (r.coins + c.coins) as u16);
                assert_eq!(q.workers, p.workers + r.workers + c.workers);
                let supply = MAX_PRIESTS - p.priests_out;
                assert_eq!(q.priests, (p.priests + r.priests + c.priests).min(supply));
                let room = |p: &Player| 2 * p.bowls[0] + p.bowls[1];
                assert_eq!(room(q), room(p).saturating_sub(r.power + c.power));
                rounds += 1;
                cults += (c.coins + c.workers + c.priests + c.power > 0) as u32;
            }
        }
        assert!((0..4).all(|i| s.next_income(i).is_none()));
    }
    assert!(rounds > 1000 && cults > 50, "{rounds} {cults}");
}
