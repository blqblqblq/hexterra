//! Matches with up to four different big networks at a table, each with its own
//! way to choose. A network may beat the one before it only because it knows
//! how that one plays; here it meets others at the same time.

use super::arena::{config, random_factions};
use super::big::{
    ask_ends, ask_options, auction_points, boards_for, encode, input_on, ranked, WHO,
};
use super::plan::{plans, Plan};
use super::taste::Taste;
use crate::*;
use std::io::{self, Read, Write};

/// One of the networks, by its number, and how it plays.
#[derive(Clone, Copy, Debug)]
pub struct Guest {
    /// Its own shortlist in one look, this long, from which it then takes what
    /// it judges best; 1 for that look alone.
    pub look: usize,
    /// What it is after when it judges. In one look it plays as it learned.
    pub taste: Taste,
}

pub struct Party {
    pub guests: Vec<Guest>,
    pub setups: usize,
    pub seed: u64,
    pub threads: usize,
    /// Games under way at the same time.
    pub tables: usize,
    /// Every setup is on another random board, that never came up in practice.
    pub boards: bool,
    /// Players start with the points that an auction gives, by what all networks
    /// here think of the seats on average.
    pub auction: bool,
}

/// How a game ended, per seat.
#[derive(Clone, Copy, Debug)]
pub struct Ending {
    pub setup: usize,
    pub who: [u8; 4],
    pub factions: [u8; 4],
    pub points: [i16; 4],
    /// With how many points everyone started.
    pub starts: [i16; 4],
    pub towns: [u8; 4],
    pub area: [u8; 4],
    /// In which round everyone built their stronghold, 0 for never.
    pub strongholds: [u8; 4],
}

struct Table {
    setup: usize,
    starts: Option<[i16; 4]>,
    who: [u8; 4],
    state: State,
    plans: Vec<Plan>,
    strongholds: [u8; 4],
}

impl Table {
    fn guest(&self) -> usize {
        self.who[self.state.to_move()] as usize
    }
    fn go_to(&mut self, after: State) {
        for (round, p) in self.strongholds.iter_mut().zip(after.players()) {
            if *round == 0 && p.has_stronghold() {
                *round = after.round;
            }
        }
        self.state = after;
    }
    /// Plays on until there is something to choose.
    fn advance(&mut self) {
        self.plans.clear();
        while !self.state.is_over() {
            plans(&self.state, &mut self.plans);
            if self.plans.len() > 1 {
                return;
            }
            self.go_to(self.plans[0].after);
        }
        self.plans.clear();
    }
}

/// Who sits where in one game: every setup is played four times, and everyone
/// moves up a seat each time. With more than four networks others take part in
/// every setup; two of them have two seats each.
pub fn seating(guests: usize, setup: usize, turn: usize, rng: &mut Rng) -> [u8; 4] {
    let mut all: Vec<u8> = match guests {
        1 => vec![0; 4],
        2 => vec![0, 0, 1, 1],
        3 => vec![0, 1, 2, (setup % 3) as u8],
        n => (0..n as u8).collect(),
    };
    for k in 0..4 {
        let other = k + rng.below(all.len() - k);
        all.swap(k, other);
    }
    std::array::from_fn(|seat| all[(seat + turn) % 4])
}

/// Plays all games. Questions are as in `solo`, with the number of the network
/// that must answer.
pub fn party(o: &Party, ask: &mut impl Write, answer: &mut impl Read) -> io::Result<Vec<Ending>> {
    let deal = |job: usize| {
        // One alone would play the same game four times.
        let setup = if o.guests.len() == 1 { job } else { job / 4 };
        let mut rng = Rng::new(o.seed.wrapping_add(setup as u64));
        let mut cfg = config(random_factions(&mut rng));
        if o.boards {
            let boards = boards_for(true);
            cfg.map = (boards.start + setup % boards.len()) as u32;
        }
        let state = State::new(&cfg, &mut rng);
        let who = seating(o.guests.len(), setup, job % 4, &mut rng);
        let starts = (!o.auction).then(|| std::array::from_fn(|i| state.players()[i].vp));
        Table { setup, starts, who, state, plans: vec![], strongholds: [0; 4] }
    };
    let jobs = 4 * o.setups;
    let mut next = o.tables.min(jobs);
    let mut tables: Vec<Table> = (0..next).map(deal).collect();
    let mut out = vec![];
    while !tables.is_empty() {
        let mut new: Vec<&mut Table> = tables.iter_mut().filter(|t| t.starts.is_none()).collect();
        let states: Vec<State> = new.iter().map(|t| t.state).collect();
        let mut ends = vec![[0.0; 4]; new.len()];
        for k in 0..o.guests.len() {
            for (sum, x) in ends.iter_mut().zip(ask_ends(&states, k as u8, ask, answer)?) {
                (0..4).for_each(|q| sum[q] += x[q] / o.guests.len() as f32);
            }
        }
        for (t, ends) in new.iter_mut().zip(ends) {
            let points = auction_points(ends);
            t.state.start_with(&points);
            t.starts = Some(points);
        }
        let share = tables.len().div_ceil(o.threads);
        std::thread::scope(|scope| {
            tables.chunks_mut(share).for_each(|part| {
                scope.spawn(|| part.iter_mut().for_each(Table::advance));
            })
        });
        for (k, guest) in o.guests.iter().enumerate() {
            let waits = |t: &Table| !t.plans.is_empty() && t.guest() == k;
            let mut mine: Vec<&mut Table> = tables.iter_mut().filter(|t| waits(t)).collect();
            if mine.is_empty() {
                continue;
            }
            let asks: Vec<_> = mine.iter().map(|t| (&t.state, &t.plans[..])).collect();
            let said = ask_options(&asks, k as u8, o.threads, ask, answer)?;
            let mut inputs = vec![];
            let mut asked = 0u32;
            for (t, scores) in mine.iter_mut().zip(&said) {
                let order = ranked(scores);
                t.plans = order.iter().take(guest.look).map(|&k| t.plans[k]).collect();
                if t.plans.len() == 1 {
                    continue;
                }
                let seat = t.state.to_move();
                for p in t.plans.iter().filter(|p| !p.after.is_over()) {
                    let at = inputs.len();
                    inputs.resize(at + input_on(p.after.map_number()), 0);
                    encode(&p.after, seat, &mut inputs[at..]);
                    asked += 1;
                }
            }
            let mut said = vec![0u8; 4 * super::big::ANSWER * asked as usize];
            if asked > 0 {
                ask.write_all(&(asked | (k as u32) << WHO).to_le_bytes())?;
                ask.write_all(&inputs)?;
                ask.flush()?;
                answer.read_exact(&mut said)?;
            }
            let said: Vec<f32> =
                said.as_chunks().0.iter().map(|&b| f32::from_le_bytes(b)).collect();
            let mut said = said.chunks(super::big::ANSWER);
            for t in mine {
                let seat = t.state.to_move();
                let taste = guest.taste.at(t.state.round);
                let mut best = (f32::NEG_INFINITY, t.plans[0].after);
                if t.plans.len() > 1 {
                    for p in &t.plans {
                        let (mut further, mut win) = ([0.0; 4], 0.0);
                        if !p.after.is_over() {
                            let x = said.next().unwrap();
                            (0..4).for_each(|q| further[(seat + q) % 4] = x[q]);
                            win = x[4];
                        }
                        let worth = taste.worth(&p.after, seat, further, win);
                        if worth > best.0 {
                            best = (worth, p.after);
                        }
                    }
                }
                t.go_to(best.1);
                t.plans.clear();
            }
        }
        tables.retain(|t| {
            if t.state.is_over() {
                let p = t.state.players();
                out.push(Ending {
                    setup: t.setup,
                    who: t.who,
                    factions: std::array::from_fn(|i| p[i].faction),
                    points: std::array::from_fn(|i| p[i].vp),
                    starts: t.starts.unwrap(),
                    towns: std::array::from_fn(|i| p[i].towns),
                    area: std::array::from_fn(|i| p[i].network_size() as u8),
                    strongholds: t.strongholds,
                });
            }
            !t.state.is_over()
        });
        while tables.len() < o.tables && next < jobs {
            tables.push(deal(next));
            next += 1;
        }
    }
    Ok(out)
}
