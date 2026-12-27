//! A hand-written evaluation: points so far, plus rough values for resources,
//! income, position and what the final scoring would give right now. It serves
//! as a yardstick for the learned bots.

use crate::board::*;
use crate::data::*;
use crate::*;

const COIN: f32 = 0.45;
const WORKER: f32 = 1.0;
const PRIEST: f32 = 2.2;
const POWER: f32 = 0.35;

fn worth(i: &Income) -> f32 {
    i.coins as f32 * COIN
        + i.workers as f32 * WORKER
        + i.priests as f32 * PRIEST
        + i.power as f32 * POWER
}

/// Estimated final points of `seat`, less a share of the opponents' average.
pub fn evaluate(s: &State, seat: usize) -> f32 {
    let n = s.players().len();
    let p = &s.players()[seat];
    let others = s.players().iter().map(|q| q.vp as f32).sum::<f32>() - p.vp as f32;
    let others = others / (n - 1) as f32;
    if s.is_over() {
        return p.vp as f32 - others;
    }
    let left = (ROUNDS - s.round) as f32;
    let progress = s.round as f32 / ROUNDS as f32;
    let mut v = p.vp as f32 - 0.3 * others;

    // Resources: worth little once there is no round left to use them.
    let keep = if p.passed && left == 0.0 { 0.33 } else { (0.45 + 0.2 * left).min(1.0) };
    let power = p.bowls[2] as f32 + 0.4 * p.bowls[1] as f32;
    v += keep
        * (p.coins as f32 * COIN
            + p.workers as f32 * WORKER
            + p.priests as f32 * PRIEST
            + power * POWER);

    // Income of the remaining rounds; the bonus card counts once.
    let mut bare = *p;
    bare.bonus = NONE;
    v += worth(&bare.income()) * left * 0.8;
    if !p.passed {
        v += p.pass_vp() as f32 + if left > 0.0 { 3.0 } else { 0.0 };
    } else if p.bonus != NONE {
        v += worth(&BONUS_INCOME[p.bonus as usize]) + 0.5;
    }

    // Final scoring as things stand, trusted more as the game goes on.
    let f = s.final_scores()[seat];
    v += (0.2 + 0.8 * progress) * (f.network + f.cults.iter().sum::<i16>()) as f32;
    v += 0.5 * f.network_size as f32;
    v += 0.25 * p.cults.iter().sum::<u8>() as f32;

    // Room to grow, and progress towards the next town.
    let free = p.reach() & !s.occupied;
    let home = p.def().color;
    for c in 0..7 {
        let near = (free & s.land[c as usize]).count_ones() as f32;
        v += near * [0.5, 0.25, 0.1, 0.0][wheel_distance(c, home) as usize] * (left + 1.0) / 6.0;
    }
    v += 0.4 * best_group(s, seat).1 as f32 * (0.3 + 0.7 * progress);
    v += p.ship as f32 * 0.4 * left + p.dig as f32 * 0.5 * left;
    v += p.favors.count_ones() as f32 * 0.6 * left;
    v
}

/// (structures, power) of the strongest group that is not a town yet.
pub fn best_group(s: &State, seat: usize) -> (u32, u32) {
    let p = &s.players()[seat];
    let mut left = p.all & !p.towned;
    let mut best = (0, 0);
    while left != 0 {
        let c = s.cluster(seat, left.isolate_lowest_one());
        left &= !c;
        let v = p.power_value(c);
        if v > best.1 {
            best = (c.count_ones(), v);
        }
    }
    best
}
