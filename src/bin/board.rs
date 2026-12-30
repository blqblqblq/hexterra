//! A board in the browser: one person against three bots.
//!
//! Serves a single page and a few JSON endpoints on this computer only. A
//! background thread plays the bots, so the page stays responsive.

use hexterra::ai::arena::random_factions;
use hexterra::ai::big::Big;
use hexterra::ai::bot::{margin, Bot, Thinker};
use hexterra::ai::net::OUT;
use hexterra::ai::plan::{by_converting, is_about, plans};
use hexterra::ai::search::{advise, pick, Advice, Budget, Memory};
use hexterra::board::*;
use hexterra::data::*;
use hexterra::*;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PAGE: &str = include_str!("board.html");
const USAGE: &str = "\
board [options]        play in the browser against three bots
  --bot NAME           `greedy` (default) or a trained network's file; for a big
                       network BIG.pt, which picks the moves worth reading
                       itself, or BIG.pt+SMALL.net, where the small one does
  --think SECONDS      how long a network reads ahead per decision (default 1)
  --hint SECONDS       the longest \"Show best move\" may take (default 60)
  --game FILE          open a saved game (what /state says), with undo
  --map NAME           original, fire-ice-1, fire-ice-2, loon-lakes or fjords; for
                       a new game on the page there is a list to choose from
  --no-extra-tiles     without the extra town tiles, bonus card and round tile;
                       for a new game on the page there is a box
  --no-landscapes      without a special landscape for every faction; also a box
  --port N             default 7878";

struct Entry {
    seat: usize,
    round: u8,
    text: String,
}

/// What one player gained and paid.
#[derive(Clone, Copy)]
struct Change {
    /// VP, coins, workers, priests, shipping, digging, then the four cults.
    amounts: [i16; 10],
    /// Power bowls before and after.
    bowls: [[u8; 3]; 2],
}
impl Change {
    fn new(p: &Player, q: &Player) -> Change {
        let all = |p: &Player| {
            let c = p.cults.map(|c| c as i16);
            let (coins, workers, priests) = (p.coins as i16, p.workers as i16, p.priests as i16);
            let (ship, dig) = (p.ship as i16, p.dig as i16);
            [p.vp, coins, workers, priests, ship, dig, c[0], c[1], c[2], c[3]]
        };
        let (a, b) = (all(p), all(q));
        Change { amounts: std::array::from_fn(|k| b[k] - a[k]), bowls: [p.bowls, q.bowls] }
    }
    fn nothing(&self) -> bool {
        self.amounts == [0; 10] && self.bowls[0] == self.bowls[1]
    }
}

/// One decision with its results, or what the game does between rounds.
struct Step {
    /// None for the game itself.
    seat: Option<usize>,
    round: u8,
    title: &'static str,
    /// Its entries in the log.
    from: usize,
    to: usize,
    hexes: Mask,
    change: [Change; 4],
    /// The final points and lead the network expects for every seat.
    outlook: Option<[[f32; 2]; 4]>,
    judged: Option<Judged>,
}

/// The network's opinion of a decision the person took.
struct Judged {
    /// Points of lead its own favourite would have been worth more.
    loss: f32,
    favourite: Vec<String>,
}

/// To go back to when the person takes a move back.
struct Saved {
    state: State,
    log: usize,
    steps: usize,
    decision: Option<State>,
}

struct Game {
    state: State,
    human: usize,
    /// Goes up with every change, so late answers can be recognised.
    version: u64,
    /// From before each of the person's moves.
    history: Vec<Saved>,
    /// Where the decision started that the person is in the middle of.
    decision: Option<State>,
    /// For opinions on the game, if the bots have a network.
    net: Option<Bot>,
    log: Vec<Entry>,
    steps: Vec<Step>,
    seed: u64,
    /// Whether the person chooses a faction, rather than being dealt one.
    choose: bool,
    clockwise: bool,
    /// With the tiles of the small expansions.
    extra: bool,
    /// With a special landscape for every faction.
    landscapes: bool,
    /// One of `MAPS`.
    map: u32,
    /// The bots wait before each of their turns until the person says go.
    paused: bool,
    go: bool,
    /// The bots share what they read, keep it, and read on while the person
    /// thinks.
    persistent: bool,
}

/// Advice for the person, worked out in the background.
struct Hint {
    /// The game's version it is about.
    version: u64,
    map: &'static Map,
    stop: Arc<AtomicBool>,
    start: Instant,
    /// Seconds it took, once it is done.
    took: Option<f32>,
    best: Vec<Advice>,
    /// Whether the thread of the bots works it out, from what they read.
    from_memory: bool,
    /// What the person asked about; empty if it is about the best move.
    asked: Vec<Move>,
    /// The longest it may take.
    most: Duration,
}

struct Shared {
    game: Mutex<Game>,
    changed: Condvar,
    bot: Bot,
    hint: Mutex<Option<Hint>>,
    /// The longest a hint may take, and with how many threads.
    hint_time: Duration,
    threads: usize,
}
impl Shared {
    /// Starts working on a hint, unless the same one exists already. With an
    /// option, it is about that one, compared with the best others.
    fn give_hint(self: &Arc<Self>, version: u64, option: Option<usize>) {
        let game = self.game.lock().unwrap();
        let (s, seat) = (game.state, game.human);
        let Some(net) = game.net.clone() else { return };
        if version != game.version || s.is_over() || s.to_move() != seat {
            return;
        }
        let (mut asked, mut most) = (vec![], self.hint_time);
        if let Some(i) = option {
            let Some(moves) = game.options().get(i).cloned() else { return };
            if !matches!(net, Bot::Big(..)) {
                return;
            }
            (asked, most) = (moves, most / 2);
        }
        let mut hint = self.hint.lock().unwrap();
        if let Some(old) = hint.as_ref() {
            if old.version == version && old.asked == asked {
                return;
            }
            old.stop.store(true, Ordering::Relaxed);
        }
        let stop = Arc::new(AtomicBool::new(false));
        *hint = Some(Hint {
            version,
            map: s.map(),
            stop: stop.clone(),
            start: Instant::now(),
            took: None,
            best: vec![],
            from_memory: game.shares(),
            asked: asked.clone(),
            most,
        });
        if game.shares() {
            self.changed.notify_all();
            return;
        }
        let shared = self.clone();
        std::thread::spawn(move || {
            let update = |best: &[Advice], done| shared.update_hint(&stop, best, done);
            if let (Bot::Big(big, _, set), false) = (&net, asked.is_empty()) {
                // First find out what to compare it with.
                let (begin, mut m) = (Instant::now(), Memory::new(big, &s, *set, true));
                m.read(big, || begin.elapsed() < most / 3 && !stop.load(Ordering::Relaxed));
                let time = most.saturating_sub(begin.elapsed());
                let best = m.advise(big, &s, &asked, time, &stop, |best| update(best, false));
                return update(&best, true);
            }
            let (time, threads) = (most, shared.threads);
            // Advice plays for the same thing as the bots do.
            let Some((mind, set)) = net.mind() else { return };
            let best = advise(mind, &s, time, threads, set, &stop, |best| update(best, false));
            update(&best, true);
        });
    }
    /// `stop` tells which hint it is about: there may be a newer one.
    fn update_hint(&self, stop: &Arc<AtomicBool>, best: &[Advice], done: bool) {
        let mut hint = self.hint.lock().unwrap();
        if let Some(h) = hint.as_mut().filter(|h| Arc::ptr_eq(&h.stop, stop)) {
            h.best = best[..best.len().min(4)].to_vec();
            h.took = done.then(|| h.start.elapsed().as_secs_f32());
        }
    }
    /// The hint that the thread of the bots should work out now, if any.
    fn hint_wanted(&self, version: u64) -> Option<(Arc<AtomicBool>, Vec<Move>, Duration)> {
        let hint = self.hint.lock().unwrap();
        let wanted = |h: &&Hint| h.from_memory && h.took.is_none() && h.version == version;
        hint.as_ref().filter(wanted).map(|h| (h.stop.clone(), h.asked.clone(), h.most))
    }
    /// The game went on, so nobody waits for the hint any more.
    fn drop_hint(&self) {
        if let Some(h) = self.hint.lock().unwrap().take() {
            h.stop.store(true, Ordering::Relaxed);
        }
    }
    /// Whether a hint is being worked out now.
    fn hinting(&self) -> bool {
        self.hint.lock().unwrap().as_ref().is_some_and(|h| h.took.is_none())
    }
    fn describe_hint(&self) -> String {
        let hint = self.hint.lock().unwrap();
        let Some(h) = hint.as_ref() else { return "{\"version\":null}".into() };
        let map = h.map;
        let best = list(&h.best, |a| {
            let hexes = a.plan.moves().iter().flat_map(|&m| place_of(map, m).1);
            let hexes = hexes.fold(0, |a: Mask, h| a | 1 << h);
            format!(
                "{{\"moves\":{},\"hexes\":{},\"lead\":{:.1},\"own\":{:.1},\"lines\":{},\"asked\":{}}}",
                list(a.plan.moves(), |m| text(&m.on(map).to_string())),
                list(Bits(hexes), |h| h.to_string()),
                a.value.lead,
                a.value.own,
                a.lines,
                is_about(a.plan.moves(), &h.asked)
            )
        });
        let seconds = h.took.unwrap_or_else(|| h.start.elapsed().as_secs_f32());
        format!(
            "{{\"version\":{},\"done\":{},\"seconds\":{seconds:.0},\"most\":{},\"asked\":{},\"best\":{best}}}",
            h.version,
            h.took.is_some(),
            h.most.as_secs(),
            h.asked.last().map_or("null".into(), |m| text(&m.on(map).to_string()))
        )
    }
}

impl Game {
    /// `clockwise` is the turn order of games saved before 28 December 2026,
    /// `loose` the rule for the second spade of those before the 30th.
    fn new(
        seed: u64,
        human: usize,
        choose: bool,
        clockwise: bool,
        extra: bool,
        landscapes: bool,
        map: u32,
        loose: bool,
        net: Option<Bot>,
    ) -> Game {
        let mut rng = Rng::new(seed);
        let factions = if choose { vec![] } else { random_factions(&mut rng) };
        let pass_order = !clockwise;
        let tiles = if extra { Extra::ALL } else { Extra::default() };
        let cfg = Config {
            factions,
            pass_order,
            extra: tiles,
            landscapes,
            map,
            loose_spades: loose,
            ..Config::new(4)
        };
        let state = State::new(&cfg, &mut rng);
        let (history, log, steps) = (vec![], vec![], vec![]);
        let (decision, paused, go) = (None, false, false);
        let version = 0;
        Game {
            state,
            human,
            version,
            history,
            decision,
            net,
            log,
            steps,
            seed,
            choose,
            clockwise,
            extra,
            landscapes,
            map,
            paused,
            go,
            persistent: false,
        }
    }
    /// Whether the bots share what they read; only big networks can.
    fn shares(&self) -> bool {
        self.persistent && matches!(self.net, Some(Bot::Big(..)))
    }
    /// Plays a saved game again, from what `/state` said about it.
    fn open(text: &str, net: Option<Bot>) -> Option<Game> {
        let number = |text: &str, key: &str| -> Option<u64> {
            let rest = &text[text.find(&format!("\"{key}\":"))? + key.len() + 3..];
            rest[..rest.find(|c: char| !c.is_ascii_digit())?].parse().ok()
        };
        let (seed, human) = (number(text, "seed")?, number(text, "human")? as usize);
        // No move has a quote or a bracket like this in it.
        let log = &text[text.find("\"log\":[")? + 7..];
        let log: Vec<&str> = log[..log.find("\"]]")?].split("\"],").collect();
        let log: Vec<&str> = log.iter().filter_map(|l| Some(l.split_once(",\"")?.1)).collect();
        // Moves of one step belong together; steps without any are the game's.
        let steps = text[text.find("\"steps\":[")?..].split("\"from\":").skip(1);
        let steps: Vec<(usize, usize)> = steps
            .filter_map(|s| Some((number(&format!("\"a\":{s}"), "a")?, number(s, "to")?)))
            .map(|(a, b)| (a as usize, b as usize))
            .collect();
        let clockwise = !text.contains("\"passOrder\":true");
        let extra = text.contains("\"extraTiles\":true");
        let lands = text.contains("\"landscapes\":true");
        // Games from before there was a choice are on the original map.
        let map = match text.split_once("\"map\":\"") {
            Some((_, rest)) => find_map(rest.split('"').next()?)?,
            None => BASE_MAP,
        };
        for (loose, choose) in [(false, false), (false, true), (true, false), (true, true)] {
            let net = net.clone();
            let mut game = Game::new(seed, human, choose, clockwise, extra, lands, map, loose, net);
            let all = steps.iter().filter(|s| s.0 < s.1).all(|&(from, to)| {
                let (mut s, mut moves) = (game.state, vec![]);
                for text in log.get(from..to).unwrap_or(&[]) {
                    let mut legal = MoveList::new();
                    s.legal_moves(&mut legal);
                    let Some(&m) = legal.iter().find(|m| m.on(s.map()).to_string() == **text)
                    else {
                        return false;
                    };
                    s.apply(m);
                    moves.push(m);
                }
                let (old, mine) = (game.save(), game.state.to_move() == human);
                let played = !moves.is_empty() && game.play(&moves);
                if played && mine {
                    game.history.push(old);
                }
                played
            });
            if all {
                return Some(game);
            }
        }
        None
    }
    fn play(&mut self, moves: &[Move]) -> bool {
        let before = self.state;
        let seat = before.to_move();
        for &m in moves {
            if self.state.try_apply(m).is_err() {
                self.state = before;
                return false;
            }
        }
        let from = self.log.len();
        for m in moves {
            self.log.push(Entry {
                seat,
                round: before.round,
                text: m.on(before.map()).to_string(),
            });
        }
        let outlook = self.outlook();
        let judged = if seat == self.human { self.judge(&before) } else { None };
        self.record(&before, seat, moves, from, outlook, judged);
        self.version += 1;
        true
    }
    /// Whether a bot's turn is held up until the person says go. Answers such
    /// as accepting power belong to the turn before and never wait.
    fn waits(&self) -> bool {
        let s = &self.state;
        if !self.paused || self.go || s.is_over() || s.to_move() == self.human {
            return false;
        }
        if s.phase != Phase::Actions {
            return true;
        }
        let mut moves = MoveList::new();
        s.legal_moves(&mut moves);
        s.pending().is_none() && !moves.iter().any(|&m| m == Move::EndTurn)
    }
    fn save(&self) -> Saved {
        let (log, steps) = (self.log.len(), self.steps.len());
        Saved { state: self.state, log, steps, decision: self.decision }
    }
    fn restore(&mut self, old: Saved) {
        self.state = old.state;
        self.decision = old.decision;
        self.log.truncate(old.log);
        self.steps.truncate(old.steps);
        self.go = false;
        self.version += 1;
    }
    /// What the network expects now, without reading ahead.
    fn outlook(&self) -> Option<[[f32; 2]; 4]> {
        let (mind, s) = (self.net.as_ref()?.mind()?.0, &self.state);
        if s.players().iter().any(|p| p.faction == NONE) {
            return None;
        }
        Some(std::array::from_fn(|i| {
            let [own, others, _] = mind.predict(s, i);
            [s.players()[i].vp as f32 + own, margin(s, i) + own - others]
        }))
    }
    /// Once the person completed a decision, compares it with the network's
    /// favourite. A decision can take several moves, such as converting first.
    fn judge(&mut self, before: &State) -> Option<Judged> {
        let bot = self.net.clone()?;
        let mind = bot.mind()?.0;
        let start = *self.decision.get_or_insert(*before);
        let (s, seat) = (&self.state, self.human);
        let mut list = vec![];
        plans(&start, &mut list);
        // Spades from cults right after passing still belong to it.
        let next_round = s.round != start.round && s.pending().is_none();
        let elsewhere = s.is_over() || s.to_move() != seat || next_round;
        if !elsewhere && !list.iter().any(|p| p.after == *s) {
            return None;
        }
        self.decision = None;
        if list.len() < 2 || start.players().iter().any(|p| p.faction == NONE) {
            return None;
        }
        let chosen = mind.shortlist(&start, &list, 12);
        let list: Vec<_> = chosen.iter().map(|&k| list[k]).collect();
        let out = mind.predict_plans(&start, &list, seat);
        let lead = |s: &State, o: [f32; OUT]| margin(s, seat) + o[0] - o[1];
        let rated = list.iter().zip(&out).map(|(p, &o)| (lead(&p.after, o), p));
        let (best, plan) = rated.max_by(|a, b| a.0.total_cmp(&b.0))?;
        let played = lead(s, mind.predict(s, seat));
        let favourite = plan.moves().iter().map(|m| m.on(start.map()).to_string()).collect();
        Some(Judged { loss: (best - played).max(0.0), favourite })
    }
    fn record(
        &mut self,
        before: &State,
        seat: usize,
        moves: &[Move],
        from: usize,
        outlook: Option<[[f32; 2]; 4]>,
        judged: Option<Judged>,
    ) {
        let s = &self.state;
        let round = before.round;
        let mut change: [Change; 4] =
            std::array::from_fn(|i| Change::new(&before.players()[i], &s.players()[i]));
        let hexes =
            moves.iter().flat_map(|&m| place_of(s.map(), m).1).fold(0, |a: Mask, h| a | 1 << h);
        // Income, cult rewards and final scoring come with the last move of a
        // round, but are not its doing: they get a step of their own.
        let title = if s.is_over() {
            "Final scoring"
        } else if s.phase == Phase::CultSpades && before.phase != Phase::CultSpades {
            "Cult rewards"
        } else if s.round != round && before.phase == Phase::CultSpades {
            "Income"
        } else if s.round > 1 && s.round != round {
            "Cult rewards and income"
        } else if s.round != round {
            "Income"
        } else {
            ""
        };
        let mut between = None;
        if !title.is_empty() {
            let mut rest = change;
            let finals = s.final_scores();
            for (i, (own, rest)) in change.iter_mut().zip(&mut rest).enumerate() {
                let vp = if s.is_over() { finals[i].total() } else { 0 };
                // Of the last move only its points and the coins on the card
                // that was taken stay with it.
                let mut coins = 0;
                if let (true, Some(&Move::Pass(card))) = (i == seat, moves.last()) {
                    coins = before.bonus_coins.get(card as usize).map_or(0, |&c| c as i16);
                }
                own.amounts = [own.amounts[0] - vp, coins, 0, 0, 0, 0, 0, 0, 0, 0];
                own.bowls[1] = own.bowls[0];
                rest.amounts[0] = vp;
                rest.amounts[1] -= coins;
            }
            let to = self.log.len();
            between = Some(Step {
                seat: None,
                round,
                title,
                from: to,
                to,
                hexes: 0,
                change: rest,
                outlook,
                judged: None,
            });
        }
        let to = self.log.len();
        self.steps.push(Step {
            seat: Some(seat),
            round,
            title: "",
            from,
            to,
            hexes,
            change,
            outlook,
            judged,
        });
        self.steps.extend(between);
    }
    /// What the person can do now: each option is a list of moves.
    fn options(&self) -> Vec<Vec<Move>> {
        let s = &self.state;
        if s.is_over() || s.to_move() != self.human {
            return vec![];
        }
        let mut buf = MoveList::new();
        s.legal_moves(&mut buf);
        let mut all: Vec<Vec<Move>> = buf.iter().map(|&m| vec![m]).collect();
        all.extend(by_converting(s));
        all
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}\n\n{USAGE}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let (mut bot, mut think, mut port) = (Bot::Greedy, 1.0f64, 7878u16);
    let (mut hint, mut saved) = (60u64, None);
    let (mut extra, mut landscapes) = (true, true);
    let mut map = BASE_MAP;
    let mut args = std::env::args().skip(1);
    while let Some(k) = args.next() {
        if k == "--help" {
            println!("{USAGE}");
            return Ok(());
        }
        // Both were off before 30 December, so those options are still allowed.
        match k.as_str() {
            "--extra-tiles" | "--no-extra-tiles" => {
                extra = k == "--extra-tiles";
                continue;
            }
            "--landscapes" | "--no-landscapes" => {
                landscapes = k == "--landscapes";
                continue;
            }
            _ => {}
        }
        let v = args.next().ok_or(format!("{k} needs a value"))?;
        let bad = |_| format!("not a number: {v}");
        match k.as_str() {
            "--bot" => bot = Bot::parse(&v)?,
            "--think" => think = v.parse().map_err(|_| format!("not a number: {v}"))?,
            "--hint" => hint = v.parse().map_err(bad)?,
            "--game" => saved = Some(v),
            "--map" => map = find_map(&v).ok_or(format!("unknown map: {v}"))?,
            "--port" => port = v.parse().map_err(bad)?,
            _ => return Err(format!("unknown option: {k}")),
        }
    }
    if !(0.0..=600.0).contains(&think) {
        return Err("--think takes 0 to 600 seconds".into());
    }
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let threads = threads.saturating_sub(2).max(1);
    if think > 0.0 && matches!(bot, Bot::Net(..) | Bot::Big(..)) {
        let budget = Budget::Time(Duration::from_secs_f64(think), threads);
        bot = bot.reading_ahead(Some(budget));
    }
    let listener =
        TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("port {port}: {e}"))?;
    let net = bot.mind().is_some().then(|| bot.clone());
    let game = match saved {
        None => {
            Game::new(clock() % 1_000_000_000, 0, true, false, extra, landscapes, map, false, net)
        }
        Some(path) => {
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
            Game::open(&text, net).ok_or(format!("{path}: not a saved game"))?
        }
    };
    let shared = Arc::new(Shared {
        game: Mutex::new(game),
        changed: Condvar::new(),
        bot,
        hint: Mutex::new(None),
        hint_time: Duration::from_secs(hint),
        threads,
    });
    let worker = shared.clone();
    std::thread::spawn(move || play_bots(&worker));
    println!("Open http://localhost:{port} in your browser. Ctrl+C here stops the game.");
    for stream in listener.incoming().flatten() {
        let shared = shared.clone();
        std::thread::spawn(move || {
            // A browser that went away is no reason to stop.
            let _ = answer(stream, &shared, port);
        });
    }
    Ok(())
}

fn clock() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros() as u64)
}

fn play_bots(shared: &Shared) {
    let mut t = Thinker::default();
    let mut rng = Rng::new(clock());
    let mut memory: Option<Memory> = None;
    // The version in which nothing was left to read for the person's turn.
    let mut rested = None;
    let mut game = shared.game.lock().unwrap();
    loop {
        let big = match &shared.bot {
            Bot::Big(big, budget, set) if game.persistent => Some((big, *budget, *set)),
            _ => None,
        };
        if big.is_none() || game.state.is_over() {
            (memory, rested) = (None, None);
        }
        let turn = !game.state.is_over() && game.state.to_move() != game.human;
        let wanted = big.and_then(|_| shared.hint_wanted(game.version));
        let rests = rested == Some(game.version) && wanted.is_none();
        let idle = big.is_none() || game.state.is_over() || rests;
        if !turn && idle {
            game = shared.changed.wait(game).unwrap();
            continue;
        }
        if !turn && wanted.is_none() && shared.hinting() {
            // Advice that was asked for before the bots shared anything.
            game = shared.changed.wait_timeout(game, Duration::from_millis(200)).unwrap().0;
            continue;
        }
        let (state, version) = (game.state, game.version);
        // In the middle of the person's decision: from where it started.
        let from = if turn { state } else { game.decision.unwrap_or(state) };
        drop(game);
        let plan = if let Some((big, budget, set)) = big {
            let m = memory.get_or_insert_with(|| Memory::new(big, &from, set, !turn));
            m.follow(big, &from, !turn);
            if let Some((stop, asked, most)) = wanted {
                let show = |best: &[Advice]| shared.update_hint(&stop, best, false);
                let best = m.advise(big, &state, &asked, most, &stop, show);
                shared.update_hint(&stop, &best, true);
                game = shared.game.lock().unwrap();
                continue;
            }
            if !turn {
                let same = || {
                    let game = shared.game.lock().unwrap();
                    game.version == version && game.persistent && !shared.hinting()
                };
                if !m.read(big, same) {
                    rested = Some(version);
                }
                game = shared.game.lock().unwrap();
                continue;
            }
            think(m, big, budget);
            plans(&state, &mut t.plans);
            t.plans[pick(&m.verdicts()).plan]
        } else {
            *t.choose(&shared.bot, &state, &mut rng)
        };
        game = shared.game.lock().unwrap();
        // The move is ready by now, so "next move" is answered at once.
        while game.version == version && game.waits() {
            game = shared.changed.wait(game).unwrap();
        }
        // Undo or a new game may have come in between.
        if game.version == version && game.state == state {
            game.play(plan.moves());
            game.go = false;
        }
    }
}

/// A bot's own time, on top of what was read before.
fn think(m: &mut Memory, big: &Big, budget: Budget) {
    if m.verdicts().len() < 2 {
        return;
    }
    let start = Instant::now();
    if let Budget::Time(time, _) = budget {
        m.read(big, || start.elapsed() < time);
    }
}

// -------------------------------------------------------------------- http

fn answer(stream: TcpStream, shared: &Arc<Shared>, port: u16) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut input = BufReader::new(stream.try_clone()?).take(64 * 1024);
    let mut line = String::new();
    input.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let (method, target) =
        (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
    // Only pages served from here may talk to the game.
    let own = [format!("localhost:{port}"), format!("127.0.0.1:{port}")];
    let (mut host_ok, mut origin_ok) = (false, true);
    loop {
        let mut h = String::new();
        if input.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
        let Some((name, value)) = h.split_once(':') else { continue };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "host" => host_ok = own.iter().any(|o| o == value),
            "origin" => origin_ok = own.iter().any(|o| value.strip_prefix("http://") == Some(o)),
            _ => {}
        }
    }
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let number = |key: &str| {
        let hit = query.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == key);
        hit.and_then(|(_, v)| v.parse::<u64>().ok())
    };
    const JSON: &str = "application/json";
    let (status, kind, body) = if !host_ok || !origin_ok {
        ("403 Forbidden", JSON, "{}".to_string())
    } else {
        match (method.as_str(), path) {
            ("GET", "/") => ("200 OK", "text/html; charset=utf-8", PAGE.to_string()),
            ("GET", "/state") => {
                let game = shared.game.lock().unwrap();
                let same = number("v") == Some(game.version) && number("seed") == Some(game.seed);
                ("200 OK", JSON, if same { "{}".into() } else { describe(&game) })
            }
            ("GET", "/hint") => ("200 OK", JSON, shared.describe_hint()),
            ("POST", "/hint" | "/ask") => {
                let option =
                    (path == "/ask").then(|| number("i").map_or(usize::MAX, |i| i as usize));
                shared.give_hint(number("v").unwrap_or(u64::MAX), option);
                ("200 OK", JSON, shared.describe_hint())
            }
            (
                "POST",
                "/move" | "/undo" | "/new" | "/restart" | "/pause" | "/next" | "/persistent",
            ) => {
                let mut game = shared.game.lock().unwrap();
                let before = game.version;
                match path {
                    "/move" => {
                        let options = game.options();
                        let pick = number("i").and_then(|i| options.get(i as usize));
                        if let (Some(moves), true) = (pick, number("v") == Some(game.version)) {
                            let old = game.save();
                            if game.play(moves) {
                                game.history.push(old);
                            }
                        }
                    }
                    "/undo" => {
                        if let Some(old) = game.history.pop() {
                            game.restore(old);
                        }
                    }
                    "/pause" => {
                        game.paused = number("on") == Some(1);
                        game.go = false;
                    }
                    "/persistent" => {
                        game.persistent = number("on") == Some(1);
                        // Another thread would have to go on with it.
                        shared.drop_hint();
                    }
                    "/next" => {
                        if number("v") == Some(game.version) && game.waits() {
                            game.go = true;
                        }
                    }
                    _ => {
                        let (extra, lands) = if path == "/restart" {
                            (game.extra, game.landscapes)
                        } else {
                            (number("extra") != Some(0), number("landscapes") != Some(0))
                        };
                        let (seed, seat, choose, clockwise, map) = if path == "/restart" {
                            (game.seed, game.human, game.choose, game.clockwise, game.map)
                        } else {
                            let seat = number("seat").unwrap_or(0).min(3) as usize;
                            let seed = number("seed").unwrap_or_else(clock) % 1_000_000_000;
                            let map = number("map").filter(|&m| m < MAPS.len() as u64);
                            let map = map.map_or(BASE_MAP, |m| m as u32);
                            (seed, seat, number("random") != Some(1), false, map)
                        };
                        let (version, paused) = (game.version + 1, game.paused);
                        let persistent = game.persistent;
                        let net = game.net.take();
                        let new =
                            Game::new(seed, seat, choose, clockwise, extra, lands, map, false, net);
                        *game = Game { version, paused, persistent, ..new };
                    }
                }
                if game.version != before {
                    shared.drop_hint();
                }
                shared.changed.notify_all();
                ("200 OK", JSON, describe(&game))
            }
            _ => ("404 Not Found", JSON, "{}".to_string()),
        }
    };
    let mut out = stream;
    write!(
        out,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nX-Frame-Options: DENY\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    out.write_all(body.as_bytes())
}

// -------------------------------------------------------------------- json

fn text(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if (c as u32) < 32 => write!(out, "\\u{:04x}", c as u32).unwrap(),
            c => out.push(c),
        }
    }
    out + "\""
}
fn list<T>(items: impl IntoIterator<Item = T>, f: impl FnMut(T) -> String) -> String {
    format!("[{}]", items.into_iter().map(f).collect::<Vec<_>>().join(","))
}
fn names(items: &[&str]) -> String {
    list(items, |n| text(n))
}

/// Which part of the page a move belongs to, and the hexes it is about.
fn place_of(map: &Map, m: Move) -> (&'static str, Vec<u8>) {
    use Move::*;
    let bridge = |b: u8| vec![map.links()[b as usize].0, map.links()[b as usize].1];
    match m {
        Place(h) => ("place", vec![h]),
        Build(h) | WitchRide(h) | SwarmUpgrade(h) | RiverTown(h) | Landscape(h)
        | SandstormCamp(h) => ("hex", vec![h]),
        Transform { hex, .. } | Upgrade { hex, .. } | Sandstorm { hex, .. } => ("hex", vec![hex]),
        PowerBridge(b) | EngineerBridge(b) => ("hex", bridge(b)),
        Burn | Convert(_) => ("convert", vec![]),
        SendPriest { .. } => ("priest", vec![]),
        PowerAction(_) => ("power", vec![]),
        BonusSpade | BonusCult(_) | FavorCult(_) | GiantSpades | AurenCult(_) | DoubleTurn => {
            ("special", vec![])
        }
        AdvanceShipping | AdvanceDigging => ("track", vec![]),
        Pass(_) => ("pass", vec![]),
        PickFaction(_) => ("faction", vec![]),
        PickBonus(_) => ("card", vec![]),
        EndTurn | Stop => ("end", vec![]),
        Leech(_) | LeechCoin | TakeFavor(_) | TakeTown(_) | CultStep(_) | TownPoints
        | TownCult(_) | Ordain(_) => ("choice", vec![]),
    }
}

/// What a faction can do from the start, what its stronghold adds, and whether
/// that is an action to take once per round.
const POWERS: [(&str, &str, bool); FACTION_COUNT] = [
    // Alchemists
    (
        "Any time: 1 VP to 1 coin, or 2 coins to 1 VP",
        "12 power at once; then 2 power per spade",
        false,
    ),
    // Darklings
    ("Pay 1 priest per spade, for 2 VP each", "At once: turn up to 3 workers into priests", false),
    // Dwarves
    ("Tunnel over 1 hex for 2 workers: 4 VP", "Tunnels cost only 1 worker", false),
    // Engineers
    (
        "Extra action: a bridge for 2 workers",
        "When passing: 3 VP per bridge between your buildings",
        false,
    ),
    // Halflings
    ("1 VP per spade", "At once: 3 spades, and you may build on one of the hexes", false),
    // Cultists
    (
        "If a neighbour takes power from your building: 1 step on a cult. If all decline: 1 power",
        "7 VP at once",
        false,
    ),
    // Nomads
    (
        "Start with 3 dwellings",
        "Sandstorm: turn a hex next to you into yellow, and you may build",
        true,
    ),
    // Fakirs
    ("Fly over 1 hex for 1 priest: 4 VP", "Fly over 2 hexes", false),
    // Giants
    ("Every hex costs exactly 2 spades", "2 free spades, and you may build", true),
    // Chaos Magicians
    ("Start with 1 dwelling; 2 favor tiles at a time", "Take two actions in a row", true),
    // Swarmlings
    ("3 extra workers per town", "Upgrade a dwelling to a trading house for free", true),
    // Mermaids
    ("A town may cross 1 river hex", "1 step of shipping at once", false),
    // Witches
    ("5 extra VP per town", "A free dwelling on any green hex", true),
    // Auren
    ("Nothing special before the stronghold", "A favor tile at once; then 2 steps on a cult", true),
];

/// The special landscapes: what a player must have first, and what they do.
const LANDSCAPES: [(&str, &str); FACTION_COUNT] = [
    // Alchemists
    ("stronghold", "At once: 1 step of shipping and 1 of digging, each without the priest"),
    // Darklings
    ("stronghold", "Counts as a dwelling for tiles that give VP for those"),
    // Dwarves
    ("", "Tunnel over 2 hexes from here; use spades from cults for a free tunnel, without points"),
    // Engineers
    ("", "Bridges from here may also go over land, between two hexes"),
    // Halflings
    ("stronghold", "Hexes next to it cost 1 spade less, but at least 1"),
    // Cultists
    ("", "Wins ties on every cult at the end of the game"),
    // Nomads
    ("trading house", "When a neighbour builds next to it: 1 coin instead of power, if you like"),
    // Fakirs
    ("", "2 coins after every carpet flight"),
    // Giants
    ("temple", "At once: 1 free step of digging, with its 6 VP"),
    // Chaos Magicians
    ("", "Free on any empty red hex, when you build your stronghold"),
    // Swarmlings
    (
        "sanctuary",
        "Its town gets another tile at 14, 21 and 28 power, or 12, 18 and 24 with favor tile 5",
    ),
    // Mermaids
    ("", "Goes on a river hex next to your buildings, for 1 spade"),
    // Witches
    ("2 temples", "For every new town: 5 VP or 3 steps on a cult"),
    // Auren
    ("", "4 VP whenever you reach the top of a cult"),
];

/// The fixed part of a player's board: costs, and the income each building
/// brings once it is on the map.
fn faction_board(faction: u8) -> String {
    let d = &FACTIONS[faction as usize];
    let (power, stronghold, action) = POWERS[faction as usize];
    let (needs, land) = LANDSCAPES[faction as usize];
    let gain = |c: u8, w: u8, p: u8, pw: u8| format!("[{c},{w},{p},{pw}]");
    let step = |x: &[u8], k: usize| x[k + 1] - x[k];
    let tracks = [
        list(0..MAX_DWELLINGS as usize, |k| gain(0, step(&d.dwelling_workers, k), 0, 0)),
        list(0..MAX_TRADING as usize, |k| {
            gain(step(&d.trading_coins, k), 0, 0, step(&d.trading_power, k))
        }),
        list(0..MAX_TEMPLES as usize, |k| {
            gain(0, 0, step(&d.temple_priests, k), step(&d.temple_power, k))
        }),
        list([&d.stronghold], |i| gain(i.coins, i.workers, i.priests, i.power)),
        list([d.sanctuary_priests], |p| gain(0, 0, p, 0)),
    ];
    format!(
        "{{\"cost\":{},\"tracks\":[{}],\"base\":{},\"maxShip\":{},\"maxDig\":{},\"digCoins\":{},\
         \"power\":{},\"stronghold\":{},\"action\":{action},\"landscape\":[{},{},{}]}}",
        list(d.cost, |(w, c)| format!("[{w},{c}]")),
        tracks.join(","),
        d.dwelling_workers[0],
        d.max_ship,
        d.max_dig,
        d.dig_coins,
        text(power),
        text(stronghold),
        text(LANDSCAPE_NAMES[faction as usize]),
        text(needs),
        text(land)
    )
}

fn question(s: &State) -> String {
    match s.pending() {
        Some(Pending::Leech { player, amount, .. }) => {
            match s.leech_gain(player as usize, amount) {
                0 => "A neighbour built next to your Trading Camp".into(),
                g => format!("A neighbour built. Gain {g} power for {} VP?", g - 1),
            }
        }
        Some(Pending::Spades { count, build: false, .. }) if s.phase == Phase::Actions => {
            format!("Use what is left on another hex, without a dwelling ({count} left)")
        }
        Some(Pending::Spades { count, .. }) => format!("Use your spades ({count} left)"),
        Some(Pending::MayBuild { hex, .. }) => format!("Build on {}?", s.map().hex_name(hex)),
        Some(Pending::Favor { .. }) => "Choose a favor tile".into(),
        Some(Pending::Town { .. }) => "You founded a town: choose its tile".into(),
        Some(Pending::Growth { .. }) => "Your town grew: choose another tile".into(),
        Some(Pending::TownReward { .. }) => "What do you want for the new town?".into(),
        Some(Pending::Workshop { .. }) => "Gloomy Workshop: advance without a priest".into(),
        Some(Pending::Portal { .. }) => "Place your Chaos Portal on a red hex".into(),
        Some(Pending::Keys { .. }) => "Which cult should reach the top?".into(),
        Some(_) => "Choose".into(),
        None => match s.phase {
            Phase::Factions => "Choose your faction".into(),
            Phase::Placement => "Place a dwelling on a marked hex".into(),
            Phase::BonusCards => "Choose a bonus card".into(),
            _ => "Your turn".into(),
        },
    }
}

fn describe(g: &Game) -> String {
    let (s, map) = (&g.state, g.state.map());
    let hexes = list(0..HEXES as u8, |h| {
        let (r, c) = row_col(h);
        // -1 for river and -2 for what is not on the map.
        let none = if map.river >> h & 1 == 1 { -1 } else { -2 };
        let color = s.land.iter().position(|m| m >> h & 1 == 1).map_or(none, |c| c as i32);
        let owner = s.players().iter().position(|p| p.all >> h & 1 == 1);
        let kind = owner.map_or(-1, |i| {
            let p = &s.players()[i];
            if p.trading >> h & 1 == 1 {
                1
            } else if p.temples >> h & 1 == 1 {
                2
            } else if p.stronghold == h {
                3
            } else if p.sanctuary == h {
                4
            } else if p.landscape == h {
                5
            } else {
                0
            }
        });
        let owner = owner.map_or(-1, |i| i as i32);
        let town = s.players().iter().any(|p| p.towned >> h & 1 == 1) as u8;
        format!("[{r},{c},{color},{owner},{kind},{town}]")
    });
    let finals = s.final_scores();
    let players = list(0..4, |i: usize| {
        let p = &s.players()[i];
        if p.faction == NONE {
            return format!("{{\"faction\":null,\"vp\":{}}}", p.vp);
        }
        let f = &finals[i];
        let next = s.next_income(i).map_or("null".into(), |n| {
            let amounts =
                |x: &Income| format!("[{},{},{},{}]", x.coins, x.workers, x.priests, x.power);
            format!(
                "{{\"regular\":{},\"card\":{},\"cult\":{},\"spades\":{}}}",
                amounts(&n.regular),
                n.card_known,
                amounts(&n.cult),
                n.cult_spades
            )
        });
        let bridges = list(&p.bridges[..p.bridge_count as usize], |&b| {
            let (u, v) = map.links()[b as usize];
            format!("[{u},{v}]")
        });
        format!(
            "{{\"faction\":{},\"color\":{},\"vp\":{},\"coins\":{},\"workers\":{},\"priests\":{},\"placed\":{},\
             \"bowls\":{:?},\"ship\":{},\"level\":{},\"dig\":{},\"cults\":{:?},\"towns\":{},\"carpet\":{},\"landscape\":{},\"passed\":{},\
             \"card\":{},\"favors\":{},\"built\":{:?},\"used\":{:?},\"def\":{},\"bridges\":{bridges},\
             \"final\":[{},{},{},{}],\"next\":{next}}}",
            text(p.def().name),
            p.def().color,
            p.vp,
            p.coins,
            p.workers,
            p.priests,
            p.priests_out,
            p.bowls,
            p.shipping(),
            p.ship,
            p.dig,
            p.cults,
            p.towns,
            p.carpet,
            p.has_landscape(),
            p.passed,
            if p.bonus == NONE { "null".into() } else { p.bonus.to_string() },
            list(Bits(p.favors as Mask), |f| f.to_string()),
            [
                p.dwellings().count_ones(),
                p.trading.count_ones(),
                p.temples.count_ones(),
                p.has_stronghold() as u32,
                p.has_sanctuary() as u32,
            ],
            [USED_STRONGHOLD, USED_BONUS, USED_FAVOR].map(|b| (p.used & b != 0) as u8),
            faction_board(p.faction),
            f.network_size,
            f.network,
            f.cults.iter().sum::<i16>(),
            f.resources
        )
    });
    let options = list(g.options(), |moves| {
        let last = *moves.last().unwrap();
        let (kind, at) = place_of(map, last);
        let first: Vec<String> =
            moves[..moves.len() - 1].iter().map(|m| m.on(map).to_string()).collect();
        // "burn 1 power" three times reads better as one line.
        let mut pay: Vec<(String, u32)> = vec![];
        for m in first {
            match pay.last_mut() {
                Some((t, n)) if *t == m => *n += 1,
                _ => pay.push((m, 1)),
            }
        }
        let pay: Vec<String> =
            pay.into_iter().map(|(t, n)| if n > 1 { format!("{n}x {t}") } else { t }).collect();
        format!(
            "{{\"text\":{},\"kind\":\"{kind}\",\"at\":{at:?},\"pay\":{}}}",
            text(&last.on(map).to_string()),
            text(&pay.join(", "))
        )
    });
    let steps = list(&g.steps, |t| {
        let change = list(&t.change, |c| {
            if c.nothing() {
                "null".into()
            } else {
                format!("[{:?},{:?},{:?}]", c.amounts, c.bowls[0], c.bowls[1])
            }
        });
        let hexes = list(Bits(t.hexes), |h| h.to_string());
        let seat = t.seat.map_or(-1, |i| i as i32);
        let title = text(t.title);
        let outlook = t.outlook.map_or("null".into(), |o| {
            list(o, |[points, lead]| format!("[{points:.1},{lead:.1}]"))
        });
        let judged = t.judged.as_ref().map_or("null".into(), |j| {
            format!("[{:.1},{}]", j.loss, list(&j.favourite, |m| text(m)))
        });
        format!(
            "{{\"seat\":{seat},\"round\":{},\"title\":{title},\"from\":{},\"to\":{},\
             \"hexes\":{hexes},\"change\":{change},\"outlook\":{outlook},\"judged\":{judged}}}",
            t.round, t.from, t.to
        )
    });
    let log = list(&g.log, |e| format!("[{},{},{}]", e.seat, e.round, text(&e.text)));
    format!(
        "{{\"version\":{},\"seed\":{},\"human\":{},\"mover\":{},\"over\":{},\"round\":{},\
         \"question\":{},\"undo\":{},\"hints\":{},\"asks\":{},\"paused\":{},\"persistent\":{},\"waits\":{},\"hexes\":{hexes},\"players\":{players},\
         \"options\":{options},\"log\":{log},\"steps\":{steps},\"order\":{:?},\"passOrder\":{},\"extraTiles\":{},\"landscapes\":{},\
         \"map\":\"{}\",\"top\":{},\"maps\":{},\
         \"scoring\":{},\"cards\":{},\"coins\":{:?},\"favorsLeft\":{:?},\"townsLeft\":{:?},\
         \"powerUsed\":{},\"spaces\":{:?},\
         \"cardNames\":{},\"favorNames\":{},\"townNames\":{},\"powerNames\":{},\"powerCost\":{:?}}}",
        g.version,
        g.seed,
        g.human,
        if s.is_over() { -1 } else { s.to_move() as i32 },
        s.is_over(),
        s.round,
        text(&question(s)),
        !g.history.is_empty(),
        g.net.is_some(),
        matches!(g.net, Some(Bot::Big(..))),
        g.paused,
        // Only big networks can do it.
        match g.net {
            Some(Bot::Big(..)) => g.persistent.to_string(),
            _ => "null".into(),
        },
        g.waits(),
        &s.order[..4],
        !g.clockwise,
        g.extra,
        g.landscapes,
        map.key,
        map.top,
        list(&MAPS, |m| format!("[\"{}\",{}]", m.key, text(m.name))),
        list(s.scoring, |t| text(SCORING[t as usize].name)),
        list(Bits(s.bonus_free as Mask), |b| b.to_string()),
        s.bonus_coins,
        s.favors_left,
        s.towns_left,
        s.power_used,
        s.cult_spaces,
        names(&BONUS_NAMES),
        names(&FAVOR_NAMES),
        names(&TOWN_NAMES),
        names(&ACT_NAMES),
        ACT_COST,
    )
}
