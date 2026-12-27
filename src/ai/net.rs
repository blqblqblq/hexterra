//! A small fully connected network, 1792 -> 256 -> 32 -> 3, written out by
//! hand so that it needs no library and evaluates in a few microseconds.
//! The two layers in the middle can also be larger.
//!
//! It predicts how many more points this player will score, and how many more
//! the opponents will score on average. Both are divided by `SCALE`. The third
//! output is the chance that this player wins, before the logistic function.

use super::features::*;
use super::bot::won;
use super::plan::Plan;
use crate::{Rng, State};
use std::io::{self, Read, Write};
use std::path::Path;

/// Sizes of the two layers in the middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub h1: usize,
    pub h2: usize,
}
impl Default for Shape {
    fn default() -> Self {
        Shape { h1: 256, h2: 32 }
    }
}
/// What the first layer can be. Each gets code of its own, so that its size
/// is known to the compiler; see `sized`.
pub const WIDTHS: [usize; 3] = [256, 512, 1024];
/// The most the second layer can be, in steps of 8.
pub const MAX_H2: usize = 64;

pub const OUT: usize = 3;
/// Outputs of older files, which lack the chance of winning.
const OLD_OUT: usize = 2;
/// How much errors in the chance of winning count in training.
pub const WIN_WEIGHT: f32 = 0.2;
pub const SCALE: f32 = 40.0;

impl Shape {
    pub fn is_valid(self) -> bool {
        WIDTHS.contains(&self.h1) && (8..=MAX_H2).contains(&self.h2) && self.h2.is_multiple_of(8)
    }
    // Layout of the parameter vector.
    fn b1(self) -> usize {
        INPUTS * self.h1
    }
    fn w2(self) -> usize {
        self.b1() + self.h1
    }
    fn b2(self) -> usize {
        self.w2() + self.h2 * self.h1
    }
    fn w3(self) -> usize {
        self.b2() + self.h2
    }
    fn b3(self) -> usize {
        self.w3() + OUT * self.h2
    }
    /// Number of parameters.
    pub fn params(self) -> usize {
        self.b3() + OUT
    }
}
impl std::fmt::Display for Shape {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}x{}", self.h1, self.h2)
    }
}
impl std::str::FromStr for Shape {
    type Err = String;
    fn from_str(text: &str) -> Result<Shape, String> {
        let sizes =
            text.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
        let shape = sizes.map(|(h1, h2)| Shape { h1, h2 }).filter(|s| s.is_valid());
        shape.ok_or(format!("not a network size: {text}; try 256x32, 512x32 or 1024x64"))
    }
}

const MAGIC: &[u8; 8] = b"HEXNET01";

pub fn logistic(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

#[derive(Clone)]
pub struct Net {
    pub w: Vec<f32>,
    shape: Shape,
}

/// Runs `$e` with the constant `$H` equal to the size of the first layer.
macro_rules! sized {
    ($net:expr, $H:ident => $e:expr) => {
        match $net.shape.h1 {
            256 => {
                const $H: usize = 256;
                $e
            }
            512 => {
                const $H: usize = 512;
                $e
            }
            1024 => {
                const $H: usize = 1024;
                $e
            }
            _ => unreachable!("checked when the network was made"),
        }
    };
}

/// Activations of one forward pass, kept for training.
struct Pass<const H1: usize> {
    a1: [f32; H1],
    a2: [f32; MAX_H2],
    out: [f32; OUT],
}

const WORDS: usize = SPARSE.div_ceil(64);

/// The first layer's sums for one position. A position one plan further on
/// shares nearly all inputs with it, so its sums need only a few changes.
struct Base<const H1: usize> {
    sums: [f32; H1],
    dense: [f32; DENSE],
    marks: [u64; WORDS],
}

/// The sparse inputs as a set of bits.
fn marks(f: &Features) -> [u64; WORDS] {
    let mut m = [0; WORDS];
    for &i in &f.sparse[..f.n_sparse] {
        m[i as usize / 64] |= 1 << (i % 64);
    }
    m
}

/// Raw outputs as points and a chance.
fn readable([own, others, win]: [f32; OUT]) -> [f32; OUT] {
    [own * SCALE, others * SCALE, logistic(win)]
}

#[inline(always)]
fn add_scaled<const H1: usize>(to: &mut [f32; H1], row: &[f32], x: f32) {
    let row: &[f32; H1] = row.try_into().unwrap();
    for k in 0..H1 {
        to[k] += row[k] * x;
    }
}
#[inline(always)]
fn dot<const H1: usize>(a: &[f32; H1], b: &[f32]) -> f32 {
    let b: &[f32; H1] = b.try_into().unwrap();
    // Eight running sums, so that the compiler can use vector registers.
    let mut acc = [0f32; 32];
    for k in 0..H1 / 32 {
        for j in 0..32 {
            acc[j] += a[k * 32 + j] * b[k * 32 + j];
        }
    }
    acc.iter().sum()
}

impl Net {
    /// Random weights, with an output layer of zero: a new network predicts
    /// no further points for anyone, so it starts out simply chasing points.
    pub fn new(rng: &mut Rng) -> Net {
        Net::sized(Shape::default(), rng)
    }

    /// The same for a network of any valid shape.
    pub fn sized(shape: Shape, rng: &mut Rng) -> Net {
        assert!(shape.is_valid(), "{shape}");
        let mut w = vec![0f32; shape.params()];
        let mut uniform = |range: f32| {
            let u = (rng.next_u64() >> 40) as f32 / (1u64 << 24) as f32;
            (2.0 * u - 1.0) * range
        };
        w[..shape.b1()].iter_mut().for_each(|x| *x = uniform(0.05));
        let range = (6.0 / (shape.h1 + shape.h2) as f32).sqrt();
        w[shape.w2()..shape.b2()].iter_mut().for_each(|x| *x = uniform(range));
        Net { w, shape }
    }

    /// A larger network that gives exactly the same answers as this one. The
    /// new neurons already react to their inputs, each in its own way, but
    /// nothing listens to them yet; training changes that. None if `shape` is
    /// smaller.
    pub fn enlarged(&self, shape: Shape, rng: &mut Rng) -> Option<Net> {
        let old = self.shape;
        if shape.h1 < old.h1 || shape.h2 < old.h2 {
            return None;
        }
        let mut net = Net::sized(shape, rng);
        // Weights into the first layer, and its biases in the last row.
        for (new, row) in net.w[..shape.w2()].chunks_mut(shape.h1).zip(self.w.chunks(old.h1)) {
            new[..old.h1].copy_from_slice(row);
        }
        for j in 0..old.h2 {
            let row = &self.w[old.w2() + j * old.h1..][..old.h1];
            let new = &mut net.w[shape.w2() + j * shape.h1..][..shape.h1];
            new.fill(0.0);
            new[..old.h1].copy_from_slice(row);
        }
        net.w[shape.b2()..][..old.h2].copy_from_slice(&self.w[old.b2()..][..old.h2]);
        for o in 0..OUT {
            let row = &self.w[old.w3() + o * old.h2..][..old.h2];
            net.w[shape.w3() + o * shape.h2..][..old.h2].copy_from_slice(row);
        }
        net.w[shape.b3()..].copy_from_slice(&self.w[old.b3()..]);
        Some(net)
    }

    pub fn shape(&self) -> Shape {
        self.shape
    }

    #[inline(always)]
    fn row<const H1: usize>(&self, i: usize) -> &[f32] {
        &self.w[i * H1..(i + 1) * H1]
    }

    /// The raw outputs: points divided by `SCALE`, and the chance of winning
    /// before the logistic function.
    pub fn forward(&self, f: &Features) -> [f32; OUT] {
        sized!(self, H => self.finish(self.sums::<H>(f)).out)
    }

    /// The first layer before its ReLU, where changes can simply be added.
    fn sums<const H1: usize>(&self, f: &Features) -> [f32; H1] {
        let mut a1: [f32; H1] = self.row::<H1>(INPUTS).try_into().unwrap(); // the biases
        for &i in &f.sparse[..f.n_sparse] {
            add_scaled(&mut a1, self.row::<H1>(i as usize), 1.0);
        }
        for (i, &x) in f.dense.iter().enumerate() {
            if x != 0.0 {
                add_scaled(&mut a1, self.row::<H1>(SPARSE + i), x);
            }
        }
        a1
    }

    fn base<const H1: usize>(&self, f: &Features) -> Base<H1> {
        Base { sums: self.sums(f), dense: f.dense, marks: marks(f) }
    }

    /// The same as `sums(f)` up to rounding, from those of a similar position.
    fn sums_from<const H1: usize>(&self, base: &Base<H1>, f: &Features) -> [f32; H1] {
        let mut a1 = base.sums;
        for (k, (new, old)) in marks(f).iter().zip(&base.marks).enumerate() {
            let mut changed = new ^ old;
            while changed != 0 {
                let bit = changed.trailing_zeros() as usize;
                changed &= changed - 1;
                let sign = if new >> bit & 1 == 1 { 1.0 } else { -1.0 };
                add_scaled(&mut a1, self.row::<H1>(64 * k + bit), sign);
            }
        }
        for (i, (new, old)) in f.dense.iter().zip(&base.dense).enumerate() {
            if new != old {
                add_scaled(&mut a1, self.row::<H1>(SPARSE + i), new - old);
            }
        }
        a1
    }

    fn finish<const H1: usize>(&self, mut a1: [f32; H1]) -> Pass<H1> {
        let (shape, h2) = (self.shape, self.shape.h2);
        let (at, bias) = (shape.w2(), &self.w[shape.b2()..]);
        a1.iter_mut().for_each(|x| *x = x.max(0.0));
        let mut a2 = [0f32; MAX_H2];
        for (j, a) in a2[..h2].iter_mut().enumerate() {
            let row = &self.w[at + j * H1..at + (j + 1) * H1];
            *a = (dot(&a1, row) + bias[j]).max(0.0);
        }
        let mut out = [0f32; OUT];
        for (o, y) in out.iter_mut().enumerate() {
            let row = &self.w[shape.w3() + o * h2..shape.w3() + (o + 1) * h2];
            *y = self.w[shape.b3() + o] + row.iter().zip(&a2).map(|(a, b)| a * b).sum::<f32>();
        }
        Pass { a1, a2, out }
    }

    /// Whether this network has learned anything about winning. Networks from
    /// older files have not, and give everyone the same chance.
    pub fn knows_wins(&self) -> bool {
        let (h2, w3) = (self.shape.h2, self.shape.w3());
        self.w[w3 + 2 * h2..w3 + 3 * h2].iter().any(|x| *x != 0.0)
    }

    /// Adds the gradient of the error to `grad`: half the squared error of the
    /// points, and the cross entropy of the chance of winning unless its
    /// target is NaN, for unknown. Returns the squared error of the points.
    pub fn backward(&self, f: &Features, want: [f32; OUT], grad: &mut [f32]) -> f32 {
        sized!(self, H => self.backward_sized::<H>(f, want, grad))
    }

    fn backward_sized<const H1: usize>(
        &self,
        f: &Features,
        want: [f32; OUT],
        grad: &mut [f32],
    ) -> f32 {
        let (shape, h2) = (self.shape, self.shape.h2);
        let (w3, b3) = (shape.w3(), shape.b3());
        let pass = self.finish(self.sums::<H1>(f));
        let mut loss = 0.0;
        let mut d2 = [0f32; MAX_H2];
        for o in 0..OUT {
            let e = if o < 2 {
                let e = pass.out[o] - want[o];
                loss += e * e;
                e
            } else if want[o].is_nan() {
                continue;
            } else {
                WIN_WEIGHT * (logistic(pass.out[o]) - want[o])
            };
            grad[b3 + o] += e;
            for j in 0..h2 {
                grad[w3 + o * h2 + j] += e * pass.a2[j];
                d2[j] += e * self.w[w3 + o * h2 + j];
            }
        }
        let mut d1 = [0f32; H1];
        for j in 0..h2 {
            if pass.a2[j] <= 0.0 {
                continue;
            }
            grad[shape.b2() + j] += d2[j];
            let at = shape.w2() + j * H1;
            let g: &mut [f32; H1] = (&mut grad[at..at + H1]).try_into().unwrap();
            add_scaled(g, &pass.a1, d2[j]);
            add_scaled(&mut d1, &self.w[at..at + H1], d2[j]);
        }
        for k in 0..H1 {
            if pass.a1[k] <= 0.0 {
                d1[k] = 0.0;
            }
        }
        let mut put = |i: usize, x: f32| {
            let g: &mut [f32; H1] = (&mut grad[i * H1..(i + 1) * H1]).try_into().unwrap();
            add_scaled(g, &d1, x);
        };
        f.sparse[..f.n_sparse].iter().for_each(|&i| put(i as usize, 1.0));
        for (i, &x) in f.dense.iter().enumerate() {
            if x != 0.0 {
                put(SPARSE + i, x);
            }
        }
        put(INPUTS, 1.0); // the biases sit right behind the input rows
        loss
    }

    /// (own further points, opponents' average further points, chance to win)
    pub fn predict(&self, s: &State, seat: usize, f: &mut Features) -> [f32; OUT] {
        if s.is_over() {
            return [0.0, 0.0, won(s, seat)];
        }
        extract(s, seat, f);
        readable(self.forward(f))
    }

    /// Predictions for `seat` after each of the plans available in `s`: what
    /// `predict` gives, but faster.
    pub fn predict_plans(
        &self,
        s: &State,
        plans: &[Plan],
        seat: usize,
        f: &mut Features,
        out: &mut Vec<[f32; OUT]>,
    ) {
        out.clear();
        if plans.len() < 3 {
            out.extend(plans.iter().map(|p| self.predict(&p.after, seat, f)));
            return;
        }
        extract(s, seat, f);
        sized!(self, H => {
            let base = self.base::<H>(f);
            out.extend(plans.iter().map(|p| {
                if p.after.is_over() {
                    return [0.0, 0.0, won(&p.after, seat)];
                }
                extract(&p.after, seat, f);
                readable(self.finish(self.sums_from(&base, f)).out)
            }))
        });
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        // Write next to the target first, so a crash cannot spoil an old file.
        let part = path.with_extension("part");
        let mut out = io::BufWriter::new(std::fs::File::create(&part)?);
        out.write_all(MAGIC)?;
        for n in [INPUTS, self.shape.h1, self.shape.h2, OUT] {
            out.write_all(&(n as u32).to_le_bytes())?;
        }
        for x in &self.w {
            out.write_all(&x.to_le_bytes())?;
        }
        out.into_inner()?.sync_all()?;
        std::fs::rename(part, path)
    }

    pub fn load(path: &Path) -> io::Result<Net> {
        let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why.to_string());
        let mut bytes = vec![];
        std::fs::File::open(path)?.read_to_end(&mut bytes)?;
        let body = bytes.strip_prefix(MAGIC).ok_or_else(|| bad("not a hexterra network"))?;
        let (head, body) = body.split_at_checked(16).ok_or_else(|| bad("empty network file"))?;
        let size =
            |k: usize| u32::from_le_bytes(head[4 * k..4 * k + 4].try_into().unwrap()) as usize;
        let shape = Shape { h1: size(1), h2: size(2) };
        let old = size(3) == OLD_OUT;
        if size(0) != INPUTS || !(old || size(3) == OUT) || !shape.is_valid() {
            return Err(bad("network of another shape"));
        }
        // Per output, a weight for every neuron before it and a bias.
        let missing = if old { (OUT - OLD_OUT) * (shape.h2 + 1) } else { 0 };
        if body.len() != 4 * (shape.params() - missing) {
            return Err(bad("network file is incomplete"));
        }
        let mut w: Vec<f32> =
            body.as_chunks().0.iter().map(|&b| f32::from_le_bytes(b)).collect();
        if old {
            // The new output starts at zero: an even chance for everyone.
            let biases = w.split_off(shape.b2() + shape.h2 + OLD_OUT * shape.h2);
            w.resize(shape.b3(), 0.0);
            w.extend(biases);
            w.resize(shape.params(), 0.0);
        }
        Ok(Net { w, shape })
    }
}
