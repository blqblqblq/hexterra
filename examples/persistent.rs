//! What a big network keeps when it goes on reading during a game, and how
//! deep it gets: `persistent NET.pt [SECONDS]`.
use hexterra::ai::arena::{config, random_factions};
use hexterra::ai::bot::{Bot, Thinker};
use hexterra::ai::plan::plans;
use hexterra::ai::search::{pick, Memory};
use hexterra::*;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let long: f32 = args.get(2).map_or(30.0, |x| x.parse().expect("a number"));
    let bot = Bot::parse(&args[1]).expect("a network");
    let Bot::Big(big, _, set) = &bot else { panic!("not a big network") };
    let (mut rng, mut t, mut list) = (Rng::new(5), Thinker::default(), vec![]);
    let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
    // On instinct to round 2.
    while s.round < 2 || s.pending().is_some() {
        s = t.choose(&bot, &s, &mut rng).after;
    }
    let mut m = Memory::new(big, &s, *set, true);
    let read = |m: &mut Memory, name: &str, seconds: f32| {
        let (start, before) = (Instant::now(), m.size());
        let more = m.read(big, || start.elapsed() < Duration::from_secs_f32(seconds));
        let (mean, most) = m.depth();
        println!(
            "{name}, {:.1} s: {} positions, {} of them new; {mean:.1} moves deep on average, {most} at most{}",
            start.elapsed().as_secs_f32(),
            m.size(),
            m.size() - before,
            if more { "" } else { "; full" }
        );
    };
    read(&mut m, "1 second", 1.0);
    read(&mut m, "3 seconds", 2.0);
    read(&mut m, "10 seconds", 7.0);
    read(&mut m, "a person thinks on", long);
    let third = args.get(3).map_or(2, |x| x.parse().expect("a number"));
    // The person plays the third favourite or another, then the bots their favourites.
    for rank in [third, 0, 0] {
        plans(&s, &mut list);
        let mut all = m.verdicts();
        let total: f32 = all.iter().map(|v| v.visits).sum();
        let best = pick(&all).plan;
        all.sort_by(|a, b| b.visits.total_cmp(&a.visits));
        let v = if rank == 0 {
            *all.iter().find(|v| v.plan == best).unwrap()
        } else {
            all[rank.min(all.len() - 1)]
        };
        s = list[v.plan].after;
        let start = Instant::now();
        m.follow(big, &s, false);
        println!(
            "number {} of {} played, which had {:.0}% of the lines; {} positions kept ({:.2} s)",
            rank + 1,
            all.len(),
            100.0 * v.visits / total,
            m.size(),
            start.elapsed().as_secs_f32()
        );
        read(&mut m, "  then", 1.0);
    }
}
