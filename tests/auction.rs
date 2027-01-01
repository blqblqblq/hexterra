//! The auction before a game: bids, its end, and what comes out of it.

use hexterra::ai::arena::{config, random_factions};
use hexterra::ai::big::auction_points;
use hexterra::auction::*;
use hexterra::data::*;
use hexterra::*;

const FOUR: [u8; 4] = [0, 4, 7, 12];

fn bids(a: &mut Auction, all: &[(usize, usize, i16)]) {
    for &(player, offer, points) in all {
        assert_eq!(a.turn(), Some(player));
        assert!(a.bid(offer, points), "{player} bids {points} on {offer}");
    }
}

#[test]
fn outbidding() {
    let mut a = Auction::new(FOUR.to_vec());
    assert!(!a.bid(0, 41) && !a.bid(0, -1) && !a.bid(4, 40));
    bids(&mut a, &[(0, 2, 40), (1, 2, 35)]);
    // Player 0 waits for their turn, after those who have not bid yet.
    assert_eq!((a.turn(), a.offer_of(0), a.offer_of(1)), (Some(2), None, Some(2)));
    // Every bid on the same offer is lower, by as much as one likes.
    assert_eq!((a.most(2), a.most(0)), (Some(34), Some(40)));
    assert!(!a.bid(2, 35));
    bids(&mut a, &[(2, 2, 20), (3, 0, 40)]);
    // Player 3 has an offer, so both who were outbid go on, in turn.
    bids(&mut a, &[(0, 0, 39), (1, 1, 40)]);
    assert_eq!(a.points(), None);
    bids(&mut a, &[(3, 3, 12)]);
    // Everyone has one: that is the end, and nobody can bid any more.
    assert_eq!((a.turn(), a.points()), (None, Some([39, 40, 20, 12])));
    assert!((0..4).all(|k| a.most(k).is_none() && !a.bid(k, 0)));
    assert_eq!([0, 1, 2, 3].map(|p| a.offer_of(p).unwrap()), [0, 1, 2, 3]);
    assert_eq!(a.bids().len(), 7);
}

#[test]
fn nobody_goes_below_zero() {
    let mut a = Auction::new(FOUR.to_vec());
    bids(&mut a, &[(0, 1, 0)]);
    assert_eq!(a.most(1), None);
    assert!(!a.bid(1, 0) && !a.bid(1, -1));
    // However good it is, a bot takes another one.
    assert_eq!(a.choice([0.0, 500.0, 1.0, 0.0]), Some((2, 40)));
}

#[test]
fn players_pick() {
    let mut a = Auction::new(vec![]);
    for (player, f) in [(0, 3), (1, 12), (2, 0)] {
        assert!(a.picking() && a.turn() == Some(player) && a.most(0).is_none());
        assert!(!a.bid(0, 40) && a.pick(f));
    }
    // Not one of the same colour as another, nor one that does not exist.
    let same = (0..FACTION_COUNT as u8).filter(|&f| !a.clone().pick(f)).count();
    assert!(same == 6 && !a.pick(FACTION_COUNT as u8));
    assert!(a.pick(9) && !a.picking() && !a.pick(4));
    assert_eq!((a.factions(), a.turn()), (&[3, 12, 0, 9][..], Some(0)));
}

#[test]
fn one_neighbouring_pair() {
    let mut rng = Rng::new(5);
    let mut seen = [0; FACTION_COUNT];
    for _ in 0..500 {
        let all = Dealt::OnePair.factions(&mut rng);
        let mut colors: Vec<u8> = all.iter().map(|&f| FACTIONS[f as usize].color).collect();
        colors.sort();
        let near = |k: usize| (colors[(k + 1) % 4] + 7 - colors[k]) % 7 == 1;
        assert_eq!((0..4).filter(|&k| near(k)).count(), 1, "{colors:?}");
        all.iter().for_each(|&f| seen[f as usize] += 1);
    }
    assert!(seen.iter().all(|&n| n > 80), "{seen:?}");
    // Without that rule there are often more.
    assert!((0..50).any(|_| neighbours(&Dealt::Random.factions(&mut rng)) > 1));
    assert!(Dealt::Picked.factions(&mut rng).is_empty());
    assert!(Dealt::ALL.iter().all(|d| Dealt::find(d.key()) == Some(*d)));
}

/// Bots that think the same end about equally well off, as in the auctions of
/// practice games, and always end, also when one offer is worth far more than 40
/// points more.
#[test]
fn bots_always_end() {
    let mut rng = Rng::new(7);
    for game in 0..2000 {
        let spread = [1, 10, 30, 120][game % 4];
        let ends: [f32; 4] = std::array::from_fn(|_| 90.0 + rng.below(10 * spread) as f32 / 10.0);
        let mut a = Auction::new(random_factions(&mut rng));
        while a.turn().is_some() {
            let (offer, points) = a.choice(ends).unwrap();
            assert!(a.bid(offer, points) && a.bids().len() <= 4 * 41);
        }
        let points = a.points().unwrap();
        assert!(points.iter().all(|p| (0..=MOST).contains(p)));
        let fair = auction_points(ends);
        assert!((0..4).all(|k| (points[k] - fair[k]).abs() <= 2), "{ends:?} {points:?} {fair:?}");
    }
    // With exactly the same everywhere nobody needs to outbid anyone.
    let mut a = Auction::new(FOUR.to_vec());
    while let Some((offer, points)) = a.choice([100.0; 4]) {
        a.bid(offer, points);
    }
    assert_eq!((a.bids().len(), a.points()), (4, Some([40; 4])));
}

/// What is worth over 40 points more than the worst is taken for 0 at once, the
/// best of those first; at 40 or less the bids go down one by one.
#[test]
fn bots_jump_to_zero() {
    let ends = [90.0, 131.0, 140.0, 120.0];
    let mut a = Auction::new(FOUR.to_vec());
    bids(&mut a, &[(0, 2, 35)]);
    assert_eq!(a.choice(ends), Some((2, 0)));
    bids(&mut a, &[(1, 2, 0)]);
    assert_eq!(a.choice(ends), Some((1, 0)));
    bids(&mut a, &[(2, 1, 0)]);
    assert_eq!(a.choice(ends), Some((3, 40)));
    let b = Auction::new(FOUR.to_vec());
    assert_eq!(b.choice([90.0, 130.0, 100.0, 100.0]), Some((1, 40)));
}

/// Players who bid anything that is allowed.
#[test]
fn any_auction_ends() {
    let mut rng = Rng::new(8);
    for _ in 0..500 {
        let mut a = Auction::new(FOUR.to_vec());
        while let Some(player) = a.turn() {
            assert!(a.offer_of(player).is_none());
            let offer = rng.below(4);
            if let Some(most) = a.most(offer) {
                assert!(a.bid(offer, most - rng.below(most as usize + 1) as i16));
            }
        }
        let mut seats = [0, 1, 2, 3].map(|p| a.offer_of(p).unwrap());
        seats.sort();
        assert_eq!(seats, [0, 1, 2, 3]);
    }
}

/// How much power still fits in the bowls.
fn room_of(p: &Player) -> u8 {
    2 * p.bowls[0] + p.bowls[1]
}

/// A whole game that someone starts with 0 points: nobody pays points they don't
/// have for power, but the first power is free.
#[test]
fn power_with_zero_points() {
    let (mut free, mut less) = (0, 0);
    for seed in 0..600 {
        let mut rng = Rng::new(seed);
        let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
        s.start_with(&[0, 0, 40, 3]);
        let mut moves = MoveList::new();
        while !s.is_over() {
            s.legal_moves(&mut moves);
            let mut m = moves[rng.below(moves.len())];
            if let Some(Pending::Leech { player, amount, .. }) = s.pending() {
                let i = player as usize;
                let (vp, gain) = (s.players()[i].vp, s.leech_gain(i, amount));
                let room = room_of(&s.players()[i]);
                assert!(moves.contains(&Move::Leech(true)) && moves.contains(&Move::Leech(false)));
                assert!(gain >= 1 && gain as i16 - 1 <= vp);
                assert_eq!(gain, amount.min(room).min(vp as u8 + 1));
                m = Move::Leech(rng.below(4) > 0);
                let (mut yes, mut no) = (s, s);
                yes.apply(Move::Leech(true));
                no.apply(Move::Leech(false));
                let after = |s: &State| (s.players()[i].vp, room_of(&s.players()[i]));
                if !yes.is_over() && yes.round == s.round {
                    assert_eq!(after(&yes), (vp - (gain as i16 - 1), room - gain));
                    assert_eq!(after(&no), (vp, room));
                }
                free += (vp == 0) as usize;
                less += (gain < amount.min(room)) as usize;
            }
            s.apply(m);
            assert!(s.players().iter().all(|p| p.vp >= 0));
        }
    }
    assert!(free > 20 && less > 20, "{free} {less}");
}
