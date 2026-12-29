//! How many lines of play each big network reads in a second per decision, over
//! positions from random moments of games: `pace NET.pt[,NET.pt] [POSITIONS]`.
use hexterra::ai::arena::{config, random_factions};
use hexterra::ai::bot::{Bot, Thinker};
use hexterra::ai::plan::plans;
use hexterra::ai::search::{study_as, Budget};

use hexterra::*;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let count = args.get(1).map_or(12, |n| n.parse().expect("a number"));
    let (mut rng, mut t, mut list) = (Rng::new(5), Thinker::default(), vec![]);
    // One position of each game, spread over its length.
    let mut asked: Vec<State> = vec![];
    while asked.len() < count {
        let factions = random_factions(&mut rng);
        let mut s = State::new(&config(factions), &mut rng);
        let stop = 20 + 180 * asked.len() / count;
        for _ in 0..stop {
            if !s.is_over() {
                s = t.choose(&Bot::Greedy, &s, &mut rng).after;
            }
        }
        while !s.is_over() && {
            plans(&s, &mut list);
            list.len() < 5
        } {
            s = t.choose(&Bot::Greedy, &s, &mut rng).after;
        }
        if !s.is_over() {
            asked.push(s);
        }
    }
    for name in args[0].split(',') {
        let bot = Bot::parse(name).expect("a network");
        let (mind, set) = bot.mind().unwrap();
        let read = |s: &State, ms: u64| {
            let start = Instant::now();
            let all = study_as(mind, s, Budget::Time(Duration::from_millis(ms), 1), set);
            (all.iter().map(|v| v.visits as f32).sum::<f32>(), start.elapsed().as_secs_f32())
        };
        read(&asked[0], 3000); // the first questions are slow
        for ms in [1000, 100] {
            let all: Vec<_> = asked.iter().map(|s| read(s, ms)).collect();
            let mut lines: Vec<f32> = all.iter().map(|x| x.0).collect();
            lines.sort_by(f32::total_cmp);
            let took = all.iter().map(|x| x.1).sum::<f32>() / all.len() as f32;
            println!("{name}, {ms} ms: {:.0} lines on average, middle {:.0}, from {:.0} to {:.0}; took {took:.2} s",
                lines.iter().sum::<f32>() / lines.len() as f32, lines[lines.len() / 2], lines[0], lines[lines.len() - 1]);
        }
    }
}
