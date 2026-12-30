//! Rebuilds human games, see `src/ai/human.rs`:
//!
//!     human GAMES.txt OUT.txt [--width N] [--threads N] [--most N]
//!     human check OUT.txt
//!
//! Skips the games that OUT.txt has already, so it can be stopped at any time.
use hexterra::ai::human::*;
use hexterra::{Rng, State};
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

/// What became of all games so far.
#[derive(Default)]
struct Sum {
    games: usize,
    skipped: usize,
    ended: usize,
    turns: usize,
    gifts: usize,
    /// Games by how much goods were given, and the points that are off.
    clean: usize,
    off: usize,
}

/// Goes through all moments of some games.
fn check(path: &str) {
    let human = Human::load(Path::new(path)).expect("the file with rebuilt games");
    let mut rng = Rng::new(1);
    let (begin, mut rounds, mut bad) = (Instant::now(), [0; 7], 0);
    const TRIES: usize = 20_000;
    for _ in 0..TRIES {
        let game = rng.below(human.len());
        match human.moment(game, rng.below(human.turns(game))) {
            Some((s, then)) if !then.is_empty() => rounds[s.round as usize] += 1,
            _ => bad += 1,
        }
    }
    let each = begin.elapsed().as_secs_f32() * 1e6 / TRIES as f32;
    let turns: usize = (0..human.len()).map(|k| human.turns(k)).sum();
    println!("{} games, {turns} moments; {each:.0} microseconds for one", human.len());
    println!("of {TRIES}: per round {:?}, {bad} without a move", &rounds[1..]);
    println!("{} bytes per position", std::mem::size_of::<State>());
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut number = |name: &str, or: usize| match args.iter().position(|a| a == name) {
        Some(k) => args.drain(k..k + 2).nth(1).unwrap().parse().expect("a number"),
        None => or,
    };
    let (width, threads, most) =
        (number("--width", 40), number("--threads", 6), number("--most", usize::MAX));
    if args[0] == "check" {
        return check(&args[1]);
    }
    let text = std::fs::read_to_string(&args[0]).expect("the file with games");
    let had = std::fs::read_to_string(&args[1]).unwrap_or_default();
    let had: HashSet<&str> = had.lines().filter(|l| l.starts_with("g ")).collect();
    let lines: Vec<&str> = text.lines().collect();
    let games: Vec<&[&str]> = lines.chunks(5).filter(|g| !had.contains(g[0])).take(most).collect();
    println!("{} games, {} done before", games.len(), had.len());
    let file = std::fs::OpenOptions::new().create(true).append(true).open(&args[1]).unwrap();
    let (next, all, begin) =
        (AtomicUsize::new(0), Mutex::new((file, Sum::default())), Instant::now());
    let work = || {
        while let Some(g) = games.get(next.fetch_add(1, Ordering::Relaxed)) {
            let found = Record::parse(g).and_then(|r| Some((r.totals(), rebuild(&r, width)?)));
            let (file, sum) = &mut *all.lock().unwrap();
            let Some((_, r)) = found else {
                sum.skipped += 1;
                continue;
            };
            file.write_all(format!("{}\n{}\n", g.join("\n"), r.text).as_bytes()).unwrap();
            sum.games += 1;
            sum.ended += r.last.is_over() as usize;
            sum.turns += r.turns;
            sum.gifts += r.gifts;
            sum.clean += (r.gifts == 0) as usize;
            sum.off += r.off.iter().map(|x| x.unsigned_abs() as usize).sum::<usize>();
            if (sum.games + sum.skipped).is_multiple_of(5000) {
                say(sum, begin);
            }
        }
    };
    std::thread::scope(|s| (0..threads).for_each(|_| drop(s.spawn(work))));
    say(&all.lock().unwrap().1, begin);
}

fn say(x: &Sum, begin: Instant) {
    let mean = |k: usize| k as f32 / x.games.max(1) as f32;
    println!(
        "{:.1} minutes: {} games, {} skipped; {:.0}% to the end, {:.1} turns, {:.2} times goods given, {:.0}% never, points off {:.2} per player",
        begin.elapsed().as_secs_f32() / 60.0, x.games, x.skipped, 100.0 * mean(x.ended), mean(x.turns), mean(x.gifts), 100.0 * mean(x.clean), mean(x.off) / 4.0
    );
}
