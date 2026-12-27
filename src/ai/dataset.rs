//! Learning from a fixed file of positions.
//!
//! Self-play mixes up two questions: how good the examples are and how much a
//! network can learn from them. Here every network size gets the same
//! examples, and is judged on games that none of them learned from.
//!
//! Positions are stored as network inputs, about half the size of a `State`.

use super::bot::Thinker;
use super::features::*;
use super::net::*;
use super::train::{self_play, Play, Sample, Trainer};
use crate::Rng;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) const MAGIC: &[u8; 8] = b"HEXDATA2";
/// Older files do not say who won.
const OLD_MAGIC: &[u8; 8] = b"HEXDATA1";
const OLD_OUT: usize = 2;
/// One in so many games is kept apart to judge by.
pub(super) const HELD: usize = 20;
const BATCH: usize = 4096;

// A record is a list of 16-bit words: its length, flags, the targets, the
// number of sparse inputs and which ones, then the dense inputs: a mask of
// those that are 1, a mask of the other ones that are not 0, and their values.
pub(super) const PLAYED: u16 = 1;
pub(super) const JUDGE: u16 = 2;
const MASK: usize = DENSE.div_ceil(16);
/// Steps per unit for dense values, which are well within -8..8.
const FINE: f32 = 4096.0;

pub(super) fn encode(f: &Features, want: [f32; OUT], flags: u16, out: &mut Vec<u16>) {
    let start = out.len();
    out.extend([0, flags]);
    for x in want {
        let b = x.to_bits();
        out.extend([b as u16, (b >> 16) as u16]);
    }
    out.push(f.n_sparse as u16);
    out.extend(&f.sparse[..f.n_sparse]);
    let masks = out.len();
    out.resize(masks + 2 * MASK, 0);
    for (i, &x) in f.dense.iter().enumerate() {
        if x == 1.0 {
            out[masks + i / 16] |= 1 << (i % 16);
        } else if x != 0.0 {
            out[masks + MASK + i / 16] |= 1 << (i % 16);
            out.push((x * FINE).round() as i16 as u16);
        }
    }
    out[start] = (out.len() - start) as u16;
}

/// `outs` is the number of targets in the file; the rest become NaN.
fn decode(record: &[u16], outs: usize, f: &mut Features) -> [f32; OUT] {
    let head = 3 + 2 * outs;
    f.n_sparse = record[head - 1] as usize;
    let masks = head + f.n_sparse;
    f.sparse[..f.n_sparse].copy_from_slice(&record[head..masks]);
    f.dense.fill(0.0);
    let each = |mask: &[u16], put: &mut dyn FnMut(usize)| {
        for (k, &word) in mask.iter().enumerate() {
            let mut left = word;
            while left != 0 {
                put(16 * k + left.trailing_zeros() as usize);
                left &= left - 1;
            }
        }
    };
    each(&record[masks..masks + MASK], &mut |i| f.dense[i] = 1.0);
    let mut values = record[masks + 2 * MASK..].iter();
    each(&record[masks + MASK..masks + 2 * MASK], &mut |i| {
        f.dense[i] = *values.next().unwrap() as i16 as f32 / FINE;
    });
    let word = |k: usize| record[k] as u32;
    let target = |o: usize| f32::from_bits(word(2 + 2 * o) | word(3 + 2 * o) << 16);
    std::array::from_fn(|o| if o < outs { target(o) } else { f32::NAN })
}

pub struct Collect {
    pub net: Arc<Net>,
    pub play: Play,
    /// Stops at whichever comes first.
    pub time: Duration,
    pub games: usize,
    pub threads: usize,
    pub seed: u64,
}

/// Plays games as in training, but saves the positions instead of learning.
/// Returns the number of games and of positions.
pub fn collect(o: &Collect, path: &Path) -> io::Result<(usize, usize)> {
    let mut file = io::BufWriter::new(std::fs::File::create(path)?);
    file.write_all(MAGIC)?;
    file.write_all(&(INPUTS as u32).to_le_bytes())?;
    let start = Instant::now();
    let next = AtomicUsize::new(0);
    // The file, games and positions so far, and the last minute reported.
    let shared = Mutex::new((file, 0, 0, 0));
    std::thread::scope(|scope| -> io::Result<()> {
        let work = || -> io::Result<()> {
            let mut t = Thinker::default();
            let mut f = Features::default();
            let (mut samples, mut words): (Vec<Sample>, Vec<u16>) = (vec![], vec![]);
            loop {
                let k = next.fetch_add(1, Ordering::Relaxed);
                if k >= o.games || start.elapsed() >= o.time {
                    return Ok(());
                }
                let mut rng = Rng::new(o.seed.wrapping_mul(1_000_003).wrapping_add(k as u64));
                samples.clear();
                words.clear();
                self_play(&o.net, &o.play, &mut rng, &mut t, &mut samples);
                let judge = if k.is_multiple_of(HELD) { JUDGE } else { 0 };
                for x in &samples {
                    extract(&x.state, x.seat as usize, &mut f);
                    let played = if x.played { PLAYED } else { 0 };
                    encode(&f, x.want, played | judge, &mut words);
                }
                let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
                let mut all = shared.lock().unwrap();
                all.0.write_all(&bytes)?;
                all.1 += 1;
                all.2 += samples.len();
                let minute = start.elapsed().as_secs() / 60;
                if minute >= all.3 + 5 {
                    all.3 = minute;
                    println!("{minute:5} minutes: {} games, {} positions", all.1, all.2);
                }
            }
        };
        let handles: Vec<_> = (0..o.threads).map(|_| scope.spawn(work)).collect();
        handles.into_iter().try_for_each(|h| h.join().unwrap())
    })?;
    let (file, games, positions, _) = shared.into_inner().unwrap();
    file.into_inner()?.sync_all()?;
    Ok((games, positions))
}

/// A whole file in memory, and where the records in it start.
pub struct Dataset {
    /// Targets per position.
    outs: usize,
    words: Vec<u16>,
    pub learn: Vec<usize>,
    pub judge: Vec<usize>,
}

impl Dataset {
    pub fn load(path: &Path) -> io::Result<Dataset> {
        let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why.to_string());
        let mut file = std::fs::File::open(path)?;
        let mut head = [0; 12];
        file.read_exact(&mut head)?;
        let old = head[..8] == OLD_MAGIC[..];
        let outs = if old { OLD_OUT } else { OUT };
        if !(old || head[..8] == MAGIC[..]) || head[8..] != (INPUTS as u32).to_le_bytes() {
            return Err(bad("not a file of positions for this version"));
        }
        // In pieces, so that the file never is in memory twice.
        let size = file.metadata()?.len() as usize - head.len();
        let mut words = Vec::with_capacity(size / 2);
        let mut part = vec![0; 1 << 22];
        let mut left = size / 2 * 2;
        while left > 0 {
            let n = left.min(part.len());
            file.read_exact(&mut part[..n])?;
            words.extend(part[..n].as_chunks().0.iter().map(|&b| u16::from_le_bytes(b)));
            left -= n;
        }
        let (mut learn, mut judge) = (vec![], vec![]);
        let mut at = 0;
        while at < words.len() {
            let len = words[at] as usize;
            if len < 3 + 2 * outs + 2 * MASK || at + len > words.len() {
                return Err(bad("the file of positions is incomplete"));
            }
            if words[at + 1] & JUDGE != 0 { &mut judge } else { &mut learn }.push(at);
            at += len;
        }
        if learn.is_empty() || judge.is_empty() {
            return Err(bad("too few games to learn from and judge by"));
        }
        Ok(Dataset { outs, words, learn, judge })
    }

    fn record(&self, at: usize) -> &[u16] {
        &self.words[at..at + self.words[at] as usize]
    }

    /// Fills in the inputs of the position at `at` and returns its target.
    pub fn read(&self, at: usize, f: &mut Features) -> [f32; OUT] {
        decode(self.record(at), self.outs, f)
    }

    pub fn played(&self, at: usize) -> bool {
        self.words[at + 1] & PLAYED != 0
    }

    pub fn megabytes(&self) -> usize {
        (self.words.len() * 2) >> 20
    }
}

/// How far off a network is on the games kept apart, as mean squared errors.
#[derive(Clone, Copy, Debug, Default)]
pub struct Verdict {
    /// Own and opponents' points together, as in the training log.
    pub error: f32,
    /// The expected lead, which decides what a bot plays: in positions that
    /// were played, and in options that only the search looked at.
    pub played: f32,
    pub options: f32,
}

pub fn judge(net: &Net, data: &Dataset, threads: usize) -> Verdict {
    // Squared errors; then those of the lead and how many, by kind.
    type Part = (f64, [f64; 2], [f64; 2]);
    let parts: Vec<Part> = std::thread::scope(|scope| {
        let share = data.judge.len().div_ceil(threads);
        let handles: Vec<_> = data
            .judge
            .chunks(share)
            .map(|part| {
                scope.spawn(move || {
                    let mut f = Features::default();
                    let (mut error, mut lead, mut count) = (0f64, [0f64; 2], [0f64; 2]);
                    for &at in part {
                        let want = data.read(at, &mut f);
                        let out = net.forward(&f);
                        let off = [0, 1].map(|o| ((out[o] - want[o]) * SCALE) as f64);
                        error += off[0] * off[0] + off[1] * off[1];
                        let k = data.played(at) as usize;
                        lead[k] += (off[0] - off[1]).powi(2);
                        count[k] += 1.0;
                    }
                    (error, lead, count)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let sum = |get: &dyn Fn(&Part) -> f64| parts.iter().map(get).sum::<f64>();
    let mean = |k: usize| (sum(&|p| p.1[k]) / sum(&|p| p.2[k]).max(1.0)) as f32;
    let error = (sum(&|p| p.0) / data.judge.len() as f64) as f32;
    Verdict { error, played: mean(1), options: mean(0) }
}

pub struct Fit {
    pub out: PathBuf,
    pub shapes: Vec<Shape>,
    /// Start from this network, enlarged to each shape, instead of from zero.
    pub from: Option<Arc<Net>>,
    /// Times every example is used.
    pub epochs: usize,
    pub threads: usize,
    pub seed: u64,
    /// First learning rate; it falls to a tenth of this.
    pub rate: f32,
    /// Existing networks to judge as well, for reference.
    pub known: Vec<(String, Arc<Net>)>,
}

/// Trains a network of every shape on the same examples in the same
/// order. Saves each where it did best on the games kept apart.
pub fn fit(o: &Fit, data: &Dataset) -> io::Result<Vec<Verdict>> {
    std::fs::create_dir_all(&o.out)?;
    println!(
        "{} positions to learn from, {} to judge by, {} MB",
        data.learn.len(),
        data.judge.len(),
        data.megabytes()
    );
    println!("network            epoch minutes  learning | kept apart: error  lead when played  lead in options");
    let show = |name: &str, progress: &str, v: &Verdict| {
        let Verdict { error, played, options } = v;
        println!("{name:18} {progress:23} | {error:17.2} {played:17.2} {options:16.2}");
    };
    for (name, net) in &o.known {
        show(name, "", &judge(net, data, o.threads));
    }
    let batches = data.learn.len().div_ceil(BATCH);
    let mut found = vec![];
    for &shape in &o.shapes {
        let mut rng = Rng::new(o.seed);
        let start = Instant::now();
        let net = match &o.from {
            Some(net) => net
                .enlarged(shape, &mut rng)
                .ok_or_else(|| io::Error::other(format!("{shape} is smaller than the network")))?,
            None => Net::sized(shape, &mut rng),
        };
        let mut trainer = Trainer::new(net, o.threads);
        let mut order = data.learn.clone();
        let mut best = Verdict { error: f32::INFINITY, ..Default::default() };
        for epoch in 0..o.epochs {
            for k in (1..order.len()).rev() {
                order.swap(k, rng.below(k + 1));
            }
            let mut error = 0.0;
            for (k, batch) in order.chunks(BATCH).enumerate() {
                let done = (epoch * batches + k) as f32 / (o.epochs * batches) as f32;
                let rate = o.rate * 0.1f32.powf(done);
                let loss = trainer.step_on(batch.len(), rate, |i, f| data.read(batch[i], f));
                error += loss * batch.len() as f32 / order.len() as f32;
            }
            let v = judge(&trainer.net, data, o.threads);
            let minutes = start.elapsed().as_secs_f32() / 60.0;
            let progress = format!("{:5} {minutes:7.1} {error:9.2}", epoch + 1);
            show(&shape.to_string(), &progress, &v);
            if v.error < best.error {
                best = v;
                trainer.net.save(&o.out.join(format!("{shape}.net")))?;
            }
        }
        found.push(best);
    }
    println!("\nat its best:");
    o.shapes.iter().zip(&found).for_each(|(shape, v)| show(&shape.to_string(), "", v));
    Ok(found)
}
