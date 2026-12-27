//! Learning from self-play.
//!
//! The current network plays all four seats, with some random variation. Each
//! position a player chose becomes a training example. Its target mixes the
//! points that really followed with the network's own later predictions
//! (TD-lambda), which is less noisy than the final result alone.
//!
//! With `Options::search`, some decisions are made by reading ahead. What the
//! search found out about each option it looked at closely becomes a target
//! too, so the network learns to see at a glance what took a search before.
//! For the option played, that is mixed with what really followed.

use super::arena::{self, config, random_factions};
use super::bot::*;
use super::features::*;
use super::net::*;
use super::search::{pick, study, Budget, Settings, Verdict};
use crate::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How the games to learn from are played.
#[derive(Clone, Copy)]
pub struct Play {
    /// Positions to look into when a decision is searched; 0 for no search.
    pub search: usize,
    /// One in so many decisions is searched.
    pub every: usize,
    pub set: Settings,
}
impl Play {
    pub fn new(search: usize) -> Play {
        Play { search, every: 4, set: Settings::default() }
    }
}

pub struct Options {
    pub out: PathBuf,
    pub from: Option<PathBuf>,
    /// Size of the network; one from a file is enlarged to it.
    pub shape: Option<Shape>,
    pub time: Duration,
    pub threads: usize,
    pub seed: u64,
    pub play: Play,
    /// First learning rate; it falls to a tenth of this.
    pub rate: f32,
    /// Games between two updates of the network that plays them.
    pub games: usize,
    /// Who to measure progress against, by name.
    pub against: Vec<(String, Bot)>,
    /// Setups per opponent for that, six games each.
    pub setups: usize,
}
impl Options {
    pub fn new(out: PathBuf, play: Play) -> Options {
        Options {
            out,
            from: None,
            shape: None,
            time: Duration::from_secs(3600),
            threads: 1,
            seed: 1,
            play,
            rate: 1e-3,
            // Searched games take longer but hold more to learn from.
            games: if play.search > 0 { 120 } else { 600 },
            against: vec![],
            setups: 60,
        }
    }
}

const REPLAY: usize = 600_000; // positions kept
const REPLAY_SEARCH: usize = 1_200_000; // the same with search; about 1 GB
const BATCH: usize = 4096;
const REUSE: f32 = 3.0; // times each position is trained on, on average
const LAMBDA: f32 = 0.85;
const EVAL_EVERY: usize = 20;
const CLOSE_LOOK: f32 = 10.0; // visits that make an option's value a target
const TRUST: f32 = 0.5; // in the search, against what really followed

pub struct Sample {
    pub state: State,
    pub seat: u8,
    /// Own further points and the opponents' average, divided by `SCALE`, and
    /// the chance of winning.
    pub want: [f32; OUT],
    /// Whether the position was really played, or only looked at by a search.
    pub played: bool,
}

/// A position someone chose.
struct Step {
    state: State,
    /// What was estimated at the time: further points, own and others', and
    /// the chance of winning.
    guess: [f32; OUT],
    /// Whether that estimate comes from a search.
    searched: bool,
}

/// Further points from `after` on, own and others', and the chance of winning
/// according to a search.
fn further(after: &State, seat: usize, v: &Verdict) -> [f32; OUT] {
    let own = after.players()[seat].vp as f32;
    [v.value.own - own, v.value.own - v.value.lead - others(after, seat), v.value.win]
}

/// Plays one game and adds its positions with their targets to `out`. Looks
/// ahead for some of the decisions, if `play` says so.
pub fn self_play(
    net: &Arc<Net>,
    play: &Play,
    rng: &mut Rng,
    t: &mut Thinker,
    out: &mut Vec<Sample>,
) -> [i16; 5] {
    let bot = &Bot::Net(net.clone(), play.set);
    // In a quarter of the games the players choose their own factions.
    let factions = if rng.below(4) == 0 { vec![] } else { random_factions(rng) };
    let mut s = State::new(&config(factions), rng);
    let temperature = [0.3, 1.0, 2.5][rng.below(3)];
    let mut steps: [Vec<Step>; 4] = Default::default();
    while !s.is_over() {
        let seat = s.to_move();
        t.think(bot, &s, rng);
        let mut found = vec![];
        if play.search > 0 && t.plans.len() > 1 && rng.below(play.every) == 0 {
            found = study(net, &s, Budget::Nodes(play.search), play.set);
            let best = pick(&found).plan;
            found.retain(|v| v.exact || v.visits >= CLOSE_LOOK || v.plan == best);
            // Choose among these only, by what the search says.
            t.values.fill(f32::NEG_INFINITY);
            found.iter().for_each(|v| t.values[v.plan] = v.value.worth);
        }
        let k = t.sample(rng, temperature, 0.02);
        s = t.plans[k].after;
        let mut step = Step { state: s, guess: t.outputs[k], searched: false };
        for v in &found {
            let after = t.plans[v.plan].after;
            let guess = further(&after, seat, v);
            if v.plan == k {
                step = Step { state: s, guess, searched: true };
            } else if !after.is_over() {
                // Never played, so the search is all there is to go by.
                let want = target_of(guess);
                out.push(Sample { state: after, seat: seat as u8, want, played: false });
            }
        }
        if !s.is_over() {
            steps[seat].push(step);
        }
    }
    for (seat, list) in steps.iter().enumerate() {
        let score = |s: &State| [s.players()[seat].vp as f32, others(s, seat)];
        let mut later = score(&s);
        // After the game: no more points, and it is known who won.
        let mut target = [0.0, 0.0, won(&s, seat)];
        let mut guess = target;
        for Step { state, guess: estimate, searched } in list.iter().rev() {
            let now = score(state);
            for o in 0..OUT {
                target[o] = LAMBDA * target[o] + (1.0 - LAMBDA) * guess[o];
            }
            for o in 0..2 {
                target[o] += later[o] - now[o];
            }
            later = now;
            guess = *estimate;
            let trust = if *searched { TRUST } else { 0.0 };
            let mixed = |o: usize| trust * guess[o] + (1.0 - trust) * target[o];
            let want = target_of(std::array::from_fn(mixed));
            out.push(Sample { state: *state, seat: seat as u8, want, played: true });
        }
    }
    s.scores()
}

/// Predictions in points as the network should output them.
fn target_of([own, others, win]: [f32; OUT]) -> [f32; OUT] {
    [own / SCALE, others / SCALE, win]
}

/// Adam, with the work of each batch shared between threads.
pub struct Trainer {
    pub net: Net,
    m: Vec<f32>,
    v: Vec<f32>,
    grads: Vec<Vec<f32>>,
    steps: i32,
}

impl Trainer {
    pub fn new(net: Net, threads: usize) -> Trainer {
        let size = net.w.len();
        let zero = || vec![0f32; size];
        Trainer { net, m: zero(), v: zero(), grads: vec![zero(); threads], steps: 0 }
    }

    /// One step on `batch`; returns the mean squared error in points.
    pub fn step(&mut self, batch: &[&Sample], lr: f32) -> f32 {
        self.step_on(batch.len(), lr, |k, f| {
            extract(&batch[k].state, batch[k].seat as usize, f);
            batch[k].want
        })
    }

    /// The same on `n` examples that `read` provides: it fills in the inputs
    /// and returns the target.
    pub fn step_on<F>(&mut self, n: usize, lr: f32, read: F) -> f32
    where
        F: Fn(usize, &mut Features) -> [f32; OUT] + Sync,
    {
        let threads = self.grads.len();
        let share = n.div_ceil(threads);
        let (net, read) = (&self.net, &read);
        let loss: f32 = std::thread::scope(|scope| {
            let handles: Vec<_> = self
                .grads
                .iter_mut()
                .zip((0..n).step_by(share))
                .map(|(grad, from)| {
                    scope.spawn(move || {
                        grad.fill(0.0);
                        let mut f = Features::default();
                        let mut loss = 0.0;
                        for k in from..n.min(from + share) {
                            let want = read(k, &mut f);
                            loss += net.backward(&f, want, grad);
                        }
                        loss
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).sum()
        });

        self.steps += 1;
        let used = n.div_ceil(share);
        let (b1, b2) = (0.9f32, 0.999f32);
        let rate = lr * (1.0 - b2.powi(self.steps)).sqrt() / (1.0 - b1.powi(self.steps));
        let scale = 1.0 / n as f32;
        let grads = &self.grads[..used];
        let size = self.net.w.len().div_ceil(threads);
        std::thread::scope(|scope| {
            let parts = self.net.w.chunks_mut(size).zip(self.m.chunks_mut(size));
            for (k, ((w, m), v)) in parts.zip(self.v.chunks_mut(size)).enumerate() {
                scope.spawn(move || {
                    let mut sum = vec![0f32; w.len()];
                    for g in grads {
                        let g = &g[k * size..k * size + w.len()];
                        sum.iter_mut().zip(g).for_each(|(a, b)| *a += b);
                    }
                    for i in 0..w.len() {
                        let g = sum[i] * scale;
                        m[i] = b1 * m[i] + (1.0 - b1) * g;
                        v[i] = b2 * v[i] + (1.0 - b2) * g * g;
                        w[i] -= rate * m[i] / (v[i].sqrt() + 1e-8);
                    }
                });
            }
        });
        loss * scale * SCALE * SCALE
    }
}

/// Self-play on all threads: positions, average points and winner's points.
fn generate(net: &Arc<Net>, o: &Options, seed: u64) -> (Vec<Sample>, f64, f64) {
    let (games, threads) = (o.games, o.threads);
    let next = AtomicUsize::new(0);
    let parts: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut t = Thinker::default();
                    let (mut out, mut sum, mut top) = (vec![], 0.0, 0.0);
                    loop {
                        let k = next.fetch_add(1, Ordering::Relaxed);
                        if k >= games {
                            return (out, sum, top);
                        }
                        let mut rng = Rng::new(seed.wrapping_add(k as u64));
                        let vp = self_play(net, &o.play, &mut rng, &mut t, &mut out);
                        sum += vp.iter().map(|&x| x as f64).sum::<f64>() / 4.0;
                        top += *vp.iter().max().unwrap() as f64;
                    }
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut all = vec![];
    let (mut sum, mut top) = (0.0, 0.0);
    for (part, s, t) in parts {
        all.extend(part);
        sum += s;
        top += t;
    }
    (all, sum / games as f64, top / games as f64)
}

pub fn run(o: &Options) -> std::io::Result<()> {
    std::fs::create_dir_all(&o.out)?;
    let mut rng = Rng::new(o.seed);
    let net = match &o.from {
        Some(path) => {
            let net = Net::load(path)?;
            let shape = o.shape.unwrap_or(net.shape());
            let bad = || std::io::Error::other(format!("{shape} is smaller than that network"));
            net.enlarged(shape, &mut rng).ok_or_else(bad)?
        }
        None => Net::sized(o.shape.unwrap_or_default(), &mut rng),
    };
    let mut trainer = Trainer::new(net, o.threads);
    let size = if o.play.search > 0 { REPLAY_SEARCH } else { REPLAY };
    let mut replay: Vec<Sample> = Vec::with_capacity(size);
    let mut at = 0;
    let start = Instant::now();
    let mut games = 0;
    let mut hours = 0;
    print!("minutes   games  error  points  winner");
    o.against.iter().for_each(|(name, _)| print!(" | against {name}: wins, points"));
    println!();
    for iteration in 1.. {
        let done = (start.elapsed().as_secs_f32() / o.time.as_secs_f32()).min(1.0);
        let player = Arc::new(trainer.net.clone());
        let (fresh, points, winner) = generate(&player, o, rng.next_u64());
        games += o.games;
        let batches = (fresh.len() as f32 * REUSE / BATCH as f32).ceil() as usize;
        for x in fresh {
            if replay.len() < size {
                replay.push(x);
            } else {
                replay[at] = x;
                at = (at + 1) % size;
            }
        }
        // Fall smoothly from the first rate to the last.
        let lr = o.rate * 0.1f32.powf(done);
        let mut error = 0.0;
        for _ in 0..batches {
            let batch: Vec<_> = (0..BATCH).map(|_| &replay[rng.below(replay.len())]).collect();
            error += trainer.step(&batch, lr) / batches as f32;
        }
        let last = done >= 1.0;
        if iteration % EVAL_EVERY == 0 || last {
            let bot = Bot::Net(Arc::new(trainer.net.clone()), o.play.set);
            let minutes = start.elapsed().as_secs_f32() / 60.0;
            print!("{minutes:7.1} {games:7} {error:6.1} {points:7.1} {winner:7.1}");
            for (_, rival) in &o.against {
                let r = arena::compete(&bot, rival, o.setups, 1, o.threads);
                let (wins, margin) = (100.0 * r.wins, 100.0 * r.error);
                print!(" | {wins:4.1}% ±{margin:.1}, {:.1} to {:.1}", r.points[0], r.points[1]);
            }
            println!();
            trainer.net.save(&o.out.join("latest.net"))?;
        }
        // One to keep from every hour, to see later whether it got worse.
        let whole = start.elapsed().as_secs() / 3600;
        if whole > hours {
            hours = whole;
            trainer.net.save(&o.out.join(format!("hour-{hours}.net")))?;
        }
        if last {
            break;
        }
    }
    trainer.net.save(&o.out.join("final.net"))
}
