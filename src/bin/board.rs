//! A board in the browser: one person against three bots, or a game played
//! elsewhere, of which the person enters everyone's moves (`Mirror`).
//!
//! Serves a single page and a few JSON endpoints on this computer only. A
//! background thread plays the bots, so the page stays responsive.

use hexterra::ai::big::Big;
use hexterra::ai::bot::{margin, Bot, Thinker};
use hexterra::ai::plan::{by_converting, is_about, plans, Plan};
use hexterra::ai::search::{
    advise, pick, positions_kept, About, Advice, Budget, End, Memory, SHOWN,
};
use hexterra::auction::{Auction, Bid, Dealt, TABLE};
use hexterra::board::*;
use hexterra::data::*;
use hexterra::*;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PAGE: &str = include_str!("board.html");
/// How much the leader counts in `Game::chase`, as `Taste::strong`. Lower numbers won
/// less often against the usual goal (`nets/results/goals-small3.txt`).
const CHASE: f32 = 20.0;
const USAGE: &str = "\
board [options]        play in the browser against three bots, copy a game from
                       elsewhere, or look back at one. Begins with a screen to
                       choose from, unless --game or an option for a new game
                       (map, tiles, landscapes, auction) is given
  --bot NAME           `greedy` or a trained network's file; for a big network
                       BIG.pt, which picks the moves worth reading itself, or
                       BIG.pt+SMALL.net, where the small one does. Without it
                       small3 and big6 are on the starting screen
  --think SECONDS      how long a network reads ahead per decision (default 1);
                       also on the starting screen
  --hint SECONDS       the longest \"Show best move\" may take. Without it there is
                       no limit: it reads on until you move, stop it, or its
                       memory of 2 GB is full
  --game FILE          open a saved game (what /state says), with undo
  --from FILE@MOVE     the finished game that --game goes on from, and at which move
                       as the page counts them, for \"Back to analysis\"
  --map NAME           original, fire-ice-1, fire-ice-2, loon-lakes or fjords; for
                       a new game on the page there is a list to choose from
  --no-extra-tiles     without the extra town tiles, bonus card and round tile;
                       for a new game on the page there is a box
  --no-landscapes      without a special landscape for every faction; also a box
  --auction HOW        players bid for the factions, each with its seat, in the
                       points they start with. What is on offer: `pick` (default),
                       everyone picks one; `random`; `pair`, random with one pair
                       of neighbouring colours. `none`: no auction, everyone
                       chooses a faction. Also in the list for a new game
  --port N             default 7878";

#[derive(Clone)]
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
#[derive(Clone)]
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
    /// From where, and what was played; nothing for the game itself.
    before: State,
    moves: Vec<Move>,
}

/// The network's opinion of a decision the person took.
#[derive(Clone)]
struct Judged {
    /// Points of lead its own favourite would have been worth more.
    loss: f32,
    favourite: Vec<String>,
}

/// To go back to when the person takes a move back.
#[derive(Clone)]
struct Saved {
    state: State,
    log: usize,
    steps: usize,
    decision: Option<State>,
    human: usize,
    auction: Option<Auction>,
}

/// What a new game begins with.
#[derive(Clone, Copy)]
struct Setup {
    seed: u64,
    /// The person's seat, or with an auction their place in its turn order.
    place: usize,
    /// None without an auction.
    auction: Option<Dealt>,
    /// Without an auction: whether everyone chooses a faction, rather than being
    /// dealt one.
    choose: bool,
    /// The turn order of games saved before 28 December 2026.
    clockwise: bool,
    /// With the tiles of the small expansions.
    extra: bool,
    /// With a special landscape for every faction.
    landscapes: bool,
    /// One of `MAPS`.
    map: u32,
    /// The rule for the second spade of games saved before 30 December 2026.
    loose: bool,
    /// For a game played elsewhere, in which the bots only give advice. With an
    /// auction the person enters the bids too.
    mirror: Option<Mirror>,
}

/// How a game that is played elsewhere begins. The person enters all its moves.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Mirror {
    /// In seat order, as are the points they start with. With an auction those
    /// points do not count, nor do the factions if everyone picks one.
    factions: [u8; TABLE],
    points: [i16; TABLE],
    /// The round tiles in order.
    rounds: [u8; ROUNDS as usize],
    /// The bonus cards in the game, one bit each.
    cards: u16,
}
impl Mirror {
    /// From lists of numbers by name, as `numbers_of` finds them. Says what is wrong
    /// if no game can begin like that.
    fn read(part: impl Fn(&str) -> Option<Vec<i16>>) -> Result<Mirror, String> {
        let get =
            |key: &str| part(key).ok_or(format!("The {key} are missing, or not all numbers."));
        let factions: [i16; TABLE] =
            get("factions")?.try_into().map_err(|_| "Four factions are needed.")?;
        if factions.iter().any(|f| !(0..FACTION_COUNT as i16).contains(f)) {
            return Err("There is no such faction.".into());
        }
        let factions = factions.map(|f| f as u8);
        let def = |k: usize| &FACTIONS[factions[k] as usize];
        for (a, b) in (0..TABLE).flat_map(|b| (0..b).map(move |a| (a, b))) {
            if def(a).color == def(b).color {
                let (one, other) = (def(a).name, def(b).name);
                let who = match one == other {
                    true => format!("Seats {} and {} both have {one}", a + 1, b + 1),
                    false => {
                        format!("{one} and {other} are both {}", COLOR_NAMES[def(a).color as usize])
                    }
                };
                return Err(format!("{who}. Every player needs another colour."));
            }
        }
        let points: [i16; TABLE] =
            get("points")?.try_into().map_err(|_| "Four players need points to start with.")?;
        if points.iter().any(|p| !(0..=100).contains(p)) {
            return Err("Players start with 0 to 100 points.".into());
        }
        let rounds: [i16; ROUNDS as usize] =
            get("rounds")?.try_into().map_err(|_| "Six round tiles are needed.")?;
        if rounds.iter().any(|t| !(0..SCORING.len() as i16).contains(t)) {
            return Err("There is no such round tile.".into());
        }
        let rounds = rounds.map(|t| t as u8);
        let name = |t: u8| SCORING[t as usize].name;
        for (a, b) in (0..rounds.len()).flat_map(|b| (0..b).map(move |a| (a, b))) {
            if rounds[a] == rounds[b] {
                let (a, b, tile) = (a + 1, b + 1, name(rounds[a]));
                return Err(format!("Rounds {a} and {b} have the same tile: {tile}."));
            }
        }
        if rounds[4] == 0 || rounds[5] == 0 {
            return Err(format!("This tile can't be in round 5 or 6: {}.", name(0)));
        }
        let list = get("cards")?;
        if list.iter().any(|c| !(0..BONUS_COUNT as i16).contains(c)) {
            return Err("There is no such pass tile.".into());
        }
        let cards = list.iter().fold(0u16, |all, c| all | 1 << c);
        let (n, most) = (cards.count_ones() as usize, TABLE + 3);
        if n != most {
            return Err(format!("With four players {most} pass tiles are in the game, not {n}."));
        }
        Ok(Mirror { factions, points, rounds, cards })
    }
    /// How a game begins that has not begun yet.
    fn of(s: &State) -> Mirror {
        Mirror {
            factions: std::array::from_fn(|i| s.players()[i].faction),
            points: std::array::from_fn(|i| s.players()[i].vp),
            rounds: s.scoring,
            cards: s.bonus_free,
        }
    }
    /// What `read` can read.
    fn describe(&self) -> String {
        let cards: Vec<u8> = Bits(self.cards as Mask).collect();
        let Mirror { factions, points, rounds, .. } = self;
        format!(
            "{{\"factions\":{factions:?},\"points\":{points:?},\"rounds\":{rounds:?},\"cards\":{cards:?}}}"
        )
    }
}

/// A turn of the person to go back to, with the whole game up to there.
#[derive(Clone)]
struct Bookmark {
    id: u64,
    name: String,
    /// Made when going back to another one, so that nothing is lost. Only the
    /// last of those is kept.
    left: bool,
    /// Without bookmarks of its own.
    game: Game,
}

/// One decision in a finished game, to look back at.
struct Turn {
    seat: usize,
    before: State,
    /// What was played, unless that were too many moves for a plan.
    played: Option<Plan>,
    /// How many steps and entries in the log there were before it.
    steps: usize,
    from: usize,
}

/// Looking back at a finished game. Meanwhile the `Game` is as it was then.
#[derive(Clone)]
struct Review {
    /// The whole game, to go back to.
    whole: Arc<Game>,
    turns: Arc<Vec<Turn>>,
    /// The decision that is shown; after the last one it is the end of the game.
    at: usize,
    /// The one from which it came here by only going on to the next one.
    since: usize,
}
impl Review {
    fn turn(&self) -> Option<&Turn> {
        self.turns.get(self.at)
    }
}

#[derive(Clone)]
struct Game {
    setup: Setup,
    /// During an auction nothing happens in it, except that factions are picked;
    /// its seats are what the players bid on.
    state: State,
    /// The person's seat. During an auction their place in that.
    human: usize,
    /// Also kept once it is over.
    auction: Option<Auction>,
    /// What the network expects every seat to end with if all start with as many
    /// points, for the bids.
    ends: Option<[f32; TABLE]>,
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
    /// The bots wait before each of their turns until the person says go.
    paused: bool,
    go: bool,
    /// The bots share what they read, keep it, and read on while the person
    /// thinks.
    persistent: bool,
    /// The bots, and the advice, mind the strongest opponent most.
    chase: bool,
    /// These also stay when a new game begins.
    bookmarks: Vec<Bookmark>,
    /// While the person looks back at the game once it is over.
    review: Option<Review>,
    /// A game from elsewhere that goes on here from some moment: the person only plays
    /// their own seat, and the bots the others.
    resumed: bool,
    /// The finished game that this one goes on from, and at which decision, to look
    /// at that again. Not in saved games.
    origin: Option<(Arc<Game>, usize)>,
    /// The page shows the starting screen: there is no game now.
    idle: bool,
    /// What `mark` was when it was opened from a file, so that there is nothing to save.
    kept: Option<u64>,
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
    /// The longest it may take, if there is a limit.
    most: Option<Duration>,
    /// What was played, when looking back.
    played: Option<Plan>,
    /// Why it is done.
    end: Option<End>,
    /// Lines read for all options compared, also those that are not shown.
    lines: f32,
}

impl Hint {
    fn was_played(&self, a: &Advice) -> bool {
        self.played.as_ref().is_some_and(|p| p.after == a.plan.after)
    }
}

/// What the thread of the bots has to know of a hint.
struct Wanted {
    stop: Arc<AtomicBool>,
    asked: Vec<Move>,
    played: Option<Plan>,
    most: Option<Duration>,
}
impl Wanted {
    /// Works it out with what was read before, in so many positions.
    fn work_out(&self, shared: &Shared, m: &mut Memory, big: &Big, s: &State, room: usize) -> End {
        let about = match &self.played {
            Some(p) => About::Played(p),
            None if self.asked.is_empty() => About::Best,
            None => About::Doing(&self.asked),
        };
        if matches!(about, About::Doing(_)) && m.size() < 1000 {
            // First find out what to compare it with.
            let (begin, most) = (Instant::now(), Duration::from_secs(5));
            let most = self.most.map_or(most, |m| most.min(m / 3));
            m.read(big, || begin.elapsed() < most && !self.stop.load(Ordering::Relaxed));
        }
        let tell = |best: &[Advice]| shared.update_hint(&self.stop, best, None);
        let (best, end) = m.advise(big, s, about, self.most, room, &self.stop, tell);
        shared.update_hint(&self.stop, &best, Some(end));
        end
    }
}

/// Where games are saved.
const GAMES: &str = "games";

/// The networks to choose from on the starting screen.
const BOTS: [(&str, &str); 2] =
    [("small3", "nets/small3/final.pt"), ("big6", "nets/big6/final.pt")];

/// Who plays, or thinks along.
#[derive(Clone)]
struct Seated {
    /// As on the starting screen; empty before anyone was chosen.
    name: String,
    /// Without reading ahead.
    bot: Bot,
    /// Seconds per decision.
    think: f64,
}
impl Seated {
    fn new(name: &str, bot: Bot, think: f64) -> Seated {
        let known = BOTS.iter().find(|(_, file)| *file == name);
        Seated { name: known.map_or(name, |b| b.0).into(), bot, think }
    }
    fn plays(&self, threads: usize) -> Bot {
        let budget = Budget::Time(Duration::from_secs_f64(self.think), threads);
        let reads = self.think > 0.0 && matches!(self.bot, Bot::Net(..) | Bot::Big(..));
        self.bot.clone().reading_ahead(reads.then_some(budget))
    }
}
fn thinking(seconds: &str) -> Result<f64, String> {
    let n = seconds.parse().map_err(|_| format!("not a number: {seconds}"))?;
    match (0.0..=600.0).contains(&n) {
        true => Ok(n),
        false => Err("bots think for 0 to 600 seconds".into()),
    }
}

struct Shared {
    game: Mutex<Game>,
    changed: Condvar,
    /// Lock `game` first, if both are needed.
    seated: Mutex<Seated>,
    /// Who was there at the start, to choose again later.
    first: Seated,
    /// Held while a network is started, or a window to choose a file is open.
    loading: Mutex<()>,
    browsing: Mutex<()>,
    /// Where games are saved.
    folder: PathBuf,
    hint: Mutex<Option<Hint>>,
    /// The longest a hint may take, if there is a limit, and with how many threads.
    hint_time: Option<Duration>,
    threads: usize,
}
impl Shared {
    fn new(game: Game, seated: Seated, hint_time: Option<Duration>, threads: usize) -> Shared {
        Shared {
            game: Mutex::new(game),
            changed: Condvar::new(),
            first: seated.clone(),
            seated: Mutex::new(seated),
            loading: Mutex::new(()),
            browsing: Mutex::new(()),
            folder: GAMES.into(),
            hint: Mutex::new(None),
            hint_time,
            threads,
        }
    }
    fn bot(&self) -> Bot {
        self.seated.lock().unwrap().plays(self.threads)
    }
    /// Whoever `bot` and `think` in a query say, and otherwise whoever is there. Starting
    /// a network takes a while, so never do this while holding the game.
    fn seat(&self, query: &str) -> Result<Seated, String> {
        let now = self.seated.lock().unwrap().clone();
        let think = value(query, "think").map_or(Ok(now.think), thinking)?;
        let name = match value(query, "bot") {
            Some(name) => decode(name),
            None => now.name.clone(),
        };
        if name == now.name {
            return Ok(Seated { think, ..now });
        }
        if name == self.first.name {
            return Ok(Seated { think, ..self.first.clone() });
        }
        let wanted = BOTS.iter().find(|b| b.0 == name);
        let file = wanted.ok_or(format!("there is no bot called {name}"))?.1;
        Ok(Seated { name, bot: Bot::parse(file)?, think })
    }
    /// Begins a new game, or opens a saved one, perhaps with another bot.
    fn begin(&self, path: &str, query: &str) -> Result<(), String> {
        let _one = self.loading.lock().unwrap();
        // First what goes wrong at once.
        let (setup, saved) = match path {
            "/new" => (Some(new_setup(query)?), None),
            _ => {
                let file = decode(value(query, "file").ok_or("no file was chosen")?);
                (None, Some((read_game(Path::new(&file))?, file)))
            }
        };
        let open = |net| match (setup, &saved) {
            (Some(setup), _) => Ok(Game::new(setup, net)),
            (None, Some((text, file))) => {
                Game::open(text, net).ok_or(format!("{file} is not a saved game"))
            }
            (None, None) => unreachable!(),
        };
        open(None)?;
        let seated = self.seat(query)?;
        let bot = seated.plays(self.threads);
        let mut new = open(bot.mind().is_some().then_some(bot))?;
        new.kept = saved.is_some().then(|| new.mark());
        let mut game = self.game.lock().unwrap();
        *self.seated.lock().unwrap() = seated;
        game.put(new);
        if saved.is_some() {
            // Looks back at it, if it is over.
            game.look_at(usize::MAX);
        }
        self.drop_hint();
        self.changed.notify_all();
        Ok(())
    }
    /// Back to the starting screen, perhaps after saving the game under a name.
    fn quit(&self, query: &str) -> Result<(), String> {
        let mut game = self.game.lock().unwrap();
        if let Some(name) = value(query, "save") {
            let whole = game.review.as_ref().map(|r| r.whole.clone());
            self.save(decode(name).trim(), &describe(whole.as_deref().unwrap_or(&game)))?;
        }
        game.bookmarks.clear();
        let setup = Setup { mirror: None, ..game.setup };
        game.put(Game { idle: true, ..Game::new(setup, None) });
        (game.paused, game.chase) = (false, false);
        self.drop_hint();
        self.changed.notify_all();
        Ok(())
    }
    fn save(&self, name: &str, state: &str) -> Result<(), String> {
        let fine = |c: char| c.is_alphanumeric() || " -_".contains(c);
        if name.is_empty() || name.chars().count() > 80 || !name.chars().all(fine) {
            return Err("a name can only have letters, digits, spaces, - and _".into());
        }
        let file = self.folder.join(format!("{name}.json"));
        let write = || {
            std::fs::create_dir_all(&self.folder)?;
            std::fs::File::create_new(&file)?.write_all(state.as_bytes())
        };
        write().map_err(|e| match e.kind() {
            ErrorKind::AlreadyExists => format!("there is a game called {name} already"),
            _ => format!("{}: {e}", file.display()),
        })
    }
    /// What the starting screen has to know.
    fn describe_start(&self) -> String {
        let now = self.seated.lock().unwrap().clone();
        let there = BOTS.iter().filter(|b| Path::new(b.1).exists()).map(|b| b.0.to_string());
        let mut all: Vec<String> = there.collect();
        let first = &self.first.name;
        if !first.is_empty() && !all.contains(first) {
            all.push(first.clone());
        }
        format!(
            "{{\"bots\":{},\"bot\":{},\"think\":{}}}",
            list(all, |b| text(&b)),
            text(&now.name),
            now.think
        )
    }
    /// Starts working on a hint, unless the same one exists already. With an
    /// option, it is about that one, compared with the best others. Looking back at a
    /// game it compares what was played. A hint that was stopped goes on.
    fn give_hint(self: &Arc<Self>, version: u64, option: Option<usize>) {
        let game = self.game.lock().unwrap();
        let s = game.state;
        let Some(net) = game.net.clone().map(|net| game.aimed(net)) else { return };
        if version != game.version || game.idle || game.in_auction() || !game.enters() {
            return;
        }
        let (mut asked, mut most) = (vec![], self.hint_time);
        if let Some(i) = option {
            let Some(moves) = game.options().get(i).cloned() else { return };
            if !matches!(net, Bot::Big(..)) {
                return;
            }
            (asked, most) = (moves, most.map(|m| m / 2));
        }
        let played = game.review.as_ref().and_then(|r| r.turn()?.played);
        let (mut best, mut lines, mut start) = (vec![], 0.0, Instant::now());
        let mut hint = self.hint.lock().unwrap();
        if let Some(old) = hint.as_ref() {
            if old.version == version && old.asked == asked {
                if old.end != Some(End::Stopped) {
                    return;
                }
                (best, lines) = (old.best.clone(), old.lines);
                let spent = Duration::from_secs_f32(old.took.unwrap_or(0.0));
                start = start.checked_sub(spent).unwrap_or(start);
            }
            old.stop.store(true, Ordering::Relaxed);
        }
        // All that big networks read is kept in one place, by the thread of the bots.
        let from_memory = matches!(net, Bot::Big(..));
        let stop = Arc::new(AtomicBool::new(false));
        *hint = Some(Hint {
            version,
            map: s.map(),
            stop: stop.clone(),
            start,
            took: None,
            best,
            from_memory,
            asked,
            most,
            played,
            end: None,
            lines,
        });
        if from_memory {
            self.changed.notify_all();
            return;
        }
        let shared = self.clone();
        std::thread::spawn(move || {
            let Some((mind, set)) = net.mind() else { return };
            let tell = |best: &[Advice]| shared.update_hint(&stop, best, None);
            let (best, end) =
                advise(mind, &s, played.as_ref(), most, shared.threads, set, &stop, tell);
            shared.update_hint(&stop, &best, Some(end));
        });
    }
    /// `stop` tells which hint it is about: there may be a newer one.
    fn update_hint(&self, stop: &Arc<AtomicBool>, best: &[Advice], end: Option<End>) {
        let mut hint = self.hint.lock().unwrap();
        if let Some(h) = hint.as_mut().filter(|h| Arc::ptr_eq(&h.stop, stop)) {
            let (top, rest) = best.split_at(best.len().min(SHOWN));
            h.best = top.to_vec();
            h.lines = best.iter().map(|a| a.lines.max(0.0)).sum();
            let played = rest.iter().find(|a| h.was_played(a)).cloned();
            h.best.extend(played);
            h.end = end;
            h.took = end.map(|_| h.start.elapsed().as_secs_f32());
        }
    }
    /// The hint that the thread of the bots should work out now, if any.
    fn hint_wanted(&self, version: u64) -> Option<Wanted> {
        let hint = self.hint.lock().unwrap();
        let wanted = |h: &&Hint| h.from_memory && h.took.is_none() && h.version == version;
        hint.as_ref().filter(wanted).map(|h| Wanted {
            stop: h.stop.clone(),
            asked: h.asked.clone(),
            played: h.played,
            most: h.most,
        })
    }
    /// The person has seen enough of it.
    fn stop_hint(&self) {
        if let Some(h) = self.hint.lock().unwrap().as_ref() {
            h.stop.store(true, Ordering::Relaxed);
        }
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
                "{{\"moves\":{},\"hexes\":{},\"lead\":{:.1},\"worth\":{:.1},\"own\":{:.1},\"lines\":{},\"asked\":{},\"played\":{}}}",
                list(a.plan.moves(), |m| text(&m.on(map).to_string())),
                list(Bits(hexes), |h| h.to_string()),
                a.value.lead,
                a.value.worth,
                a.value.own,
                a.lines,
                is_about(a.plan.moves(), &h.asked),
                h.was_played(a)
            )
        });
        let seconds = h.took.unwrap_or_else(|| h.start.elapsed().as_secs_f32());
        format!(
            "{{\"version\":{},\"done\":{},\"end\":{},\"lines\":{},\"seconds\":{seconds:.0},\"most\":{},\"asked\":{},\"best\":{best}}}",
            h.version,
            h.took.is_some(),
            h.end.map_or("null".into(), |e| text(&format!("{e:?}").to_lowercase())),
            h.lines,
            h.most.map_or("null".into(), |m| m.as_secs().to_string()),
            h.asked.last().map_or("null".into(), |m| text(&m.on(map).to_string()))
        )
    }
}

impl Game {
    fn new(setup: Setup, net: Option<Bot>) -> Game {
        let mut rng = Rng::new(setup.seed);
        let dealt = match setup.auction {
            Some(how) => how,
            None if setup.choose => Dealt::Picked,
            None => Dealt::Random,
        };
        let mut factions = dealt.factions(&mut rng);
        if let Some(m) = setup.mirror.filter(|_| setup.auction != Some(Dealt::Picked)) {
            factions = m.factions.to_vec();
        }
        let auction = setup.auction.map(|_| Auction::new(factions.clone()));
        let mut extra = if setup.extra { Extra::ALL } else { Extra::default() };
        if let Some(m) = &setup.mirror {
            // Elsewhere these may be in play without the extra town tiles.
            extra.card |= m.cards >> BONUS_SHIP_VP & 1 == 1;
            extra.round |= m.rounds.iter().any(|&t| t as usize >= BASE_SCORING);
        }
        let cfg = Config {
            factions,
            pass_order: !setup.clockwise,
            extra,
            landscapes: setup.landscapes,
            map: setup.map,
            loose_spades: setup.loose,
            ..Config::new(TABLE)
        };
        let mut state = State::new(&cfg, &mut rng);
        if let Some(m) = &setup.mirror {
            (state.scoring, state.bonus_free) = (m.rounds, m.cards);
            if auction.is_none() {
                state.start_with(&m.points);
            }
        }
        Game {
            setup,
            state,
            human: setup.place,
            auction,
            ends: None,
            version: 0,
            history: vec![],
            decision: None,
            net,
            log: vec![],
            steps: vec![],
            paused: false,
            go: false,
            persistent: false,
            chase: false,
            bookmarks: vec![],
            review: None,
            resumed: false,
            origin: None,
            idle: false,
            kept: None,
        }
    }
    /// A number for what happened in the game up to the person's last move, also while
    /// looking back at it. What bots did since then is no loss.
    fn mark(&self) -> u64 {
        let g = self.review.as_ref().map_or(self, |r| &r.whole);
        let mut h = DefaultHasher::new();
        g.setup.seed.hash(&mut h);
        describe_auction(g).hash(&mut h);
        let last = g.history.last().map_or(0, |old| old.log);
        let seat = g.log.get(last).map(|e| e.seat);
        let own = g.log.iter().skip(last).take_while(|e| Some(e.seat) == seat);
        g.log[..last].iter().chain(own).for_each(|e| (e.seat, &e.text).hash(&mut h));
        h.finish()
    }
    /// Whether something would be lost by leaving: the person did something that is in
    /// no file.
    fn unsaved(&self) -> bool {
        !self.history.is_empty() && self.kept != Some(self.mark())
    }
    /// Puts a new game in place of this one; the bookmarks stay.
    fn put(&mut self, new: Game) {
        let (version, paused) = (self.version + 1, self.paused);
        let (persistent, chase) = (self.persistent, self.chase);
        let bookmarks = std::mem::take(&mut self.bookmarks);
        *self = Game { version, paused, persistent, chase, bookmarks, ..new };
    }
    /// Keeps the game as it is now, to go back to.
    fn bookmark(&mut self, left: bool) {
        let (round, mirror) = (self.state.round, self.mirrors());
        let me = if mirror { self.state.to_move() } else { self.human };
        let mine = |e: &&Entry| e.seat == me && e.round == round && e.text == "end turn";
        let mut name = match round {
            _ if self.state.is_over() => "End of the game".into(),
            _ if self.in_auction() => "Auction".into(),
            0 => "Setup".into(),
            _ => {
                let turn = self.log.iter().filter(mine).count() + 1;
                match mirror {
                    true => format!(
                        "Round {round}, {} turn {turn}",
                        self.state.players()[me].def().name
                    ),
                    false => format!("Round {round}, turn {turn}"),
                }
            }
        };
        if left {
            self.bookmarks.retain(|b| !b.left);
            name = format!("Where you left: {}", name.to_lowercase());
        }
        let same = |name: &str| self.bookmarks.iter().any(|b| b.name == name);
        if let Some(n) = (2..).find(|n| !same(&format!("{name} ({n})"))).filter(|_| same(&name)) {
            name = format!("{name} ({n})");
        }
        let id = self.bookmarks.iter().map(|b| b.id + 1).max().unwrap_or(0);
        let bookmarks = std::mem::take(&mut self.bookmarks);
        let game = self.clone();
        self.bookmarks = bookmarks;
        self.bookmarks.push(Bookmark { id, name, left, game });
    }
    /// Whether this is the moment of a bookmark.
    fn is_at(&self, b: &Bookmark) -> bool {
        b.game.setup.seed == self.setup.seed
            && b.game.state == self.state
            && b.game.log.len() == self.log.len()
            && b.game.auction == self.auction
    }
    /// Goes back to a bookmark, which stays. What was played since is kept as
    /// a bookmark as well.
    fn go_to(&mut self, id: u64) -> bool {
        self.end_review();
        let Some(b) = self.bookmarks.iter().find(|b| b.id == id) else { return false };
        let game = b.game.clone();
        self.switch_to(game);
        true
    }
    /// Puts another game in place of this one, which is kept as a bookmark.
    fn switch_to(&mut self, game: Game) {
        self.end_review();
        let begun = !self.log.is_empty() || !self.history.is_empty();
        if begun && !self.bookmarks.iter().any(|b| self.is_at(b)) {
            self.bookmark(true);
        }
        *self = Game {
            version: self.version + 1,
            paused: self.paused,
            persistent: self.persistent,
            chase: self.chase,
            go: false,
            bookmarks: std::mem::take(&mut self.bookmarks),
            ..game
        };
    }
    /// Whether the auction is still going on, and the game has to wait.
    fn in_auction(&self) -> bool {
        self.auction.as_ref().is_some_and(|a| a.turn().is_some())
    }
    /// Who has to do something now: a seat, or during the auction a place in that.
    fn mover(&self) -> Option<usize> {
        let bidder = self.auction.as_ref().and_then(|a| a.turn());
        bidder.or_else(|| (!self.state.is_over()).then(|| self.state.to_move()))
    }
    /// Whether the person enters the moves of everyone.
    fn mirrors(&self) -> bool {
        self.setup.mirror.is_some() && !self.resumed
    }
    /// Whether the person says what happens now: in their own turn, or always in a
    /// game that is played elsewhere. Looking back no bot plays either.
    fn enters(&self) -> bool {
        let all = self.mirrors() || self.review.is_some();
        self.mover().is_some_and(|i| i == self.human || all)
    }
    /// Puts a faction on offer, for whoever's turn it is.
    fn pick(&mut self, faction: u8) -> bool {
        let Some(a) = &mut self.auction else { return false };
        if !a.pick(faction) {
            return false;
        }
        self.state.apply(Move::PickFaction(faction));
        self.ends = None;
        self.version += 1;
        true
    }
    /// Bids for whoever's turn it is. The last bid begins the game.
    fn bid(&mut self, offer: usize, points: i16) -> bool {
        let Some(a) = &mut self.auction else { return false };
        if !a.bid(offer, points) {
            return false;
        }
        if let Some(points) = a.points() {
            self.human = a.offer_of(self.setup.place).unwrap();
            self.state.start_with(&points);
        }
        self.version += 1;
        true
    }
    /// A bot with the goal that was chosen for this game.
    fn aimed(&self, bot: Bot) -> Bot {
        match self.chase {
            true => bot.against_strong(CHASE),
            false => bot,
        }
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
        // Nothing was played yet, but there may have been bids.
        let log = if log.starts_with(']') { "" } else { &log[..log.find("\"]]")?] };
        let log: Vec<&str> = log.split("\"],").collect();
        let log: Vec<&str> = log.iter().filter_map(|l| Some(l.split_once(",\"")?.1)).collect();
        // Moves of one step belong together; steps without any are the game's.
        let steps = text[text.find("\"steps\":[")?..].split("\"from\":").skip(1);
        let steps: Vec<(usize, usize)> = steps
            .filter_map(|s| Some((number(&format!("\"a\":{s}"), "a")?, number(s, "to")?)))
            .map(|(a, b)| (a as usize, b as usize))
            .collect();
        let clockwise = !text.contains("\"passOrder\":true");
        let old = !text.contains(HEX_NAMES);
        let extra = text.contains("\"extraTiles\":true");
        let lands = text.contains("\"landscapes\":true");
        // Games from before there was a choice are on the original map.
        let map = match text.split_once("\"map\":\"") {
            Some((_, rest)) => find_map(rest.split('"').next()?)?,
            None => BASE_MAP,
        };
        let auction = match text.split_once("\"auction\":{") {
            Some((_, rest)) => Some(OldAuction::read(rest)?),
            None => None,
        };
        // Games from before 1 January 2027 do not have it, others have null.
        let mirror = match text.split_once("\"mirror\":{") {
            Some((_, rest)) if human < TABLE => Some(
                Mirror::read(|key| {
                    let list = rest.split_once(&format!("\"{key}\":["))?.1.split(']').next()?;
                    numbers(list)
                })
                .ok()?,
            ),
            Some(_) => return None,
            None => None,
        };
        let place = auction.as_ref().map_or(human, |a| a.place);
        for (loose, choose) in [(false, false), (false, true), (true, false), (true, true)] {
            // Games from before 1 January 2027 do not say it.
            if text.contains(&format!("\"chosen\":{}", !choose)) {
                continue;
            }
            let how = auction.as_ref().map(|a| a.how);
            let setup = Setup {
                seed,
                place,
                auction: how,
                choose,
                clockwise,
                extra,
                landscapes: lands,
                map,
                loose,
                mirror,
            };
            let mut game = Game::new(setup, net.clone());
            if auction.as_ref().is_some_and(|a| !a.replay(&mut game)) || game.human != human {
                continue;
            }
            let all = steps.iter().filter(|s| s.0 < s.1).all(|&(from, to)| {
                let (mut s, mut moves) = (game.state, vec![]);
                for played in log.get(from..to).unwrap_or(&[]) {
                    let mut legal = MoveList::new();
                    s.legal_moves(&mut legal);
                    let Some(&m) = legal.iter().find(|m| m.in_game(s.map(), old) == **played)
                    else {
                        return false;
                    };
                    s.apply(m);
                    moves.push(m);
                }
                let (old, mine) = (game.save(), game.enters());
                let played = !moves.is_empty() && game.play(&moves);
                if played && mine {
                    game.history.push(old);
                }
                played
            });
            if all {
                // Only now, because until here everyone's moves were entered.
                game.resumed = mirror.is_some() && text.contains("\"resumed\":true");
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
        let mine = seat == self.human || self.mirrors();
        let judged = if mine { self.judge(&before) } else { None };
        self.record(&before, seat, moves, from, outlook, judged);
        self.version += 1;
        true
    }
    /// Whether a bot's turn is held up until the person says go. Answers such
    /// as accepting power belong to the turn before and never wait.
    fn waits(&self) -> bool {
        let s = &self.state;
        if !self.paused || self.go || self.mover().is_none() || self.enters() {
            return false;
        }
        if self.in_auction() || s.phase != Phase::Actions {
            return true;
        }
        let mut moves = MoveList::new();
        s.legal_moves(&mut moves);
        s.pending().is_none() && !moves.iter().any(|&m| m == Move::EndTurn)
    }
    fn save(&self) -> Saved {
        let (log, steps) = (self.log.len(), self.steps.len());
        Saved {
            state: self.state,
            log,
            steps,
            decision: self.decision,
            human: self.human,
            auction: self.auction.clone(),
        }
    }
    fn restore(&mut self, old: Saved) {
        self.state = old.state;
        self.decision = old.decision;
        (self.human, self.auction) = (old.human, old.auction);
        // Another faction may be picked now.
        self.ends = self.ends.filter(|_| !self.auction.as_ref().is_some_and(|a| a.picking()));
        self.log.truncate(old.log);
        self.steps.truncate(old.steps);
        self.go = false;
        self.version += 1;
    }
    /// What the network expects now, without reading ahead.
    fn outlook(&self) -> Option<[[f32; 2]; 4]> {
        outlook(self.net.as_ref()?, &self.state)
    }
    /// Whether the auction is past the picking of factions, but not over.
    fn bidding(&self) -> bool {
        self.in_auction() && self.auction.as_ref().is_some_and(|a| !a.picking())
    }
    /// Once the person completed a decision, compares it with the network's
    /// favourite. A decision can take several moves, such as converting first.
    fn judge(&mut self, before: &State) -> Option<Judged> {
        let bot = self.aimed(self.net.clone()?);
        let (mind, set) = bot.mind()?;
        let start = *self.decision.get_or_insert(*before);
        let (s, seat) = (&self.state, before.to_move());
        let mut list = vec![];
        plans(&start, &mut list);
        if !decided(&start, s, seat, &list) {
            return None;
        }
        self.decision = None;
        let only = list.len() < 2 && list.iter().any(|p| p.after == *s);
        if only || start.players().iter().any(|p| p.faction == NONE) {
            return None;
        }
        let chosen = mind.shortlist(&start, &list, 12);
        let list: Vec<_> = chosen.iter().map(|&k| list[k]).collect();
        let mut all: Vec<State> = list.iter().map(|p| p.after).collect();
        all.push(*s);
        let worth = mind.values(&all, seat, &set);
        let rated = list.iter().zip(&worth).map(|(p, v)| (v.worth, p));
        let (best, plan) = rated.max_by(|a, b| a.0.total_cmp(&b.0))?;
        let played = worth[list.len()].worth;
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
                before: *before,
                moves: vec![],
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
            before: *before,
            moves: moves.to_vec(),
        });
        self.steps.extend(between);
    }
    /// All decisions so far. Entries of one decision belong together, and only
    /// ending a turn is none.
    fn turns(&self) -> Vec<Turn> {
        let (mut all, mut open) = (vec![], None::<(usize, Vec<Move>, Vec<Plan>)>);
        for (k, step) in self.steps.iter().enumerate() {
            let Some(seat) = step.seat else { continue };
            let (first, mut moves, list) = open.take().unwrap_or_else(|| {
                let mut list = vec![];
                plans(&step.before, &mut list);
                (k, vec![], list)
            });
            moves.extend(&step.moves);
            let start = &self.steps[first];
            let now = self.steps.get(k + 1..).and_then(|s| s.iter().find(|s| s.seat.is_some()));
            let now = now.map_or(self.state, |s| s.before);
            if !decided(&start.before, &now, seat, &list) {
                open = Some((first, moves, list));
            } else if moves != [Move::EndTurn] {
                let (before, from) = (start.before, start.from);
                let played = Plan::of(&before, &moves);
                all.push(Turn { seat, before, played, steps: first, from });
            }
        }
        all
    }
    /// Looks back at a decision of the finished game, or at its end.
    fn look_at(&mut self, at: usize) {
        self.look_from(at, false);
    }
    /// The same; `on` if it goes on from the one before, one after the other.
    fn look_from(&mut self, at: usize, on: bool) {
        let before = self.review.as_ref().filter(|r| on && r.at < at).map(|r| r.since);
        let (whole, turns) = match &self.review {
            Some(r) => (r.whole.clone(), r.turns.clone()),
            None if !self.state.is_over() => return,
            None => {
                let (turns, bookmarks) = (self.turns(), std::mem::take(&mut self.bookmarks));
                let whole = Arc::new(self.clone());
                self.bookmarks = bookmarks;
                (whole, Arc::new(turns))
            }
        };
        let at = at.min(turns.len());
        (self.state, self.log, self.steps) = match turns.get(at) {
            Some(t) => (t.before, whole.log[..t.from].to_vec(), whole.steps[..t.steps].to_vec()),
            None => (whole.state, whole.log.clone(), whole.steps.clone()),
        };
        self.review = Some(Review { whole, turns, at, since: before.unwrap_or(at) });
        self.version += 1;
    }
    /// Back to the finished game.
    fn end_review(&mut self) {
        if self.review.is_some() {
            self.look_at(usize::MAX);
            self.review = None;
        }
    }
    /// Goes on with the game from the decision that is looked at. The person plays
    /// their own seat, the bots the others. The finished game becomes a bookmark.
    fn play_on(&mut self) -> bool {
        let Some(from) = self.review.as_ref().and_then(|r| r.turn()).map(|t| t.from) else {
            return false;
        };
        let (state, log, steps) = (self.state, self.log.clone(), self.steps.clone());
        let origin = self.review.as_ref().map(|r| (r.whole.clone(), r.at));
        self.end_review();
        if !self.bookmarks.iter().any(|b| self.is_at(b)) {
            self.bookmark(false);
        }
        // Undo only goes back to what was before this.
        self.history.retain(|h| h.log < from);
        (self.state, self.log, self.steps) = (state, log, steps);
        (self.decision, self.go) = (None, false);
        self.resumed = self.setup.mirror.is_some();
        self.origin = origin;
        self.version += 1;
        true
    }
    /// Says so of a game that was opened from a file: then it is as after `play_on`.
    fn goes_on_from(&mut self, mut whole: Game, at: usize) -> bool {
        whole.kept = Some(whole.mark());
        whole.look_at(at);
        let same = |r: &Review| {
            let from = r.turn()?.from;
            let log =
                |g: &Game| g.log.iter().take(from).map(|e| e.text.clone()).collect::<Vec<_>>();
            let fits = self.log.len() >= from && self.setup.seed == whole.setup.seed;
            (fits && log(self) == log(&whole)).then(|| r.whole.clone())
        };
        let Some(finished) = whole.review.as_ref().and_then(same) else { return false };
        self.origin = Some((finished.clone(), at));
        let mut game = (*finished).clone();
        game.bookmark(false);
        self.bookmarks.append(&mut game.bookmarks);
        true
    }
    /// Back from there to looking at the finished game, at the same decision. What was
    /// played since becomes a bookmark.
    fn to_origin(&mut self) -> bool {
        let Some((whole, at)) = self.origin.clone() else { return false };
        self.switch_to((*whole).clone());
        self.look_at(at);
        true
    }
    /// Takes back the person's last move, and what came after it.
    fn undo(&mut self) {
        while let Some(old) = self.history.pop() {
            self.restore(old);
            // In a game from elsewhere the moves of others were entered too.
            if self.enters() {
                break;
            }
        }
    }
    /// What the person can do now: each option is a list of moves.
    fn options(&self) -> Vec<Vec<Move>> {
        let s = &self.state;
        if self.review.is_some() || !self.enters() || self.bidding() {
            return vec![];
        }
        let mut buf = MoveList::new();
        s.legal_moves(&mut buf);
        let mut all: Vec<Vec<Move>> = buf.iter().map(|&m| vec![m]).collect();
        all.extend(by_converting(s));
        all
    }
}

/// Whether `seat` is done with the decision that began at `start`, with the plans `list`.
fn decided(start: &State, s: &State, seat: usize, list: &[Plan]) -> bool {
    // Spades from cults right after passing still belong to it.
    let next_round = s.round != start.round && s.pending().is_none();
    // So is an answer to power on offer, also one that no bot would give.
    let answered = matches!(start.pending(), Some(Pending::Leech { .. }));
    let elsewhere = s.is_over() || s.to_move() != seat || next_round || answered;
    elsewhere || list.iter().any(|p| p.after == *s)
}

/// The final points and lead that a bot's network expects for every seat, without
/// reading ahead.
fn outlook(bot: &Bot, s: &State) -> Option<[[f32; 2]; 4]> {
    let mind = bot.mind()?.0;
    if s.players().iter().any(|p| p.faction == NONE) {
        return None;
    }
    Some(std::array::from_fn(|i| {
        let [own, others, _] = mind.predict(s, i);
        [s.players()[i].vp as f32 + own, margin(s, i) + own - others]
    }))
}

/// The auction of a saved game.
struct OldAuction {
    how: Dealt,
    place: usize,
    factions: Vec<u8>,
    bids: Vec<[i16; 3]>,
}
impl OldAuction {
    /// From what follows `"auction":{` in `/state`, see `describe_auction`.
    fn read(text: &str) -> Option<OldAuction> {
        let part = |key: &str, end: char| -> Option<&str> {
            text.split_once(&format!("\"{key}\":"))?.1.split(end).next()
        };
        let numbers = |text: &str| -> Vec<i16> {
            text.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect()
        };
        let bids = text.split_once("\"bids\":[")?.1;
        let bids = if bids.starts_with(']') { "" } else { bids.split("]]").next()? };
        Some(OldAuction {
            how: Dealt::find(part("dealt", ',')?.trim_matches('"'))?,
            place: part("place", ',')?.parse().ok().filter(|&p| p < TABLE)?,
            factions: numbers(part("factions", ']')?).iter().map(|&f| f as u8).collect(),
            bids: numbers(bids).chunks_exact(3).map(|b| [b[0], b[1], b[2]]).collect(),
        })
    }
    /// Does it again in a new game, so that bids can be taken back too.
    fn replay(&self, game: &mut Game) -> bool {
        for (k, &f) in self.factions.iter().enumerate() {
            let dealt = game.auction.as_ref().and_then(|a| a.factions().get(k));
            if let Some(&dealt) = dealt {
                if dealt != f {
                    return false;
                }
                continue;
            }
            let (old, mine) = (game.save(), game.enters());
            if !game.pick(f) {
                return false;
            }
            if mine {
                game.history.push(old);
            }
        }
        for &[player, offer, points] in &self.bids {
            let (old, mine) = (game.save(), game.enters());
            if game.mover() != Some(player as usize) || !game.bid(offer as usize, points) {
                return false;
            }
            if mine {
                game.history.push(old);
            }
        }
        true
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}\n\n{USAGE}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let (mut seated, mut think, mut port) = (Seated::new("", Bot::Greedy, 1.0), 1.0, 7878u16);
    let (mut hint, mut saved) = (None, None);
    let (mut extra, mut landscapes) = (true, true);
    let mut map = BASE_MAP;
    let mut auction = Some(Dealt::Picked);
    let mut from = None;
    // Without any choice of a game the page begins with the starting screen.
    let mut idle = true;
    let mut args = std::env::args().skip(1);
    while let Some(k) = args.next() {
        if k == "--help" {
            println!("{USAGE}");
            return Ok(());
        }
        idle &= ["--bot", "--think", "--hint", "--port"].contains(&k.as_str());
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
            "--bot" => seated = Seated::new(&v, Bot::parse(&v)?, 1.0),
            "--think" => think = thinking(&v)?,
            "--hint" => hint = Some(Duration::from_secs(v.parse().map_err(bad)?)),
            "--game" => saved = Some(v),
            "--from" => from = Some(v),
            "--map" => map = find_map(&v).ok_or(format!("unknown map: {v}"))?,
            "--auction" if v == "none" => auction = None,
            "--auction" => {
                let all = "--auction takes pick, random, pair or none";
                auction = Some(Dealt::find(&v).ok_or(all)?);
            }
            "--port" => port = v.parse().map_err(bad)?,
            _ => return Err(format!("unknown option: {k}")),
        }
    }
    seated.think = think;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let threads = threads.saturating_sub(2).max(1);
    let bot = seated.plays(threads);
    let listener =
        TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("port {port}: {e}"))?;
    let net = bot.mind().is_some().then_some(bot);
    let open = |path: &str| {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        Game::open(&text, net.clone()).ok_or(format!("{path}: not a saved game"))
    };
    let mut game = match &saved {
        None => {
            let setup = Setup {
                seed: clock() % 1_000_000_000,
                place: 0,
                auction,
                choose: true,
                clockwise: false,
                extra,
                landscapes,
                map,
                loose: false,
                mirror: None,
            };
            Game { idle, ..Game::new(setup, net.clone()) }
        }
        Some(path) => open(path)?,
    };
    // A file from elsewhere is a copy of what was on a board, which may be gone soon.
    let real = |p: &Path| p.canonicalize().ok();
    let folder = saved.as_ref().and_then(|f| real(Path::new(f).parent()?));
    let safe = folder.is_some() && folder == real(Path::new(GAMES));
    game.kept = safe.then(|| game.mark());
    if let Some(from) = from {
        let (path, at) = from.rsplit_once('@').ok_or("--from takes FILE@MOVE")?;
        let at: usize = at.parse().map_err(|_| format!("not a number: {at}"))?;
        if !game.goes_on_from(open(path)?, at.wrapping_sub(1)) {
            return Err(format!("the game does not go on from move {at} of {path}"));
        }
    }
    let shared = Arc::new(Shared::new(game, seated, hint, threads));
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
    // What was read. It is only ever here, in `read` or in `memory`, so that both
    // together stay within `MEMORY`.
    let (mut memory, mut read) = (None::<Memory>, Looked::default());
    // The version in which nothing was left to read for the person's turn.
    let mut rested = None;
    // What the memory was read for, see `Game::chase`.
    let mut chase = false;
    // And by which network.
    let mut reader = None::<Arc<Big>>;
    let mut game = shared.game.lock().unwrap();
    loop {
        if game.idle {
            (memory, rested, reader, read) = (None, None, None, Looked::default());
            game = shared.changed.wait(game).unwrap();
            continue;
        }
        if game.review.is_some() {
            (memory, rested) = (None, None);
            game = look_back(shared, game, &mut read);
            continue;
        }
        read = Looked::default();
        if game.in_auction() {
            (memory, rested) = (None, None);
            game = auction_turn(shared, game, &mut t, &mut rng);
            continue;
        }
        if chase != game.chase {
            chase = game.chase;
            (memory, rested) = (None, None);
        }
        let bot = game.aimed(shared.bot());
        let all = match &bot {
            Bot::Big(big, budget, set) => Some((big, *budget, *set)),
            _ => None,
        };
        let same =
            |(big, ..): &(&Arc<Big>, _, _)| reader.as_ref().is_some_and(|r| Arc::ptr_eq(r, big));
        if !all.as_ref().is_some_and(same) {
            (memory, rested) = (None, None);
            reader = all.map(|a| a.0.clone());
        }
        let big = all.filter(|_| game.persistent);
        let turn = !game.state.is_over() && !game.enters();
        // Without sharing only advice reads here, and only for the person's turn.
        if all.is_none() || game.state.is_over() || big.is_none() && turn {
            (memory, rested) = (None, None);
        }
        let wanted = all.and_then(|_| shared.hint_wanted(game.version));
        let rests = rested == Some(game.version) && wanted.is_none();
        let idle = big.is_none() || game.state.is_over() || rests;
        if !turn && idle && wanted.is_none() {
            game = shared.changed.wait(game).unwrap();
            continue;
        }
        let (state, version) = (game.state, game.version);
        // In the middle of the person's decision: from where it started.
        let from = if turn { state } else { game.decision.unwrap_or(state) };
        drop(game);
        let reads = if wanted.is_some() { all } else { big };
        let plan = if let Some((big, budget, set)) = reads {
            let m = memory.get_or_insert_with(|| Memory::new(big, &from, set, !turn));
            m.follow(big, &from, !turn);
            if let Some(wanted) = wanted {
                wanted.work_out(shared, m, big, &state, positions_kept(&set));
                game = shared.game.lock().unwrap();
                continue;
            }
            if !turn {
                let same = || {
                    let game = shared.game.lock().unwrap();
                    let same = game.version == version && game.chase == chase;
                    same && game.persistent && !shared.hinting()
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
            *t.choose(&bot, &state, &mut rng)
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

/// What was read while looking back at a finished game.
#[derive(Default)]
struct Looked {
    /// Of which game and for which goal.
    of: Option<(Arc<Game>, bool)>,
    /// From which decision on.
    read: Option<(usize, Memory)>,
}

/// Looking back at a game: works out the advice for the decision that is shown. Going on to
/// the next one keeps what was read from there on; after any other step it starts anew.
fn look_back<'a>(
    shared: &'a Shared,
    game: MutexGuard<'a, Game>,
    looked: &mut Looked,
) -> MutexGuard<'a, Game> {
    let review = game.review.as_ref().expect("looking back");
    let same = |(whole, chase): &(Arc<Game>, bool)| {
        Arc::ptr_eq(whole, &review.whole) && *chase == game.chase
    };
    if !looked.of.as_ref().is_some_and(same) {
        *looked = Looked { of: Some((review.whole.clone(), game.chase)), read: None };
    }
    let (at, state) = (review.at, game.state);
    if looked.read.as_ref().is_some_and(|(k, _)| !(review.since..=at).contains(k)) {
        looked.read = None;
    }
    let bot = game.aimed(shared.bot());
    let (Bot::Big(big, _, set), Some(wanted)) = (&bot, shared.hint_wanted(game.version)) else {
        return shared.changed.wait(game).unwrap();
    };
    drop(game);
    let mut m = match looked.read.take() {
        Some((_, m)) => m,
        None => Memory::new(big, &state, *set, true),
    };
    m.follow(big, &state, true);
    wanted.work_out(shared, &mut m, big, &state, positions_kept(set));
    looked.read = Some((at, m));
    shared.game.lock().unwrap()
}

/// What the bots do in an auction: one pick or one bid, or waiting for the person.
fn auction_turn<'a>(
    shared: &'a Shared,
    mut game: MutexGuard<'a, Game>,
    t: &mut Thinker,
    rng: &mut Rng,
) -> MutexGuard<'a, Game> {
    let (state, version) = (game.state, game.version);
    // Bids are on first instinct, so that they come at once. Also worked out
    // before the person bids: then it is ready, and can be shown.
    if game.bidding() && game.ends.is_none() && game.net.is_some() {
        drop(game);
        let ends = outlook(&shared.bot(), &state).map(|o| o.map(|[points, _]| points));
        game = shared.game.lock().unwrap();
        if game.version == version && game.state == state {
            game.ends = ends;
            if ends.is_some() && game.setup.mirror.is_some() {
                game.version += 1; // so that the page shows the advice
            }
        }
        return game;
    }
    if game.enters() || game.waits() {
        return shared.changed.wait(game).unwrap();
    }
    if game.bidding() {
        // Without a network all offers are the same to them.
        let ends = game.ends.unwrap_or_default();
        if let Some((offer, points)) = game.auction.as_ref().and_then(|a| a.choice(ends)) {
            game.bid(offer, points);
        }
    } else {
        drop(game);
        let bot = shared.bot().reading_ahead(Some(Budget::Nodes(0)));
        let plan = *t.choose(&bot, &state, rng);
        game = shared.game.lock().unwrap();
        if let (&[Move::PickFaction(f)], true) = (plan.moves(), game.version == version) {
            game.pick(f);
        }
    }
    game.go = false;
    game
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
    let number = |key: &str| value(query, key).and_then(|v| v.parse::<u64>().ok());
    const JSON: &str = "application/json";
    let (status, kind, body) = if !host_ok || !origin_ok {
        ("403 Forbidden", JSON, "{}".to_string())
    } else {
        match (method.as_str(), path) {
            ("GET", "/") => ("200 OK", "text/html; charset=utf-8", PAGE.to_string()),
            ("GET", "/state") => {
                let game = shared.game.lock().unwrap();
                let same =
                    number("v") == Some(game.version) && number("seed") == Some(game.setup.seed);
                ("200 OK", JSON, if same { "{}".into() } else { told(&game) })
            }
            // The finished game, while `/state` says how it was at some decision.
            ("GET", "/whole") => {
                let game = shared.game.lock().unwrap();
                let whole = game.review.as_ref().map(|r| r.whole.clone());
                ("200 OK", JSON, describe(whole.as_deref().unwrap_or(&game)))
            }
            ("POST", "/stop") => {
                shared.stop_hint();
                ("200 OK", JSON, shared.describe_hint())
            }
            ("GET", "/start") => ("200 OK", JSON, shared.describe_start()),
            ("POST", "/browse" | "/open" | "/new" | "/quit") => {
                let done = match path {
                    "/browse" => shared.browse(value(query, "kind") == Some("bga")),
                    "/quit" => shared.quit(query).map(|_| None),
                    _ => shared.begin(path, query).map(|_| None),
                };
                match done {
                    Ok(Some(file)) => ("200 OK", JSON, format!("{{\"file\":{}}}", text(&file))),
                    Ok(None) => ("200 OK", JSON, told(&shared.game.lock().unwrap())),
                    Err(why) => ("400 Bad Request", JSON, format!("{{\"error\":{}}}", text(&why))),
                }
            }
            ("GET", "/deal") => ("200 OK", JSON, describe_deal()),
            ("GET", "/hint") => ("200 OK", JSON, shared.describe_hint()),
            ("POST", "/hint" | "/ask") => {
                let option =
                    (path == "/ask").then(|| number("i").map_or(usize::MAX, |i| i as usize));
                shared.give_hint(number("v").unwrap_or(u64::MAX), option);
                ("200 OK", JSON, shared.describe_hint())
            }
            (
                "POST",
                "/move" | "/bid" | "/undo" | "/restart" | "/pause" | "/next" | "/persistent"
                | "/chase" | "/bookmark" | "/back" | "/forget" | "/review" | "/resume" | "/origin",
            ) => {
                let mut game = shared.game.lock().unwrap();
                let before = game.version;
                match path {
                    _ if game.idle => {}
                    "/review" => match number("at") {
                        Some(at) => game.look_from(at as usize, number("on") == Some(1)),
                        None => game.end_review(),
                    },
                    "/resume" => {
                        if number("v") == Some(game.version) {
                            game.play_on();
                        }
                    }
                    "/origin" => {
                        game.to_origin();
                    }
                    // Those are about a game that goes on.
                    "/undo" | "/bookmark" | "/bid" if game.review.is_some() => {}
                    "/move" => {
                        let options = game.options();
                        let pick = number("i").and_then(|i| options.get(i as usize));
                        if let (Some(moves), true) = (pick, number("v") == Some(game.version)) {
                            let old = game.save();
                            let done = match moves[..] {
                                [Move::PickFaction(f)] if game.in_auction() => game.pick(f),
                                _ => game.play(moves),
                            };
                            if done {
                                game.history.push(old);
                            }
                        }
                    }
                    "/bid" => {
                        let mine =
                            number("v") == Some(game.version) && game.bidding() && game.enters();
                        if let (true, Some(offer), Some(points)) =
                            (mine, number("offer"), number("points"))
                        {
                            let old = game.save();
                            if game.bid(offer as usize, points.min(i16::MAX as u64) as i16) {
                                game.history.push(old);
                            }
                        }
                    }
                    "/undo" => {
                        game.undo();
                    }
                    "/bookmark" => {
                        if number("v") == Some(game.version) && game.enters() {
                            game.bookmark(false);
                        }
                    }
                    "/back" => {
                        if let Some(id) = number("id") {
                            game.go_to(id);
                        }
                    }
                    "/forget" => {
                        game.bookmarks.retain(|b| Some(b.id) != number("id"));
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
                    "/chase" => {
                        game.chase = number("on") == Some(1);
                        shared.drop_hint();
                    }
                    "/next" => {
                        if number("v") == Some(game.version) && game.waits() {
                            game.go = true;
                        }
                    }
                    _ => {
                        let (setup, net) = (Setup { loose: false, ..game.setup }, game.net.clone());
                        game.put(Game::new(setup, net));
                    }
                }
                if game.version != before {
                    shared.drop_hint();
                }
                shared.changed.notify_all();
                ("200 OK", JSON, told(&game))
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

// ------------------------------------------------------------ files of games

/// A program that opens no window of its own.
fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    c.stdin(Stdio::null());
    c
}

/// Shows a window to choose a file, above all others, and prints what was chosen.
const CHOOSE: &str = "\
Add-Type -AssemblyName System.Windows.Forms
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
$d = New-Object System.Windows.Forms.OpenFileDialog
$d.Title = $env:TITLE; $d.Filter = $env:FILTER; $d.InitialDirectory = $env:FOLDER
if (!$env:FOLDER) { $d.InitialDirectory = (New-Object -ComObject Shell.Application).NameSpace('shell:Downloads').Self.Path }
$top = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true; ShowInTaskbar = $false; Opacity = 0; StartPosition = 'CenterScreen' }
$top.Show(); $top.Activate()
if ($d.ShowDialog($top) -eq 'OK') { [Console]::Write($d.FileName) }
$top.Close()";

impl Shared {
    /// Lets the person choose a file. None if they chose nothing.
    fn browse(&self, bga: bool) -> Result<Option<String>, String> {
        if !cfg!(windows) {
            return Err("this window is only there on Windows; start with --game FILE".into());
        }
        let _one = self.browsing.try_lock().map_err(|_| "the window to choose a file is open")?;
        let folder = match std::path::absolute(&self.folder) {
            Ok(folder) if !bga => folder,
            _ => PathBuf::new(), // the one for downloads
        };
        let (title, filter) = match bga {
            true => ("The saved page of a game on Board Game Arena", "Saved pages|*.html;*.htm"),
            false => ("A saved game", "Saved games|*.json"),
        };
        let out = quiet("powershell.exe")
            .args(["-NoProfile", "-STA", "-Command", CHOOSE])
            .envs([("TITLE", title), ("FILTER", filter)])
            .env("FOLDER", folder)
            .output()
            .map_err(|e| format!("the window to choose a file does not open: {e}"))?;
        let file = String::from_utf8_lossy(&out.stdout).trim().to_string();
        match out.status.success() {
            true => Ok((!file.is_empty()).then_some(file)),
            false => Err("the window to choose a file does not open".into()),
        }
    }
}

/// The text of a saved game, or of what a saved page of Board Game Arena has in it.
fn read_game(file: &Path) -> Result<String, String> {
    let page = file.extension().is_some_and(|e| e.to_string_lossy().starts_with("htm"));
    if page {
        return from_arena(file);
    }
    std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))
}

/// Lets `big/bga.py` play the game of a saved page again, on a board of its own.
fn from_arena(page: &Path) -> Result<String, String> {
    struct Stopped(Child);
    impl Drop for Stopped {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let problem = |e: std::io::Error| format!("the page can't be read: {e}");
    let free = TcpListener::bind(("127.0.0.1", 0)).and_then(|l| l.local_addr());
    let port = free.map_err(problem)?.port();
    let board = quiet(std::env::current_exe().map_err(problem)?)
        .args(["--bot", "greedy", "--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let _board = Stopped(board.map_err(problem)?);
    let begin = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        if begin.elapsed() > Duration::from_secs(10) {
            return Err("the page can't be read: the board for it does not start".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = std::env::temp_dir().join(format!("hexterra-{}.json", clock()));
    let ran = quiet("big/.venv/Scripts/python.exe")
        .arg("big/bga.py")
        .args([page, &out])
        .args(["--port", &port.to_string()])
        .env("PYTHONUTF8", "1")
        .output()
        .map_err(problem)?;
    let game = std::fs::read_to_string(&out);
    let _ = std::fs::remove_file(&out);
    match game {
        Ok(text) if ran.status.success() => Ok(text),
        _ => {
            let said = String::from_utf8_lossy(&ran.stderr);
            let last = said.lines().rev().find(|l| !l.trim().is_empty());
            Err(format!("the page can't be read: {}", last.unwrap_or("no game came out")))
        }
    }
}

/// Undoes `encodeURIComponent`.
fn decode(s: &str) -> String {
    let (mut out, mut rest) = (vec![], s.as_bytes());
    while let Some((&c, after)) = rest.split_first() {
        let code = after.get(..2).filter(|_| c == b'%');
        let code = code.and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(code.unwrap_or(c));
        rest = &after[if code.is_some() { 2 } else { 0 }..];
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What a query such as `seat=2&map=0` says about one thing.
fn value<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    let mut all = query.split('&').filter_map(|p| p.split_once('='));
    all.find(|(k, _)| *k == key).map(|(_, v)| v)
}
/// Numbers with commas between them, if that is all there is.
fn numbers(list: &str) -> Option<Vec<i16>> {
    list.split(',').map(|n| n.trim().parse().ok()).collect()
}

/// The new game that the page asks for, or why it can't be.
fn new_setup(query: &str) -> Result<Setup, String> {
    let number = |key: &str| value(query, key).and_then(|v| v.parse::<u64>().ok());
    let map = number("map").filter(|&m| m < MAPS.len() as u64);
    let mirror = match number("mirror") {
        Some(1) => Some(Mirror::read(|key| numbers(value(query, key)?))?),
        _ => None,
    };
    let how = match number("auction") {
        None if mirror.is_some() => None,
        Some(0) => None,
        n => Dealt::ALL.get(n.unwrap_or(1) as usize - 1).copied(),
    };
    Ok(Setup {
        seed: number("seed").unwrap_or_else(clock) % 1_000_000_000,
        place: number("seat").unwrap_or(0).min(3) as usize,
        auction: how,
        choose: number("random") != Some(1) && mirror.is_none(),
        clockwise: mirror.is_some() && number("clockwise") == Some(1),
        extra: number("extra") != Some(0),
        landscapes: number("landscapes") != Some(0),
        map: map.map_or(BASE_MAP, |m| m as u32),
        loose: false,
        mirror,
    })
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

/// For the form to copy a game from elsewhere: what there is to choose from, and a
/// random game to begin with.
fn describe_deal() -> String {
    let setup = new_setup("auction=0&random=1").expect("it is a game like any other");
    format!(
        "{{\"factions\":{},\"rounds\":{},\"cards\":{},\"deal\":{}}}",
        list(&FACTIONS, |f| format!("[{},{}]", text(f.name), f.color)),
        list(&SCORING, |t| text(t.name)),
        names(&BONUS_NAMES),
        Mirror::of(&Game::new(setup, None).state).describe()
    )
}

/// Who bids what, for the page and for saved games. In here people have the
/// number of their place in the auction; offers have the number of their seat.
fn describe_auction(g: &Game) -> String {
    let (Some(a), Some(how)) = (&g.auction, g.setup.auction) else { return "null".into() };
    let bid = |b: &Bid| format!("[{},{},{}]", b.player, b.offer, b.points);
    let or_null = |x: Option<String>| x.unwrap_or("null".into());
    // What a bot would bid now.
    let advice = g.ends.filter(|_| g.bidding()).and_then(|e| a.choice(e));
    format!(
        "{{\"dealt\":\"{}\",\"place\":{},\"factions\":{:?},\"bids\":{},\"running\":{},\
         \"bidding\":{},\"held\":{},\"most\":{},\"ends\":{},\"advice\":{},\"judges\":{}}}",
        how.key(),
        g.setup.place,
        a.factions(),
        list(a.bids(), bid),
        g.in_auction(),
        g.bidding(),
        list(0..TABLE, |k| or_null(a.held(k).as_ref().map(bid))),
        list(0..TABLE, |k| or_null(a.most(k).map(|m| m.to_string()))),
        or_null(g.ends.map(|e| list(e, |x| format!("{x:.1}")))),
        or_null(advice.map(|(offer, points)| format!("[{offer},{points}]"))),
        g.net.is_some()
    )
}

/// Where the person is when looking back: every decision as its seat and the entry of
/// the log it begins with, and what was played in the one that is shown.
fn describe_review(g: &Game) -> String {
    let Some(r) = &g.review else { return "null".into() };
    let map = g.state.map();
    let next = r.turns.get(r.at + 1).map_or(r.whole.log.len(), |t| t.from);
    let (played, hexes) = r.turn().map_or((vec![], 0), |t| {
        let steps = r.whole.steps[t.steps..].iter().take_while(|s| s.from < next);
        let own = steps.filter(|s| s.seat == Some(t.seat));
        own.fold((vec![], 0), |(mut all, hexes), s| {
            all.extend(s.moves.iter().map(|m| m.on(map).to_string()));
            (all, hexes | s.hexes)
        })
    });
    format!(
        "{{\"at\":{},\"whole\":{},\"turns\":{},\"played\":{},\"hexes\":{}}}",
        r.at,
        r.whole.version,
        list(r.turns.iter(), |t| format!("[{},{}]", t.seat, t.from)),
        list(played, |m| text(&m)),
        list(Bits(hexes), |h| h.to_string())
    )
}

/// What the page gets: the game, or only that there is none yet.
fn told(g: &Game) -> String {
    if !g.idle {
        return describe(g);
    }
    let maps = list(&MAPS, |m| format!("[\"{}\",{}]", m.key, text(m.name)));
    format!("{{\"version\":{},\"seed\":{},\"idle\":true,\"maps\":{maps}}}", g.version, g.setup.seed)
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
    // At the end, because `Game::open` looks for the first of every name.
    let bookmarks = list(&g.bookmarks, |b| {
        let other = b.game.setup.seed != g.setup.seed;
        let of = if other { format!(" (setup {})", b.game.setup.seed) } else { String::new() };
        let name = text(&format!("{}{of}", b.name));
        format!("{{\"id\":{},\"name\":{name},\"here\":{}}}", b.id, g.is_at(b))
    });
    let log = list(&g.log, |e| format!("[{},{},{}]", e.seat, e.round, text(&e.text)));
    format!(
        "{{\"version\":{},\"seed\":{},\"human\":{},\"mover\":{},\"over\":{},\"round\":{},\
         \"question\":{},\"undo\":{},\"unsaved\":{},\"hints\":{},\"asks\":{},\"paused\":{},\"persistent\":{},\"chase\":{},\"waits\":{},\"hexes\":{hexes},\"players\":{players},\
         \"options\":{options},\"log\":{log},\"steps\":{steps},\"order\":{:?},\"passOrder\":{},\"extraTiles\":{},\"landscapes\":{},\
         {HEX_NAMES},\"map\":\"{}\",\"top\":{},\"maps\":{},\
         \"scoring\":{},\"cards\":{},\"coins\":{:?},\"favorsLeft\":{:?},\"townsLeft\":{:?},\
         \"powerUsed\":{},\"spaces\":{:?},\"auction\":{},\"chosen\":{},\"mirror\":{},\"resumed\":{},\"origin\":{},\
         \"cardNames\":{},\"favorNames\":{},\"townNames\":{},\"powerNames\":{},\"powerCost\":{:?},\"bookmarks\":{},\"review\":{}}}",
        g.version,
        g.setup.seed,
        g.human,
        g.mover().map_or(-1, |i| i as i32),
        s.is_over(),
        s.round,
        text(&match g.in_auction() {
            true if g.bidding() => "Bid on a faction, with its seat".into(),
            true => "Choose a faction to bid on".to_string(),
            false => question(s),
        }),
        !g.history.is_empty(),
        g.unsaved(),
        // The network has nothing to say about what to put up for auction.
        g.net.is_some() && !g.in_auction(),
        matches!(g.net, Some(Bot::Big(..))) && !g.in_auction(),
        g.paused,
        // Only big networks can do it.
        match g.net {
            Some(Bot::Big(..)) => g.persistent.to_string(),
            _ => "null".into(),
        },
        match g.net {
            Some(Bot::Big(..)) => g.chase.to_string(),
            _ => "null".into(),
        },
        g.waits(),
        &s.order[..4],
        !g.setup.clockwise,
        g.setup.extra,
        g.setup.landscapes,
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
        describe_auction(g),
        g.setup.choose,
        g.setup.mirror.map_or("null".into(), |m| m.describe()),
        g.resumed,
        g.origin.as_ref().map_or("null".into(), |o| o.1.to_string()),
        names(&BONUS_NAMES),
        names(&FAVOR_NAMES),
        names(&TOWN_NAMES),
        names(&ACT_NAMES),
        ACT_COST,
        bookmarks,
        describe_review(g),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(seed: u64, auction: Option<Dealt>) -> Setup {
        let (extra, landscapes, map) = (true, true, seed as u32 % 5);
        let (choose, clockwise, loose) = (true, false, false);
        let mirror = None;
        Setup { seed, place: 2, auction, choose, clockwise, extra, landscapes, map, loose, mirror }
    }

    /// One step of anyone, as the page or the bots take it.
    fn step(g: &mut Game, rng: &mut Rng) {
        let (old, mine) = (g.save(), g.enters());
        let done = if g.bidding() {
            let (offer, most) =
                g.auction.as_ref().unwrap().choice([90.0, 95.0, 99.0, 90.5]).unwrap();
            // The person bids lower than needed now and then.
            g.bid(offer, if mine { most - rng.below(3).min(most as usize) as i16 } else { most })
        } else {
            let mut moves = MoveList::new();
            g.state.legal_moves(&mut moves);
            match moves[rng.below(moves.len())] {
                Move::PickFaction(f) if g.in_auction() => g.pick(f),
                m => g.play(&[m]),
            }
        };
        assert!(done);
        if mine {
            g.history.push(old);
        }
    }

    /// What `/state` says, but for the version, which only goes up.
    fn told(g: &Game) -> String {
        let all = describe(g).split_once(',').unwrap().1.to_string();
        // That only says whether it came from a file.
        all.replace("\"unsaved\":true", "").replace("\"unsaved\":false", "")
    }

    #[test]
    fn saved_games_open_again() {
        let all = [None, Some(Dealt::Picked), Some(Dealt::Random), Some(Dealt::OnePair)];
        for (k, how) in all.into_iter().cycle().take(20).enumerate() {
            let mut rng = Rng::new(k as u64);
            let mut g = Game::new(setup(100 + k as u64, how), None);
            assert_eq!(g.in_auction(), how.is_some());
            for n in 0..150 {
                // Also halfway the picks, the bids and the game.
                if n < 12 || n % 30 == 0 {
                    let text = describe(&g);
                    assert!(told(&Game::open(&text, None).expect("opens")) == told(&g), "{k} {n}");
                }
                step(&mut g, &mut rng);
            }
            let Some(a) = &g.auction else { continue };
            let seat = a.offer_of(2).unwrap();
            assert!(!g.in_auction() && g.human == seat && !g.log.is_empty());
            // Undo goes back through the bids to the very start.
            let mut back = Game::open(&describe(&g), None).unwrap();
            for g in [&mut g, &mut back] {
                let mut bids = g.auction.as_ref().unwrap().bids().len();
                while let Some(old) = g.history.pop() {
                    g.restore(old);
                    let now = g.auction.as_ref().unwrap().bids().len();
                    assert!(now <= bids && g.mover() == Some(g.human));
                    bids = now;
                }
                assert!(g.in_auction() && g.human == 2 && g.log.is_empty() && bids <= 2);
                assert!(g.state.players().iter().all(|p| p.vp == 20));
            }
        }
    }

    #[test]
    fn bookmarks_bring_a_turn_back() {
        for how in [None, Some(Dealt::Picked)] {
            let mut rng = Rng::new(7);
            let mut g = Game::new(setup(31, how), None);
            let without = |g: &Game| told(g).split("\"bookmarks\"").next().unwrap().to_string();
            while g.state.round < 2 || g.mover() != Some(g.human) {
                step(&mut g, &mut rng);
            }
            let (before, version) = (without(&g), g.version);
            g.bookmark(false);
            assert!(g.version == version && without(&g) == before && g.is_at(&g.bookmarks[0]));
            for _ in 0..40 {
                step(&mut g, &mut rng);
            }
            // To the bookmark, to where it was left, and to the bookmark again.
            let (after, version) = (without(&g), g.version);
            assert!(after != before && g.go_to(0) && g.version > version);
            assert!(without(&g) == before && g.bookmarks.len() == 2);
            let left = g.bookmarks.iter().find(|b| b.left).unwrap().id;
            assert!(g.go_to(left) && without(&g) == after && g.bookmarks.len() == 2);
            assert!(g.go_to(0) && without(&g) == before && g.bookmarks.len() == 2);
            // Moves can still be taken back, and another game keeps the bookmarks.
            let old = g.history.pop().unwrap();
            g.restore(old);
            assert!(without(&g) != before);
            let marks = std::mem::take(&mut g.bookmarks);
            g = Game { version: g.version + 1, bookmarks: marks, ..Game::new(setup(5, how), None) };
            assert!(describe(&g).contains("(setup 31)") && !g.go_to(99));
            assert!(
                g.go_to(0) && without(&g) == before && Game::open(&describe(&g), None).is_some()
            );
        }
    }

    /// A game played elsewhere, with everything other than usual.
    const ELSEWHERE: &str = "mirror=1&seat=2&map=3&extra=0&landscapes=0&clockwise=1\
        &factions=12,10,6,8&points=37,20,40,0&rounds=8,0,3,5,1,2&cards=0,2,3,5,6,7,9";

    fn elsewhere(change: &str, to: &str) -> Result<Setup, String> {
        assert!(ELSEWHERE.contains(change));
        new_setup(&ELSEWHERE.replacen(change, to, 1))
    }

    #[test]
    fn a_game_from_elsewhere_begins_as_it_does_there() {
        let g = Game::new(elsewhere("", "").unwrap(), None);
        let s = &g.state;
        assert_eq!(s.players().iter().map(|p| p.faction).collect::<Vec<_>>(), [12, 10, 6, 8]);
        assert_eq!(s.players().iter().map(|p| p.vp).collect::<Vec<_>>(), [37, 20, 40, 0]);
        assert_eq!(s.scoring, [8, 0, 3, 5, 1, 2]);
        assert_eq!(Bits(s.bonus_free as Mask).collect::<Vec<_>>(), [0, 2, 3, 5, 6, 7, 9]);
        assert!(g.human == 2 && s.map_number() == 3 && g.setup.clockwise && !g.in_auction());
        assert!(!s.landscapes && !s.loose_spades && s.towns_left[BASE_TOWNS..] == [0, 0, 0]);
        assert!(s.to_move() == 0 && s.phase == Phase::Placement && g.enters());
        let text = describe(&g);
        assert!(text.contains("\"passOrder\":false") && text.contains("\"extraTiles\":false"));
        let usual = elsewhere("&clockwise=1", "").unwrap();
        assert!(!usual.clockwise && Mirror::of(&g.state) == usual.mirror.unwrap());
        // What the form begins with is a game that is possible.
        for _ in 0..50 {
            let deal = describe_deal();
            let deal = deal.split_once("\"deal\":").unwrap().1;
            let part = |key: &str| {
                let list = deal.split_once(&format!("\"{key}\":["))?.1.split(']').next()?;
                numbers(list)
            };
            assert_eq!(Mirror::read(part).unwrap().points, [20; 4]);
        }
    }

    #[test]
    fn an_auction_from_elsewhere_is_entered_too() {
        for (how, extra) in [("auction=2", 0), ("auction=1", 4)] {
            let setup = elsewhere("mirror=1", &format!("mirror=1&{how}")).unwrap();
            let (mut rng, mut g) = (Rng::new(5), Game::new(setup, None));
            let (first, mut n) = (told(&g), 0);
            while g.in_auction() {
                // Every pick and bid is the person's, and the points typed in do not count.
                assert!(g.enters() && g.state.players().iter().all(|p| p.vp == 20));
                step(&mut g, &mut rng);
                n += 1;
                let back = Game::open(&describe(&g), None).expect("opens");
                assert!(told(&back) == told(&g) && back.history.len() == n && g.history.len() == n);
            }
            let a = g.auction.clone().unwrap();
            assert!(n == a.bids().len() + extra && g.human == a.offer_of(2).unwrap());
            assert!(g.state.players().iter().map(|p| p.vp).eq(a.points().unwrap()));
            assert_eq!(g.state.scoring, [8, 0, 3, 5, 1, 2]);
            if extra == 0 {
                assert!(a.factions() == [12, 10, 6, 8]);
            }
            for _ in 0..30 {
                assert!(g.enters());
                step(&mut g, &mut rng);
            }
            while let Some(old) = g.history.pop() {
                g.restore(old);
            }
            assert!(told(&g) == first);
            // What a bot would bid is there once it has judged the seats.
            if extra == 0 {
                assert!(first.contains("\"advice\":null"));
                g.ends = Some([90.0, 95.0, 99.0, 90.5]);
                assert!(describe(&g).contains("\"advice\":[2,40]"));
            }
        }
    }

    #[test]
    fn impossible_games_are_refused() {
        for (part, wrong, why) in [
            ("factions=12,10", "factions=12,12", "both have Witches"),
            ("factions=12,10", "factions=12,13", "Witches and Auren are both green"),
            ("factions=12,10", "factions=12", "Four factions"),
            ("factions=12,10", "factions=12,14", "no such faction"),
            ("points=37", "points=", "not all numbers"),
            ("points=37", "points=-1", "0 to 100"),
            ("points=37", "points=5,37", "Four players"),
            ("rounds=8,0", "rounds=8,3", "Rounds 2 and 3"),
            ("1,2&cards", "1,9&cards", "no such round"),
            ("5,1,2&cards", "5,1&cards", "Six round"),
            ("8,0,3,5,1,2", "8,1,3,5,0,2", "round 5 or 6"),
            ("8,0,3,5,1,2", "8,2,3,5,1,0", "round 5 or 6"),
            ("cards=0,2,", "cards=0,", "not 6"),
            ("cards=0,2,", "cards=0,1,2,", "not 8"),
            ("cards=0,2,", "cards=0,0,", "not 6"),
            ("cards=0,2,", "cards=10,2,", "no such pass tile"),
            ("&cards=0,2,3,5,6,7,9", "", "missing"),
        ] {
            let said = elsewhere(part, wrong).err().expect(wrong);
            assert!(said.contains(why), "{wrong}: {said}");
        }
    }

    #[test]
    fn the_person_enters_the_moves_of_all() {
        let (mut replies, mut spades) = ([0; 4], [0; 4]);
        let mut t = Thinker::default();
        for seed in 0..12u32 {
            let mut rng = Rng::new(seed as u64);
            let mut setup = elsewhere("map=3", &format!("map={}", seed % 5)).unwrap();
            (setup.extra, setup.landscapes) = (seed % 2 == 0, seed % 3 == 0);
            let mut g = Game::new(setup, None);
            g.paused = true;
            let first = told(&g);
            let mut n = 0;
            while !g.state.is_over() {
                assert!(g.enters() && !g.waits());
                let (seat, old) = (g.state.to_move(), g.save());
                match g.state.pending() {
                    Some(Pending::Leech { .. }) => replies[seat] += 1,
                    _ if g.state.phase == Phase::CultSpades => spades[seat] += 1,
                    _ => {}
                }
                if n % 37 == 0 {
                    let back = Game::open(&describe(&g), None).expect("opens");
                    g.paused = false;
                    assert!(told(&back) == told(&g) && back.state == g.state, "{seed} {n}");
                    assert!(back.history.len() == g.history.len());
                    g.paused = true;
                }
                // Undo takes back just this, of whoever it was.
                let options = g.options();
                // At random few games have neighbours and spades from cults.
                let first = t.choose(&Bot::Greedy, &g.state, &mut rng).moves()[0];
                let pick = match rng.below(20) {
                    0 => rng.below(options.len()),
                    _ => options.iter().position(|o| o[..] == [first]).unwrap(),
                };
                for again in 0..2 {
                    assert!(g.play(&options[pick]));
                    g.history.push(old.clone());
                    if again == 0 {
                        let before = g.history.pop().unwrap();
                        g.restore(before);
                        assert!(g.state == old.state && g.state.to_move() == seat);
                        assert!(g.log.len() == old.log && g.options() == options);
                    }
                }
                n += 1;
            }
            assert!(g.options().is_empty() && !g.enters() && g.history.len() == n);
            let mut back = Game::open(&describe(&g), None).expect("opens");
            while let Some(old) = back.history.pop() {
                back.restore(old);
            }
            back.paused = true;
            assert!(told(&back) == first);
        }
        assert!(replies.iter().all(|&n| n > 0), "{replies:?}");
        // The Giants can't do anything with a single spade.
        assert!(spades[..3].iter().all(|&n| n > 0), "{spades:?}");
    }

    /// Every decision of a finished game can be looked back at, and afterwards the
    /// game is as it was.
    #[test]
    fn looking_back_goes_through_the_whole_game() {
        for (k, auction) in [None, Some(Dealt::Random), None].into_iter().enumerate() {
            let (mut rng, mut alone) = (Rng::new(k as u64 + 5), 0);
            let setup = if k == 2 { elsewhere("", "").unwrap() } else { setup(k as u64, auction) };
            let mut g = Game::new(setup, None);
            g.look_at(3);
            assert!(g.review.is_none() && g.version == 0);
            while !g.state.is_over() {
                step(&mut g, &mut rng);
            }
            let (before, decided) = (told(&g), g.history.len());
            g.look_at(usize::MAX);
            let n = g.review.as_ref().unwrap().turns.len();
            assert!(n > 60 && g.state.is_over());
            for at in 0..=n {
                let version = g.version;
                g.look_at(at);
                let r = g.review.clone().unwrap();
                assert!(r.at == at && g.version > version && g.options().is_empty());
                let Some(t) = r.turn() else { break };
                assert!(g.state == t.before && g.enters() && g.mover() == Some(t.seat));
                assert!(r.whole.log[..g.log.len()]
                    .iter()
                    .zip(&g.log)
                    .all(|(a, b)| a.text == b.text));
                assert!(describe(&g).contains(&format!("\"review\":{{\"at\":{at},")));
                // What was played leads to the next decision, sometimes after only
                // ending the turn.
                let mut next = t.played.expect("no decision is that long").after;
                let then = r.turns.get(at + 1).map_or(r.whole.state, |t| t.before);
                if next != then && next.try_apply(Move::EndTurn).is_ok() {
                    alone += 1;
                }
                assert!(next == then, "game {k}, decision {at} of {n}");
            }
            assert!(alone < n / 2);
            g.look_at(10);
            g.end_review();
            assert!(told(&g) == before && g.history.len() == decided && g.review.is_none());
            // Another game can begin from there, or a bookmark come back.
            g.look_at(10);
            g.bookmarks.push(Bookmark { id: 7, name: "a".into(), left: false, game: g.clone() });
            g.bookmarks[0].game.end_review();
            assert!(g.go_to(7) && g.review.is_none() && g.state.is_over());
        }
    }

    /// From any decision the game can go on, with bots at the other seats.
    #[test]
    fn a_finished_game_goes_on_from_a_decision() {
        for mirror in [true, false] {
            let setup = if mirror { elsewhere("", "").unwrap() } else { setup(4, None) };
            let (mut g, mut rng) = (Game::new(setup, None), Rng::new(6));
            assert!(!g.play_on());
            while !g.state.is_over() {
                step(&mut g, &mut rng);
            }
            let end = g.state;
            g.look_at(usize::MAX);
            // After the last decision there is nothing to play.
            assert!(!g.play_on() && g.review.is_some());
            let turns = g.review.as_ref().unwrap().turns.clone();
            for at in [0, 30, turns.len() / 2, turns.len() - 1] {
                g.look_at(at);
                assert!(g.play_on() && g.review.is_none() && g.state == turns[at].before);
                assert!(g.log.len() == turns[at].from && !g.mirrors());
                let mine = turns[at].seat == g.human;
                assert!(g.enters() == mine && g.options().is_empty() != mine);
                // Saved and opened it goes on in the same way.
                let mut back = Game::open(&describe(&g), None).expect("opens");
                assert!(back.state == g.state && back.resumed == mirror);
                let file = |g: &Game| Game::open(&describe(g), None).unwrap();
                let whole = file(&g.bookmarks.iter().find(|b| b.game.state == end).unwrap().game);
                // Not from a later move than where they are, nor from the end.
                assert!(!back.goes_on_from(file(&whole), turns.len()) && back.origin.is_none());
                assert!(at + 1 == turns.len() || !back.goes_on_from(file(&whole), at + 1));
                assert!(back.goes_on_from(whole, at) && back.bookmarks.len() == 1);
                let mut again = back.clone();
                assert!(again.to_origin() && again.state == turns[at].before);
                assert!(again.review.as_ref().unwrap().whole.state == end);
                assert!(back.enters() == mine && back.history.len() == g.history.len());
                // Going back stops at an own decision, or at the very beginning.
                back.undo();
                assert!(back.enters() || back.history.is_empty());
                let (log, own) = (g.log.len(), g.human);
                while !g.state.is_over() {
                    step(&mut g, &mut rng);
                }
                while g.history.last().is_some_and(|h| h.log >= log) {
                    assert!(g.history.last().unwrap().state.to_move() == own);
                    g.undo();
                }
                // Back to the same decision of the finished game, and what was played is kept.
                let (played, marks) = (g.state, g.bookmarks.len());
                assert!(g.to_origin() && g.state == turns[at].before);
                let r = g.review.as_ref().unwrap();
                assert!(r.at == at && r.whole.state == end && g.mirrors() == mirror);
                assert!(g.bookmarks.len() <= marks + 1);
                // Not twice, if it went exactly like the finished game.
                assert!(g.bookmarks.iter().any(|b| b.game.state == played));
                assert!(played == end || g.bookmarks.iter().any(|b| b.game.origin.is_some()));
                // From there it can go on again, and back again.
                assert!(g.play_on() && g.to_origin() && g.review.as_ref().unwrap().at == at);
                // The finished game is still there.
                let whole = g.bookmarks.iter().find(|b| b.game.state.is_over()).unwrap();
                assert!(!whole.left && whole.game.log.len() > log);
                let id = whole.id;
                assert!(g.go_to(id) && g.state == end && g.mirrors() == mirror);
            }
        }
    }

    /// The advice while looking back: about the right decision, with what was played,
    /// without an end until it is stopped, and going on from there.
    #[test]
    fn looking_back_gives_advice() {
        use hexterra::ai::{big::Big, net::Net, search::Settings};
        let small = Arc::new(Net::new(&mut Rng::new(2)));
        let big = Arc::new(Big::new(Some(small), |_, size| Ok(vec![0; size])));
        let set = Settings { width: 4, ..Settings::default() };
        let (mut g, mut rng) = (Game::new(elsewhere("", "").unwrap(), None), Rng::new(3));
        while !g.state.is_over() {
            step(&mut g, &mut rng);
        }
        let bot = Bot::Big(big, Budget::Nodes(0), set);
        g.net = Some(bot.clone());
        let shared = Arc::new(Shared::new(g, Seated::new("test", bot, 0.0), None, 1));
        let worker = shared.clone();
        std::thread::spawn(move || play_bots(&worker));
        let lines = || -> f32 {
            shared.hint.lock().unwrap().as_ref().unwrap().best.iter().map(|a| a.lines).sum()
        };
        let until = |what: &dyn Fn() -> bool| {
            let begin = Instant::now();
            while !what() {
                assert!(begin.elapsed() < Duration::from_secs(20), "nothing came");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let mut read = vec![];
        for at in [40, 41, 40] {
            let version = {
                let mut g = shared.game.lock().unwrap();
                g.look_at(at);
                shared.drop_hint();
                g.version
            };
            shared.give_hint(version, None);
            until(&|| lines() > 500.0);
            let game = shared.game.lock().unwrap();
            let played = game.review.as_ref().unwrap().turn().unwrap().played.unwrap();
            drop(game);
            let hint = shared.hint.lock().unwrap();
            let h = hint.as_ref().unwrap();
            assert!(h.version == version && h.end.is_none() && h.best.len() <= SHOWN + 1);
            let own = h.best.iter().filter(|a| h.was_played(a)).count();
            assert!(own == 1 && h.played.unwrap().after == played.after);
            drop(hint);
            shared.stop_hint();
            until(&|| !shared.hinting());
            assert!(shared.hint.lock().unwrap().as_ref().unwrap().end == Some(End::Stopped));
            read.push(lines());
            // Asking again goes on from what was read.
            shared.give_hint(version, None);
            until(&|| lines() > *read.last().unwrap());
        }
        // Going on to the next one keeps the lines from there on, anything else does not.
        let go = |at: usize, on: bool| {
            let mut g = shared.game.lock().unwrap();
            g.look_from(at, on);
            shared.drop_hint();
            let (version, since) = (g.version, g.review.as_ref().unwrap().since);
            drop(g);
            shared.give_hint(version, None);
            until(&|| !shared.hint.lock().unwrap().as_ref().unwrap().best.is_empty());
            (since, lines())
        };
        for (at, on, since) in [(50, false, 50), (51, true, 50), (50, false, 50), (51, false, 51)] {
            let (from, first) = go(at, on);
            assert!(from == since && (first > 100.0) == on, "{at}: {from}, {first}");
            until(&|| lines() > 3000.0);
        }
    }

    #[test]
    fn bots_leave_a_game_from_elsewhere_alone() {
        for mirror in [true, false] {
            let mut g = match mirror {
                true => Game::new(elsewhere("", "").unwrap(), None),
                false => {
                    Game::new(Setup { place: 3, ..new_setup("auction=0&random=1").unwrap() }, None)
                }
            };
            g.human = 3;
            let seated = Seated::new("greedy", Bot::Greedy, 0.0);
            let shared = Arc::new(Shared::new(g, seated, Some(Duration::from_secs(1)), 1));
            let worker = shared.clone();
            std::thread::spawn(move || play_bots(&worker));
            std::thread::sleep(Duration::from_millis(500));
            // Seat 1 to 3 place a dwelling in the usual game.
            assert_eq!(shared.game.lock().unwrap().log.is_empty(), mirror);
        }
    }

    #[test]
    fn bookmarks_name_the_player_whose_moves_are_entered() {
        let (mut g, mut rng) = (Game::new(elsewhere("", "").unwrap(), None), Rng::new(3));
        while g.state.round < 1 || g.state.to_move() != 1 || g.state.pending().is_some() {
            step(&mut g, &mut rng);
        }
        g.bookmark(false);
        assert_eq!(g.bookmarks[0].name, "Round 1, Swarmlings turn 1");
        let (state, decided) = (g.state, g.history.len());
        for _ in 0..30 {
            step(&mut g, &mut rng);
        }
        assert!(g.go_to(0) && g.state == state && g.history.len() == decided);
        let old = g.history.pop().unwrap();
        g.restore(old);
        assert!(g.state != state);
    }

    #[test]
    fn going_back_keeps_the_goal_of_the_bots() {
        let (mut g, mut rng) = (Game::new(elsewhere("", "").unwrap(), None), Rng::new(3));
        step(&mut g, &mut rng);
        g.bookmark(false);
        g.chase = true;
        step(&mut g, &mut rng);
        assert!(g.go_to(0) && g.chase);
        // Without a big network there is nothing to choose.
        assert!(describe(&g).contains("\"chase\":null"));
    }

    /// From the starting screen into every kind of game, and back to it.
    #[test]
    fn the_starting_screen_leads_to_games_and_back() {
        let folder = std::env::temp_dir().join(format!("hexterra-test-{}", clock()));
        let idle = Game { idle: true, ..Game::new(new_setup("").unwrap(), None) };
        let seated = Seated::new("greedy", Bot::Greedy, 1.0);
        let shared = Shared { folder: folder.clone(), ..Shared::new(idle, seated, None, 1) };
        let now = || shared.game.lock().unwrap();
        assert!(super::told(&now()).contains("\"idle\":true"));
        // Against bots: saved halfway, and opened again.
        let play = |steps: usize| {
            let mut rng = Rng::new(7);
            let mut g = now();
            for _ in 0..steps {
                if !g.state.is_over() {
                    step(&mut g, &mut rng);
                }
            }
            describe(&g).split_once("\"log\":").unwrap().1.to_string()
        };
        shared.begin("/new", "seat=1&auction=0&think=0.5&seed=3").unwrap();
        assert!(!now().idle && !now().unsaved() && shared.seated.lock().unwrap().think == 0.5);
        play(60);
        assert!(now().unsaved());
        // Names that could end up elsewhere, and a wrong one keeps the game.
        for bad in ["", "..%2Fx", "a.b", "C%3Ax", "%5Cx"] {
            assert!(shared.quit(&format!("save={bad}")).is_err() && !now().idle, "{bad}");
        }
        let log = now().log.len();
        shared.quit("save=my%20g%C3%A1me").unwrap();
        assert!(now().idle && now().log.is_empty() && now().bookmarks.is_empty());
        let file = folder.join("my g\u{e1}me.json");
        let open = format!("file={}", file.display().to_string().replace(' ', "%20"));
        shared.begin("/open", &open).unwrap();
        assert!(!now().idle && now().log.len() == log && !now().unsaved());
        assert!(now().review.is_none());
        // Bots that go on do not change that, another move of the person does.
        while now().log.last().is_none_or(|e| e.seat != 2) {
            play(1);
        }
        let begun = now().history.len();
        let unsaved = now().unsaved();
        while now().history.len() == begun {
            assert_eq!(now().unsaved(), unsaved);
            play(1);
        }
        assert!(now().unsaved());
        // Played on it is another game, and never saved over the old one.
        play(3000);
        assert!(now().state.is_over() && now().unsaved());
        assert!(shared.quit("save=my%20g%C3%A1me").unwrap_err().contains("already"));
        shared.quit("save=over").unwrap();
        // A finished one opens in the analysis, where there is nothing to save.
        shared.begin("/open", &format!("file={}", folder.join("over.json").display())).unwrap();
        assert!(now().review.is_some() && !now().unsaved());
        now().look_at(50);
        assert!(!now().unsaved());
        assert!(now().play_on());
        play(5);
        assert!(now().unsaved());
        shared.quit("").unwrap();
        // What can't be opened changes nothing.
        std::fs::write(folder.join("other.json"), "{}").unwrap();
        for wrong in ["other.json", "nothing.json"] {
            let query = format!("file={}", folder.join(wrong).display());
            assert!(shared.begin("/open", &query).is_err() && now().idle);
        }
        for wrong in ["bot=nobody", "think=-1", "think=x", "mirror=1"] {
            assert!(shared.begin("/new", wrong).is_err() && now().idle, "{wrong}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// The ones in `games/`, from before there were auctions, maps and so on too.
    #[test]
    fn old_saved_games_still_open() {
        let Ok(folder) = std::fs::read_dir("games") else { return };
        let log = |text: &str| -> String {
            let rest = text.split_once("\"log\":").unwrap().1;
            rest.split_once(",\"steps\"").unwrap().0.to_string()
        };
        for file in folder.flatten().map(|f| f.path()) {
            if file.extension().is_some_and(|e| e == "json") {
                let text = std::fs::read_to_string(&file).unwrap();
                let g = Game::open(&text, None).unwrap_or_else(|| panic!("{}", file.display()));
                let now = log(&describe(&g));
                if text.contains(HEX_NAMES) {
                    assert!(now == log(&text), "{}", file.display());
                } else {
                    // Other names for the hexes, but the same moves; and it opens again.
                    let verbs =
                        |l: &str| l.replace("R~", "").replace(|c: char| c.is_ascii_digit(), "");
                    assert!(verbs(&now) == verbs(&log(&text)), "{}", file.display());
                    let again = Game::open(&describe(&g), None).unwrap();
                    assert!(log(&describe(&again)) == now && again.state == g.state);
                }
                assert!(text.contains("\"mirror\":{") == g.setup.mirror.is_some());
            }
        }
    }
}
