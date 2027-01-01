//! Picking a plan.

use super::big::Big;
use super::features::Features;
use super::greedy;
use super::net::{Net, OUT};
use super::plan::{plans, Plan};
use super::search::{pick, search_with, study_as, Budget, Mind, Settings, Value};
use crate::*;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone)]
pub enum Bot {
    /// Any legal move, all equally likely.
    Random,
    Greedy,
    /// A network that plays on first instinct.
    Net(Arc<Net>, Settings),
    /// A network that also reads ahead.
    Search(Arc<Net>, Budget, Settings),
    /// The big network on the graphics card; `Nodes(0)` is first instinct.
    Big(Arc<Big>, Budget, Settings),
}

/// Options a big network looks into when it makes its own shortlists.
const OWN_LIST: usize = 4;

fn big_bot(
    path: &str,
    helper: Option<Arc<Net>>,
    budget: Option<Budget>,
    set: Settings,
) -> Result<Bot, String> {
    if set.win > 0.0 {
        return Err("a big network only plays for points so far".into());
    }
    let big = Arc::new(Big::start(path, helper)?);
    Ok(Bot::Big(big, budget.unwrap_or(Budget::Nodes(0)), set))
}

impl Bot {
    /// "random", "greedy" or the path of a saved network. `path@200` makes
    /// the network look into 200 positions per decision, `path@50ms` lets it
    /// think that long on one thread. Settings of the search can follow, as in
    /// `path@200,explore=3,width=8,temperature=2`; without search only
    /// `path,win=0.5` makes a difference, or `strong=20` for a big network: the
    /// strongest opponents then count more. A big network, `big.pt`, makes its
    /// own shortlists, or lets a small one do that: `big.pt+small.net`; both
    /// with the same additions.
    pub fn parse(name: &str) -> Result<Bot, String> {
        match name {
            "random" => Ok(Bot::Random),
            "greedy" => Ok(Bot::Greedy),
            _ => {
                let mut set = Settings::default();
                if name.contains(".pt+") {
                    set.width = 8;
                } else if name.contains(".pt") {
                    set.width = OWN_LIST;
                }
                let (path, budget) = match name.rsplit_once('@') {
                    Some((path, how)) => {
                        let mut parts = how.split(',');
                        let n = parts.next().unwrap_or_default();
                        for part in parts {
                            set.change(part)?;
                        }
                        let bad = |_| format!("not a number: {n}");
                        let budget = match n.strip_suffix("ms") {
                            Some(ms) => {
                                Budget::Time(Duration::from_millis(ms.parse().map_err(bad)?), 1)
                            }
                            None => Budget::Nodes(n.parse().map_err(bad)?),
                        };
                        (path, Some(budget))
                    }
                    None => {
                        let mut parts = name.split(',');
                        let path = parts.next().unwrap_or_default();
                        for part in parts {
                            set.change(part)?;
                        }
                        (path, None)
                    }
                };
                let (big, path) = match path.split_once('+') {
                    Some((big, small)) => (Some(big), small),
                    None => (None, path),
                };
                if path.ends_with(".pt") {
                    return big_bot(path, None, budget, set);
                }
                let net = Net::load(Path::new(path)).map_err(|e| format!("{path}: {e}"))?;
                if set.win > 0.0 && !net.knows_wins() {
                    return Err(format!("{path} has not learned to predict who wins"));
                }
                let net = Arc::new(net);
                if let Some(big) = big {
                    return big_bot(big, Some(net), budget, set);
                }
                if set.strong > 0.0 {
                    return Err(format!("{path} does not say what every opponent will end with"));
                }
                Ok(match budget {
                    Some(budget) => Bot::Search(net, budget, set),
                    None => Bot::Net(net, set),
                })
            }
        }
    }

    /// Adds search to a network bot; other bots stay as they are.
    pub fn reading_ahead(self, budget: Option<Budget>) -> Bot {
        match (self, budget) {
            (Bot::Net(net, set) | Bot::Search(net, _, set), Some(budget)) => {
                Bot::Search(net, budget, set)
            }
            (Bot::Big(big, _, set), Some(budget)) => Bot::Big(big, budget, set),
            (bot, _) => bot,
        }
    }

    /// The same bot, but the strongest opponents count more, as `Taste::strong`.
    /// Only for a big network; 0 is the usual game.
    pub fn against_strong(mut self, strong: f32) -> Bot {
        if let Bot::Big(_, _, set) = &mut self {
            set.strong = strong;
        }
        self
    }

    /// The network behind the bot, if it has one, and its settings.
    pub fn mind(&self) -> Option<(Mind<'_>, Settings)> {
        match self {
            Bot::Random | Bot::Greedy => None,
            Bot::Net(net, set) | Bot::Search(net, _, set) => Some((Mind::Small(net), *set)),
            Bot::Big(big, _, set) => Some((Mind::Big(big), *set)),
        }
    }
}

/// Points ahead of the opponents' average.
pub fn margin(s: &State, seat: usize) -> f32 {
    let own = s.players()[seat].vp as f32;
    own - others(s, seat)
}
/// Average points of the opponents.
pub fn others(s: &State, seat: usize) -> f32 {
    let sum: f32 = s.players().iter().map(|p| p.vp as f32).sum();
    (sum - s.players()[seat].vp as f32) / (s.players().len() - 1) as f32
}
/// Share of the win if the game ended like this: players with equal points
/// divide it.
pub fn won(s: &State, seat: usize) -> f32 {
    let vp = |i: usize| s.players()[i].vp;
    let ahead = (0..s.players().len()).any(|i| vp(i) > vp(seat));
    let equal = (0..s.players().len()).filter(|&i| vp(i) == vp(seat)).count();
    if ahead {
        0.0
    } else {
        1.0 / equal as f32
    }
}

/// Reusable buffers for one thread.
#[derive(Default)]
pub struct Thinker {
    pub plans: Vec<Plan>,
    pub values: Vec<f32>,
    /// The network's predictions per plan, for training.
    pub outputs: Vec<[f32; OUT]>,
    features: Features,
}

impl Thinker {
    /// Lists the plans in `s` and values them; higher is better.
    pub fn think(&mut self, bot: &Bot, s: &State, rng: &mut Rng) {
        self.values.clear();
        self.outputs.clear();
        let seat = s.to_move();
        match bot {
            Bot::Random => {
                let mut buf = MoveList::new();
                s.legal_moves(&mut buf);
                self.plans.clear();
                self.plans.push(Plan::single(s, buf[rng.below(buf.len())]));
                self.values.push(0.0);
            }
            Bot::Greedy => {
                plans(s, &mut self.plans);
                self.values.extend(self.plans.iter().map(|p| greedy::evaluate(&p.after, seat)));
            }
            Bot::Net(net, set) => {
                plans(s, &mut self.plans);
                net.predict_plans(s, &self.plans, seat, &mut self.features, &mut self.outputs);
                let rated = self.plans.iter().zip(&self.outputs);
                self.values
                    .extend(rated.map(|(p, out)| Value::new(&p.after, seat, *out, set).worth));
            }
            Bot::Search(net, budget, set) => {
                plans(s, &mut self.plans);
                let (k, lead) = search_with(net, s, *budget, *set);
                self.values.resize(self.plans.len(), f32::NEG_INFINITY);
                self.values[k] = lead;
            }
            Bot::Big(big, budget, set) => {
                plans(s, &mut self.plans);
                let best = pick(&study_as(Mind::Big(big), s, *budget, *set));
                self.values.resize(self.plans.len(), f32::NEG_INFINITY);
                self.values[best.plan] = best.value.worth;
            }
        }
    }

    /// The best plan, ties going to the first.
    pub fn best(&self) -> usize {
        let mut best = 0;
        for (k, v) in self.values.iter().enumerate() {
            if *v > self.values[best] {
                best = k;
            }
        }
        best
    }

    pub fn choose(&mut self, bot: &Bot, s: &State, rng: &mut Rng) -> &Plan {
        self.think(bot, s, rng);
        &self.plans[self.best()]
    }

    /// Mostly good plans, for variety in training: with probability `stray`
    /// any plan, otherwise weighted by value at `temperature` points.
    pub fn sample(&self, rng: &mut Rng, temperature: f32, stray: f32) -> usize {
        let mut unit = || (rng.next_u64() >> 40) as f32 / (1u64 << 24) as f32;
        let n = self.values.len();
        if unit() < stray {
            return ((unit() * n as f32) as usize).min(n - 1);
        }
        let top = self.values[self.best()];
        let weight = |v: f32| ((v - top) / temperature).exp();
        let mut left = unit() * self.values.iter().map(|&v| weight(v)).sum::<f32>();
        for (k, &v) in self.values.iter().enumerate() {
            left -= weight(v);
            if left < 0.0 {
                return k;
            }
        }
        self.best()
    }
}
