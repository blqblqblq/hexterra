//! Lets a big network judge positions of a small one's games after reading
//! ahead: `deeper DIR JUDGE.pt PLAYER.pt NODES WIDTH GAMES ROUNDS SEED`.

use hexterra::ai::big::Big;
use hexterra::ai::deeper::{deeper, Deeper};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [dir, judge, player, numbers @ ..] = &a[..] else { panic!("see the top of this file") };
    let n: Vec<usize> = numbers.iter().map(|x| x.parse().expect("a number")).collect();
    let [nodes, width, games, rounds, seed] = n[..] else { panic!("five numbers") };
    let start = |path: &str| Big::start(path, None).unwrap_or_else(|e| panic!("{e}"));
    let (judge, player) = (start(judge), start(player));
    let o = Deeper { nodes, width, games, rounds, sparse: 20, seed: seed as u64 };
    deeper(&o, &player, &judge, std::path::Path::new(dir)).unwrap();
}
