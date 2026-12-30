//! Games of people, rebuilt from what their site says about them.

use hexterra::ai::human::*;

const GAME: &str = include_str!("games/people.txt");

fn record() -> Record {
    Record::parse(&GAME.lines().collect::<Vec<_>>()).expect("a map that fits")
}

/// A whole game comes out with the points that were written down.
#[test]
fn rebuilds_a_game() {
    let r = rebuild(&record(), 40).unwrap();
    assert!(r.stuck.is_none() && r.last.is_over() && r.gifts == 0, "{:?}", r.stuck);
    let points: Vec<i32> = r.last.players().iter().map(|p| p.vp as i32).collect();
    let close = points.iter().zip(record().totals()).all(|(a, b)| (a - b).abs() <= 1);
    assert!(close, "{points:?}, not {:?}", record().totals());
}

/// Practice can begin from any turn in it.
#[test]
fn gives_every_moment() {
    let r = rebuild(&record(), 40).unwrap();
    let file = std::env::temp_dir().join(format!("hexterra-people-{}.txt", std::process::id()));
    std::fs::write(&file, format!("{}{}\n", GAME, r.text)).unwrap();
    let human = Human::load(&file).unwrap();
    std::fs::remove_file(file).unwrap();
    assert_eq!((human.len(), human.turns(0)), (1, r.turns));
    let mut before = (0, 0);
    for turn in 0..r.turns {
        let (s, then) = human.moment(0, turn).unwrap();
        assert!(s.pending().is_none() && s.round >= before.0 && !then.is_empty());
        assert!(
            {
                let mut x = s;
                x.try_apply(then[0]).is_ok()
            },
            "turn {turn}"
        );
        before = (s.round, turn);
    }
    assert!(human.moment(0, r.turns).is_none());
}
