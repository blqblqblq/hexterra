//! Practice positions that a big network judges after reading ahead, to find out
//! whether that teaches a small one more than its judgement at first sight.
//! Only on the original map.

use super::arena::random_factions;
use super::big::{mixed, practice_points, ranked, remember, write_judged, Big, JUDGE, WELL};
use super::plan::{plans, Plan};
use super::search::{study_all, Settings};
use crate::*;
use std::path::Path;
use std::time::{Duration, Instant};

pub struct Deeper {
    /// Positions read per judgement.
    pub nodes: usize,
    /// Options followed in every position; twice as many in the first.
    pub width: usize,
    /// Games in one go, and how many times.
    pub games: usize,
    pub rounds: usize,
    /// One decision in so many is judged.
    pub sparse: usize,
    pub seed: u64,
}

/// Positions read ahead from at the same time.
const GROUP: usize = 1024;

/// `player` plays games, with what it likes best in one look, and `judge` says
/// what some of the positions are worth. Saved are, for the same positions:
/// `.deep`: the real result, then the judgement of `judge` at first sight, after
/// the best move, and after reading ahead (chances of winning are left 0);
/// `solo*.look` and `read*.look`: the same options, worth what it thinks at first
/// sight and after reading ahead. While there is a file `pause` it waits.
pub fn deeper(o: &Deeper, player: &Big, judge: &Big, dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let set = Settings { width: o.width, ..Settings::default() };
    let wait = || {
        while dir.join("pause").exists() {
            std::thread::sleep(Duration::from_secs(2));
        }
    };
    for round in 0..o.rounds {
        let start = Instant::now();
        let mut rng = Rng::new(o.seed.wrapping_mul(1_000_003).wrapping_add(round as u64));
        let mut games: Vec<(State, usize)> = (0..o.games)
            .map(|_| (State::new(&mixed(random_factions(&mut rng), &mut rng), &mut rng), 0))
            .collect();
        let starts: Vec<_> = games.iter().map(|g| (&g.0, 0)).collect();
        for (k, ends) in judge.further(&starts).into_iter().enumerate() {
            if rng.below(4) > 0 {
                games[k].0.start_with(&practice_points(ends, &mut rng));
            }
        }
        // Which game, whose view, and the position.
        let mut found: Vec<(usize, usize, State)> = vec![];
        let mut lists: Vec<Vec<Plan>> = vec![vec![]; o.games];
        while games.iter().any(|g| !g.0.is_over()) {
            wait();
            let share = o.games.div_ceil(8);
            std::thread::scope(|scope| {
                for (part, lists) in games.chunks_mut(share).zip(lists.chunks_mut(share)) {
                    scope.spawn(move || {
                        for ((s, last), list) in part.iter_mut().zip(lists) {
                            list.clear();
                            while !s.is_over() {
                                plans(s, list);
                                if list.len() > 1 {
                                    break;
                                }
                                *last = s.to_move();
                                *s = list[0].after;
                                list.clear();
                            }
                        }
                    });
                }
            });
            let open: Vec<usize> = (0..o.games).filter(|&k| !lists[k].is_empty()).collect();
            let asks: Vec<_> = open.iter().map(|&k| (&games[k].0, &lists[k][..])).collect();
            let said = player.look(&asks, 8);
            for (k, scores) in open.into_iter().zip(said) {
                let (s, last) = &mut games[k];
                if rng.below(o.sparse) == 0 {
                    found.push((k, *last, *s));
                }
                *last = s.to_move();
                *s = lists[k][ranked(&scores)[0]].after;
            }
        }
        let played = start.elapsed().as_secs_f32();
        let (mut deep, mut sight, mut read) = (vec![], vec![], vec![]);
        for part in found.chunks(GROUP) {
            wait();
            let now =
                judge.further(&part.iter().map(|(_, view, s)| (s, *view)).collect::<Vec<_>>());
            let states: Vec<State> = part.iter().map(|x| x.2).collect();
            let told = study_all(judge, &states, o.nodes, &set);
            for (((game, view, s), now), told) in part.iter().zip(now).zip(told) {
                let flags = WELL | if game % 10 == 0 { JUDGE } else { 0 };
                let further = |ends: [f32; 4]| -> [[f32; 2]; 4] {
                    std::array::from_fn(|q| [ends[q] - s.players()[q].vp as f32, 0.0])
                };
                let thoughts = [now.map(|x| [x, 0.0]), further(told.first), further(told.read)];
                write_judged(s, *view, &games[*game].0, &thoughts, flags, &mut deep);
                let mut list = vec![];
                plans(s, &mut list);
                let options: Vec<Plan> = told.options.iter().map(|x| list[x.0]).collect();
                let values = |f: fn(&(usize, f32, f32, f32)) -> f32| -> Vec<f32> {
                    told.options.iter().map(f).collect()
                };
                remember(s, &options, &values(|x| x.1), flags, &mut sight);
                remember(s, &options, &values(|x| x.2), flags, &mut read);
            }
        }
        for (name, kind, data) in
            [("solo", "deep", &deep), ("solo", "look", &sight), ("read", "look", &read)]
        {
            std::fs::write(dir.join(format!("{name}-{}-{round:04}.{kind}", o.seed)), data)?;
        }
        println!(
            "{round}: {} positions; played in {played:.0} s, all in {:.0} s",
            found.len(),
            start.elapsed().as_secs_f32()
        );
    }
    Ok(())
}
