//! How surprised networks are by the best move: what they expect of the lead
//! after it, minus what they expected before. In bot games, played by each
//! network on instinct, and in saved games of the board.
//!
//!     cargo run --release --example jumps -- GAMES NETWORK.pt[,NETWORK.pt] [SAVED.json...]

use hexterra::ai::arena::{config, random_factions};
use hexterra::ai::big::Big;
use hexterra::ai::bot::margin;
use hexterra::ai::plan::{Plan, plans};
use hexterra::*;

/// The jump, and the best plan.
fn jump(net: &Big, s: &State, list: &[Plan]) -> (f32, usize) {
    let seat = s.to_move();
    let mut asks = vec![(s, seat)];
    asks.extend(list.iter().map(|p| (&p.after, seat)));
    let lead = |s: &State, x: &[f32; 4]| {
        margin(s, seat) + x[seat] - (x.iter().sum::<f32>() - x[seat]) / 3.0
    };
    let said = net.further(&asks);
    let v: Vec<f32> = asks.iter().zip(&said).map(|(a, x)| lead(a.0, x)).collect();
    let best = (1..v.len()).max_by(|&a, &b| v[a].total_cmp(&v[b])).unwrap();
    (v[best] - v[0], best - 1)
}

fn show(name: &str, mut x: Vec<f32>) {
    x.sort_by(f32::total_cmp);
    let n = x.len() as f32;
    let mean = x.iter().sum::<f32>() / n;
    let spread = (x.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n).sqrt();
    let over = |t: f32| 100.0 * x.iter().filter(|&&v| v > t).count() as f32 / n;
    println!(
        "{name}: {n} decisions, jump {mean:+.2} on average, spread {spread:.2}, over 3 points {:.1}%, over 5 {:.1}%, largest {:.1}",
        over(3.0),
        over(5.0),
        x.last().unwrap()
    );
}

/// The positions of a saved game in which someone decides, and what was played.
fn saved(text: &str) -> Option<(usize, Vec<(State, String)>)> {
    let number = |text: &str, key: &str| -> Option<usize> {
        let rest = &text[text.find(&format!("\"{key}\":"))? + key.len() + 3..];
        rest[..rest.find(|c: char| !c.is_ascii_digit())?].parse().ok()
    };
    let (seed, human) = (number(text, "seed")? as u64, number(text, "human")?);
    let log = &text[text.find("\"log\":[")? + 7..];
    let log: Vec<&str> = log[..log.find("\"]]")?].split("\"],").collect();
    let log: Vec<&str> = log.iter().filter_map(|l| Some(l.split_once(",\"")?.1)).collect();
    let steps = text[text.find("\"steps\":[")?..].split("\"from\":").skip(1);
    let steps: Vec<(usize, usize)> = steps
        .filter_map(|s| Some((number(&format!("\"a\":{s}"), "a")?, number(s, "to")?)))
        .collect();
    let pass_order = text.contains("\"passOrder\":true");
    let old = !text.contains(HEX_NAMES);
    'way: for (loose_spades, choose) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut rng = Rng::new(seed);
        let factions = if choose { vec![] } else { random_factions(&mut rng) };
        let cfg = Config { factions, pass_order, loose_spades, ..Config::new(4) };
        let mut s = State::new(&cfg, &mut rng);
        let mut all = vec![];
        for &(from, to) in steps.iter().filter(|s| s.0 < s.1) {
            let Some(moves) = log.get(from..to) else { continue 'way };
            all.push((s, moves.join(", ")));
            for played in moves {
                let mut legal = MoveList::new();
                s.legal_moves(&mut legal);
                let Some(&m) = legal.iter().find(|m| m.in_game(s.map(), old) == **played) else {
                    continue 'way;
                };
                s.apply(m);
            }
        }
        return Some((human, all));
    }
    None
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let games: u64 = a[1].parse().unwrap();
    let names: Vec<&str> = a[2].split(',').collect();
    let nets: Vec<Big> = names.iter().map(|n| Big::start(n, None).unwrap()).collect();
    let mut list = vec![];
    for (who, player) in names.iter().zip(&nets) {
        let mut jumps = vec![vec![]; nets.len()];
        for k in 0..games {
            let mut rng = Rng::new(9000 + k);
            let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
            while !s.is_over() {
                plans(&s, &mut list);
                let mut k = 0;
                if list.len() > 1 {
                    for (net, to) in nets.iter().zip(&mut jumps) {
                        let (x, best) = jump(net, &s, &list);
                        to.push(x);
                        if std::ptr::eq(net, player) {
                            k = best;
                        }
                    }
                }
                s = list[k].after;
            }
        }
        for (name, x) in names.iter().zip(jumps) {
            if !x.is_empty() {
                show(&format!("games of {who}, judged by {name}"), x);
            }
        }
    }
    for file in &a[3..] {
        let (human, all) = saved(&std::fs::read_to_string(file).unwrap()).expect("a saved game");
        println!("== {file}: {} steps, the person in seat {human}", all.len());
        for (name, net) in names.iter().zip(&nets) {
            let (mut own, mut others, mut large) = (vec![], vec![], vec![]);
            // A person can take several steps for one decision; networks only
            // know positions between decisions.
            let mut start: Option<State> = None;
            for (s, played) in &all {
                if let Some(from) = &start {
                    plans(from, &mut list);
                    if from != s && !list.iter().any(|p| p.after == *s) && from.to_move() == s.to_move() {
                        continue;
                    }
                }
                start = Some(*s);
                plans(s, &mut list);
                if list.len() < 2 {
                    continue;
                }
                let (x, best) = jump(net, s, &list);
                let to = if s.to_move() == human { &mut own } else { &mut others };
                to.push(x);
                let moves: Vec<String> =
                    list[best].moves().iter().map(|m| m.to_string()).collect();
                large.push((x, s.round, s.to_move(), moves.join(", "), played));
            }
            show(&format!("{name}, the person's turns"), own);
            show(&format!("{name}, the others'"), others);
            large.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (x, round, seat, best, played) in large.iter().take(5) {
                println!("  {x:+.1} round {round} seat {seat}: {best} | played: {played}");
            }
        }
    }
}
