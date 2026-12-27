//! The part of the big network's training that runs on the processor.
//! `big/train.py` starts it; see there.

use hexterra::ai::{big, bot::Bot, net::Net, train::Play};
use hexterra::board::*;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const USAGE: &str = "\
big layout                  the map and the format of a position, as JSON
big collect DIR [options]   play games of a small network and save the positions
  --from FILE               that network
  --search N, --every K     look into N positions for one in K decisions (0, 4)
  --minutes N, --positions N   stop after either
  --chunk N                 positions per file (default 65536)
  --prefix NAME             of the files (default games)
  --keep N                  one position in so many (default 1)
  --area X                  players imagine up to X extra points per building in
                            their largest area (default 0) ...
  --fade A,B                ... which fades out between these minutes
  --again X                 (solo) share of the games that begin at or before a
                            position that turned out to be a surprise
  --openings X              share of the games in which someone must or must not
                            build the stronghold in round 1 (default 0)
big solo DIR [options]      the big network plays itself, answering on stdin;
                            --from, --chunk, --prefix, --keep, --area, --fade,
                            --top and --tables as above and below
  --extra N                 options besides the shortlist (default 2)
  --look N, --look-from M   after M minutes the big network makes its own
                            shortlist of N in one look (default 4, never)
  --sparse N                then judge and save only about one move in N, and
                            play the others after one look: more games (1)
  --rivals N                N other networks answer too and have two seats in
                            half of the games (0)
big label FILE [options]    positions for a small network to copy the big one's
                            judgement, which answers on stdin; then `ai fit`
  --from A.net,B.net        small networks that play
  --positions N, --tables N   how many; games at a time
big match RIVAL [options]   let the big network play, which answers on stdin;
                            RIVAL `big` is another one that answers as well
  --from FILE               small network that makes the shortlist
  --top N                   options on that list (default 8; 0 for all)
  --look N                  instead, the big network makes its own shortlist in
                            one look; 1 plays what comes first
  --rival-look N            the same for a RIVAL `big` (default 0: as --top)
  --setups N, --tables N    six games each; games at the same time (60, 256)
All: --threads N, --seed N";

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}\n\n{USAGE}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut take = |name: &str| -> Option<String> {
        let k = args.iter().position(|a| a == name).filter(|k| k + 1 < args.len())?;
        args.remove(k);
        Some(args.remove(k))
    };
    let number = |v: Option<String>, default: usize| match v {
        Some(v) => v.parse::<usize>().map_err(|_| format!("not a number: {v}")),
        None => Ok(default),
    };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let threads = number(take("--threads"), cores.saturating_sub(2))?.max(1);
    let seed = number(take("--seed"), 1)? as u64;
    let from = take("--from");
    let mut play = Play::new(number(take("--search"), 0)?);
    play.every = number(take("--every"), play.every)?.max(1);
    let minutes = number(take("--minutes"), usize::MAX)?.min(100_000);
    let positions = number(take("--positions"), usize::MAX)?;
    let chunk = number(take("--chunk"), 65536)?.max(1);
    let prefix = take("--prefix").unwrap_or("games".into());
    let area = take("--area")
        .map_or(Ok(0.0), |v| v.parse::<f32>().map_err(|_| format!("not a number: {v}")))?;
    let decimal = |v: Option<String>, or: f32| {
        v.map_or(Ok(or), |v| v.parse::<f32>().map_err(|_| format!("not a number: {v}")))
    };
    let openings = decimal(take("--openings"), 0.0)?;
    let again = decimal(take("--again"), 0.0)?;
    let how = big::Practice { area, keep: number(take("--keep"), 1)?.max(1), openings, again };
    let look = take("--look");
    let rival_look = take("--rival-look");
    let look_from = Duration::from_secs_f32(60.0 * decimal(take("--look-from"), 1e6)?.max(0.0));
    let fade = take("--fade").unwrap_or("100000,100001".into());
    let (a, b) = fade.split_once(',').ok_or("--fade takes two numbers")?;
    let minutes_in = |v: &str| v.parse::<f64>().map(|m| Duration::from_secs_f64(60.0 * m.max(0.0)));
    let fade = [a, b].map(|v| minutes_in(v).map_err(|_| format!("not a number: {v}")));
    let fade = {
        let [a, b] = fade;
        [a?, b?]
    };
    let extra = number(take("--extra"), 2)?;
    let sparse = number(take("--sparse"), 1)?.max(1);
    let rivals = number(take("--rivals"), 0)?.min(15);
    let top = number(take("--top"), 8)?;
    let setups = number(take("--setups"), 60)?.max(2);
    let tables = number(take("--tables"), 256)?.max(1);
    let load = || -> Result<Arc<Net>, String> {
        let path = from.clone().ok_or("--from FILE is missing")?;
        Ok(Arc::new(Net::load(Path::new(&path)).map_err(|e| format!("{path}: {e}"))?))
    };
    let words: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    match words[..] {
        ["layout"] => {
            let hexes: Vec<_> = Bits(LAND).map(|h| [row_col(h).0, row_col(h).1]).collect();
            let river: Vec<_> = Bits(RIVER).map(|h| [row_col(h).0, row_col(h).1]).collect();
            let index = |h: u8| Bits(LAND).position(|x| x == h).unwrap();
            let bridges: Vec<_> = BRIDGES.iter().map(|&(u, v)| [index(u), index(v)]).collect();
            println!(
                "{{\"input\":{},\"record\":{},\"option\":{},\"most\":{},\"decision\":{},\"land\":{hexes:?},\"river\":{river:?},\
                 \"bridges\":{bridges:?}}}",
                big::INPUT,
                big::RECORD,
                big::OPTION,
                big::MOST,
                big::DECISION
            );
            Ok(())
        }
        ["collect", dir] => {
            let time = Duration::from_secs(60 * minutes as u64);
            let o = big::Collect {
                net: load()?,
                play,
                how,
                fade,
                time,
                positions,
                chunk,
                threads,
                seed,
            };
            let (games, n) =
                big::collect(&o, Path::new(dir), &prefix).map_err(|e| format!("{dir}: {e}"))?;
            println!("{games} games, {n} positions");
            Ok(())
        }
        ["solo", dir] => {
            let helper = load()?;
            let look = number(look, 4)?.max(1);
            let o = big::Solo {
                helper,
                top,
                look_from,
                look,
                extra,
                sparse,
                rivals,
                how,
                fade,
                chunk,
                seed,
                threads,
                tables,
            };
            let (mut ask, mut answer) =
                (std::io::BufWriter::new(std::io::stdout().lock()), std::io::stdin().lock());
            match big::solo(&o, Path::new(dir), &prefix, &mut ask, &mut answer) {
                // The other end is done with us.
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(()),
                r => r.map_err(|e| e.to_string()),
            }
        }
        ["label", file] => {
            let names = from.ok_or("--from FILE is missing")?;
            let load =
                |p: &str| Net::load(Path::new(p)).map(Arc::new).map_err(|e| format!("{p}: {e}"));
            let players = names.split(',').map(load).collect::<Result<Vec<_>, _>>()?;
            let o = big::Label { players, positions, threads, seed, tables };
            let (mut ask, mut answer) =
                (std::io::BufWriter::new(std::io::stdout().lock()), std::io::stdin().lock());
            let n = big::label(&o, Path::new(file), &mut ask, &mut answer)
                .map_err(|e| format!("{file}: {e}"))?;
            eprintln!("{n} positions in {file}");
            Ok(())
        }
        ["match", rival] => {
            let seed = 1_000_000_007u64.wrapping_mul(seed);
            let duel = rival == "big";
            let rival = if duel { Bot::Greedy } else { Bot::parse(rival)? };
            let (helper, look) = (load()?, [number(look, 0)?, number(rival_look, 0)?]);
            let o = big::Contest { helper, duel, top, look, rival, setups, seed, threads, tables };
            let (mut ask, mut answer) =
                (std::io::BufWriter::new(std::io::stdout().lock()), std::io::stdin().lock());
            let (r, areas) = big::contest(&o, &mut ask, &mut answer).map_err(|e| e.to_string())?;
            // No positions means that the result follows.
            let text = format!(
                "{{\"games\":{},\"wins\":{},\"error\":{},\"points\":{:?},\"winner\":{},\"areas\":{areas:?}}}",
                6 * r.setups,
                r.wins,
                r.error,
                r.points,
                r.winner_points
            );
            let send = ask.write_all(&0u32.to_le_bytes()).and_then(|_| writeln!(ask, "{text}"));
            send.and_then(|_| ask.flush()).map_err(|e| e.to_string())
        }
        _ => Err(format!("cannot make sense of: {}", words.join(" "))),
    }
}
