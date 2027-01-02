//! Bundles raw moves into complete decisions.
//!
//! A `Plan` is an action with the conversions needed to pay for it and the
//! follow-up choices (favor tile, town tile, spades) it leads to. Moves that
//! are almost never useful are left out, such as terraforming towards someone
//! else's colour or converting without buying anything, except power that
//! would otherwise go to waste.

use crate::board::*;
use crate::data::*;
use crate::*;

const MAX_MOVES: usize = 32;
/// Follow-ups stop being expanded beyond this many plans; what is left
/// becomes a decision of its own.
const EXPAND: usize = 400;
/// Room to keep for power from neighbours, where possible.
const ROOM: u8 = 4;

#[derive(Clone, Copy)]
pub struct Plan {
    pub after: State,
    moves: [Move; MAX_MOVES],
    len: u8,
}

impl Plan {
    pub(super) fn new(s: &State) -> Plan {
        Plan { after: *s, moves: [Move::Stop; MAX_MOVES], len: 0 }
    }
    pub fn moves(&self) -> &[Move] {
        &self.moves[..self.len as usize]
    }
    /// Plays `m`; false if the plan has become too long.
    pub(super) fn play(&mut self, m: Move) -> bool {
        if self.len as usize == MAX_MOVES {
            return false;
        }
        self.moves[self.len as usize] = m;
        self.len += 1;
        self.after.apply(m);
        true
    }
    /// Exactly these moves, which must be legal. None if there are too many.
    pub fn of(s: &State, moves: &[Move]) -> Option<Plan> {
        let mut p = Plan::new(s);
        moves.iter().all(|&m| p.play(m)).then_some(p)
    }
    /// Whether it pays for spades that do not make a hex the player's colour yet.
    pub fn digs_halfway(&self, s: &State) -> bool {
        let home = s.players()[s.to_move()].def().color;
        let free = |m: &&Move| !matches!(m, Move::Burn | Move::Convert(_));
        let first = self.moves().iter().find(free);
        s.pending().is_none()
            && matches!(first, Some(Move::Transform { color, .. }) if *color != home)
    }
    /// A plan of one raw move.
    pub fn single(s: &State, m: Move) -> Plan {
        let mut p = Plan::new(s);
        p.play(m);
        p
    }
}

/// Whether `moves` do what `asked` does, whatever is converted before it and
/// chosen after it.
pub fn is_about(moves: &[Move], asked: &[Move]) -> bool {
    let free = |m: &Move| matches!(m, Move::Burn | Move::Convert(_));
    match asked.last() {
        None => false,
        Some(m) if free(m) => moves.first() == Some(m),
        Some(m) => moves.iter().find(|m| !free(m)) == Some(m),
    }
}

/// Fills `out` with the plans for the player to move. Never empty before the
/// end of the game.
pub fn plans(s: &State, out: &mut Vec<Plan>) {
    out.clear();
    expand(&Plan::new(s), s.to_move(), out);
    debug_assert!(!out.is_empty() || s.is_over());
}

fn expand(base: &Plan, seat: usize, out: &mut Vec<Plan>) {
    let s = &base.after;
    let mut buf = MoveList::new();
    // Conversions are possible in these cases only.
    let flexible = s.phase == Phase::Actions
        && matches!(
            s.pending(),
            None | Some(
                Pending::Spades { .. } | Pending::MayBuild { .. } | Pending::Workshop { .. }
            )
        );
    if !flexible {
        s.legal_moves(&mut buf);
        for &m in buf.iter() {
            if useful(s, seat, m) {
                follow(base, &[m], seat, out);
            }
        }
        if out.is_empty() {
            buf.iter().for_each(|&m| follow(base, &[m], seat, out));
        }
        return;
    }

    each_payable(s, seat, true, &mut |moves| follow(base, moves, seat, out));
    if out.is_empty() {
        // Only pathological positions get here: fall back to raw moves.
        s.legal_moves(&mut buf);
        buf.iter().for_each(|&m| follow(base, &[m], seat, out));
    }
}

/// Calls `emit` with every useful action that can be paid for, each preceded by
/// the conversions it needs. For positions in which converting is allowed.
/// With `save`, power that may go to waste is converted as well.
fn each_payable(s: &State, seat: usize, save: bool, emit: &mut dyn FnMut(&[Move])) {
    // Ask for the moves of a player who has already converted everything into
    // everything, then keep those that can really be paid for.
    let p = &s.players()[seat];
    let mut rich = *s;
    {
        let r = rich.player_mut(seat);
        let power = p.bowls[2] + p.bowls[1] / 2;
        let room = MAX_PRIESTS - p.priests_out;
        // Only Darklings ever need more than one priest for a move.
        let extra =
            if p.faction == DARKLINGS { power / 5 } else { (p.priests == 0 && power >= 5) as u8 };
        // Stay below the limit, so that gaining a priest still looks possible.
        r.priests = (p.priests + extra).min(room.saturating_sub(1)).max(p.priests);
        r.workers = p.workers + p.priests + power / 3;
        r.coins = p.coins + (p.workers + p.priests + power) as u16;
        if p.faction == ALCHEMISTS {
            r.coins += p.vp.max(0) as u16;
        }
        r.bowls[2] = power;
    }
    let mut buf = MoveList::new();
    rich.legal_moves(&mut buf);
    for &m in buf.iter() {
        if matches!(m, Move::Burn | Move::Convert(_)) || !useful(s, seat, m) {
            continue;
        }
        if let (true, Move::Pass(card)) = (save, m) {
            cash_in(p, card, s.round == ROUNDS, &mut |mut pay| {
                pay.push(m);
                emit(pay.moves());
            });
            continue;
        }
        let price = s.price(m);
        if save && s.pending().is_none() && p.power_room() < ROOM {
            if let Some(pay) = make_room(s, seat, m, price) {
                emit(pay.moves());
            }
        }
        let mut ways = [Payment::default(); 3];
        for (k, first) in [First::Power, First::Goods, First::Priests].into_iter().enumerate() {
            let mut pay = Payment::default();
            if !pay.cover(p, price, first) {
                break;
            }
            pay.push(m);
            if ways[..k].iter().all(|w| w.moves() != pay.moves()) {
                emit(pay.moves());
            }
            ways[k] = pay;
            if pay.len == 1 {
                break; // nothing had to be converted
            }
        }
        // Alchemists can also spare their power and goods. Without points in
        // the payment it is one of those above.
        let mut pay = Payment::default();
        if p.faction == ALCHEMISTS
            && pay.cover(p, price, First::Points)
            && pay.moves().contains(&Move::Convert(Conv::VpToCoin))
        {
            pay.push(m);
            if ways.iter().all(|w| w.moves() != pay.moves()) {
                emit(pay.moves());
            }
        }
    }
}

/// Pays for `m` and turns a little more power into coins, so that power from
/// neighbours still finds a place. None if there is room or nothing to spare.
fn make_room(s: &State, seat: usize, m: Move, price: Price) -> Option<Payment> {
    let mut pay = Payment::default();
    if !pay.cover(&s.players()[seat], price, First::Power) {
        return None;
    }
    let mut x = *s;
    pay.moves().iter().for_each(|&c| x.apply(c));
    let spare = x.players()[seat].bowls[2] - price.power;
    x.apply(m);
    let short = ROOM.saturating_sub(x.players()[seat].power_room());
    let coins = short.div_ceil(2).min(spare);
    (0..coins).for_each(|_| pay.push(Move::Convert(Conv::PowerToCoin)));
    pay.push(m);
    (coins > 0 && !pay.failed).then_some(pay)
}

/// Ways to convert ready power before passing, or not to. Income moves power
/// on, and what finds no place is lost, so a full third bowl is a waste.
fn cash_in(p: &Player, card: u8, last: bool, emit: &mut dyn FnMut(Payment)) {
    let [one, two, ready] = p.bowls;
    if last {
        // It counts as coins at the end anyway, and this makes room for more.
        let mut pay = Payment::default();
        (0..ready).for_each(|_| pay.push(Move::Convert(Conv::PowerToCoin)));
        return emit(pay);
    }
    let income = Player { bonus: card, ..*p }.income().power;
    // Converted power can be moved twice again.
    let waste = income.saturating_sub(2 * one + two).div_ceil(2).min(ready);
    let priest = ready >= 5 && p.priests + p.priests_out < MAX_PRIESTS;
    // Priests, workers and coins: just enough to lose nothing, or everything.
    let ways = [
        [0; 3],
        [0, 0, waste],
        [0, waste.div_ceil(3).min(ready / 3), 0],
        [0, 0, ready],
        [0, ready / 3, ready % 3],
        [priest as u8, 0, if priest { ready - 5 } else { 0 }],
    ];
    for (k, way) in ways.iter().enumerate() {
        if ways[..k].contains(way) {
            continue;
        }
        let mut pay = Payment::default();
        for (n, c) in way.iter().zip([Conv::PowerToPriest, Conv::PowerToWorker, Conv::PowerToCoin])
        {
            (0..*n).for_each(|_| pay.push(Move::Convert(c)));
        }
        emit(pay);
    }
}

/// Actions the player can only afford by converting first: the conversions,
/// then the action itself.
pub fn by_converting(s: &State) -> Vec<Vec<Move>> {
    let mut out = vec![];
    if s.phase == Phase::Actions && s.pending().is_none() && s.actions_left > 0 {
        each_payable(s, s.to_move(), false, &mut |moves| {
            if moves.len() > 1 {
                out.push(moves.to_vec());
            }
        });
    }
    out
}

/// Plays `moves`, then expands this player's own follow-up decisions.
fn follow(base: &Plan, moves: &[Move], seat: usize, out: &mut Vec<Plan>) {
    let mut plan = *base;
    for &m in moves {
        if !plan.play(m) {
            return;
        }
    }
    let s = &plan.after;
    if !s.is_over() && s.to_move() == seat {
        match s.pending() {
            Some(Pending::Leech { .. }) => {}
            Some(_) if out.len() < EXPAND => return expand(&plan, seat, out),
            None if s.phase == Phase::Actions && s.actions_left == 0 => {
                plan.play(Move::EndTurn);
            }
            _ => {}
        }
    }
    out.push(plan);
}

/// Whether an opponent who can still build has this home colour.
fn wanted(s: &State, seat: usize, color: u8) -> bool {
    let done = |p: &Player| p.passed && s.round == ROUNDS;
    let all = s.players().iter().enumerate();
    all.filter(|&(i, p)| i != seat && !done(p)).any(|(_, p)| p.def().color == color)
}

/// Whether power is on offer now that there is no reason to decline: 1 for no points.
/// With Cultists in the game taking it may help them, and Nomads may rather have a coin.
pub fn free_power(s: &State) -> bool {
    let Some(Pending::Leech { player, amount, coin }) = s.pending() else { return false };
    let cultists = s.players().iter().any(|p| p.faction == CULTISTS);
    !coin && !cultists && s.leech_gain(player as usize, amount) == 1
}

fn useful(s: &State, seat: usize, m: Move) -> bool {
    let p = &s.players()[seat];
    match m {
        Move::Leech(false) => !free_power(s),
        Move::Transform { hex, color, build } => {
            let home = p.def().color;
            if color == home {
                return build || !matches!(s.pending(), Some(Pending::MayBuild { .. }));
            }
            let from = s.color_of(hex);
            let steps = wheel_distance(from, color);
            let closer = wheel_distance(color, home) + steps == wheel_distance(from, home);
            // Partial steps only with spades that would otherwise be lost, or one
            // at a time when spades are cheapest. That takes a hex from an opponent,
            // in their colour also by going the other way. Dwarves and Fakirs get
            // points for every tunnel or flight, so they always may with those.
            let Some(Pending::Spades { count, .. }) = s.pending() else {
                return steps == 1
                    && p.faction != GIANTS
                    && (p.dig == 2 && (closer || wanted(s, seat, from)) || closer && s.skips(hex));
            };
            // Next to the Halflings' Driller one spade can take two steps.
            let off = (steps > 1 && p.drilled() >> hex & 1 == 1) as u8;
            p.faction != GIANTS && steps - off == count && closer
        }
        // Spades can depend on workers that only exist after converting.
        Move::PowerAction(a @ 4..=5) => s.spades_usable(seat, a - 3, true, NONE, NONE),
        Move::BonusSpade => s.spades_usable(seat, 1, true, NONE, NONE),
        // The most steps on offer, or a single one to get the priest back.
        Move::SendPriest { cult, steps } => {
            let [three, twos] = s.cult_spaces[cult as usize];
            let best = if three == 0 {
                3
            } else if twos < 3 {
                2
            } else {
                1
            };
            steps == best || steps == 1
        }
        Move::PowerBridge(b) | Move::EngineerBridge(b) => {
            let (u, v) = s.map().links()[b as usize];
            let ends: Mask = 1 << u | 1 << v;
            s.occupied & !p.all & ends == 0
        }
        _ => true,
    }
}

/// What a payment uses up first.
#[derive(Clone, Copy, PartialEq, Eq)]
enum First {
    /// For coins before workers: a coin takes 1 power and a worker 3, while a
    /// priest is worth one of either.
    Power,
    /// Spare priests and workers.
    Goods,
    /// Spare priests for workers, power for coins.
    Priests,
    /// For coins only; Alchemists.
    Points,
}

/// The free moves that raise the resources for a price.
#[derive(Clone, Copy)]
struct Payment {
    buf: [Move; MAX_MOVES],
    len: usize,
    failed: bool,
}
impl Default for Payment {
    fn default() -> Self {
        Payment { buf: [Move::Stop; MAX_MOVES], len: 0, failed: false }
    }
}
impl Payment {
    fn moves(&self) -> &[Move] {
        &self.buf[..self.len]
    }
    fn push(&mut self, m: Move) {
        if self.len < MAX_MOVES {
            self.buf[self.len] = m;
            self.len += 1;
        } else {
            self.failed = true;
        }
    }
    fn cover(&mut self, p: &Player, need: Price, first: First) -> bool {
        let [_, mut two, mut three] = p.bowls;
        let (mut w, mut c, mut pr, mut vp) = (p.workers, p.coins, p.priests, p.vp);
        let need_c = need.coins as u16;
        let Some(mut spare) = (three + two / 2).checked_sub(need.power) else { return false };

        // Burns only as far as needed for the next `n` power.
        let mut spend = |this: &mut Self, n: u8, spare: &mut u8| {
            while three < n {
                two -= 2;
                three += 1;
                this.push(Move::Burn);
            }
            three -= n;
            *spare = spare.saturating_sub(n);
        };
        while pr < need.priests {
            if spare < 5 || pr + p.priests_out >= MAX_PRIESTS {
                return false;
            }
            spend(self, 5, &mut spare);
            self.push(Move::Convert(Conv::PowerToPriest));
            pr += 1;
        }
        // Power kept for the coins that goods or points do not pay.
        let points = if first == First::Points { vp.max(0) as u16 } else { 0 };
        let coins = need_c.saturating_sub(c).saturating_sub(points);
        while w < need.workers {
            let goods = pr > need.priests;
            let goods_first = matches!(first, First::Goods | First::Priests);
            if goods && (goods_first || (spare as u16) < 3 + coins) {
                pr -= 1;
                self.push(Move::Convert(Conv::PriestToWorker));
            } else if spare >= 3 {
                spend(self, 3, &mut spare);
                self.push(Move::Convert(Conv::PowerToWorker));
            } else {
                return false;
            }
            w += 1;
        }
        while c < need_c {
            let goods = w > need.workers || pr > need.priests;
            let points = p.faction == ALCHEMISTS && vp > 0;
            if points && first == First::Points {
                vp -= 1;
                self.push(Move::Convert(Conv::VpToCoin));
            } else if goods && (first == First::Goods || spare == 0) {
                if w == need.workers {
                    pr -= 1;
                    w += 1;
                    self.push(Move::Convert(Conv::PriestToWorker));
                }
                w -= 1;
                self.push(Move::Convert(Conv::WorkerToCoin));
            } else if spare >= 1 {
                spend(self, 1, &mut spare);
                self.push(Move::Convert(Conv::PowerToCoin));
            } else if points {
                vp -= 1;
                self.push(Move::Convert(Conv::VpToCoin));
            } else {
                return false;
            }
            c += 1;
        }
        // Burn for the action's own power; the action itself spends it.
        spend(self, need.power, &mut spare);
        !self.failed && self.len < MAX_MOVES
    }
}
