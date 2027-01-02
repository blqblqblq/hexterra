//! Tree search for use at play time.
//!
//! The network values every option of a position; the search then follows the
//! promising ones through the opponents' replies, growing the tree where it
//! matters. Each player is assumed to play for their own good (max^n): their
//! lead, their chance of winning or a mix of these. So a position has one
//! value per seat. Nothing is hidden or random after setup,
//! which means the tree describes the real game.
//!
//! Several threads can grow one tree together. Each reserves a line under a
//! lock, values its last position without the lock, and then adds the result.

use super::big::{ranked, Big};
use super::bot::{margin, won};
use super::features::Features;
use super::net::{Net, OUT};
use super::plan::{is_about, plans, Plan};
use super::taste::{Taste, WIN_POINTS};
use crate::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Options followed per position, best first by the network's estimate.
    pub width: usize,
    /// How strongly a gap in points between options turns into a preference.
    pub temperature: f32,
    /// Weight of exploration, in points.
    pub explore: f32,
    /// What everyone plays for: 0 for their lead in points, 1 for their chance
    /// of winning, or a mix. Needs a network that has learned about winning.
    pub win: f32,
    /// Extra points everyone imagines for each building in their largest area.
    /// A nudge for practice games: it sways choices, not what is expected.
    pub area: f32,
    /// How much the strongest opponents count, as `Taste::strong`. Only big networks
    /// say what every seat will end with.
    pub strong: f32,
    /// Lines a big network reads at the same time, at most. 0 is the old way:
    /// 32, or fewer once a line ends where others are still being read.
    pub group: usize,
}
impl Default for Settings {
    fn default() -> Self {
        Settings {
            width: 12,
            temperature: 3.0,
            explore: 6.0,
            win: 0.0,
            area: 0.0,
            strong: 0.0,
            group: 128,
        }
    }
}
impl Settings {
    /// Applies a change such as `explore=3`.
    pub fn change(&mut self, text: &str) -> Result<(), String> {
        let bad = || format!("not a search setting: {text}");
        let (name, value) = text.split_once('=').ok_or_else(bad)?;
        let number = value.parse::<f32>().ok().filter(|x| x.is_finite() && *x >= 0.0);
        let number = number.ok_or_else(bad)?;
        match name {
            "width" => self.width = value.parse().ok().filter(|&n| n > 0).ok_or_else(bad)?,
            "group" => self.group = number as usize,
            "temperature" if number > 0.0 => self.temperature = number,
            "explore" if number > 0.0 => self.explore = number,
            "win" if number <= 1.0 => self.win = number,
            "area" => self.area = number,
            "strong" => self.strong = number,
            _ => return Err(bad()),
        }
        Ok(())
    }
}

/// Per thread; limits memory to roughly 100 MB for each.
const MAX_NODES: usize = 10_000;

#[derive(Clone, Copy, Debug)]
pub enum Budget {
    /// Positions to look into, on one thread. Repeatable.
    Nodes(usize),
    /// Thinking time per decision, on several threads.
    Time(Duration, usize),
}

/// What a player can expect at the end of the game.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Value {
    /// What everyone plays for, in points; see `Settings::win`.
    pub worth: f32,
    /// Points ahead of the opponents' average.
    pub lead: f32,
    /// Points. Only passed along, as something to learn from.
    pub own: f32,
    /// Chance of winning.
    pub win: f32,
}
impl Value {
    /// From what the network predicts for the time after `s`.
    pub fn new(s: &State, seat: usize, [own, others, win]: [f32; OUT], set: &Settings) -> Value {
        let lead = margin(s, seat) + own - others;
        let mut worth = (1.0 - set.win) * lead + set.win * WIN_POINTS * win;
        if set.area > 0.0 {
            worth += set.area * s.players()[seat].network_size() as f32;
        }
        Value { worth, lead, own: s.players()[seat].vp as f32 + own, win }
    }
    /// The same from every seat's further points, as a big network gives them.
    fn of_all(s: &State, seat: usize, further: &[f32; 4], win: f32, set: &Settings) -> Value {
        let [own, others, _] = seen_by(seat, further);
        let mut out = Value::new(s, seat, [own, others, win], set);
        if set.strong > 0.0 {
            let taste = Taste { strong: set.strong, ..Taste::default() };
            out.worth += (1.0 - set.win) * (taste.worth(s, seat, *further, 0.0) - out.lead);
        }
        out
    }
    fn add(&mut self, v: Value) {
        self.worth += v.worth;
        self.lead += v.lead;
        self.own += v.own;
        self.win += v.win;
    }
}

struct Child {
    state: State,
    /// Which of the position's plans this is.
    plan: usize,
    prior: f32,
    /// Sum of the mover's values; starts with the network's own estimate.
    sum: Value,
    /// Sum of every seat's final points, from a big network; for `study_all`.
    all: [f32; 4],
    visits: f32,
    /// Threads now following a line through this option.
    busy: f32,
    /// The group of lines in which nothing further on was left to read.
    full: usize,
    node: Option<usize>,
    /// Every seat's result, once all lines from here are read to the end.
    exact: Option<[Value; 4]>,
}

struct Node {
    mover: usize,
    children: Vec<Child>,
}

/// Values positions; every thread has its own.
struct Valuer<'a> {
    net: &'a Net,
    features: Features,
    plans: Vec<Plan>,
    outputs: Vec<[f32; OUT]>,
    set: Settings,
}

impl<'a> Valuer<'a> {
    fn new(net: &'a Net, set: Settings) -> Self {
        let features = Features::default();
        Valuer { net, features, plans: vec![], outputs: vec![], set }
    }

    /// A tree node for a position, and the position's value for every seat.
    fn expand(&mut self, s: &State) -> (Node, [Value; 4]) {
        let mover = s.to_move();
        let mut list = std::mem::take(&mut self.plans);
        plans(s, &mut list);
        self.net.predict_plans(s, &list, mover, &mut self.features, &mut self.outputs);
        let outputs = self.outputs.iter().enumerate();
        let mut rated: Vec<(Value, usize)> = outputs
            .map(|(k, &out)| (Value::new(&list[k].after, mover, out, &self.set), k))
            .collect();
        rated.sort_by(|a, b| b.0.worth.total_cmp(&a.0.worth));
        rated.truncate(self.set.width);
        let top = rated[0].0;
        let weight = |v: Value| ((v.worth - top.worth) / self.set.temperature).exp();
        let total: f32 = rated.iter().map(|r| weight(r.0)).sum();
        let children = rated
            .iter()
            .map(|&(v, k)| Child {
                state: list[k].after,
                plan: k,
                prior: weight(v) / total,
                sum: v,
                all: [0.0; 4],
                visits: 1.0,
                busy: 0.0,
                full: 0,
                node: None,
                exact: exact_end(&list[k].after, &self.set),
            })
            .collect();
        self.plans = list;
        // The mover will pick well, so their best option is the better guess.
        let mut values = [top; 4];
        for (seat, v) in values.iter_mut().enumerate() {
            if seat != mover {
                let out = self.net.predict(s, seat, &mut self.features);
                *v = Value::new(s, seat, out, &self.set);
            }
        }
        (Node { mover, children }, values)
    }
}

/// The network that judges positions.
#[derive(Clone, Copy)]
pub enum Mind<'a> {
    Small(&'a Net),
    Big(&'a Big),
}
impl<'a> From<&'a Net> for Mind<'a> {
    fn from(net: &'a Net) -> Self {
        Mind::Small(net)
    }
}

/// `[own, others, win]` for a seat, from every seat's further points.
fn seen_by(seat: usize, further: &[f32; 4]) -> [f32; OUT] {
    let others = (further.iter().sum::<f32>() - further[seat]) / 3.0;
    [further[seat], others, 0.0]
}

impl<'a> Mind<'a> {
    /// What the network expects for `seat` after `s`, without reading ahead.
    pub fn predict(self, s: &State, seat: usize) -> [f32; OUT] {
        match self {
            Mind::Small(net) => net.predict(s, seat, &mut Features::default()),
            Mind::Big(big) => seen_by(seat, &big.further(&[(s, seat)])[0]),
        }
    }

    /// Which of the plans in `s` deserve attention, by a big network that
    /// makes its own shortlists. Others look at all of them.
    pub fn shortlist(self, s: &State, list: &[Plan], most: usize) -> Vec<usize> {
        match self {
            Mind::Big(big) if big.helper.is_none() && list.len() > most => {
                let mut order = ranked(&big.look(&[(s, list)], 1)[0]);
                order.truncate(most);
                order
            }
            _ => (0..list.len()).collect(),
        }
    }

    /// What positions are worth to a seat, without reading ahead.
    pub fn values(self, all: &[State], seat: usize, set: &Settings) -> Vec<Value> {
        match self {
            Mind::Small(_) => {
                all.iter().map(|s| Value::new(s, seat, self.predict(s, seat), set)).collect()
            }
            Mind::Big(big) => {
                let asks: Vec<_> = all.iter().map(|s| (s, seat)).collect();
                let further = big.further(&asks);
                all.iter().zip(&further).map(|(s, f)| Value::of_all(s, seat, f, 0.0, set)).collect()
            }
        }
    }

    /// What the network expects for `seat` after each of the plans in `s`.
    pub fn predict_plans(self, s: &State, list: &[Plan], seat: usize) -> Vec<[f32; OUT]> {
        let mut out = vec![];
        match self {
            Mind::Small(net) => {
                net.predict_plans(s, list, seat, &mut Features::default(), &mut out)
            }
            Mind::Big(big) => {
                let asks: Vec<_> = list.iter().map(|p| (&p.after, seat)).collect();
                out.extend(big.further(&asks).iter().map(|f| seen_by(seat, f)));
            }
        }
        out
    }
}

/// Does something for every position, on several threads.
fn for_all<T: Send>(ends: &[State], work: impl Fn(&[State]) -> Vec<T> + Sync) -> Vec<T> {
    std::thread::scope(|scope| {
        let mut parts = ends.chunks(ends.len().div_ceil(HANDS).max(4));
        let (first, work) = (parts.next().unwrap_or_default(), &work);
        let handles: Vec<_> = parts.map(|part| scope.spawn(move || work(part))).collect();
        let mut all = work(first);
        all.extend(handles.into_iter().flat_map(|h| h.join().unwrap()));
        all
    })
}

/// For every position the `width` options that the helper likes best.
fn helped(net: &Net, ends: &[State], width: usize, set: &Settings) -> Vec<Vec<(usize, State)>> {
    for_all(ends, |part| {
        let mut v = Valuer::new(net, *set);
        let shortlist = |s: &State| {
            plans(s, &mut v.plans);
            let seat = s.to_move();
            net.predict_plans(s, &v.plans, seat, &mut v.features, &mut v.outputs);
            let worth = |k: usize| Value::new(&v.plans[k].after, seat, v.outputs[k], set).worth;
            let mut order = ranked(&(0..v.plans.len()).map(worth).collect::<Vec<_>>());
            order.truncate(width);
            order.iter().map(|&k| (k, v.plans[k].after)).collect()
        };
        part.iter().map(shortlist).collect()
    })
}

/// The same by the big network itself, from one look at all of them.
fn own_choice(big: &Big, ends: &[State], width: usize) -> Vec<Vec<(usize, State)>> {
    let all: Vec<Vec<Plan>> = for_all(ends, |part| {
        let list = |s: &State| {
            let mut out = vec![];
            plans(s, &mut out);
            out
        };
        part.iter().map(list).collect()
    });
    // With few options there is nothing to choose.
    let asks = ends.iter().zip(&all).filter(|(_, list)| list.len() > width);
    let asks: Vec<_> = asks.map(|(s, list)| (s, &list[..])).collect();
    let mut said = big.look(&asks, HANDS.min(asks.len().div_ceil(4))).into_iter();
    let shortlist = |list: &Vec<Plan>| {
        let mut order: Vec<usize> = (0..list.len()).collect();
        if list.len() > width {
            order = ranked(&said.next().unwrap());
            order.truncate(width);
        }
        order.iter().map(|&k| (k, list[k].after)).collect()
    };
    all.iter().map(shortlist).collect()
}

/// The shortlists, by the helper or by the big network itself.
fn choose(big: &Big, ends: &[State], width: usize, set: &Settings) -> Vec<Vec<(usize, State)>> {
    match &big.helper {
        Some(net) => helped(net, ends, width, set),
        None => own_choice(big, ends, width),
    }
}

/// Tree nodes for a group of positions, valued by the big network in one go.
/// Only the `width` options on the shortlist get its attention.
fn expand_all(big: &Big, ends: &[State], width: usize, set: &Settings) -> Vec<(Node, [Value; 4])> {
    rate_all(big, ends, choose(big, ends, width, set), set)
}

/// The same for shortlists that are there already.
fn rate_all(
    big: &Big,
    ends: &[State],
    lists: Vec<Vec<(usize, State)>>,
    set: &Settings,
) -> Vec<(Node, [Value; 4])> {
    let asks = ends.iter().zip(&lists).flat_map(|(s, list)| {
        let open = list.iter().filter(|(_, after)| !after.is_over());
        open.map(|(_, after)| (after, s.to_move()))
    });
    let mut further = big.further(&asks.collect::<Vec<_>>()).into_iter();
    let node = |(s, list): (&State, Vec<(usize, State)>)| {
        let mover = s.to_move();
        // For every option what it is worth to all seats.
        let mut rated: Vec<([Value; 4], usize, State)> = vec![];
        for (k, after) in list {
            let values = exact_end(&after, set).unwrap_or_else(|| {
                let f = further.next().unwrap();
                std::array::from_fn(|i| Value::of_all(&after, i, &f, 0.0, set))
            });
            rated.push((values, k, after));
        }
        rated.sort_by(|a, b| b.0[mover].worth.total_cmp(&a.0[mover].worth));
        // The mover will pick well, so that is what the position is worth.
        let top = rated[0].0;
        let weight = |v: Value| ((v.worth - top[mover].worth) / set.temperature).exp();
        let total: f32 = rated.iter().map(|r| weight(r.0[mover])).sum();
        let child = |(values, plan, state): ([Value; 4], usize, State)| Child {
            state,
            plan,
            prior: weight(values[mover]) / total,
            sum: values[mover],
            all: values.map(|v| v.own),
            visits: 1.0,
            busy: 0.0,
            full: 0,
            node: None,
            exact: state.is_over().then_some(values),
        };
        (Node { mover, children: rated.into_iter().map(child).collect() }, top)
    };
    ends.iter().zip(lists).map(node).collect()
}

/// Threads that make shortlists, and positions looked into at the same time:
/// the graphics card is only fast with many at once.
const HANDS: usize = 6;
const GROUP: usize = 32;

/// Like `grow` with a small network, but a group of lines at a time. Groups
/// start small, because their lines do not know of each other's results.
fn grow_big(big: &Big, s: &State, set: Settings, go_on: impl Fn(&Tree) -> bool) -> Tree {
    // A look at more options costs little if it is done only once.
    let mut t = plant(big, s, &set, 2 * set.width);
    grow_on(big, &mut t, &set, 4 * MAX_NODES, go_on);
    t
}

/// A tree with only its first position, and so many options in it.
fn plant(big: &Big, s: &State, set: &Settings, width: usize) -> Tree {
    let (root, sum) = expand_all(big, &[*s], width, set).pop().unwrap();
    let (nodes, explore) = (vec![root], set.explore);
    Tree { nodes, explore, group: 0, spread: false, focus: vec![], started: 0, sum, lines: 1.0 }
}

/// Reads on until `go_on` says no, or until there are `most` positions or
/// nothing is left to read: then the answer is false.
fn grow_on(
    big: &Big,
    t: &mut Tree,
    set: &Settings,
    most: usize,
    go_on: impl Fn(&Tree) -> bool,
) -> bool {
    while t.nodes.len() < most && t.solved(0).is_none() {
        let old = set.group == 0;
        let size = (t.lines as usize / 2).clamp(1, if old { GROUP } else { set.group });
        t.group += 1;
        let (mut lines, mut ends, mut line) = (vec![], vec![], vec![]);
        while lines.len() < size && go_on(t) {
            let end = if old { t.reserve(&mut line) } else { t.reserve_any(&mut line) };
            let Some(end) = end else { break };
            t.started += 1;
            lines.push(line.clone());
            ends.push(end);
        }
        if lines.is_empty() {
            return true;
        }
        for (line, (node, values)) in lines.iter().zip(expand_all(big, &ends, set.width, set)) {
            t.add(line, node, values);
        }
    }
    false
}

/// What reading ahead says about one position.
pub(super) struct Reading {
    /// Of every option followed: its number in `plans`, how much it is worth
    /// at first sight and after reading ahead, and how many lines went there.
    pub options: Vec<(usize, f32, f32, f32)>,
    /// Every seat's final points after the best option, at first sight.
    pub first: [f32; 4],
    /// The same after reading ahead.
    pub read: [f32; 4],
}

/// Lines per tree at the same time in `study_all`: many make them alike.
const TOGETHER: usize = 8;

/// Reads ahead from many positions at the same time, which keeps the graphics
/// card busy: `nodes` positions for each. They must be on the same map.
pub(super) fn study_all(big: &Big, all: &[State], nodes: usize, set: &Settings) -> Vec<Reading> {
    let plant = |(root, sum): (Node, [Value; 4])| Tree {
        nodes: vec![root],
        explore: set.explore,
        group: 0,
        spread: false,
        focus: vec![],
        started: 0,
        sum,
        lines: 1.0,
    };
    let mut trees: Vec<Tree> =
        expand_all(big, all, 2 * set.width, set).into_iter().map(plant).collect();
    let sight = |t: &Tree| -> Vec<(f32, [f32; 4])> {
        t.nodes[0].children.iter().map(|c| (c.sum.worth, c.all)).collect()
    };
    let first: Vec<_> = trees.iter().map(sight).collect();
    loop {
        let (mut lines, mut ends, mut line) = (vec![], vec![], vec![]);
        for (k, t) in trees.iter_mut().enumerate() {
            let size = (t.lines as usize / 2).clamp(1, TOGETHER);
            t.group += 1;
            for _ in 0..size {
                if t.started >= nodes || t.solved(0).is_some() {
                    break;
                }
                let Some(end) = t.reserve_any(&mut line) else { break };
                t.started += 1;
                lines.push((k, line.clone()));
                ends.push(end);
            }
        }
        if lines.is_empty() {
            break;
        }
        for ((k, line), (node, values)) in lines.iter().zip(expand_all(big, &ends, set.width, set))
        {
            trees[*k].add(line, node, values);
        }
    }
    let reading = |(t, first): (&Tree, Vec<(f32, [f32; 4])>)| {
        let told = t.verdicts();
        let best = pick(&told);
        let at = told.iter().position(|v| v.plan == best.plan).unwrap();
        let c = &t.nodes[0].children[at];
        let read = c.exact.map_or(c.all.map(|x| x / c.visits), |v| v.map(|v| v.own));
        let options = told.iter().zip(&first);
        let options = options.map(|(v, f)| (v.plan, f.0, v.value.worth, v.visits)).collect();
        Reading { options, first: first[0].1, read }
    };
    trees.iter().zip(first).map(reading).collect()
}

/// How often a person plays the network's first favourite, the second and so on:
/// 313 decisions in five games of the user against big networks, smoothed.
const PERSON: [f32; 16] = [
    0.45, 0.13, 0.11, 0.05, 0.035, 0.035, 0.035, 0.035, 0.015, 0.015, 0.015, 0.015, 0.015, 0.015,
    0.015, 0.015,
];

/// What a `Memory` may take, in bytes, advice included (the user, 2 Jan 2027).
pub const MEMORY: usize = 2_000_000_000;

/// How many positions fit in `MEMORY`: about 4.4 KB each at 4 options.
pub fn positions_kept(set: &Settings) -> usize {
    // The last part is for what the system keeps about every list.
    MEMORY / (size_of::<Node>() + set.width.max(1) * size_of::<Child>() + 32)
}
/// How many of those may be read while nobody asks anything, so that there is always
/// room to compare options.
fn read_ahead(set: &Settings) -> usize {
    positions_kept(set) / 5 * 4
}

/// What advice is about.
#[derive(Clone, Copy)]
pub enum About<'a> {
    /// The best options.
    Best,
    /// Every way to do these moves, next to a few of the best others.
    Doing(&'a [Move]),
    /// The best options, next to this one that was played.
    Played(&'a Plan),
}

/// Why advice ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    /// Nothing is left to find out.
    Known,
    /// `stop` was set.
    Stopped,
    /// Its time is over, if it had any limit.
    Late,
    /// There is no room to read more.
    Full,
}

/// What a big network read during a game, so that nothing need be read twice.
/// It holds the values of all seats, so all bots at the table can share it.
pub struct Memory {
    state: State,
    set: Settings,
    tree: Tree,
}

impl Memory {
    /// `person` says that a person is to move, see `follow`.
    pub fn new(big: &Big, s: &State, set: Settings, person: bool) -> Memory {
        Memory { state: *s, set, tree: Memory::start(big, s, &set, person) }
    }

    fn start(big: &Big, s: &State, set: &Settings, person: bool) -> Tree {
        let width = if person { PERSON.len() } else { 2 * set.width };
        Tree { spread: person, ..plant(big, s, set, width) }
    }

    /// Goes on to a later position and keeps what was read from there on.
    /// Starts anew if that position was never looked into.
    ///
    /// If a person is to move there, all that they may well do gets its share
    /// of the lines, not nearly everything what the network would do itself:
    /// only lines after the move they choose are of use.
    pub fn follow(&mut self, big: &Big, s: &State, person: bool) {
        if self.state == *s {
            return;
        }
        let fresh = Memory::start(big, s, &self.set, person);
        self.tree = match self.tree.find(s) {
            Some(at) => self.tree.below(at, fresh),
            None => fresh,
        };
        self.state = *s;
    }

    /// Reads on while `go_on` says so. False once there is nothing more to do.
    pub fn read(&mut self, big: &Big, go_on: impl Fn() -> bool) -> bool {
        grow_on(big, &mut self.tree, &self.set, read_ahead(&self.set), |_| go_on())
    }

    /// Like the function `advise`, but it starts from what was read before, and
    /// what it reads is kept. In each round the options read least come first,
    /// until all have as many lines.
    ///
    /// `s` is the position of this memory, or one in the middle of the decision
    /// that starts there.
    ///
    /// With moves asked about, all time goes to the plans that do that and to
    /// a few of the best others. The best answer comes first, then the others.
    ///
    /// Without a `time` it goes on until `stop` is set, all is known or there are
    /// `room` positions. Then it goes over all options again and again, each time
    /// twice as long, so that one dropped too soon gets another chance. When the room
    /// is used up, it forgets what it read about the worst ones and goes on with the best.
    #[allow(clippy::too_many_arguments)]
    pub fn advise(
        &mut self,
        big: &Big,
        s: &State,
        about: About,
        time: Option<Duration>,
        room: usize,
        stop: &AtomicBool,
        mut report: impl FnMut(&[Advice]),
    ) -> (Vec<Advice>, End) {
        let begin = Instant::now();
        let mut list = vec![];
        plans(s, &mut list);
        let known =
            |t: &Tree, after: &State| t.nodes[0].children.iter().position(|c| c.state == *after);
        // Halfway a decision there may be good options that were not among the
        // best at its start.
        let mut new = choose(big, &[*s], OWN_ADVISED, &self.set).pop().unwrap();
        let asked = if let About::Doing(moves) = about { moves } else { &[] };
        // The ways to do what was asked, best first at a glance.
        let mut own: Vec<Plan> =
            list.iter().filter(|p| is_about(p.moves(), asked)).copied().collect();
        if own.is_empty() && !asked.is_empty() {
            own.extend(Plan::of(s, asked));
        }
        if own.len() > 1 {
            let seat = s.to_move();
            let after: Vec<State> = own.iter().map(|p| p.after).collect();
            let values = Mind::Big(big).values(&after, seat, &self.set);
            let worths: Vec<f32> = values.iter().map(|v| v.worth).collect();
            own = ranked(&worths).iter().take(ASKED).map(|&k| own[k]).collect();
        }
        new.extend(own.iter().map(|p| (0, p.after)));
        if let About::Played(p) = about {
            new.push((0, p.after));
            if !list.iter().any(|x| x.after == p.after) {
                list.push(*p);
            }
        }
        new.retain(|(_, after)| known(&self.tree, after).is_none());
        // The played one may have been chosen already.
        let twice = |k: usize| new[..k].iter().any(|x| x.1 == new[k].1);
        let new: Vec<_> = (0..new.len()).filter(|&k| !twice(k)).map(|k| new[k]).collect();
        if !new.is_empty() {
            let (node, _) = rate_all(big, &[*s], vec![new], &self.set).pop().unwrap();
            let unnamed = node.children.into_iter().map(|c| Child { plan: usize::MAX, ..c });
            self.tree.nodes[0].children.extend(unnamed);
        }

        let find = |p: &Plan| Some((known(&self.tree, &p.after)?, *p));
        let mut all: Vec<(usize, Plan)> = list.iter().filter_map(find).collect();
        let mut rivals = vec![];
        if !own.is_empty() {
            rivals = std::mem::replace(&mut all, own.iter().filter_map(find).collect());
            rivals.retain(|r| !is_about(r.1.moves(), asked));
        }
        let played = match about {
            About::Played(p) => known(&self.tree, &p.after),
            _ => None,
        };
        let finalists = match about {
            About::Best => FINALISTS,
            About::Doing(_) => 1,
            About::Played(_) => SHOWN,
        };
        let advice = |t: &Tree, &(k, plan): &(usize, Plan)| {
            let (root, c) = (&t.nodes[0], &t.nodes[0].children[k]);
            let value = c.exact.map_or(mean(c.sum, c.visits), |v| v[root.mover]);
            Advice { plan, value, lines: c.visits - 1.0, exact: c.exact.is_some() }
        };
        // A hopeful first look is no match for what was really read.
        let best_first = |t: &Tree, some: &mut [(usize, Plan)]| {
            some.sort_by(|a, b| {
                let (a, b) = (advice(t, a), advice(t, b));
                let glance = |a: &Advice| !a.exact && a.lines < 200.0;
                glance(&a).cmp(&glance(&b)).then(b.value.worth.total_cmp(&a.value.worth))
            })
        };
        best_first(&self.tree, &mut rivals);
        rivals.truncate(RIVALS);
        // The best first, now and while reading.
        let show = |t: &Tree, all: &[(usize, Plan)], rivals: &[(usize, Plan)]| -> Vec<Advice> {
            let (mut all, mut rivals) = (all.to_vec(), rivals.to_vec());
            best_first(t, &mut all);
            best_first(t, &mut rivals);
            let (top, rest) = all.split_at(1);
            top.iter().chain(&rivals).chain(rest).map(|a| advice(t, a)).collect()
        };
        // Those still compared: the best `left`, the one that was played, and the rivals.
        let compared = |all: &[(usize, Plan)], left: usize, rivals: &[(usize, Plan)]| {
            let more = all[left..].iter().filter(|a| Some(a.0) == played);
            all[..left].iter().chain(more).chain(rivals).map(|a| a.0).collect::<Vec<usize>>()
        };
        if !own.is_empty() {
            self.make_room(room / 5 * 4, &compared(&all, all.len(), &rivals));
        }

        // For the values to appear on the page while a long round goes on.
        let told = std::cell::RefCell::new((Instant::now(), &mut report));
        let mut span = time.unwrap_or(FIRST_PASS);
        // Once there was no room for more than the best.
        let mut narrow = false;
        let end = 'passes: loop {
            best_first(&self.tree, &mut all);
            let pass = if time.is_some() { begin + span } else { Instant::now() + span };
            let mut left = if narrow { finalists.min(all.len()) } else { all.len() };
            if all.len() + rivals.len() < 2 {
                break End::Known;
            }
            loop {
                (told.borrow_mut().1)(&show(&self.tree, &all, &rivals));
                let until = Instant::now() + share_of(left, finalists, pass);
                self.tree.focus = compared(&all, left, &rivals);
                while Instant::now() < until && !stop.load(Ordering::Relaxed) {
                    let more = grow_on(big, &mut self.tree, &self.set, room, |t| {
                        let mut told = told.borrow_mut();
                        if told.0.elapsed() > TELL_EVERY {
                            told.0 = Instant::now();
                            (told.1)(&show(t, &all, &rivals));
                        }
                        Instant::now() < until && !stop.load(Ordering::Relaxed)
                    });
                    if more || self.size() < room {
                        break;
                    }
                    // Only what is known about the best ones matters from here on.
                    best_first(&self.tree, &mut all);
                    (narrow, left) = (true, finalists.min(all.len()));
                    let keep = compared(&all, left, &rivals);
                    self.make_room(room / 5 * 4, &keep);
                    self.tree.focus = keep;
                    if self.size() > room / 10 * 9 {
                        self.tree.focus.clear();
                        break 'passes End::Full;
                    }
                }
                let root = &self.tree.nodes[0].children;
                let done = self.tree.focus.iter().all(|&k| root[k].exact.is_some());
                self.tree.focus.clear();
                best_first(&self.tree, &mut all[..left]);
                if stop.load(Ordering::Relaxed) {
                    break 'passes End::Stopped;
                }
                if done {
                    break 'passes End::Known;
                }
                if left <= finalists {
                    break;
                }
                left = left.div_ceil(2);
            }
            if time.is_some() {
                break End::Late;
            }
            span = (span * 2).min(LONGEST_PASS);
        };
        let all = show(&self.tree, &all, &rivals);
        report(&all);
        (all, end)
    }

    /// Forgets positions until there are at most `most`, if it can be done
    /// without the options `keep` of the first position: the worst options go
    /// first. What was found out about the options themselves stays.
    pub fn make_room(&mut self, most: usize, keep: &[usize]) {
        let mut size = self.size();
        if size <= most {
            return;
        }
        let worth = |c: &Child| c.sum.worth / c.visits;
        let root = &self.tree.nodes[0].children;
        let mut order: Vec<usize> = (0..root.len()).filter(|k| !keep.contains(k)).collect();
        order.sort_by(|&a, &b| worth(&root[a]).total_cmp(&worth(&root[b])));
        for k in order {
            if size <= most {
                break;
            }
            if let Some(at) = self.tree.nodes[0].children[k].node.take() {
                size -= self.tree.count(at);
            }
        }
        self.tree.nodes = self.tree.gather(0);
    }

    /// Positions looked into from here on.
    pub fn size(&self) -> usize {
        self.tree.nodes.len()
    }

    /// How many moves deep those positions are, on average and at most.
    pub fn depth(&self) -> (f32, usize) {
        let (mut level, mut depth, mut sum) = (vec![0], 0, 0);
        loop {
            let next = level.iter().flat_map(|&at: &usize| &self.tree.nodes[at].children);
            level = next.filter_map(|c| c.node).collect();
            if level.is_empty() {
                return (sum as f32 / self.size().max(2) as f32, depth);
            }
            depth += 1;
            sum += depth * level.len();
        }
    }

    pub fn verdicts(&self) -> Vec<Verdict> {
        self.tree.verdicts()
    }
}

/// Options taken from the first position on, as (node, child).
type Line = Vec<(usize, usize)>;

struct Tree {
    nodes: Vec<Node>,
    explore: f32,
    /// The group now being put together, from 1 on.
    group: usize,
    /// Whether a person chooses in the first position, as in `PERSON`.
    spread: bool,
    /// If not empty, only these options of the first position are read, the one
    /// with the fewest lines first.
    focus: Vec<usize>,
    /// Lines handed out so far.
    started: usize,
    /// Sum of what the lines were worth to every seat, and how many.
    sum: [Value; 4],
    lines: f32,
}

impl Tree {
    /// The node of a position at most a few moves on, if it was looked into.
    fn find(&self, s: &State) -> Option<usize> {
        let mut level = vec![0];
        for _ in 0..4 {
            let mut next = vec![];
            for c in level.iter().flat_map(|&at: &usize| &self.nodes[at].children) {
                if c.state == *s {
                    return c.node;
                }
                next.extend(c.node);
            }
            level = next;
        }
        None
    }

    /// How many nodes there are from this one on.
    fn count(&self, at: usize) -> usize {
        let (mut from, mut n) = (vec![at], 0);
        while let Some(at) = from.pop() {
            n += 1;
            from.extend(self.nodes[at].children.iter().filter_map(|c| c.node));
        }
        n
    }

    /// Takes out a node and all that comes after it.
    fn gather(&mut self, at: usize) -> Vec<Node> {
        let mut old: Vec<Option<Node>> = self.nodes.drain(..).map(Some).collect();
        let (mut from, mut nodes) = (vec![at], vec![]);
        while let Some(&k) = from.get(nodes.len()) {
            let mut node = old[k].take().expect("every node hangs on one option");
            for c in &mut node.children {
                if let Some(next) = &mut c.node {
                    from.push(*next);
                    *next = from.len() - 1;
                }
                c.full = 0;
            }
            nodes.push(node);
        }
        nodes
    }

    /// Only what comes after a node. The new first position gets the options of
    /// `fresh`, which are more, and keeps what is known about them.
    fn below(&mut self, at: usize, mut fresh: Tree) -> Tree {
        let mut nodes = self.gather(at);
        let mut known = std::mem::take(&mut nodes[0].children);
        let mut root = fresh.nodes.pop().unwrap();
        for c in &mut root.children {
            if let Some(k) = known.iter().position(|x| x.plan == c.plan) {
                *c = Child { prior: c.prior, ..known.swap_remove(k) };
            }
        }
        root.children.append(&mut known);
        nodes[0] = root;
        Tree { started: nodes.len(), lines: nodes.len() as f32, nodes, ..fresh }
    }

    fn verdicts(&self) -> Vec<Verdict> {
        let root = &self.nodes[0];
        let verdict = |c: &Child| {
            let value = c.exact.map_or(mean(c.sum, c.visits), |v| v[root.mover]);
            Verdict { plan: c.plan, visits: c.visits, value, exact: c.exact.is_some() }
        };
        root.children.iter().map(verdict).collect()
    }

    /// The mover's best option among those read to the end.
    fn best_exact(&self, at: usize) -> Option<[Value; 4]> {
        let node = &self.nodes[at];
        let known = node.children.iter().filter_map(|c| c.exact);
        known.max_by(|a, b| a[node.mover].worth.total_cmp(&b[node.mover].worth))
    }

    /// The exact value of a position, if every option has been read to the end.
    fn solved(&self, at: usize) -> Option<[Value; 4]> {
        let done = self.nodes[at].children.iter().all(|c| c.exact.is_some());
        done.then(|| self.best_exact(at)).flatten()
    }

    /// Reserves the most interesting unfinished line, whose last position is
    /// yet to be valued. None if other threads are at every end of the line;
    /// they will be done in a moment.
    fn reserve(&mut self, line: &mut Line) -> Option<State> {
        self.walk(line).then(|| self.take(line))
    }

    /// The same, but where every option is being read already it looks
    /// elsewhere. None if that is so everywhere.
    fn reserve_any(&mut self, line: &mut Line) -> Option<State> {
        while !self.walk(line) {
            let &(at, k) = line.last()?;
            self.nodes[at].children[k].full = self.group;
        }
        Some(self.take(line))
    }

    /// Follows the most interesting line; false if it ends where nothing is
    /// left to read now.
    fn walk(&self, line: &mut Line) -> bool {
        line.clear();
        let mut at = 0;
        loop {
            let node = &self.nodes[at];
            // Lines under way count as visits for exploring, not for the
            // average, so threads spread out without distorting any value.
            let total: f32 = node.children.iter().map(|c| c.visits + c.busy).sum();
            let mut best = (usize::MAX, f32::NEG_INFINITY);
            for (k, c) in node.children.iter().enumerate() {
                let taken = c.node.is_none() && c.busy > 0.0;
                let bonus = self.explore * c.prior * total.sqrt() / (c.visits + c.busy);
                let mut score = c.sum.worth / c.visits + bonus;
                if at == 0 && self.spread {
                    let share = PERSON.get(k).copied().unwrap_or(0.01);
                    score = -(c.visits + c.busy) / share;
                }
                if at == 0 && !self.focus.is_empty() {
                    if !self.focus.contains(&k) {
                        continue;
                    }
                    score = -(c.visits + c.busy);
                }
                let full = c.full > 0 && c.full == self.group;
                if c.exact.is_none() && !taken && !full && score > best.1 {
                    best = (k, score);
                }
            }
            let k = best.0;
            if k == usize::MAX {
                return false;
            }
            line.push((at, k));
            match node.children[k].node {
                Some(next) => at = next,
                None => return true,
            }
        }
    }

    fn take(&mut self, line: &Line) -> State {
        for &(at, k) in line.iter() {
            self.nodes[at].children[k].busy += 1.0;
        }
        let &(at, k) = line.last().unwrap();
        self.nodes[at].children[k].state
    }

    /// Adds the position at the end of a reserved line and passes its value
    /// back to the start.
    fn add(&mut self, line: &Line, node: Node, mut values: [Value; 4]) {
        self.nodes.push(node);
        let mut next = self.nodes.len() - 1;
        for &(at, k) in line.iter().rev() {
            let exact = self.solved(next);
            values = exact.unwrap_or(values);
            let mover = self.nodes[at].mover;
            let child = &mut self.nodes[at].children[k];
            child.node = Some(next);
            child.exact = exact;
            child.sum.add(values[mover]);
            child.all.iter_mut().zip(values).for_each(|(sum, v)| *sum += v.own);
            child.visits += 1.0;
            child.busy -= 1.0;
            // The mover would rather take a known better option than this one.
            if let Some(known) = self.best_exact(at) {
                if known[mover].worth > values[mover].worth {
                    values = known;
                }
            }
            next = at;
        }
        for (sum, v) in self.sum.iter_mut().zip(values) {
            sum.add(v);
        }
        self.lines += 1.0;
    }
}

fn exact_end(s: &State, set: &Settings) -> Option<[Value; 4]> {
    s.is_over().then(|| std::array::from_fn(|i| Value::of_all(s, i, &[0.0; 4], won(s, i), set)))
}

/// What a tree found out about one option of the first position.
#[derive(Clone, Copy, Debug)]
pub struct Verdict {
    /// Index into `plans(s)`.
    pub plan: usize,
    /// Lines that went through it, plus one.
    pub visits: f32,
    pub value: Value,
    /// Whether every line was read to the end of the game.
    pub exact: bool,
}

/// Grows one tree from `s` until `go_on` says no.
fn grow(
    mind: Mind,
    s: &State,
    set: Settings,
    threads: usize,
    go_on: impl Fn(&Tree) -> bool + Sync,
) -> Tree {
    let net = match mind {
        Mind::Small(net) => net,
        Mind::Big(big) => return grow_big(big, s, set, go_on),
    };
    let (root, sum) = Valuer::new(net, set).expand(s);
    let tree = Tree {
        nodes: vec![root],
        explore: set.explore,
        group: 0,
        spread: false,
        focus: vec![],
        started: 0,
        sum,
        lines: 1.0,
    };
    let tree = Mutex::new(tree);
    let work = || {
        let mut valuer = Valuer::new(net, set);
        let mut line = vec![];
        loop {
            let mut t = tree.lock().unwrap();
            let full = t.nodes.len() >= MAX_NODES * threads;
            if full || t.solved(0).is_some() || !go_on(&t) {
                return;
            }
            let Some(end) = t.reserve(&mut line) else {
                drop(t);
                std::thread::yield_now();
                continue;
            };
            t.started += 1;
            drop(t);
            let (node, values) = valuer.expand(&end);
            tree.lock().unwrap().add(&line, node, values);
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..threads {
            scope.spawn(work);
        }
        work();
    });
    tree.into_inner().unwrap()
}

fn mean(sum: Value, count: f32) -> Value {
    Value {
        worth: sum.worth / count,
        lead: sum.lead / count,
        own: sum.own / count,
        win: sum.win / count,
    }
}

/// The chosen index into `plans(s)`, with what it expects that to be worth.
pub fn search(net: &Net, s: &State, budget: Budget) -> (usize, f32) {
    search_with(net, s, budget, Settings::default())
}

pub fn search_with(net: &Net, s: &State, budget: Budget, set: Settings) -> (usize, f32) {
    let best = pick(&study(net, s, budget, set));
    (best.plan, best.value.worth)
}

/// What the search finds out about each option it follows.
pub fn study(net: &Net, s: &State, budget: Budget, set: Settings) -> Vec<Verdict> {
    study_as(net.into(), s, budget, set)
}

/// The same with either kind of network.
pub fn study_as(mind: Mind, s: &State, budget: Budget, set: Settings) -> Vec<Verdict> {
    // With one option there is nothing to find out.
    let open = |t: &Tree| t.nodes[0].children.len() > 1;
    let tree = match budget {
        Budget::Nodes(n) => grow(mind, s, set, 1, |t| open(t) && t.started < n),
        Budget::Time(time, threads) => {
            let start = Instant::now();
            grow(mind, s, set, threads.max(1), |t| open(t) && start.elapsed() < time)
        }
    };
    tree.verdicts()
}

/// An option as advice for a person.
#[derive(Clone)]
pub struct Advice {
    pub plan: Plan,
    pub value: Value,
    /// Lines read for this value; 0 if the network only had a glance.
    pub lines: f32,
    /// Whether every line was read to the end of the game.
    pub exact: bool,
}

/// Options that get a search of their own at first, and at the end.
const ADVISED: usize = 24;
/// At first, for a big network that makes its own shortlists.
const OWN_ADVISED: usize = 12;
const FINALISTS: usize = 3;
/// As many of the best are compared with what was played.
pub const SHOWN: usize = 4;
/// How long advice without a time limit takes to compare all options for the first time.
const FIRST_PASS: Duration = Duration::from_secs(10);
/// Every pass takes twice as long as the one before, up to this.
const LONGEST_PASS: Duration = Duration::from_secs(3600);
/// How often it says how things stand.
const TELL_EVERY: Duration = Duration::from_millis(700);
/// Ways to do what was asked, and other options to compare it with.
const ASKED: usize = 6;
const RIVALS: usize = 3;

/// The time for this round, if every round gets as much.
fn share_of(left: usize, finalists: usize, end: Instant) -> Duration {
    let halvings = std::iter::successors(Some(left), |&n| Some(n.div_ceil(2)));
    let rounds = 1 + halvings.take_while(|&n| n > finalists).count() as u32;
    end.saturating_duration_since(Instant::now()) / rounds
}

/// Compares the options in `s` more fairly than `study`, which spends nearly
/// all its time on the first favourite. Here every option gets a tree of its
/// own. The better half then gets a new one with twice the time, and so on.
///
/// Calls `report` after each of these rounds, with the best options so far
/// first. Takes `time` at most, and ends early once `stop` is set. Without a `time` it
/// does all that again with twice the time, until the trees of the best are full.
/// What was `played` is always among those.
#[allow(clippy::too_many_arguments)]
pub fn advise<'a>(
    mind: impl Into<Mind<'a>>,
    s: &State,
    played: Option<&Plan>,
    time: Option<Duration>,
    threads: usize,
    set: Settings,
    stop: &AtomicBool,
    mut report: impl FnMut(&[Advice]),
) -> (Vec<Advice>, End) {
    let (mind, seat) = (mind.into(), s.to_move());
    let mut list = vec![];
    plans(s, &mut list);
    // What the network would never consider itself comes last.
    let chosen = mind.shortlist(s, &list, OWN_ADVISED);
    if let Some(p) = played.filter(|p| !list.iter().any(|x| x.after == p.after)) {
        list.push(*p);
    }
    let after: Vec<State> = list.iter().map(|p| p.after).collect();
    let glance = |(plan, value): (&Plan, Value)| {
        let exact = plan.after.is_over();
        Advice { plan: *plan, value, lines: 0.0, exact }
    };
    let all: Vec<Advice> = list.iter().zip(mind.values(&after, seat, &set)).map(glance).collect();
    let best_first = |a: &Advice, b: &Advice| b.value.worth.total_cmp(&a.value.worth);
    let mut k = 0;
    let (mut first, mut rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|_| {
        k += 1;
        chosen.contains(&(k - 1))
    });
    first.sort_by(best_first);
    rest.sort_by(best_first);
    first.append(&mut rest);
    let mut all = first;
    let finalists = if played.is_some() { SHOWN + 1 } else { FINALISTS };
    // A tree that was full before would only come out the same.
    let full = |a: &Advice| a.lines >= (MAX_NODES * threads.max(1)) as f32;
    // Among the first `left` belongs what was played.
    let keep_played = |all: &mut [Advice], left: usize| {
        let at = played.and_then(|p| all.iter().position(|a| a.plan.after == p.after));
        if let Some(at) = at.filter(|&at| at >= left) {
            all[left - 1..=at].rotate_right(1);
        }
    };
    let mut span = time.unwrap_or(FIRST_PASS);
    let end = 'passes: loop {
        if all.len() < 2 {
            break End::Known;
        }
        let end = Instant::now() + span;
        let mut left = chosen.len().min(ADVISED).max(finalists).min(all.len());
        loop {
            keep_played(&mut all, left);
            report(&all);
            let share = share_of(left, finalists, end);
            let begin = Instant::now();
            for k in 0..left {
                // Time that others did not need goes to those still to come.
                let until = (begin + share).saturating_duration_since(Instant::now());
                let until = Instant::now() + until / (left - k) as u32;
                let a = &mut all[k];
                if a.exact || full(a) {
                    continue;
                }
                let go_on = |_: &Tree| Instant::now() < until && !stop.load(Ordering::Relaxed);
                let tree = grow(mind, &a.plan.after, set, threads.max(1), go_on);
                if stop.load(Ordering::Relaxed) {
                    break 'passes End::Stopped;
                }
                let exact = tree.solved(0);
                // In a next pass the first trees are smaller than the last ones before.
                if exact.is_some() || tree.lines >= a.lines {
                    a.exact = exact.is_some();
                    a.value = exact.map_or(mean(tree.sum[seat], tree.lines), |v| v[seat]);
                    a.lines = tree.lines;
                }
            }
            all[..left].sort_by(best_first);
            if all[..left].iter().all(|a| a.exact) {
                break 'passes End::Known;
            }
            if left <= finalists {
                break;
            }
            left = left.div_ceil(2).max(finalists.min(left));
        }
        if all[..left].iter().all(|a| a.exact || full(a)) {
            break End::Full;
        }
        if time.is_some() {
            break End::Late;
        }
        span = (span * 2).min(LONGEST_PASS);
    };
    report(&all);
    (all, end)
}

/// The option to play.
pub fn pick(options: &[Verdict]) -> Verdict {
    let worth = |o: &Verdict| o.value.worth;
    // The most visited option, unless one read to the end is known to be better.
    let known = options.iter().filter(|o| o.exact);
    let known = known.max_by(|a, b| worth(a).total_cmp(&worth(b)));
    let open = options.iter().filter(|o| !o.exact);
    let open =
        open.max_by(|a, b| a.visits.total_cmp(&b.visits).then(worth(a).total_cmp(&worth(b))));
    *match (known, open) {
        (Some(k), Some(o)) => {
            if worth(k) >= worth(o) {
                k
            } else {
                o
            }
        }
        (k, o) => k.or(o).expect("a position has options"),
    }
}
