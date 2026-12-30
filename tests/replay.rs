//! Replays two games logged for Juho Snellman's online Terra Mystica
//! (github.com/jsnell/terra-mystica, see games/LICENSE). Every move must be
//! legal here, and the numbers must match those his program arrives at.

use hexterra::board::*;
use hexterra::data::*;
use hexterra::*;
use std::collections::VecDeque;

/// Town tiles are numbered differently there.
const TOWNS: [u8; 5] = [0, 2, 4, 1, 3];

#[derive(Debug, Clone)]
struct Row {
    line: usize,
    seat: usize,
    /// What is left of the row, in lower case.
    todo: VecDeque<String>,
}

/// There, river hexes do not count in a hex's name.
fn hex(name: &str) -> u8 {
    let row = (name.as_bytes()[0] - b'a') as usize;
    let nth: usize = name[1..].parse().unwrap();
    let mut land =
        (0..row_len(row)).map(|c| hex_at(row, c)).filter(|&h| MAPS[0].land >> h & 1 == 1);
    land.nth(nth - 1).unwrap_or_else(|| panic!("no hex {name}"))
}
fn cult(name: &str) -> u8 {
    ["fire", "water", "earth", "air"].iter().position(|c| *c == name).unwrap() as u8
}
fn squash(name: &str) -> String {
    name.to_lowercase().replace(' ', "")
}

struct Replay {
    s: State,
    rows: VecDeque<Row>,
}

impl Replay {
    fn new(text: &str) -> Replay {
        let (mut names, mut deleted, mut scoring) = (vec![], vec![], vec![]);
        let mut rows = VecDeque::new();
        for (k, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap().trim().to_lowercase();
            if let Some(name) = line.strip_prefix("setup ") {
                names.push(name.to_string());
            } else if let Some(tile) = line.strip_prefix("delete bon") {
                deleted.push(tile.parse::<u8>().unwrap() - 1);
            } else if let Some(list) = line.strip_prefix("score ") {
                let tile =
                    |x: &str| x.trim().strip_prefix("score").unwrap().parse::<u8>().unwrap() - 1;
                scoring = list.split(',').map(tile).collect();
            } else if let Some((name, moves)) = line.split_once(':') {
                let seat = names.iter().position(|n| n == name).unwrap();
                let todo = moves.split('.').map(|m| m.trim().to_string()).filter(|m| !m.is_empty());
                rows.push_back(Row { line: k + 1, seat, todo: todo.collect() });
            }
        }
        let faction =
            |n: &String| FACTIONS.iter().position(|f| squash(f.name) == *n).unwrap() as u8;
        let factions: Vec<u8> = names.iter().map(faction).collect();
        let cfg = Config {
            factions,
            pass_order: false,
            loose_spades: true, // that site allows it
            ..Config::new(names.len())
        };
        let mut s = State::new(&cfg, &mut Rng::new(1));
        s.scoring.copy_from_slice(&scoring);
        let all = (1u16 << BASE_BONUS) - 1;
        s.bonus_free = deleted.iter().fold(all, |m, b| m & !(1 << b));
        assert_eq!(s.bonus_free.count_ones() as usize, names.len() + 3);
        Replay { s, rows }
    }

    fn legal(&self) -> Vec<Move> {
        let mut buf = MoveList::new();
        self.s.legal_moves(&mut buf);
        buf.iter().copied().collect()
    }

    /// Answers a question the log is silent about.
    fn default_answer(&mut self, why: &str) {
        let legal = self.legal();
        let m = match self.s.pending() {
            Some(Pending::Leech { .. }) => Move::Leech(false),
            Some(Pending::MayBuild { .. } | Pending::Spades { .. }) => Move::Stop,
            _ => Move::EndTurn,
        };
        assert!(legal.contains(&m), "{why}: stuck at {:?} with {legal:?}", self.s.pending());
        self.s.apply(m);
    }
    fn name(&self, seat: usize) -> &'static str {
        self.s.players()[seat].def().name
    }

    /// Power offers wait for an answer before anything else can happen. The
    /// log may list the answers in another order.
    fn answer_offers(&mut self) {
        while let Some(Pending::Leech { player, amount, .. }) = self.s.pending() {
            let seat = player as usize;
            let gain = self.s.leech_gain(seat, amount);
            let is_answer = |r: &Row| r.todo.len() == 1 && r.todo[0].starts_with("leech");
            let found = self.rows.iter().take_while(|r| is_answer(r)).position(|r| r.seat == seat);
            match found {
                Some(k) => {
                    let row = self.rows.remove(k).unwrap();
                    let n: u8 = row.todo[0]["leech ".len()..].parse().unwrap();
                    assert!(n == amount || n == gain, "line {}: power {n}", row.line);
                    self.s.apply(Move::Leech(true));
                }
                None => {
                    let line = self.rows.front().map_or(0, |r| r.line);
                    self.default_answer(&format!("before line {line}"));
                }
            }
        }
    }

    /// The engine's moves for one command; several for "convert 3pw to 3c".
    fn translate(&self, seat: usize, cmd: &str, dig: &mut bool) -> Vec<Move> {
        let p = &self.s.players()[seat];
        let home = p.def().color;
        let words: Vec<&str> = cmd.split_whitespace().collect();
        let is_home = |h: u8| self.s.land[home as usize] >> h & 1 == 1;
        let one = |m: Move| vec![m];
        match words[..] {
            ["build", h] if self.s.phase == Phase::Placement => one(Move::Place(hex(h))),
            ["build", h] => {
                let h = hex(h);
                let sandstorm = Move::Sandstorm { hex: h, build: true };
                if is_home(h) {
                    one(Move::Build(h))
                } else if self.legal().contains(&sandstorm) && !*dig && self.s.pending().is_none() {
                    one(sandstorm)
                } else {
                    one(Move::Transform { hex: h, color: home, build: true })
                }
            }
            ["transform", h, "to", c] => {
                let color = COLOR_NAMES.iter().position(|n| *n == c).unwrap() as u8;
                one(Move::Transform { hex: hex(h), color, build: false })
            }
            ["upgrade", h, "to", ..] => {
                let to = match words[3] {
                    "tp" | "trading" => 1,
                    "te" | "temple" => 2,
                    "sh" => 3,
                    "sa" => 4,
                    x => panic!("{x}"),
                };
                let h = hex(h);
                if to == 1 && self.legal().contains(&Move::SwarmUpgrade(h)) {
                    return one(Move::SwarmUpgrade(h));
                }
                let all = self.legal();
                let built = |m: &&Move| matches!(m, Move::Upgrade { hex, to: t } if *hex == h && BUILDING_NAMES[*t as usize] == ["dwelling", "trading house", "temple", "stronghold", "sanctuary"][to]);
                all.iter().find(built).map_or(vec![], |m| one(*m))
            }
            ["burn", n] => vec![Move::Burn; n.parse().unwrap()],
            ["convert", ..] => {
                let text = words[1..].join("");
                let (from, to) = text.split_once("to").unwrap();
                let part = |x: &str| {
                    let at = x.find(|c: char| !c.is_ascii_digit()).unwrap();
                    let kind = match x[at..].trim_end_matches('s') {
                        "pw" | "power" => "pw",
                        "c" | "coin" => "c",
                        "w" | "worker" => "w",
                        "p" | "priest" => "p",
                        k => panic!("{k}"),
                    };
                    (x[..at].parse::<usize>().unwrap_or(1), kind)
                };
                let ((n, from), (k, to)) = (part(from), part(to));
                let times = |m: Conv, each: usize| {
                    assert_eq!(n, k * each, "{cmd}");
                    vec![Move::Convert(m); k]
                };
                match (from, to) {
                    ("pw", "c") => times(Conv::PowerToCoin, 1),
                    ("pw", "w") => times(Conv::PowerToWorker, 3),
                    ("pw", "p") => times(Conv::PowerToPriest, 5),
                    ("w", "c") => times(Conv::WorkerToCoin, 1),
                    ("p", "w") => times(Conv::PriestToWorker, 1),
                    ("p", "c") => {
                        let step = [
                            Move::Convert(Conv::PriestToWorker),
                            Move::Convert(Conv::WorkerToCoin),
                        ];
                        step.repeat(n)
                    }
                    ("w", "p") => one(Move::Ordain(n as u8)),
                    _ => panic!("{cmd}"),
                }
            }
            ["action", a] => match a {
                "bon1" => one(Move::BonusSpade),
                "acta" | "acts" | "actn" | "bon2" | "fav6" => vec![],
                _ => match a.strip_prefix("act").unwrap().parse::<u8>().unwrap() {
                    1 => vec![],
                    n => one(Move::PowerAction(n - 1)),
                },
            },
            ["bridge", ends] => {
                let (a, b) = ends.split_once(':').unwrap();
                let (a, b) = (hex(a), hex(b));
                let k = MAPS[0]
                    .bridges()
                    .iter()
                    .position(|&(u, v)| (u, v) == (a, b) || (u, v) == (b, a));
                one(Move::PowerBridge(k.unwrap() as u8))
            }
            ["send", "p", "to", c] => {
                let c = cult(c);
                let best = |m: &Move| match m {
                    Move::SendPriest { cult, steps } if *cult == c => Some(*steps),
                    _ => None,
                };
                let steps = self.legal().iter().filter_map(best).max();
                steps.map_or(vec![], |steps| one(Move::SendPriest { cult: c, steps }))
            }
            ["advance", "ship"] => one(Move::AdvanceShipping),
            ["advance", "dig"] => one(Move::AdvanceDigging),
            ["pass"] => one(Move::Pass(PASS_FINAL)),
            ["pass", b] => one(Move::Pass(b[3..].parse::<u8>().unwrap() - 1)),
            [gain] if gain.starts_with("+bon") => {
                one(Move::PickBonus(gain[4..].parse::<u8>().unwrap() - 1))
            }
            [gain] if gain.starts_with("+fav") => {
                one(Move::TakeFavor(gain[4..].parse::<u8>().unwrap() - 1))
            }
            [gain] if gain.starts_with("+tw") => {
                let take = Move::TakeTown(TOWNS[gain[3..].parse::<usize>().unwrap() - 1]);
                // Mermaids say here across which river hex; there it is implied.
                let river = self.legal().into_iter().find(|m| matches!(m, Move::RiverTown(_)));
                river.into_iter().chain([take]).collect()
            }
            [gain] if gain.starts_with('+') => {
                let c = cult(gain[1..].trim_start_matches('2'));
                let two = gain.starts_with("+2");
                let legal = self.legal();
                let options = [Move::AurenCult(c), Move::BonusCult(c), Move::FavorCult(c)];
                let fits = |m: &&Move| legal.contains(m) && two == matches!(m, Move::AurenCult(_));
                options.iter().find(fits).map_or(vec![], |m| one(*m))
            }
            _ => panic!("cannot read: {cmd}"),
        }
    }

    fn row(&mut self, mut row: Row) {
        let who = format!("line {} ({})", row.line, self.name(row.seat));
        // Which special action a cult step belongs to is said separately.
        let mut dig = false;
        // Converting right after passing is the same as right before it.
        if let Some(k) = row.todo.iter().position(|c| c.starts_with("pass")) {
            let pass = row.todo.remove(k).unwrap();
            row.todo.push_back(pass);
        }
        // Conversions come before the action here, not between it and the
        // favor tile, whose power is too late for them anyway.
        if let Some(k) = row.todo.iter().position(|c| c.starts_with("+fav")) {
            if k > 1 && row.todo[k - 1].starts_with("convert") {
                let early = row.todo.remove(k - 1).unwrap();
                row.todo.push_front(early);
            }
        }
        // Several turns in a row, once all others have passed.
        if self.s.to_move() == row.seat && self.legal().contains(&Move::EndTurn) {
            self.s.apply(Move::EndTurn);
        }
        while !row.todo.is_empty() {
            // Corrections written by hand.
            let first = row.todo[0].clone();
            if let Some(fix) = first.strip_prefix(['+', '-']).filter(|f| {
                f.as_bytes()[0].is_ascii_digit()
                    && !f.starts_with("2fire")
                    && !f.starts_with("2air")
            }) {
                let (n, what) = (fix[..1].parse::<i16>().unwrap(), &fix[1..]);
                let n = if first.starts_with('-') { -n } else { n };
                let p = self.s.player_mut(row.seat);
                match what {
                    "w" => p.workers = (p.workers as i16 + n) as u8,
                    "c" => p.coins = (p.coins as i16 + n) as u16,
                    "vp" => p.vp += n,
                    x => panic!("{x}"),
                }
                row.todo.pop_front();
                continue;
            }
            if let Some(n) = first.strip_prefix("leech ") {
                // Taken without an offer. The other program lets this pass
                // with a warning, so do the same here.
                let mut n: u8 = n.parse().unwrap();
                let p = self.s.player_mut(row.seat);
                let (mut gained, vp) = (0, p.vp);
                while n > 0 && (p.bowls[0] > 0 || p.bowls[1] > 0) {
                    let k = if p.bowls[0] > 0 { 0 } else { 1 };
                    p.bowls[k] -= 1;
                    p.bowls[k + 1] += 1;
                    gained += 1;
                    n -= 1;
                }
                p.vp = vp - (gained - 1).max(0);
                row.todo.pop_front();
                continue;
            }
            if first == "income" {
                row.todo.pop_front();
                continue;
            }
            // Get to a point where this player decides.
            let mut guard = 0;
            while self.s.to_move() != row.seat {
                self.answer_offers();
                if self.s.to_move() != row.seat {
                    self.default_answer(&who);
                }
                guard += 1;
                assert!(guard < 20, "{who}: it is {}'s turn", self.name(self.s.to_move()));
            }
            // Choices after one move may be listed in any order, and
            // conversions may follow a pass.
            let mut done = false;
            let mut tried = vec![];
            for k in 0..row.todo.len() {
                let cmd = row.todo[k].clone();
                if let Some(rest) = cmd.strip_prefix("dig ") {
                    assert!(rest.parse::<u8>().is_ok());
                    dig = true;
                    row.todo.remove(k);
                    done = true;
                    break;
                }
                let moves = self.translate(row.seat, &cmd, &mut dig);
                if moves.is_empty() && cmd.starts_with("action") {
                    row.todo.remove(k);
                    done = true;
                    break;
                }
                let before = self.s;
                let fine = !moves.is_empty() && moves.iter().all(|&m| self.s.try_apply(m).is_ok());
                if fine {
                    row.todo.remove(k);
                    done = true;
                    break;
                }
                self.s = before;
                tried.push(cmd);
            }
            if !done {
                // Perhaps an unmentioned choice is in the way.
                let blocked = self.s.pending().is_some();
                assert!(
                    blocked,
                    "{who}: {tried:?} not possible; {:?}\n{}",
                    self.s.players()[row.seat],
                    self.options()
                );
                self.answer_offers();
                if self.s.pending().is_some() && self.s.to_move() == row.seat {
                    self.default_answer(&who);
                }
            }
        }
    }
    fn options(&self) -> String {
        self.legal().iter().map(|m| m.to_string()).collect::<Vec<_>>().join(", ")
    }

    fn run(&mut self) {
        while let Some(row) = self.rows.pop_front() {
            // Points written down after the last move are compared instead.
            if self.s.is_over() {
                self.rows.push_front(row);
                return;
            }
            self.row(row);
            self.answer_offers();
        }
    }
}

/// (points, coins, workers, priests, power, cults)
type Numbers = (i16, u16, u8, u8, [u8; 3], [u8; 4]);

fn numbers(s: &State) -> Vec<Numbers> {
    let of = |p: &Player| (p.vp, p.coins, p.workers, p.priests, p.bowls, p.cults);
    s.players().iter().map(of).collect()
}

#[test]
fn four_player_game() {
    let mut r = Replay::new(include_str!("games/testgame2.txt"));
    r.run();
    assert!(r.s.is_over());
    let expected = [
        (115, 0, 1, 0, [4, 2, 0], [9, 8, 8, 7]),
        (117, 0, 3, 1, [6, 0, 0], [6, 4, 3, 10]),
        (85, 2, 0, 0, [1, 1, 1], [10, 10, 7, 0]),
        (135, 0, 0, 0, [7, 0, 0], [0, 2, 10, 3]),
    ];
    assert_eq!(numbers(&r.s), expected);
    // The log ends with the final scoring, added up by hand.
    let bonus = r.s.final_scores();
    assert_eq!(r.rows.len(), 4);
    for row in &r.rows {
        let points = |c: &String| c[1..c.len() - 2].parse::<i16>().unwrap();
        assert_eq!(row.todo.iter().map(points).sum::<i16>(), bonus[row.seat].total());
    }
}

#[test]
fn five_player_opening() {
    let mut r = Replay::new(include_str!("games/testgame1.txt"));
    r.run();
    assert_eq!(r.s.round, 3);
    let expected = [
        (30, 2, 4, 0, [5, 3, 0], [1, 1, 1, 0]),
        (27, 1, 1, 0, [0, 6, 0], [6, 6, 0, 7]),
        (36, 2, 2, 0, [0, 7, 2], [6, 2, 2, 2]),
        (35, 4, 1, 0, [0, 5, 1], [1, 1, 0, 8]),
        (26, 8, 4, 0, [1, 0, 4], [0, 4, 5, 0]),
    ];
    assert_eq!(numbers(&r.s), expected);
}
