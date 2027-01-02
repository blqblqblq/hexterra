//! Replays the user's game of 26 December 2026 up to the two digging upgrades in
//! round 4, then lets bots finish it many times, with and without digging.
//! Also prints what each network expects there on instinct.
//!
//!     cargo run --release --example digging -- GAMES TEMPERATURE NETWORK...

use hexterra::ai::arena::random_factions;
use hexterra::ai::bot::*;
use hexterra::*;
use std::sync::Mutex;
fn find(s: &State, t: &str) -> Option<Move> {
    let mut l = MoveList::new();
    s.legal_moves(&mut l);
    // That file has the old names of the hexes.
    let r = l.iter().copied().find(|m| m.in_game(s.map(), true) == t);
    r
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let file = include_str!("../games/2026-12-26-digging.txt");
    let mut file = file.lines().filter(|l| !l.starts_with('#'));
    let seed = file.next().unwrap().strip_prefix("seed ").unwrap().parse().unwrap();
    let log: Vec<&str> = file.map(|l| l.splitn(3, ' ').nth(2).unwrap()).collect();
    let (games, temp): (usize, f32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut rng = Rng::new(seed);
    let f = random_factions(&mut rng);
    let mut s = State::new(&Config { factions: f, pass_order: false, ..Config::new(4) }, &mut rng);
    let (mut first, mut second) = (None, None);
    let mut digs = 0;
    for t in &log {
        let Some(m) = find(&s, t) else { panic!("cannot replay {t}") };
        if *t == "advance digging" && s.to_move() == 1 {
            digs += 1;
            if digs == 1 {
                first = Some(s)
            } else {
                second = Some(s)
            }
        }
        s.apply(m);
    }
    println!("replayed; final {:?} over {}", s.scores(), s.is_over());
    let (d, e6, th) =
        ("advance digging", "transform E6 to red and build", "upgrade E3 to trading house");
    let lines: Vec<(&str, State, Vec<&str>)> = vec![
        ("before 1st: bots choose", first.unwrap(), vec![]),
        ("before 1st: trading house (favourite)", first.unwrap(), vec![th]),
        ("before 1st: E6 now", first.unwrap(), vec![e6]),
        ("before 1st: dig, then bots choose", first.unwrap(), vec![d]),
        ("before 1st: dig, E6", first.unwrap(), vec![d, e6]),
        ("before 1st: dig, dig, E6 (as played)", first.unwrap(), vec![d, d, e6]),
        ("before 2nd: bots choose", second.unwrap(), vec![]),
        ("before 2nd: E6 now (favourite)", second.unwrap(), vec![e6]),
        ("before 2nd: dig, E6 (as played)", second.unwrap(), vec![d, e6]),
    ];
    for name in &a[3..] {
        let bot = Bot::parse(name).unwrap();
        println!("\n{name}, {games} games, temperature {temp}");
        let mind = bot.mind().expect("a network").0;
        let expects = |s: &State| {
            let [own, others, _] = mind.predict(s, 1);
            margin(s, 1) + own - others
        };
        let mut after = second.unwrap();
        after.apply(find(&after, d).unwrap());
        println!(
            "expected lead on instinct: {:.1} before the 1st upgrade, {:.1} before the 2nd, {:.1} after it",
            expects(&first.unwrap()), expects(&second.unwrap()), expects(&after)
        );
        for (what, start, force) in &lines {
            let all = Mutex::new(vec![]);
            std::thread::scope(|sc| {
                for th in 0..4u64 {
                    let (all, bot) = (&all, &bot);
                    sc.spawn(move || {
                        let mut t = Thinker::default();
                        let mut rng = Rng::new(1000 + th);
                        for _ in 0..games / 4 {
                            let (mut s, mut k, mut done) = (*start, 0, 0);
                            while !s.is_over() {
                                let me = s.to_move() == 1
                                    && s.phase == Phase::Actions
                                    && s.pending().is_none();
                                if me && k < force.len() && find(&s, "end turn").is_none() {
                                    let m = find(&s, force[k]);
                                    k += 1;
                                    if let Some(m) = m {
                                        s.apply(m);
                                        done += 1;
                                        continue;
                                    }
                                }
                                t.think(bot, &s, &mut rng);
                                let i = t.sample(&mut rng, temp, 0.0);
                                s = t.plans[i].after;
                            }
                            let v = s.scores();
                            let lead = margin(&s, 1) as f64;
                            let top = *v[..4].iter().max().unwrap();
                            let ties = v[..4].iter().filter(|&&x| x == top).count() as f64;
                            let win = if v[1] == top { 1.0 / ties } else { 0.0 };
                            all.lock().unwrap().push((lead, win, v[1] as f64, done as f64));
                        }
                    });
                }
            });
            let r = all.into_inner().unwrap();
            let n = r.len() as f64;
            let m = |f: &dyn Fn(&(f64, f64, f64, f64)) -> f64| r.iter().map(f).sum::<f64>() / n;
            let lead = m(&|x| x.0);
            let se = (m(&|x| (x.0 - lead).powi(2)) / n).sqrt();
            println!(
                "{what:40} lead {lead:6.2} +-{se:.2}  points {:6.1}  wins {:4.1}%  forced {:.2}/{}",
                m(&|x| x.2),
                100.0 * m(&|x| x.1),
                m(&|x| x.3),
                force.len()
            );
        }
    }
}
