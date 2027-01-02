//! Terminal front end: `play` a game at one keyboard, or `sim` for speed.

use hexterra::ai::bot::{Bot, Thinker};
use hexterra::ai::search::Budget;
use hexterra::board::*;
use hexterra::data::*;
use hexterra::*;
use std::io::{self, BufRead, IsTerminal, Write};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const USAGE: &str = "\
hexterra play [options]     play in the terminal
hexterra sim  [options]     random games as a speed test

  --players N        2 to 5 (default 3)
  --factions a,b,..  seat order; default: chosen in the game (play) or random (sim)
  --bots N           play: the computer takes the last N seats (default 0)
  --bot NAME         `random`, `greedy` (default) or a trained network's file,
                     which needs 4 players
  --think SECONDS    how long a trained network reads ahead per decision
                     (default 1; 0 plays at once)
  --seed N           repeatable setup and bots
  --clockwise        next round the first to pass starts, then clockwise;
                     normally the order follows the order of passing
  --map NAME         original, fire-ice-1, fire-ice-2, loon-lakes or fjords
  --extra-tiles      with the extra town tiles, bonus card and round tile
  --landscapes       with a special landscape for every faction
  --seconds N        sim: how long to run (default 5)
  --threads N        sim: default is every core
  --fast             sim: no conversions after an action";

struct Args {
    cfg: Config,
    bots: usize,
    bot: Bot,
    think: f64,
    seed: u64,
    seconds: u64,
    threads: usize,
}

fn parse(mut it: impl Iterator<Item = String>) -> Result<Args, String> {
    let clock = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mut a = Args {
        cfg: Config::new(3),
        bots: 0,
        bot: Bot::Greedy,
        think: 1.0,
        seed: clock,
        seconds: 5,
        threads: std::thread::available_parallelism().map_or(1, |n| n.get()),
    };
    let mut players = None;
    while let Some(k) = it.next() {
        let mut value = || it.next().ok_or(format!("{k} needs a value"));
        let num = |v: String| v.parse::<u64>().map_err(|_| format!("not a number: {v}"));
        match k.as_str() {
            "--players" => players = Some(num(value()?)? as usize),
            "--bots" => a.bots = num(value()?)? as usize,
            "--think" => {
                let v = value()?;
                a.think = v.parse().map_err(|_| format!("not a number: {v}"))?;
                if !(0.0..=600.0).contains(&a.think) {
                    return Err("--think takes 0 to 600 seconds".into());
                }
            }
            "--bot" => a.bot = Bot::parse(&value()?)?,
            "--seed" => a.seed = num(value()?)?,
            "--seconds" => a.seconds = num(value()?)?.max(1),
            "--threads" => a.threads = (num(value()?)? as usize).max(1),
            "--clockwise" => a.cfg.pass_order = false,
            "--extra-tiles" => a.cfg.extra = Extra::ALL,
            "--landscapes" => a.cfg.landscapes = true,
            "--map" => {
                let v = value()?;
                a.cfg.map = find_map(&v).ok_or(format!("unknown map: {v}"))?;
            }
            "--fast" => a.cfg.convert_after_action = false,
            "--factions" => {
                for name in value()?.split(',') {
                    let f = find_faction(name).ok_or(format!("unknown faction: {name}"))?;
                    let color = FACTIONS[f as usize].color;
                    if a.cfg.factions.iter().any(|&g| FACTIONS[g as usize].color == color) {
                        return Err(format!("two {} factions", COLOR_NAMES[color as usize]));
                    }
                    a.cfg.factions.push(f);
                }
            }
            _ => return Err(format!("unknown option: {k}")),
        }
    }
    a.cfg.players =
        players.unwrap_or(if a.cfg.factions.is_empty() { 3 } else { a.cfg.factions.len() });
    if !(2..=5).contains(&a.cfg.players) {
        return Err("2 to 5 players".into());
    }
    if a.bots > 0 && matches!(a.bot, Bot::Net(..) | Bot::Search(..)) && a.cfg.players != 4 {
        return Err("a trained network only plays with 4 players".into());
    }
    if !a.cfg.factions.is_empty() && a.cfg.factions.len() != a.cfg.players {
        return Err("name one faction per player".into());
    }
    if a.think > 0.0 && matches!(a.bot, Bot::Net(..)) {
        let time = Duration::from_secs_f64(a.think);
        a.bot = a.bot.reading_ahead(Some(Budget::Time(time, a.threads)));
    }
    Ok(a)
}

fn find_faction(name: &str) -> Option<u8> {
    let name = name.trim().to_lowercase();
    let hit = |f: &FactionDef| !name.is_empty() && f.name.to_lowercase().starts_with(&name);
    FACTIONS.iter().position(hit).map(|f| f as u8)
}

fn main() {
    let mut argv = std::env::args().skip(1);
    let command = argv.next().unwrap_or_default();
    if !matches!(command.as_str(), "play" | "sim") {
        println!("{USAGE}");
        return;
    }
    match parse(argv) {
        Ok(a) if command == "play" => play(&a),
        Ok(a) => sim(&a),
        Err(e) => {
            eprintln!("{e}\n\n{USAGE}");
            std::process::exit(2);
        }
    }
}

// --------------------------------------------------------------------- sim

fn sim(a: &Args) {
    let start = Instant::now();
    let limit = Duration::from_secs(a.seconds);
    let (games, moves) = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..a.threads as u64)
            .map(|t| {
                scope.spawn(move || {
                    let mut rng = Rng::new(a.seed.wrapping_add(t.wrapping_mul(0x9E37_79B9)));
                    let mut buf = MoveList::new();
                    let (mut games, mut moves) = (0u64, 0u64);
                    while start.elapsed() < limit {
                        for _ in 0..64 {
                            let mut s = State::new(&a.cfg, &mut rng);
                            moves += s.playout(&mut rng, &mut buf) as u64;
                            games += 1;
                        }
                    }
                    (games, moves)
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).fold((0, 0), |x, y| (x.0 + y.0, x.1 + y.1))
    });
    let secs = start.elapsed().as_secs_f64();
    println!("{} players, {} threads, {:.1} s", a.cfg.players, a.threads, secs);
    println!("{games} games, {:.0} games/s", games as f64 / secs);
    println!("{moves} moves, {:.2} million moves/s", moves as f64 / secs / 1e6);
    println!("{:.0} moves per game", moves as f64 / games as f64);
    println!("{:.0} ns per move per thread", secs * a.threads as f64 * 1e9 / moves as f64);
    println!("{} bytes per state", std::mem::size_of::<State>());
}

// -------------------------------------------------------------------- play

const HELP: &str = "\
  <number>   play that move
  <text>     show only moves containing every word, e.g. `build` or `transform e7`
  all        show every move
  board      draw the board again
  info       tiles, cards and cult tracks
  undo       take back the last move made by a person
  quit";

fn play(a: &Args) {
    let mut rng = Rng::new(a.seed);
    let mut s = State::new(&a.cfg, &mut rng);
    let color = io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let first_bot = a.cfg.players.saturating_sub(a.bots);
    let mut history: Vec<State> = vec![];
    let mut thinker = Thinker::default();
    let mut buf = MoveList::new();
    println!("seed {} (type `help` for commands)", a.seed);
    print_info(&s);
    let mut lines = io::stdin().lock().lines();

    while !s.is_over() {
        s.legal_moves(&mut buf);
        let seat = s.to_move();
        if seat >= first_bot {
            let plan = thinker.choose(&a.bot, &s, &mut rng);
            for m in plan.moves() {
                println!("{}: {}", seat_name(&s, seat), m.on(s.map()));
            }
            s = plan.after;
            continue;
        }
        print_board(&s, color);
        print_players(&s);
        let short: Vec<usize> = (0..buf.len()).filter(|&k| is_common(&s, seat, buf[k])).collect();
        list(&buf, &short);
        if short.len() < buf.len() {
            println!("  ({} more: `all`)", buf.len() - short.len());
        }
        loop {
            print!("{}{}> ", seat_name(&s, seat), prompt_hint(&s));
            io::stdout().flush().ok();
            let Some(Ok(line)) = lines.next() else { return };
            let line = line.trim().to_lowercase();
            match line.as_str() {
                "" => continue,
                "quit" | "exit" => return,
                "help" | "?" => println!("{HELP}"),
                "board" => {
                    print_board(&s, color);
                    print_players(&s);
                }
                "info" => print_info(&s),
                "all" => list(&buf, &(0..buf.len()).collect::<Vec<_>>()),
                "undo" => match history.pop() {
                    Some(old) => {
                        s = old;
                        break;
                    }
                    None => println!("nothing to undo"),
                },
                _ => {
                    if let Ok(k) = line.parse::<usize>() {
                        if (1..=buf.len()).contains(&k) {
                            history.push(s);
                            s.apply(buf[k - 1]);
                            break;
                        }
                        println!("no move {k}");
                        continue;
                    }
                    let hits: Vec<usize> = (0..buf.len())
                        .filter(|&k| {
                            let text = buf[k].on(s.map()).to_string().to_lowercase();
                            line.split_whitespace().all(|w| text.contains(w))
                        })
                        .collect();
                    if hits.is_empty() {
                        println!("no such move; `help` lists the commands");
                    }
                    list(&buf, &hits);
                }
            }
        }
    }

    print_board(&s, color);
    println!("Final scores");
    let last = s.final_scores();
    let mut rank: Vec<usize> = (0..s.players().len()).collect();
    rank.sort_by_key(|&i| -s.players()[i].vp);
    for i in rank {
        let f = &last[i];
        println!(
            "  {:<18} {:>4} VP  (network of {}: {}, cults: {}, resources: {})",
            seat_name(&s, i),
            s.players()[i].vp,
            f.network_size,
            f.network,
            f.cults.iter().sum::<i16>(),
            f.resources
        );
    }
}

/// Hides terraforming to a colour that is not the player's own.
fn is_common(s: &State, seat: usize, m: Move) -> bool {
    match m {
        Move::Transform { color, .. } => color == s.players()[seat].def().color,
        _ => true,
    }
}

fn list(buf: &MoveList, which: &[usize]) {
    for &k in which {
        println!("  {:>3}  {}", k + 1, buf[k]);
    }
}

fn seat_name(s: &State, i: usize) -> String {
    match s.players()[i].faction {
        NONE => format!("P{}", i + 1),
        f => format!("P{} {}", i + 1, FACTIONS[f as usize].name),
    }
}

fn prompt_hint(s: &State) -> String {
    match s.pending() {
        Some(Pending::Leech { player, amount, .. }) => {
            let g = s.leech_gain(player as usize, amount);
            format!(" (gain {g} power for {} VP)", g.saturating_sub(1))
        }
        Some(Pending::Spades { count, .. }) => format!(" ({count} spades)"),
        Some(Pending::Favor { .. }) => " (favor tile)".into(),
        Some(Pending::Town { .. } | Pending::Growth { .. }) => " (town tile)".into(),
        _ => String::new(),
    }
}

fn print_board(s: &State, color: bool) {
    // Terrain letters: Yellow browN blacK Blue Green graY(S) Red, `~` river.
    const LETTERS: &[u8; 7] = b"YNKBGSR";
    const ANSI: [&str; 7] = ["30;103", "97;48;5;94", "97;40", "97;44", "30;42", "30;47", "97;41"];
    let map = s.map();
    match s.round {
        0 => println!("\nSetup"),
        r => println!("\nRound {r} of {ROUNDS}"),
    }
    println!("(rows {} sit half a hex to the right)", ["B, D, F, H", "A, C, E, G, I"][map.top]);
    for r in map.top..map.top + MAP_ROWS {
        print!("{} {}", (b'A' + (r - map.top) as u8) as char, if r % 2 == 1 { "   " } else { " " });
        for c in 0..row_len(r) {
            let h = hex_at(r, c);
            let owner = s.players().iter().position(|p| p.all >> h & 1 == 1);
            let Some(t) = s.land.iter().position(|m| m >> h & 1 == 1) else {
                // Only the Mermaids' special landscape stands on a river.
                match owner {
                    Some(i) => print!("~{}L  ", i + 1),
                    None => print!(" ~~  "),
                }
                continue;
            };
            let what = owner.map_or("  ".into(), |i| {
                let p = &s.players()[i];
                let kind = if p.trading >> h & 1 == 1 {
                    'T'
                } else if p.temples >> h & 1 == 1 {
                    'E'
                } else if p.stronghold == h {
                    'H'
                } else if p.sanctuary == h {
                    'A'
                } else if p.landscape == h {
                    'L'
                } else {
                    'D'
                };
                format!("{}{kind}", i + 1)
            });
            let cell = format!("{}{what}", LETTERS[t] as char);
            if color {
                print!("\x1b[{}m{cell} \x1b[0m ", ANSI[t]);
            } else {
                print!("{cell}  ");
            }
        }
        println!();
        // The names of the hexes, without the letter of the row.
        print!("  {}", if r % 2 == 1 { "   " } else { " " });
        for h in (0..row_len(r)).map(|c| hex_at(r, c)) {
            let nth = match map.land >> h & 1 == 1 {
                true => map.hex_name(h)[1..].to_string(),
                false => String::new(),
            };
            print!("{nth:<5}");
        }
        println!();
    }
    println!("Numbers under a row name its land, as in E7");
    println!("Y yellow, N brown, K black, B blue, G green, S gray, R red, ~~ river");
    println!("1D = player 1's Dwelling; T trading house, E temple, H stronghold, A sanctuary");
    if s.landscapes {
        println!("L special landscape");
    }
    for (i, p) in s.players().iter().enumerate() {
        for &b in &p.bridges[..p.bridge_count as usize] {
            let (u, v) = s.map().links()[b as usize];
            println!("bridge P{}: {}-{}", i + 1, map.hex_name(u), map.hex_name(v));
        }
    }
}

fn print_players(s: &State) {
    println!(
        "\n{:<19}{:>4}{:>4}{:>4}{:>4}  {:<9}{:<6}{:<5}{:<13}{:<6}card, favor tiles",
        "", "VP", "C", "W", "P", "power", "ship", "dig", "F/W/E/A", "towns"
    );
    for (i, p) in s.players().iter().enumerate() {
        if p.faction == NONE {
            continue;
        }
        let favors: Vec<String> =
            Bits(p.favors as Mask).map(|f| format!("[{}]", FAVOR_NAMES[f as usize])).collect();
        println!(
            "{:<19}{:>4}{:>4}{:>4}{:>4}  {:<9}{:<6}{:<5}{:<13}{:<6}{}{} {}",
            seat_name(s, i),
            p.vp,
            p.coins,
            p.workers,
            p.priests,
            p.bowls.map(|b| b.to_string()).join("/"),
            p.shipping(),
            p.dig,
            p.cults.map(|b| b.to_string()).join("/"),
            p.towns,
            if p.bonus == NONE { "-" } else { BONUS_NAMES[p.bonus as usize] },
            if p.passed { " (passed)" } else { "" },
            favors.join(" ")
        );
    }
    println!();
}

fn print_info(s: &State) {
    println!("\nRound scoring");
    for (r, &t) in s.scoring.iter().enumerate() {
        let now = if s.round as usize == r + 1 { ">" } else { " " };
        println!(" {now}{}  {}", r + 1, SCORING[t as usize].name);
    }
    println!("Bonus cards available");
    for b in Bits(s.bonus_free as Mask) {
        println!("  {}  {} (+{} coins)", b + 1, BONUS_NAMES[b as usize], s.bonus_coins[b as usize]);
    }
    println!("Favor tiles left");
    for (f, n) in s.favors_left.iter().enumerate() {
        println!("  {n}x {}", FAVOR_NAMES[f]);
    }
    println!("Town tiles left");
    for (t, n) in s.towns_left.iter().enumerate() {
        if t < BASE_TOWNS || *n > 0 {
            println!("  {n}x {}", TOWN_NAMES[t]);
        }
    }
    println!("Shared power actions");
    for a in 0..6 {
        let used = if s.power_used >> a & 1 == 1 { " (taken)" } else { "" };
        println!("  {} power: {}{used}", ACT_COST[a], ACT_NAMES[a]);
    }
    println!("Free priest spaces");
    for (c, [three, twos]) in s.cult_spaces.iter().enumerate() {
        println!("  {:<6} 3 steps: {}, 2 steps: {}", CULT_NAMES[c], 1 - three, 3 - twos);
    }
}
