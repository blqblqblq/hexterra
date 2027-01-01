//! Other goals than the largest lead, uneven starting points, and matches with
//! several networks at a table.

use hexterra::ai::arena::{config, random_factions};
use hexterra::ai::big::{auction_points, practice_points};
use hexterra::ai::bot::{margin, Bot, Thinker};
use hexterra::ai::party::*;
use hexterra::ai::taste::Taste;
use hexterra::*;
use std::io::Read;

/// Answers every question with zeros.
struct Zeros;
impl Read for Zeros {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        b.fill(0);
        Ok(b.len())
    }
}

fn start(points: Vec<i16>) -> State {
    let mut rng = Rng::new(4);
    let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
    if !points.is_empty() {
        s.start_with(&points);
    }
    s
}

#[test]
fn players_start_with_other_points() {
    let vp = |s: &State| s.players().iter().map(|p| p.vp).collect::<Vec<_>>();
    assert_eq!(vp(&start(vec![])), [20; 4]);
    let s = start(vec![0, 35, 40, 7]);
    assert_eq!(vp(&s), [0, 35, 40, 7]);
    // Nothing else is different.
    let (a, b) = (start(vec![]), s);
    assert!((0..4).all(|i| a.players()[i].faction == b.players()[i].faction));
    assert_eq!(a.scoring, b.scoring);
}

/// Everyone would end with as many points.
#[test]
fn auctions_even_out() {
    assert_eq!(auction_points([120.0, 130.0, 110.0, 115.5]), [30, 20, 40, 35]);
    assert_eq!(auction_points([80.0, 130.0, 80.0, 80.0]), [40, 0, 40, 40]);
}

/// Practice games have more very low starts, but not many, and those are as fair.
#[test]
fn some_start_very_low() {
    let mut rng = Rng::new(2);
    let (mut five, mut ten, n) = (0, 0, 20_000);
    for _ in 0..n {
        let p = practice_points([120.0, 130.0, 110.0, 115.0], &mut rng);
        assert!(p.iter().all(|x| (0..=40).contains(x)));
        // As far apart as they should be, but for the two mistakes.
        assert!((p[2] - p[1] - 20).abs() <= 8 && (p[3] - p[0] - 5).abs() <= 8, "{p:?}");
        five += p.iter().any(|&x| x <= 5) as usize;
        ten += p.iter().any(|&x| x <= 10) as usize;
    }
    let share = |k: usize| 100.0 * k as f32 / n as f32;
    assert!((share(five) - 7.5).abs() < 1.0 && (share(ten) - 10.0).abs() < 1.0);
}

#[test]
fn goals_differ() {
    let s = start(vec![20, 30, 10, 0]);
    let none = [0.0; 4];
    let worth = |text: &str, win: f32| Taste::parse(text).unwrap().worth(&s, 0, none, win);
    assert!((worth("", 0.3) - margin(&s, 0)).abs() < 1e-4);
    assert!((worth("", 0.3) - (20.0 - 40.0 / 3.0)).abs() < 1e-4);
    // Only the strongest, everyone about equally, and in between.
    assert!((worth("strong=0.1", 0.0) + 10.0).abs() < 1e-3);
    assert!((worth("strong=100000", 0.0) - worth("", 0.0)).abs() < 1e-2);
    let e = |x: f32| (x / 10.0).exp();
    let theirs = (30.0 * e(30.0) + 10.0 * e(10.0)) / (e(30.0) + e(10.0) + e(0.0));
    assert!((worth("strong=10", 0.0) - (20.0 - theirs)).abs() < 1e-3);
    // The chance of winning, alone and as half of it.
    assert_eq!(worth("win=1", 0.25), 10.0);
    assert!((worth("win=0.5", 0.25) - (5.0 + 10.0 / 3.0)).abs() < 1e-4);
    // What still comes counts as well.
    let more = Taste::default().worth(&s, 0, [3.0, 0.0, 3.0, 0.0], 0.0);
    assert!((more - (worth("", 0.0) + 2.0)).abs() < 1e-4);
    // Only from a given round on.
    let late = Taste::parse("strong=10,win=0.5,town=2,from=4").unwrap();
    assert_eq!((late.at(3).strong, late.at(3).win, late.at(3).town), (0.0, 0.0, 2.0));
    assert_eq!((late.at(4).strong, late.at(4).win), (10.0, 0.5));
    for bad in ["from=7", "from=1.5", "win=2", "town", "town=-1", "speed=3", "area=x"] {
        assert!(Taste::parse(bad).is_err(), "{bad}");
    }
}

/// Towns count at once, the area only at the end.
#[test]
fn extra_points_for_towns_and_area() {
    let taste = Taste::parse("town=5,area=2").unwrap();
    assert!(taste.counts_differently() && !Taste::parse("win=1").unwrap().counts_differently());
    let (mut towns, mut t) = (0, Thinker::default());
    for seed in 0..12 {
        let mut rng = Rng::new(seed);
        let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
        while !s.is_over() {
            for (q, p) in s.players().iter().enumerate() {
                assert_eq!(taste.points(&s, q), p.vp as f32 + 5.0 * p.towns as f32);
            }
            s = t.choose(&Bot::Greedy, &s, &mut rng).after;
        }
        for (q, p) in s.players().iter().enumerate() {
            let extra = 5 * p.towns as u32 + 2 * p.network_size();
            assert_eq!(taste.points(&s, q), p.vp as f32 + extra as f32);
            towns += p.towns;
        }
    }
    assert!(towns > 0);
}

/// In the four games of a setup everyone has every seat equally often.
#[test]
fn seats_even_out() {
    for guests in 1..=7 {
        for setup in 0..50 {
            let games: Vec<[u8; 4]> =
                (0..4).map(|k| seating(guests, setup, k, &mut Rng::new(setup as u64))).collect();
            let mut all = games[0].to_vec();
            all.sort();
            all.dedup();
            assert_eq!(all.len(), guests.min(4));
            for who in all {
                let times = |i: usize| games.iter().filter(|g| g[i] == who).count();
                assert!((0..4).all(|i| times(i) == times(0)), "{games:?}");
            }
        }
    }
}

#[test]
fn parties_are_played() {
    let guest = |look: usize, taste: &str| Guest { look, taste: Taste::parse(taste).unwrap() };
    let guests =
        vec![guest(1, ""), guest(3, "strong=10"), guest(4, "town=4,win=0.5"), guest(2, "")];
    let o =
        Party { guests, setups: 5, seed: 3, threads: 2, tables: 7, boards: false, auction: false };
    let all = party(&o, &mut std::io::sink(), &mut Zeros).unwrap();
    assert_eq!(all.len(), 20);
    for setup in 0..5 {
        let same: Vec<_> = all.iter().filter(|x| x.setup == setup).collect();
        assert_eq!(same.len(), 4);
        assert!(same.iter().all(|x| x.factions == same[0].factions));
        assert!(same.iter().all(|x| x.points.iter().all(|&p| p > 0)));
    }
    assert!(all.iter().all(|x| x.starts == [20; 4]));
    // Which seat a network has does not matter if all answer and choose alike.
    let guests = vec![guest(1, ""); 4];
    let all =
        party(&Party { guests, auction: true, ..o }, &mut std::io::sink(), &mut Zeros).unwrap();
    for x in &all {
        let same = all.iter().find(|y| y.setup == x.setup).unwrap();
        assert_eq!(x.points, same.points);
        assert_eq!(x.starts, [40; 4], "all seats seem equally good to them");
    }
}
