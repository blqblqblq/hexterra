//! Trains computer players and lets them compete.

use hexterra::ai::net::{Net, Shape};
use hexterra::ai::{arena, bot::Bot, dataset, train};
use hexterra::board::find_map;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const USAGE: &str = "\
ai train [options]          learn by self-play
  --out DIR                 where networks go (default nets)
  --minutes N               how long to train (default 60)
  --from FILE               continue from a saved network
  --size 1024x64            sizes of the middle layers (default 256x32, or as in
                            --from; larger than that enlarges the network)
  --search N                also learn from looking into N positions, for one
                            in four decisions (default 0: no search)
  --every K                 the same for one in K decisions
  --set win=0.7             play these games with other settings, see below;
                            can be repeated
  --rate X                  first learning rate, falls to a tenth (default 0.001)
  --against BOT             measure progress against this bot; can be repeated
                            (default: the network from --from, or else greedy)
ai collect FILE [options]   save positions from self-play, to compare networks on
  --from, --search, --every, --set, --minutes  as above
ai fit FILE [options]       train new networks on such a file; one game in 20 is
                            kept apart to judge them by
  --size 512x32             can be repeated (default 256x32; also 512 and
                            1024 wide)
  --from FILE               start from this network, enlarged to each size
  --epochs N                times every position is used (default 10)
  --out, --rate             as above
  --against FILE            also judge this network; can be repeated
ai match A B [options]      four-player games, two seats each; --map NAME for
                            another map than the original
  --setups N                each is played six times (default 200)
A and B: `random`, `greedy` or a network file: SMALL.net, BIG.pt or
BIG.pt+SMALL.net, where the small one makes the shortlists. `FILE@200` lets the network
read ahead, looking into 200 positions per decision; `FILE@50ms` gives it that
much time on one thread. Search settings can follow the number, as in
`FILE@200,explore=3,width=8,temperature=2`. With `win=0.7`, or `FILE,win=0.7`
without reading ahead, a bot plays 70% for its chance of winning and 30% for its
lead in points.
All: --threads N (default: all but two), --seed N";

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}\n\n{USAGE}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut take = |name: &str| -> Result<Option<String>, String> {
        let Some(k) = args.iter().position(|a| a == name) else { return Ok(None) };
        if k + 1 == args.len() {
            return Err(format!("{name} needs a value"));
        }
        let v = args.remove(k + 1);
        args.remove(k);
        Ok(Some(v))
    };
    let number = |v: Option<String>, default: u64| match v {
        Some(v) => v.parse::<u64>().map_err(|_| format!("not a number: {v}")),
        None => Ok(default),
    };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let threads = number(take("--threads")?, cores.saturating_sub(2) as u64)?.max(1) as usize;
    let seed = number(take("--seed")?, 1)?;
    let minutes = number(take("--minutes")?, 60)?.max(1);
    if let Some(name) = take("--map")? {
        let map = find_map(&name).ok_or(format!("unknown map: {name}"))?;
        arena::MAP.store(map, std::sync::atomic::Ordering::Relaxed);
    }
    let setups = number(take("--setups")?, 200)?.max(2) as usize;
    let out = PathBuf::from(take("--out")?.unwrap_or("nets".into()));
    let from = take("--from")?;
    let search = number(take("--search")?, 0)? as usize;
    let mut play = train::Play::new(search);
    play.every = number(take("--every")?, play.every as u64)?.max(1) as usize;
    while let Some(change) = take("--set")? {
        play.set.change(&change)?;
    }
    let rate = take("--rate")?.unwrap_or("0.001".into());
    let mut against = vec![];
    while let Some(name) = take("--against")? {
        against.push((name.clone(), Bot::parse(&name)?));
    }
    let mut shapes: Vec<Shape> = vec![];
    while let Some(size) = take("--size")? {
        shapes.push(size.parse()?);
    }
    let epochs = number(take("--epochs")?, 10)?.max(1) as usize;
    let rate = rate.parse().ok().filter(|r| (1e-7..0.1).contains(r));
    let rate = rate.ok_or("--rate takes a small number such as 0.0003")?;
    let load = |path: &str| Net::load(Path::new(path)).map_err(|e| format!("{path}: {e}"));
    let words: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    match words[..] {
        ["train"] => {
            if against.is_empty() {
                let name = from.clone().unwrap_or("greedy".into());
                against.push((name.clone(), Bot::parse(&name)?));
            }
            let from = from.map(PathBuf::from);
            let time = Duration::from_secs(60 * minutes);
            let base = train::Options::new(out, play);
            let shape = shapes.first().copied();
            let options =
                train::Options { from, shape, time, threads, seed, rate, against, ..base };
            train::run(&options).map_err(|e| e.to_string())
        }
        ["collect", file] => {
            let net = Arc::new(load(&from.ok_or("collect needs a network: --from FILE")?)?);
            let time = Duration::from_secs(60 * minutes);
            let o = dataset::Collect { net, play, time, games: usize::MAX, threads, seed };
            let (games, positions) =
                dataset::collect(&o, Path::new(file)).map_err(|e| format!("{file}: {e}"))?;
            println!("{games} games, {positions} positions in {file}");
            Ok(())
        }
        ["fit", file] => {
            let mut known = vec![];
            for (name, bot) in against {
                let Bot::Net(net, _) = bot else { return Err(format!("{name} is not a network")) };
                known.push((name, net));
            }
            if shapes.is_empty() {
                shapes.push(Shape::default());
            }
            let data =
                dataset::Dataset::load(Path::new(file)).map_err(|e| format!("{file}: {e}"))?;
            let from = from.map(|path| load(&path)).transpose()?.map(Arc::new);
            let o = dataset::Fit { out, shapes, from, epochs, threads, seed, rate, known };
            dataset::fit(&o, &data).map(|_| ()).map_err(|e| e.to_string())
        }
        ["match", a, b] => {
            let start = Instant::now();
            // Setups far away from those used while training.
            let seed = 1_000_000_007u64.wrapping_mul(seed);
            let r = arena::compete(&Bot::parse(a)?, &Bot::parse(b)?, setups, seed, threads);
            let secs = start.elapsed().as_secs_f64();
            println!(
                "{a} against {b}: {} games, {:.0} games/s",
                6 * setups,
                6.0 * setups as f64 / secs
            );
            println!("  wins    {:.1}% ±{:.1} (50% is even)", 100.0 * r.wins, 100.0 * r.error);
            println!(
                "  points  {:.1} to {:.1}, winner {:.1}",
                r.points[0], r.points[1], r.winner_points
            );
            Ok(())
        }
        [] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(format!("cannot make sense of: {}", words.join(" "))),
    }
}
