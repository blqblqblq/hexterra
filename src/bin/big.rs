//! The part of the big network's training that runs on the processor.
//! `big/train.py` starts it; see there.

use hexterra::ai::{
    arena::{CLOCKWISE, EXTRA, LANDSCAPES, MAP},
    big,
    bot::Bot,
    human,
    net::Net,
    party::{party, Guest, Party},
    taste::Taste,
    train::Play,
};
use hexterra::board::*;
use hexterra::builder::random_map;
use hexterra::Rng;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const USAGE: &str = "\
big layout                  the map and the format of a position, as JSON
big boards FILE [options]   builds random boards to practise on: --count N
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
  --digs X                  (--lessons) share of the games in which someone must
                            upgrade digging once or twice (default 0)
  --mix                     (solo) games with and without the extra tiles, the
                            special landscapes and the clockwise turn order
  --tries X                 (solo) share of the games with something new in which
                            a player must try it once (default 0)
  --trace X                 what is left of the real result after each decision,
                            against a later guess (default 0.96)
big solo DIR [options]      the big network plays itself, answering on stdin;
                            --from, --chunk, --prefix, --keep, --area, --fade,
                            --top and --tables as above and below
  --extra N                 options besides the shortlist (default 2)
  --look N, --look-from M   after M minutes the big network makes its own
                            shortlist of N in one look (default 4, never)
  --sparse N                then judge and save only about one move in N, and
                            play the others after one look: more games (1)
  --guests A.net,B.net      the big network only judges and the first rival
                            plays; the others and these join a fifth of the
                            games
  --human FILE              games begin from a moment in one of these games of
                            people, made by `human`
  --from-human X            that share of them (default 1, all)
  --lessons                 the first rival plays, and the big network says what
                            it thinks of one position in --sparse, now and
                            after the best move, for a smaller one to learn
  --rivals N                N other networks answer too and have two seats in
                            half of the games (0)
big label FILE [options]    positions for a small network to copy the big one's
                            judgement, which answers on stdin; then `ai fit`
  --from A.net,B.net        small networks that play
  --positions N, --tables N   how many; games at a time
big imitate DIR OWN [options]  what the big network thinks of positions of
                            many games, for a smaller transformer to copy; both
                            answer on stdin, the small one as number 1
  --from A.net,B.net        small networks that play the games in DIR
  --tables N, --own N       so many of those at a time, and of the copy itself
  --own-from M              which plays along after M minutes, in OWN
  --every A,B               ask about one decision in so many (50,12)
  --full                    options are worth what it thinks of the positions
                            after them, not what it thinks in one look
big match RIVAL [options]   let the big network play, which answers on stdin;
                            RIVAL `big` is another one that answers as well
  --from FILE               small network that makes the shortlist
  --top N                   options on that list (default 8; 0 for all)
  --look N                  instead, the big network makes its own shortlist in
                            one look; 1 plays what comes first
  --rival-look N            the same for a RIVAL `big` (default 0: as --top)
  --setups N, --tables N    six games each; games at the same time (60, 256)
big party [options]         up to four different big networks at a table, which all
                            answer on stdin; how every game ended as JSON
  --guest LOOK,TASTE        once per network: the length of its own shortlist,
                            and what it is after (see --taste), which may lack
  --setups N, --tables N    four games each; games at the same time
  --auction                 everyone starts with the points that an auction
                            gives, by what they think of the seats on average
--starts X (solo)           share of the games in which players start with the
                            points that an auction gives, instead of 20 each
--taste T (solo)            what everyone plays for: a list of town=X and area=X
                            (extra points per town, and at the end per building
                            in the largest area), strong=X (opponents who will
                            end with X more points count e times as much), win=X
                            (how much the chance of winning counts, 0 to 1)
All: --threads N, --seed N, --clockwise (the old turn order), --extra-tiles,
     --landscapes\n\
     --map NAME (layout, collect and match: another map than the original),
     --wide (layout, solo and match: positions of all maps have one size and say
     which map it is), --boards FILE (random boards, from `big boards`; solo
     then plays on all maps with --random X as the share of random boards, 0.2,
     and match on the boards that are never practised on)";

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}\n\n{USAGE}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut given =
        |name: &str| args.iter().position(|a| a == name).map(|k| args.remove(k)).is_some();
    for (name, to) in
        [("--clockwise", &CLOCKWISE), ("--extra-tiles", &EXTRA), ("--landscapes", &LANDSCAPES)]
    {
        if given(name) {
            to.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    let mix = given("--mix");
    let lessons = given("--lessons");
    let auction = given("--auction");
    big::WIDE.store(given("--wide"), std::sync::atomic::Ordering::Relaxed);
    if let Some(k) = args.iter().position(|a| a == "--map").filter(|k| k + 1 < args.len()) {
        let name = args.drain(k..k + 2).nth(1).unwrap();
        let map = find_map(&name).ok_or(format!("unknown map: {name}"))?;
        if map != BASE_MAP
            && !["layout", "collect", "match", "party"].map(String::from).contains(&args[0])
        {
            return Err("networks train on the original map only".into());
        }
        MAP.store(map, std::sync::atomic::Ordering::Relaxed);
    }
    let full = args.iter().position(|a| a == "--full").map(|k| args.remove(k)).is_some();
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
    let every = take("--every").unwrap_or("50,12".into());
    if !every.contains(',') {
        play.every = number(Some(every.clone()), 1)?.max(1);
    }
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
    let digs = decimal(take("--digs"), 0.0)?;
    let again = decimal(take("--again"), 0.0)?;
    let tries = decimal(take("--tries"), 0.0)?;
    let trace = decimal(take("--trace"), big::Practice::default().trace)?.clamp(0.0, 1.0);
    let keep = number(take("--keep"), 1)?.max(1);
    let starts = decimal(take("--starts"), 0.0)?;
    let taste = Taste::parse(&take("--taste").unwrap_or_default())?;
    let mut party_of = vec![];
    while let Some(text) = take("--guest") {
        let (look, taste) = text.split_once(',').unwrap_or((&text, ""));
        let look = number(Some(look.into()), 1)?.max(1);
        party_of.push(Guest { look, taste: Taste::parse(taste)? });
    }
    let boards = take("--boards");
    if let Some(path) = &boards {
        load_boards(Path::new(path)).map_err(|e| format!("{path}: {e}"))?;
    }
    let random = decimal(take("--random"), 0.2)?;
    let maps = boards.is_some().then_some(random);
    let how = big::Practice {
        area,
        keep,
        openings,
        digs,
        again,
        mix,
        tries,
        trace,
        maps,
        lessons,
        taste,
        starts,
    };
    let human = match take("--human") {
        Some(path) => {
            Some(human::Human::load(Path::new(&path)).map_err(|e| format!("{path}: {e}"))?)
        }
        None => None,
    };
    let from_human = decimal(take("--from-human"), 1.0)?;
    let count = number(take("--count"), 100_000)?;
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
    let guests = take("--guests");
    let own = number(take("--own"), 0)?;
    let own_from = decimal(take("--own-from"), 0.0)?;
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
    let wide = big::WIDE.load(std::sync::atomic::Ordering::Relaxed);
    if boards.is_some() && !wide {
        return Err("--boards needs --wide".into());
    }
    if wide && !["layout", "solo", "match", "party"].contains(&words[0]) {
        return Err(format!("{} does not know --wide", words[0]));
    }
    match words[..] {
        ["boards", file] => {
            let next = std::sync::atomic::AtomicUsize::new(0);
            let build = || {
                let mut found = vec![];
                loop {
                    let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if k >= count {
                        return found;
                    }
                    let mut rng = Rng::new(seed.wrapping_mul(1_000_003).wrapping_add(k as u64));
                    found.push((k, board_bytes(&random_map(&mut rng))));
                }
            };
            let mut all: Vec<_> = std::thread::scope(|scope| {
                let handles: Vec<_> = (0..threads).map(|_| scope.spawn(build)).collect();
                handles.into_iter().flat_map(|h| h.join().unwrap()).collect()
            });
            all.sort();
            let bytes: Vec<u8> = all.iter().flat_map(|b| b.1).collect();
            std::fs::write(file, bytes).map_err(|e| format!("{file}: {e}"))
        }
        ["layout"] => {
            println!("{}", big::layout(MAP.load(std::sync::atomic::Ordering::Relaxed)));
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
            let guest =
                |p: &str| Net::load(Path::new(p)).map(Arc::new).map_err(|e| format!("{p}: {e}"));
            let guests = guests
                .map(|v| v.split(',').filter(|p| !p.is_empty()).map(guest).collect())
                .transpose()?;
            if guests.is_some() && rivals == 0 {
                return Err("--guests needs a rival that plays".into());
            }
            if lessons && (guests.is_none() || !look_from.is_zero()) {
                return Err("--lessons needs --guests and --look-from 0".into());
            }
            if lessons && taste.counts_differently() {
                return Err("the judge of --lessons knows only the usual points".into());
            }
            let o = big::Solo {
                helper,
                top,
                look_from,
                look,
                extra,
                sparse,
                rivals,
                guests,
                human: human.map(|x| (x, from_human)),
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
        ["imitate", dir, own_dir] => {
            let names = from.ok_or("--from FILE is missing")?;
            let load =
                |p: &str| Net::load(Path::new(p)).map(Arc::new).map_err(|e| format!("{p}: {e}"));
            let helpers = names.split(',').map(load).collect::<Result<Vec<_>, _>>()?;
            let (a, b) = every.split_once(',').ok_or("--every takes two numbers")?;
            let every = [number(Some(a.into()), 1)?.max(1), number(Some(b.into()), 1)?.max(1)];
            let own_from = Duration::from_secs_f32(60.0 * own_from.max(0.0));
            let o = big::Imitate {
                helpers,
                helped: tables,
                own,
                own_from,
                every,
                full,
                openings,
                chunk,
                seed,
                threads,
            };
            let (mut ask, mut answer) =
                (std::io::BufWriter::new(std::io::stdout().lock()), std::io::stdin().lock());
            let dirs = [Path::new(dir), Path::new(own_dir)];
            match big::imitate(&o, dirs, &prefix, &mut ask, &mut answer) {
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
            let boards = boards.is_some();
            let o = big::Contest {
                helper,
                duel,
                top,
                look,
                rival,
                boards,
                setups,
                seed,
                threads,
                tables,
            };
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
        ["party"] => {
            if party_of.is_empty() || party_of.len() > 16 {
                return Err("--guest once per network, 16 at most".into());
            }
            let seed = 1_000_000_007u64.wrapping_mul(seed);
            let boards = boards.is_some();
            let o = Party { guests: party_of, setups, seed, threads, tables, boards, auction };
            let (mut ask, mut answer) =
                (std::io::BufWriter::new(std::io::stdout().lock()), std::io::stdin().lock());
            let all = party(&o, &mut ask, &mut answer).map_err(|e| e.to_string())?;
            let text: Vec<String> = all
                .iter()
                .map(|x| {
                    format!(
                        "[{},{:?},{:?},{:?},{:?},{:?},{:?},{:?}]",
                        x.setup,
                        x.who,
                        x.factions,
                        x.points,
                        x.towns,
                        x.area,
                        x.starts,
                        x.strongholds
                    )
                })
                .collect();
            let send = ask.write_all(&0u32.to_le_bytes());
            let send = send.and_then(|_| writeln!(ask, "[{}]", text.join(",")));
            send.and_then(|_| ask.flush()).map_err(|e| e.to_string())
        }
        _ => Err(format!("cannot make sense of: {}", words.join(" "))),
    }
}
