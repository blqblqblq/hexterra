//! The inputs about towns against the rules.
use hexterra::ai::arena::config;
use hexterra::ai::big::*;
use hexterra::ai::plan::plans;
use hexterra::data::*;
use hexterra::*;

/// What networks are told about towns is what the rules make of it: whoever is said to
/// found a town or to let the Swarmlings' one grow with one more dwelling or bridge
/// does so when it is built, and nobody else does.
#[test]
fn towns_are_told_as_the_rules_have_them() {
    use hexterra::ai::towns::TOWN_PLAYER;
    let mut rng = Rng::new(3);
    let (mut list, mut said) = (vec![], [0; 4]);
    for game in 0..60 {
        let mut factions = vec![SWARMLINGS];
        factions
            .extend([[DWARVES, WITCHES, FAKIRS], [HALFLINGS, CHAOS_MAGICIANS, NOMADS]][game % 2]);
        let cfg = Config { landscapes: true, ..config(factions) };
        let mut s = State::new(&cfg, &mut rng);
        while !s.is_over() {
            plans(&s, &mut list);
            let seat = s.to_move();
            let mut x = vec![0; input_on(0)];
            encode(&s, seat, &mut x);
            let me = &x[x.len() - 4 * TOWN_PLAYER..][..TOWN_PLAYER];
            let p = &s.players()[seat];
            for plan in &list {
                let q = &plan.after.players()[seat];
                // What one action adds, without anything that comes after it.
                let (new, bridge) =
                    (q.all.count_ones() - p.all.count_ones(), q.bridge_count > p.bridge_count);
                if q.has_landscape() != p.has_landscape() || s.round == 0 {
                    continue;
                }
                let tiles = plan.moves().iter().filter(|m| matches!(m, Move::TakeTown(_))).count();
                if tiles > 0 && new == 1 && !bridge {
                    assert!(me[6] + me[11] + me[10] > 0, "a dwelling brought a town: {me:?}");
                    said[0] += 1;
                }
                if tiles > 0 && new == 0 && bridge {
                    assert!(me[8] + me[12] + me[10] > 0, "a bridge brought a town: {me:?}");
                    said[1] += 1;
                }
                if tiles > 0 && new == 0 && !bridge && me[10] == 0 {
                    said[2] += (me[9] + me[13] > 0) as usize;
                }
            }
            // Towns, so that there is something to see: a plan with one if there is any.
            let town =
                list.iter().position(|p| p.moves().iter().any(|m| matches!(m, Move::TakeTown(_))));
            let k = town.filter(|_| rng.below(2) == 0).unwrap_or(rng.below(list.len()));
            said[3] += (me[11] + me[12] + me[13] > 0) as usize;
            s = list[k].after;
        }
    }
    println!("{said:?}");
    assert!(said[0] > 100 && said[1] > 5 && said[2] > 100, "{said:?}");
}
