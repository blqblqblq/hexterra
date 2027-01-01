//! What a network does not see coming: how much its expected lead rises with the
//! player's own move, by the kind of move, in games with itself. Around 0 it knew.
//!
//!     cargo run --release --example foresight -- PLAYER.pt GAMES SEED [JUDGE.pt]

use hexterra::ai::arena::{config, random_factions};
use hexterra::ai::big::Big;
use hexterra::ai::bot::margin;
use hexterra::ai::plan::{plans, Plan};
use hexterra::*;
use std::collections::BTreeMap;

/// What a decision is, as far as towns go.
fn kinds(before: &State, plan: &Plan, seat: usize) -> Vec<String> {
    let (a, b) = (&before.players()[seat], &plan.after.players()[seat]);
    let does = |f: &dyn Fn(&Move) -> bool| plan.moves().iter().any(f);
    let land = does(&|m| matches!(m, Move::Landscape(_)));
    let bridge = b.linked_bridges() > a.linked_bridges();
    let town = b.towns > a.towns;
    let new = b.all & !a.all;
    // Whether the new building touches buildings that did not touch each other.
    let joins = b.network_size() > a.network_size() + new.count_ones();
    let built = new != 0;
    let what = match (town, land, bridge, built) {
        (true, true, ..) if b.def().name == "Swarmlings" && a.towns > 0 => {
            "town, with the landscape, Swarmlings with a town already"
        }
        (true, true, ..) => "town, with the landscape",
        (true, _, true, _) => "town, with a bridge",
        (true, _, _, true) if joins => "town, by joining groups",
        (true, _, _, true) => "town, by a new building",
        (true, ..) => "town, by an upgrade or favor tile",
        (_, true, ..) => "no town, landscape",
        (_, _, true, _) => "no town, bridge",
        (_, _, _, true) if joins => "no town, joining groups",
        (_, _, _, true) => "no town, new building",
        _ if does(&|m| matches!(m, Move::Pass(_))) => "no town, pass",
        _ => "no town, anything else",
    };
    let bridged = town && !bridge && a.linked_bridges() > 0;
    let mut out = vec!["all".into(), what.into()];
    if town {
        out.push(format!(
            "town: all, {}",
            if bridged { "has a bridge already" } else { "no bridge before" }
        ));
        out.push(format!("town: all, round {}", before.round));
    }
    out
}

fn leads(net: &Big, asks: &[(State, usize)]) -> Vec<f32> {
    let refs: Vec<_> = asks.iter().map(|(s, q)| (s, *q)).collect();
    let said: Vec<_> = refs.chunks(512).flat_map(|a| net.further(a)).collect();
    let lead = |((s, q), x): (&(State, usize), &[f32; 4])| {
        margin(s, *q) + x[*q] - (x.iter().sum::<f32>() - x[*q]) / 3.0
    };
    asks.iter().zip(&said).map(lead).collect()
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (games, seed): (usize, u64) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    let net = Big::start(&a[1], None).unwrap();
    let judge = a.get(4).map(|j| Big::start(j, None).unwrap());
    let mut tables: Vec<(State, Rng, Vec<Plan>)> = (0..games)
        .map(|k| {
            let mut rng = Rng::new(seed * 1_000_003 + k as u64);
            let extra = Extra::ALL;
            let cfg = Config { extra, landscapes: true, ..config(random_factions(&mut rng)) };
            (State::new(&cfg, &mut rng), rng, vec![])
        })
        .collect();
    let mut steps: Vec<(State, Plan)> = vec![];
    while !tables.is_empty() {
        for (s, _, list) in &mut tables {
            plans(s, list);
            while !s.is_over() && list.len() == 1 {
                *s = list[0].after;
                plans(s, list);
            }
        }
        tables.retain(|t| !t.0.is_over());
        let asks: Vec<_> = tables.iter().map(|t| (&t.0, &t.2[..])).collect();
        let said = net.look(&asks, 4);
        for ((s, rng, list), v) in tables.iter_mut().zip(&said) {
            let k = (0..v.len()).max_by(|&a, &b| v[a].total_cmp(&v[b])).unwrap();
            // A third is enough, and the end needs no guess.
            if s.phase == Phase::Actions && !list[k].after.is_over() && rng.below(3) == 0 {
                steps.push((*s, list[k]));
            }
            *s = list[k].after;
        }
    }
    let judge = judge.as_ref().unwrap_or(&net);
    let before = leads(judge, &steps.iter().map(|(s, _)| (*s, s.to_move())).collect::<Vec<_>>());
    let after =
        leads(judge, &steps.iter().map(|(s, p)| (p.after, s.to_move())).collect::<Vec<_>>());
    let mut groups: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    for (k, (s, p)) in steps.iter().enumerate() {
        for kind in kinds(s, p, s.to_move()) {
            groups.entry(kind).or_default().push(after[k] - before[k]);
        }
    }
    println!("rise of the expected lead with the own move; {games} games");
    for (name, v) in groups {
        let n = v.len() as f32;
        let mean = v.iter().sum::<f32>() / n;
        let error = (v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / n / n).sqrt();
        let over = 100.0 * v.iter().filter(|&&x| x > 5.0).count() as f32 / n;
        println!("{name:58} {n:6} {mean:+6.2} +-{error:.2}   over 5 points: {over:4.1}%");
    }
}
