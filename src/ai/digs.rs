//! Practice games in which a player must upgrade digging, which the networks
//! rarely do by themselves before the last rounds, so that they learn what it is
//! worth there. The player first saves up for it, counting what it still lacks
//! as worth extra; that sways its choices only, never what is learned.

use super::plan::Plan;
use crate::data::{Income, ROUNDS};
use crate::*;

/// What a coin, a worker and a priest that are still missing for the upgrade
/// count for, in points.
const LACKS: [f32; 3] = [0.7, 0.7, 2.0];
/// The round tile that pays for spades.
const SPADES: u8 = 0;

/// One or two upgrades by one player, the first not before a certain round.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Digs {
    pub seat: usize,
    /// From which round on, for every upgrade that is left; the last one first.
    rounds: [u8; 2],
    left: u8,
}

impl Digs {
    /// For `share` of the games. Before round 5 very rarely, except for Halflings
    /// and Alchemists, or when round 4 pays for spades. Players must have their
    /// factions.
    pub fn draw(s: &State, share: f32, rng: &mut Rng) -> Option<Digs> {
        if rng.below(1000) as f32 >= 1000.0 * share || s.players().iter().any(|p| p.faction == NONE)
        {
            return None;
        }
        let able: Vec<usize> = (0..4).filter(|&q| s.players()[q].def().max_dig > 0).collect();
        let seat = *able.get(rng.below(able.len().max(1)))?;
        let d = s.players()[seat].def();
        let first = if ["Halflings", "Alchemists"].contains(&d.name) {
            2 + rng.below(4) as u8
        } else if s.scoring[3] == SPADES {
            [4, 4, 5, 6][rng.below(4)]
        } else {
            match rng.below(20) {
                0 => 3,
                1 | 2 => 4,
                3..12 => 5,
                _ => 6,
            }
        };
        let second = (first + rng.below(2) as u8).min(ROUNDS);
        let left = 1 + (d.max_dig > 1 && rng.below(2) == 0) as u8;
        let rounds = if left == 2 { [second, first] } else { [first, 0] };
        Some(Digs { seat, rounds, left })
    }

    /// From which round on the next one must come.
    pub fn from(&self) -> u8 {
        self.rounds[self.left as usize - 1]
    }

    /// Whether the player is working towards it: from the round before on.
    pub fn begun(&self, s: &State) -> bool {
        s.round + 1 >= self.from()
    }

    fn saving(&self, s: &State) -> bool {
        s.to_move() == self.seat && s.phase == Phase::Actions && self.begun(s)
    }

    pub fn upgrades(p: &Plan) -> bool {
        p.moves().contains(&Move::AdvanceDigging)
    }

    /// The plans that remain when it is time, or `None` for all of them. Only
    /// once the player has the coins, or the power for the last of them, and
    /// not always at once: others may be quicker for something else.
    pub fn allowed(&self, s: &State, plans: &[Plan], rng: &mut Rng) -> Option<Vec<usize>> {
        if !self.saving(s) || s.round < self.from() || !plans.iter().any(Digs::upgrades) {
            return None;
        }
        let p = &s.players()[self.seat];
        let rich = p.coins + p.bowls[2] as u16 >= p.def().dig_coins as u16
            && p.workers >= 2
            && p.priests >= 1;
        if !rich || rng.below(2) == 0 {
            return None;
        }
        Some((0..plans.len()).filter(|&k| Digs::upgrades(&plans[k])).collect())
    }

    /// What is still missing for the upgrade, in points. With `income` also
    /// counting what comes in before the next round.
    fn lack(&self, s: &State, income: bool) -> f32 {
        let p = &s.players()[self.seat];
        let inc =
            if income { p.income() } else { Income { coins: 0, workers: 0, priests: 0, power: 0 } };
        let has = [p.coins as u8 + inc.coins, p.workers + inc.workers, p.priests + inc.priests];
        let needs = [p.def().dig_coins, 2, 1];
        (0..3).map(|k| LACKS[k] * needs[k].saturating_sub(has[k]) as f32).sum()
    }

    /// How many points more every plan seems worth to someone who saves up, or
    /// `None` if that plays no part. Passing only differs by the card that is
    /// taken: nobody should pass early for it.
    pub fn sways(&self, s: &State, plans: &[Plan]) -> Option<Vec<f32>> {
        if !self.saving(s) || s.round == ROUNDS && !plans.iter().any(Digs::upgrades) {
            return None;
        }
        let early = s.round < self.from();
        let passes = |p: &Plan| p.moves().iter().any(|m| matches!(m, Move::Pass(_)));
        let now = self.lack(s, early);
        let lacks = |p: &Plan| self.lack(&p.after, passes(p) || early);
        let least = plans.iter().filter(|p| passes(p)).map(lacks).fold(f32::INFINITY, f32::min);
        let sway = |p: &Plan| match p {
            p if Digs::upgrades(p) => 0.0,
            p if passes(p) => least - lacks(p),
            p => now - lacks(p),
        };
        Some(plans.iter().map(sway).collect())
    }

    /// After a move of anyone: what is left to do from here on.
    pub fn after(self, before: &State, after: &State) -> Option<Digs> {
        let level = |s: &State| s.players()[self.seat].dig;
        let left = self.left.saturating_sub(level(after) - level(before));
        let d = after.players()[self.seat].def();
        (left > 0 && level(after) < d.max_dig && !after.is_over()).then_some(Digs { left, ..self })
    }
}

#[cfg(test)]
mod tests {
    use super::super::arena::{config, random_factions};
    use super::super::plan::plans;
    use super::*;

    /// Upgrades come from the right player, never earlier than meant and only
    /// when it has the coins; before round 5 only for those who may.
    #[test]
    fn upgrades_come_in_time() {
        let (mut rng, mut list) = (Rng::new(3), vec![]);
        let (mut asked, mut made, mut early) = (0, 0, 0);
        for _ in 0..400 {
            let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
            let Some(start) = Digs::draw(&s, 1.0, &mut rng) else { panic!("nobody can") };
            let d = s.players()[start.seat].def();
            assert!(d.max_dig >= start.left && start.from() >= 2);
            let good = ["Halflings", "Alchemists"].contains(&d.name);
            early += (!good && s.scoring[3] != SPADES && start.from() < 5) as u32;
            let mut digs = Some(start);
            asked += 1;
            while !s.is_over() {
                plans(&s, &mut list);
                let some = digs.and_then(|d| d.allowed(&s, &list, &mut rng));
                if let Some(some) = &some {
                    let p = &s.players()[start.seat];
                    assert!(s.to_move() == start.seat && s.round >= digs.unwrap().from());
                    assert!(p.workers >= 2 && p.priests >= 1);
                    assert!(some.iter().all(|&k| Digs::upgrades(&list[k])));
                }
                if let Some(x) = digs.and_then(|d| d.sways(&s, &list)) {
                    assert!(x.len() == list.len() && x.iter().all(|x| x.is_finite()));
                }
                let all = some.unwrap_or_else(|| (0..list.len()).collect());
                let k = all[rng.below(all.len())];
                let after = list[k].after;
                let level = |s: &State| s.players()[start.seat].dig;
                let next = digs.and_then(|d| d.after(&s, &after));
                if let (Some(was), true) = (digs, level(&after) > level(&s)) {
                    assert!(next != Some(was));
                    made += (s.round >= was.from()) as u32;
                } else if !after.is_over() {
                    assert_eq!(next, digs);
                }
                (s, digs) = (after, next);
            }
        }
        assert!(early < asked / 4 && made > asked / 10, "{asked} {made} {early}");
    }
}
