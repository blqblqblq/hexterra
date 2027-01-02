use hexterra::ai::arena::{config, random_factions};
use hexterra::ai::bot::*;
use hexterra::ai::dataset::{self, Collect, Dataset, Fit};
use hexterra::ai::features::*;
use hexterra::ai::net::*;
use hexterra::ai::plan::{free_power, plans, Plan};
use hexterra::ai::search::*;
use hexterra::ai::train::{self, self_play, Options, Play};
use hexterra::*;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Prices must match what the rules accept: paying exactly the price works,
/// and one unit less of anything in it does not.
#[test]
fn prices_are_exact() {
    let mut buf = MoveList::new();
    let mut checked = 0;
    for seed in 0..150 {
        let mut rng = Rng::new(seed);
        let mut cfg = config(random_factions(&mut rng));
        cfg.landscapes = seed % 2 == 0;
        let mut s = State::new(&cfg, &mut rng);
        while !s.is_over() {
            s.legal_moves(&mut buf);
            let m = buf[rng.below(buf.len())];
            let price = s.price(m);
            // Whether shared spades can be used at all depends on other resources.
            let spades = matches!(m, Move::PowerAction(4 | 5));
            if price != Price::default() && !spades {
                let i = s.to_move();
                let with = |w: u8, c: u8, pr: u8, pw: u8| {
                    let mut t = s;
                    let p = t.player_mut(i);
                    (p.workers, p.coins, p.priests) = (w, c as u16, pr);
                    p.bowls = [12 - pw, 0, pw];
                    t.try_apply(m).is_ok()
                };
                let Price { workers: w, coins: c, priests: pr, power: pw } = price;
                assert!(with(w, c, pr, pw), "{m} for {price:?}");
                assert!(w == 0 || !with(w - 1, c, pr, pw), "{m} for {price:?}");
                assert!(c == 0 || !with(w, c - 1, pr, pw), "{m} for {price:?}");
                assert!(pr == 0 || !with(w, c, pr - 1, pw), "{m} for {price:?}");
                assert!(pw == 0 || !with(w, c, pr, pw - 1), "{m} for {price:?}");
                checked += 1;
            }
            s.apply(m);
        }
    }
    assert!(checked > 3000, "{checked}");
}

/// Every plan must be a legal sequence that ends where it says.
#[test]
fn plans_are_legal() {
    let (mut decisions, mut total, mut most) = (0, 0, 0);
    for seed in 0..60 {
        let mut rng = Rng::new(seed);
        let factions = if seed % 5 == 0 { vec![] } else { random_factions(&mut rng) };
        let mut cfg = config(factions);
        cfg.convert_after_action = seed % 2 == 0;
        cfg.extra = if seed % 3 == 0 { Extra::ALL } else { Extra::default() };
        cfg.landscapes = seed % 4 < 2;
        let mut s = State::new(&cfg, &mut rng);
        let mut t = Thinker::default();
        while !s.is_over() {
            t.think(
                if s.phase == Phase::Factions { &Bot::Random } else { &Bot::Greedy },
                &s,
                &mut rng,
            );
            for p in &t.plans {
                let mut x = s;
                for &m in p.moves() {
                    x.try_apply(m).unwrap_or_else(|e| panic!("{e} in {:?}", p.moves()));
                }
                assert_eq!(x, p.after);
            }
            decisions += 1;
            total += t.plans.len();
            most = most.max(t.plans.len());
            s = t.plans[t.sample(&mut rng, 3.0, 0.1)].after;
        }
    }
    println!(
        "{decisions} decisions, {:.1} plans each, at most {most}",
        total as f32 / decisions as f32
    );
}

const SHAPES: [Shape; 4] = [
    Shape { h1: 256, h2: 32 },
    Shape { h1: 512, h2: 32 },
    Shape { h1: 1024, h2: 64 },
    Shape { h1: 256, h2: 8 },
];

/// A new network whose last layer is not zero, as it normally is at first.
fn lively(shape: Shape, rng: &mut Rng) -> Net {
    let mut net = Net::sized(shape, rng);
    let last = OUT * shape.h2 + OUT;
    let at = net.w.len() - last;
    net.w[at..].iter_mut().enumerate().for_each(|(k, x)| *x = 0.1 * ((k % 7) as f32 - 3.0));
    net
}

/// Compares the hand-written gradient with finite differences.
#[test]
fn gradient_is_right() {
    SHAPES.iter().for_each(|&shape| check_gradient(shape));
}

fn check_gradient(shape: Shape) {
    let mut rng = Rng::new(5);
    let mut net = lively(shape, &mut rng);
    let n = net.w.len();
    let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
    let mut t = Thinker::default();
    for _ in 0..60 {
        s = t.choose(&Bot::Greedy, &s, &mut rng).after;
    }
    let mut f = Features::default();
    extract(&s, 2, &mut f);
    // Also with nothing known about who won.
    let want = [0.7, -0.4, if shape.h2 == 8 { f32::NAN } else { 0.3 }];
    let mut grad = vec![0f32; n];
    net.backward(&f, want, &mut grad);
    let loss = |net: &Net| {
        let out = net.forward(&f);
        let pairs = out[..2].iter().zip(want);
        let points = 0.5 * pairs.map(|(a, b)| (*a as f64 - b as f64).powi(2)).sum::<f64>();
        let (p, y) = (1.0 / (1.0 + (-out[2] as f64).exp()), want[2] as f64);
        let win = -y * p.ln() - (1.0 - y) * (1.0 - p).ln();
        points + if y.is_nan() { 0.0 } else { WIN_WEIGHT as f64 * win }
    };
    let (mut live, mut off) = (0, 0);
    for _ in 0..4000 {
        // Half of the checks in the small upper layers.
        let i = if live % 2 == 0 { rng.below(n) } else { n - 1 - rng.below(8000) };
        if grad[i] == 0.0 {
            live += (rng.below(4) == 0) as usize;
            continue;
        }
        let (old, h) = (net.w[i], 5e-4);
        net.w[i] = old + h;
        let up = loss(&net);
        net.w[i] = old - h;
        let down = loss(&net);
        net.w[i] = old;
        let slope = ((up - down) / (2.0 * h as f64)) as f32;
        off += ((slope - grad[i]).abs() > 0.02 * grad[i].abs().max(0.1)) as usize;
        live += 1;
    }
    // A step can cross the kink of a ReLU, where the slope is not defined.
    assert!(live > 200 && off * 50 < live, "{shape}: {off} of {live} are off");
}

/// The shortcut for whole lists of plans gives what valuing each one does.
#[test]
fn plans_are_predicted_right() {
    SHAPES.iter().for_each(|&shape| check_plans(shape));
}

fn check_plans(shape: Shape) {
    let mut rng = Rng::new(6);
    let net = lively(shape, &mut rng);
    let bot = Bot::Net(Arc::new(net.clone()), Settings::default());
    let mut t = Thinker::default();
    let (mut f, mut list, mut out) = (Features::default(), vec![], vec![]);
    let mut varied = 0;
    for seed in 0..4 {
        let factions = if seed % 3 == 0 { vec![] } else { random_factions(&mut rng) };
        let mut s = State::new(&config(factions), &mut rng);
        while !s.is_over() {
            plans(&s, &mut list);
            // Also from the seat of someone who is not to move.
            for seat in [s.to_move(), (s.to_move() + 1) % 4] {
                net.predict_plans(&s, &list, seat, &mut f, &mut out);
                assert_eq!(out.len(), list.len());
                for (p, fast) in list.iter().zip(&out) {
                    let slow = net.predict(&p.after, seat, &mut f);
                    assert!(
                        (0..OUT).all(|o| (fast[o] - slow[o]).abs() < 0.01),
                        "{fast:?} {slow:?}"
                    );
                    varied += (slow[..2] != [0.0; 2] && *fast != out[0]) as usize;
                }
            }
            s = t.choose(&bot, &s, &mut rng).after;
        }
    }
    assert!(varied > 3000, "{varied}");
}

/// An enlarged network plays exactly like the original, and what was added
/// takes part as soon as it is trained.
#[test]
fn enlarged_networks_agree() {
    let mut rng = Rng::new(12);
    let small = lively(Shape::default(), &mut rng);
    assert!(small.enlarged(SHAPES[3], &mut rng).is_none());
    assert!(small.enlarged(small.shape(), &mut rng).unwrap().w == small.w);
    let mut t = Thinker::default();
    let (mut f, mut list) = (Features::default(), vec![]);
    let (mut a, mut b) = (vec![], vec![]);
    for shape in [SHAPES[1], SHAPES[2]] {
        let large = small.enlarged(shape, &mut rng).unwrap();
        assert_eq!(large.shape(), shape);
        let bot = Bot::Net(Arc::new(small.clone()), Settings::default());
        let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
        let mut trainer = train::Trainer::new(large.clone(), 1);
        while !s.is_over() {
            plans(&s, &mut list);
            let seat = s.to_move();
            small.predict_plans(&s, &list, seat, &mut f, &mut a);
            large.predict_plans(&s, &list, seat, &mut f, &mut b);
            assert_eq!(a, b);
            let state = s;
            s = t.choose(&bot, &s, &mut rng).after;
            let x = train::Sample { state, seat: seat as u8, want: [1.0, 0.5, 1.0], played: true };
            trainer.step(&[&x], 1e-3);
        }
        // Weights that were zero: from new neurons to old ones and to the output.
        let changed = |from: usize, n: usize| {
            let (old, new) = (&large.w[from..from + n], &trainer.net.w[from..from + n]);
            assert!(old.iter().all(|x| *x == 0.0));
            new.iter().any(|x| *x != 0.0)
        };
        assert!(changed(INPUTS * shape.h1 + shape.h1 + 256, shape.h1 - 256));
        let last = large.w.len() - OUT * shape.h2 - OUT;
        assert!(shape.h2 == 32 || changed(last + 32, shape.h2 - 32));
    }
}

#[test]
fn network_files_round_trip() {
    let path = std::env::temp_dir().join(format!("hexterra-test-{}.net", std::process::id()));
    for shape in SHAPES {
        let net = Net::sized(shape, &mut Rng::new(9));
        net.save(&path).unwrap();
        let back = Net::load(&path).unwrap();
        assert!(net.w == back.w && back.shape() == shape && net.w.len() == shape.params());
        // Cut short, it must not load.
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..bytes.len() - 4]).unwrap();
        assert!(Net::load(&path).is_err());
    }
    for text in [&b"nonsense"[..], b"HEXNET01", b""] {
        std::fs::write(&path, text).unwrap();
        assert!(Net::load(&path).is_err());
    }
    std::fs::remove_file(&path).unwrap();
    assert_eq!("1024x64".parse(), Ok(Shape { h1: 1024, h2: 64 }));
    for wrong in ["", "256", "300x32", "256x33", "256x72", "256x0", "x"] {
        assert!(wrong.parse::<Shape>().is_err(), "{wrong}");
    }
}

/// Positions come back from a file as they were, in the right group, and
/// networks of every size learn something from them.
#[test]
fn positions_are_saved_and_learned_from() {
    let dir = std::env::temp_dir().join(format!("hexterra-data-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("positions");
    let net = Arc::new(lively(Shape::default(), &mut Rng::new(4)));
    let time = Duration::from_secs(600);
    // On one thread, so that the order is known.
    let o = Collect { net: net.clone(), play: Play::new(60), time, games: 21, threads: 1, seed: 5 };
    let (games, positions) = dataset::collect(&o, &path).unwrap();
    let data = Dataset::load(&path).unwrap();
    assert_eq!((games, positions), (21, data.learn.len() + data.judge.len()));

    let (mut t, mut f, mut g) = (Thinker::default(), Features::default(), Features::default());
    let (mut learn, mut kept) = (data.learn.iter(), data.judge.iter());
    let mut looked_at = 0;
    for k in 0..21 {
        let mut samples = vec![];
        let mut rng = Rng::new(5 * 1_000_003 + k);
        self_play(&net, &Play::new(60), &mut rng, &mut t, &mut samples);
        for x in samples {
            let at = *if k % 20 == 0 { kept.next() } else { learn.next() }.unwrap();
            extract(&x.state, x.seat as usize, &mut f);
            assert_eq!(data.read(at, &mut g), x.want);
            assert_eq!(data.played(at), x.played);
            assert_eq!(f.sparse[..f.n_sparse], g.sparse[..g.n_sparse]);
            assert!(f.dense.iter().zip(&g.dense).all(|(a, b)| (a - b).abs() < 2e-4));
            looked_at += !x.played as usize;
        }
    }
    assert!(learn.next().is_none() && kept.next().is_none());
    println!("{looked_at} of {positions} were only looked at");
    assert!(looked_at > 100);

    let fit = Fit {
        out: dir.clone(),
        shapes: SHAPES[..3].to_vec(),
        from: None,
        epochs: 12,
        threads: 2,
        seed: 1,
        rate: 3e-3,
        known: vec![("before".into(), net.clone())],
    };
    let found = dataset::fit(&fit, &data).unwrap();
    // A network that has learned nothing predicts no further points at all.
    for (shape, v) in fit.shapes.iter().zip(&found) {
        let blank = dataset::judge(&Net::sized(*shape, &mut Rng::new(1)), &data, 3);
        let saved = Net::load(&dir.join(format!("{shape}.net"))).unwrap();
        let again = dataset::judge(&saved, &data, 3);
        assert_eq!(saved.shape(), *shape);
        assert!((again.error - v.error).abs() < 0.01 * v.error);
        assert!(v.error < 0.75 * blank.error, "{shape}: {v:?} {blank:?}");
    }

    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(&path, &bytes[..bytes.len() - 10]).unwrap();
    assert!(Dataset::load(&path).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Sending a priest for one step, which returns it to the supply, is always
/// an option next to the space with the most steps.
#[test]
fn priests_can_be_kept() {
    let (mut buf, mut list, mut both) = (MoveList::new(), vec![], 0);
    for seed in 0..40 {
        let mut rng = Rng::new(seed);
        let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
        while !s.is_over() {
            s.legal_moves(&mut buf);
            plans(&s, &mut list);
            for c in 0..4 {
                let steps = |m: &Move| match *m {
                    Move::SendPriest { cult, steps } if cult == c => Some(steps),
                    _ => None,
                };
                let Some(most) = buf.iter().filter_map(steps).max() else { continue };
                let has = |n| list.iter().any(|p| p.moves().iter().any(|m| steps(m) == Some(n)));
                assert!(has(1) && has(most), "{most} steps on cult {c}");
                both += (most > 1) as u32;
            }
            s = list[rng.below(list.len())].after;
        }
    }
    assert!(both > 1000, "{both}");
}

/// Alchemists can pay with points and keep their power, or the other way round.
#[test]
fn points_can_be_paid_with() {
    let mut list = vec![];
    let (mut digging, mut others) = (0, 0);
    for seed in 0..60 {
        let mut rng = Rng::new(seed);
        let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
        while !s.is_over() {
            let i = s.to_move();
            let alchemists = s.players()[i].def().name == "Alchemists";
            if s.phase == Phase::Actions && s.pending().is_none() {
                let mut t = s;
                let p = t.player_mut(i);
                (p.workers, p.coins, p.priests, p.bowls) = (2, 0, 1, [2, 5, 5]);
                plans(&t, &mut list);
                let dug = |x: &State| x.players()[i].dig > t.players()[i].dig;
                let ways: Vec<&State> = list.iter().map(|p| &p.after).filter(|x| dug(x)).collect();
                // Points paid, with 6 gained for digging, and power left.
                let spared = |x: &&&State| {
                    let q = x.players()[i];
                    q.vp == t.players()[i].vp + 6 - 5 && q.bowls == [2, 5, 5]
                };
                if alchemists && !ways.is_empty() {
                    assert_eq!(ways.iter().filter(spared).count(), 1);
                    assert!(ways.iter().any(|x| x.players()[i].vp == t.players()[i].vp + 6));
                    digging += 1;
                } else {
                    assert_eq!(ways.iter().filter(spared).count(), 0);
                    others += 1;
                }
            }
            plans(&s, &mut list);
            s = list[rng.below(list.len())].after;
        }
    }
    assert!(digging > 50 && others > 1000, "{digging} {others}");
}

/// What converting changes: power in the third and second bowl, priests,
/// workers, coins and points.
type Goods = [i32; 6];

fn can_pass(s: &State) -> bool {
    let mut legal = MoveList::new();
    s.legal_moves(&mut legal);
    legal.iter().any(|m| matches!(m, Move::Pass(_)))
}

/// All that a player can have after converting, in any way.
fn converted(from: Goods, points: bool, room: i32) -> std::collections::HashSet<Goods> {
    let (mut all, mut todo) = (std::collections::HashSet::new(), vec![from]);
    while let Some(g) = todo.pop() {
        if g.iter().any(|&x| x < 0) || g[2] > room || !all.insert(g) {
            continue;
        }
        let ways: [Goods; 7] = [
            [1, -2, 0, 0, 0, 0],
            [-1, 0, 0, 0, 1, 0],
            [-3, 0, 0, 1, 0, 0],
            [-5, 0, 1, 0, 0, 0],
            [0, 0, -1, 1, 0, 0],
            [0, 0, 0, -1, 1, 0],
            [0, 0, 0, 0, 1, -1],
        ];
        let ways = &ways[..6 + points as usize];
        todo.extend(ways.iter().map(|w| std::array::from_fn(|k| g[k] + w[k])));
    }
    all
}

/// No plan pays in a way that leaves less of something, and more of nothing,
/// than another way to pay for the same.
#[test]
fn payments_waste_nothing() {
    let mut rng = Rng::new(9);
    let (mut list, mut seen, mut mixed) = (vec![], 0, 0);
    for _ in 0..12 {
        let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
        while !s.is_over() {
            // With little of everything, so that there is much to convert.
            let seat = s.to_move();
            if s.phase == Phase::Actions && s.pending().is_none() && can_pass(&s) {
                let mut poor = s;
                let p = poor.player_mut(seat);
                p.workers = p.workers.min(rng.below(4) as u8);
                p.coins = p.coins.min(rng.below(5) as u16);
                p.priests = p.priests.max(rng.below(4) as u8).min(7 - p.priests_out);
                p.vp = 3;
                let p = poor.players()[seat];
                let goods = |p: &Player| -> Goods {
                    let [_, two, three] = p.bowls.map(i32::from);
                    let (pr, w, c) = (p.priests as i32, p.workers as i32, p.coins as i32);
                    [three, two, pr, w, c, p.vp as i32]
                };
                let room = 7 - p.priests_out as i32;
                let all = converted(goods(&p), p.faction == hexterra::data::ALCHEMISTS, room);
                plans(&poor, &mut list);
                for plan in &list {
                    let moves = plan.moves();
                    let free = |m: &Move| matches!(m, Move::Burn | Move::Convert(_));
                    let n = moves.iter().take_while(|m| free(m)).count();
                    if n == 0 || n == moves.len() || matches!(moves[n], Move::Pass(_)) {
                        continue;
                    }
                    let price = poor.price(moves[n]);
                    let mut paid = poor;
                    moves[..n].iter().for_each(|&m| paid.apply(m));
                    let left = goods(&paid.players()[seat]);
                    let enough = |g: &Goods| {
                        g[0] >= price.power as i32
                            && g[2] >= price.priests as i32
                            && g[3] >= price.workers as i32
                            && g[4] >= price.coins as i32
                    };
                    assert!(enough(&left));
                    let better = |g: &&Goods| **g != left && (0..6).all(|k| g[k] >= left[k]);
                    let other = all.iter().filter(|g| enough(g)).find(better);
                    assert!(other.is_none(), "{:?} from {:?}: {other:?}", moves, goods(&p));
                    let has = |c: Conv| moves[..n].contains(&Move::Convert(c));
                    mixed += (has(Conv::PriestToWorker) && has(Conv::PowerToCoin)) as usize;
                    seen += 1;
                }
            }
            plans(&s, &mut list);
            s = list[rng.below(list.len())].after;
        }
    }
    assert!(seen > 1000 && mixed > 100, "{seen} payments, {mixed} mixed");
}

/// Power for no points is always taken, unless Cultists are in the game or Nomads can
/// have a coin instead. Any other power may be declined.
#[test]
fn free_power_is_always_taken() {
    let (mut rng, mut list) = (Rng::new(11), vec![]);
    // Taken for free; the same with Cultists; with a coin; for points.
    let mut seen = [0; 4];
    for game in 0..600 {
        let mut cfg = Config::new(4);
        (cfg.landscapes, cfg.extra) = (true, Extra::ALL);
        // Half of them with Nomads, or their coin would hardly ever come up.
        cfg.factions = loop {
            let all = random_factions(&mut rng);
            if game % 2 == 0 || all.iter().any(|&f| data::FACTIONS[f as usize].name == "Nomads") {
                break all;
            }
        };
        let mut s = State::new(&cfg, &mut rng);
        while !s.is_over() {
            plans(&s, &mut list);
            if let Some(Pending::Leech { player, amount, coin }) = s.pending() {
                let gain = s.leech_gain(player as usize, amount);
                let cultists = s.players().iter().any(|p| p.def().name == "Cultists");
                let declines = list.iter().any(|p| p.moves() == [Move::Leech(false)]);
                let accepts = list.iter().find(|p| p.moves() == [Move::Leech(true)]);
                let kind = match gain {
                    1 if coin => 2,
                    1 if cultists => 1,
                    1 => 0,
                    _ => 3,
                };
                seen[kind] += 1;
                assert_eq!(declines, kind != 0);
                assert_eq!(free_power(&s), kind == 0);
                assert!(accepts.is_some() || coin);
                if kind == 0 {
                    let (i, after) = (player as usize, &accepts.unwrap().after);
                    assert!(list.len() == 1 && after.players()[i].vp == s.players()[i].vp);
                }
            }
            s = list[rng.below(list.len())].after;
        }
    }
    assert!(seen.iter().all(|&n| n > 10), "{seen:?}");
}

/// Ready power can be converted before passing. In the last round all of it is.
#[test]
fn power_can_be_converted_before_passing() {
    let (mut list, mut checked, mut last) = (vec![], 0, 0);
    for seed in 0..60 {
        let mut rng = Rng::new(seed);
        let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
        while !s.is_over() {
            let i = s.to_move();
            plans(&s, &mut list);
            let ready = s.players()[i].bowls[2] as usize;
            let card = |p: &Plan| {
                p.moves().iter().find_map(|m| if let Move::Pass(c) = m { Some(*c) } else { None })
            };
            let count = |p: &Plan, c| p.moves().iter().filter(|m| **m == Move::Convert(c)).count();
            for c in list.iter().filter_map(card) {
                let has = |conv, n| list.iter().any(|p| card(p) == Some(c) && count(p, conv) == n);
                assert!(has(Conv::PowerToCoin, ready));
                assert_eq!(has(Conv::PowerToCoin, 0), s.round < 6 || ready == 0);
                assert!(s.round == 6 || has(Conv::PowerToWorker, ready / 3));
                checked += (ready > 0) as u32;
                last += (ready > 0 && s.round == 6) as u32;
            }
            s = list[rng.below(list.len())].after;
        }
    }
    assert!(checked > 500 && last > 20, "{checked} {last}");
}

/// With hardly any room for power, every action can also be taken with one or
/// two coins' worth converted. Exactly one more way than without.
#[test]
fn room_can_be_made_for_power() {
    let (mut list, mut checked) = (vec![], 0);
    for seed in 0..60 {
        let mut rng = Rng::new(seed);
        let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
        while !s.is_over() {
            if s.phase == Phase::Actions && s.pending().is_none() {
                let i = s.to_move();
                for bowls in [[0, 0, 12], [0, 2, 10], [2, 0, 10]] {
                    let mut t = s;
                    t.player_mut(i).bowls = bowls;
                    plans(&t, &mut list);
                    let kept = |p: &&Plan| p.moves()[0] == Move::AdvanceShipping;
                    let made = |p: &&Plan| {
                        let coins = Move::Convert(Conv::PowerToCoin);
                        let n = p.moves().iter().take_while(|m| **m == coins).count();
                        n > 0 && p.moves().get(n) == Some(&Move::AdvanceShipping)
                    };
                    let q = &t.players()[i];
                    // Paid in full without converting.
                    if list.iter().any(|p| kept(&p)) {
                        let more = list.iter().filter(made).count();
                        let room = 2 * bowls[0] + bowls[1];
                        assert_eq!(more, (room < 4) as usize, "{:?}", q.bowls);
                        checked += 1;
                    }
                }
            }
            plans(&s, &mut list);
            s = list[rng.below(list.len())].after;
        }
    }
    assert!(checked > 100, "{checked}");
}

/// The network's inputs stay in a sensible range all through real games.
#[test]
fn features_are_bounded() {
    let bot = Bot::Net(Arc::new(Net::new(&mut Rng::new(1))), Settings::default());
    let mut t = Thinker::default();
    let mut f = Features::default();
    for seed in 0..12 {
        let mut rng = Rng::new(seed);
        let factions = if seed % 3 == 0 { vec![] } else { random_factions(&mut rng) };
        let extra = if seed % 2 == 0 { Extra::ALL } else { Extra::default() };
        let landscapes = seed % 3 == 0;
        let mut s = State::new(
            &Config { extra, landscapes, map: (seed % 5) as u32, ..config(factions) },
            &mut rng,
        );
        while !s.is_over() {
            for seat in 0..4 {
                extract(&s, seat, &mut f);
                assert!(f.dense.iter().all(|x| x.is_finite() && x.abs() <= 6.0));
            }
            s = t.choose(&bot, &s, &mut rng).after;
        }
    }
}

/// With an untrained network (which only counts points) the search must still
/// return valid choices, repeatably, and see points that need two steps.
#[test]
fn search_is_sound() {
    let net = Net::new(&mut Rng::new(2));
    let bot = Bot::Net(Arc::new(net.clone()), Settings::default());
    let mut t = Thinker::default();
    let mut list = vec![];
    for seed in 0..4 {
        let mut rng = Rng::new(seed);
        let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
        while !s.is_over() {
            if rng.below(8) == 0 {
                plans(&s, &mut list);
                let a = search(&net, &s, Budget::Nodes(40));
                assert!(a.0 < list.len() && a.1.is_finite());
                assert_eq!(a, search(&net, &s, Budget::Nodes(40)));
            }
            s = t.choose(&bot, &s, &mut rng).after;
        }
    }
}

/// Near the end the whole rest of the game fits in the tree, so the expected
/// play must match trying everything. The network is untrained and no guide,
/// hence the settings that make the search look everywhere.
#[test]
fn search_reads_the_endgame_exactly() {
    let net = Net::new(&mut Rng::new(2));
    let mut t = Thinker::default();
    let (mut tried, mut exact, mut worst) = (0, 0, 0f32);
    let wide = Settings { width: 1000, temperature: 1e6, explore: 40.0, ..Settings::default() };
    for seed in 0..60 {
        let mut rng = Rng::new(seed);
        let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
        while !s.is_over() {
            let last = s.round == 6 && s.players().iter().filter(|p| p.passed).count() == 3;
            if last && s.pending().is_none() {
                // One player left: compare with trying every order of plans.
                let seat = s.to_move();
                let (mut left, mut tied) = (300, false);
                if let Some(best) = exhaust(&s, &mut left, &mut tied).map(|v| v[seat]) {
                    let mut x = s;
                    let expected = pick(&study(&net, &s, Budget::Nodes(20000), wide)).value;
                    while !x.is_over() {
                        let k = search_with(&net, &x, Budget::Nodes(20000), wide).0;
                        let mut list = vec![];
                        plans(&x, &mut list);
                        x = list[k].after;
                    }
                    let got = margin(&x, seat);
                    println!("seed {seed}: {got:.2} of {best:.2}, tied: {tied}");
                    if tied {
                        s = t.choose(&Bot::Greedy, &s, &mut rng).after;
                        continue;
                    }
                    worst = worst.max((got - best).abs());
                    // The points it learns from belong to the same ending.
                    let own = x.players()[seat].vp as f32;
                    assert_eq!((expected.own, expected.lead), (own, got), "seed {seed}");
                    exact += ((got - best).abs() < 0.01) as usize;
                    tried += 1;
                }
            }
            s = t.choose(&Bot::Greedy, &s, &mut rng).after;
        }
    }
    println!("{exact} of {tried} exact, worst gap {worst}");
    assert!(tried >= 5 && exact == tried, "{exact} of {tried}, worst {worst}");
}

/// Every seat's lead when all play their best, or `None` if there are too many
/// positions to try.
fn exhaust(s: &State, left: &mut i32, tied: &mut bool) -> Option<[f32; 4]> {
    if s.is_over() {
        return Some(std::array::from_fn(|i| margin(s, i)));
    }
    *left -= 1;
    if *left < 0 {
        return None;
    }
    let mut list = vec![];
    plans(s, &mut list);
    let mover = s.to_move();
    let mut best = [f32::MIN; 4];
    for p in &list {
        let v = exhaust(&p.after, left, tied)?;
        // Equally good for the mover but not for the rest: no single answer.
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        *tied |= near(v[mover], best[mover]) && !(0..4).all(|i| near(v[i], best[i]));
        if v[mover] > best[mover] {
            best = v;
        }
    }
    Some(best)
}

/// Threads growing one tree must not disturb each other: an ending they read
/// completely gets its true value, however the work was divided.
#[test]
fn threads_share_a_search() {
    let net = Net::new(&mut Rng::new(2));
    let mut t = Thinker::default();
    let wide = Settings { width: 1000, temperature: 1e6, explore: 40.0, ..Settings::default() };
    let budget = Budget::Time(Duration::from_secs(20), 8);
    let mut tried = 0;
    for seed in 100..160 {
        let mut rng = Rng::new(seed);
        let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
        while !s.is_over() {
            let last = s.round == 6 && s.players().iter().filter(|p| p.passed).count() == 3;
            if last && s.pending().is_none() {
                let mut tied = false;
                if let Some(best) = exhaust(&s, &mut 300, &mut tied).filter(|_| !tied) {
                    let mut list = vec![];
                    plans(&s, &mut list);
                    let (k, lead) = search_with(&net, &s, budget, wide);
                    assert!(k < list.len());
                    if list.len() > 1 {
                        assert!((lead - best[s.to_move()]).abs() < 0.01, "seed {seed}");
                        tried += 1;
                    }
                }
            }
            s = t.choose(&Bot::Greedy, &s, &mut rng).after;
        }
    }
    println!("{tried} endings");
    assert!(tried >= 5, "{tried}");
}

/// Advice near the end is what trying everything says; earlier in the game it
/// keeps to its time, covers every option and stops when told to.
#[test]
fn advice_is_sound() {
    let net = Net::new(&mut Rng::new(2));
    let mut t = Thinker::default();
    let mut list = vec![];
    let go = AtomicBool::new(false);
    let mut endings = 0;
    for seed in 100..140 {
        let mut rng = Rng::new(seed);
        let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
        while !s.is_over() {
            plans(&s, &mut list);
            let last = s.round == 6 && s.players().iter().filter(|p| p.passed).count() == 3;
            let best = if last { exhaust(&s, &mut 60, &mut false) } else { None };
            if let Some(best) = best {
                let time = Some(Duration::from_secs(20));
                let (found, end) =
                    advise(&net, &s, None, time, 2, Settings::default(), &go, |_| ());
                assert!(end == End::Known || list.len() > 24);
                assert!(found[0].exact || list.len() == 1);
                assert!(list.len() == 1 || (found[0].value.lead - best[s.to_move()]).abs() < 0.01);
                endings += (list.len() > 1) as usize;
            } else if seed < 102 && rng.below(20) == 0 {
                // On a busy PC it can take seconds (2 Jan 2027: 0.15 alone, up to 8 with four
                // of these programs at once), so it may try a few times.
                let in_time = (0..5).any(|_| {
                    let (mut reports, start) = (0, Instant::now());
                    let time = Some(Duration::from_millis(150));
                    let (found, end) =
                        advise(&net, &s, None, time, 2, Settings::default(), &go, |all| {
                            assert_eq!(all.len(), list.len());
                            reports += 1;
                        });
                    assert!(reports > 0 && end != End::Stopped);
                    assert!(found.iter().all(|a| list.iter().any(|p| p.after == a.plan.after)));
                    start.elapsed() < Duration::from_secs(2)
                });
                assert!(in_time);
                let stop = AtomicBool::new(true);
                // Also without a time limit. What was played is always there.
                let played = rng.below(list.len());
                let (found, end) = advise(
                    &net,
                    &s,
                    Some(&list[played]),
                    None,
                    2,
                    Settings::default(),
                    &stop,
                    |_| (),
                );
                let at = found.iter().position(|a| a.plan.after == list[played].after);
                assert!(at.unwrap() < 24 && (end == End::Stopped || list.len() == 1));
            }
            s = t.choose(&Bot::Greedy, &s, &mut rng).after;
        }
    }
    println!("{endings} endings");
    assert!(endings >= 5, "{endings}");
}

/// Self-play with search: every target is about a position that was really
/// possible, and options that were looked at but not played are among them.
#[test]
fn searched_games_give_targets() {
    let net = Arc::new(Net::new(&mut Rng::new(3)));
    let mut t = Thinker::default();
    let count = |search: usize, t: &mut Thinker| {
        let mut out = vec![];
        for seed in 0..12 {
            self_play(&net, &Play::new(search), &mut Rng::new(seed), t, &mut out);
        }
        for x in &out {
            assert!(!x.state.is_over() && x.seat < 4);
            // No more than about 200 points can still follow.
            assert!(x.want[..2].iter().all(|w| w.is_finite() && w.abs() * SCALE < 200.0));
        }
        out.len()
    };
    let (plain, searched) = (count(0, &mut t), count(100, &mut t));
    println!("{plain} targets without search, {searched} with");
    // Games differ in length, but not by this much over twelve of them.
    assert!(searched > plain + plain / 10);
}

/// A few seconds of everything `ai train --search` does, ending with matches
/// against two opponents.
#[test]
fn training_with_search_runs() {
    let dir = std::env::temp_dir().join(format!("hexterra-train-{}", std::process::id()));
    let mut o = Options::new(dir.clone(), Play::new(20));
    o.time = Duration::from_millis(500);
    o.threads = 2;
    (o.games, o.setups) = (2, 2);
    o.against = vec![("greedy".into(), Bot::Greedy), ("random".into(), Bot::Random)];
    train::run(&o).unwrap();
    let net = Net::load(&dir.join("final.net")).unwrap();
    assert!(net.w.iter().all(|x| x.is_finite()));
    assert!(net.w != Net::new(&mut Rng::new(o.seed)).w);
    assert!(dir.join("latest.net").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Settings in a bot's name reach the search, and wrong ones are refused.
#[test]
fn search_settings_are_read() {
    let path = std::env::temp_dir().join(format!("hexterra-set-{}.net", std::process::id()));
    Net::new(&mut Rng::new(1)).save(&path).unwrap();
    let parse = |how: &str| Bot::parse(&format!("{}@{how}", path.display()));
    let Ok(Bot::Search(_, Budget::Nodes(70), set)) = parse("70,explore=2.5,width=8") else {
        panic!("not a searching bot")
    };
    let normal = Settings::default();
    assert_eq!((set.explore, set.width, set.temperature), (2.5, 8, normal.temperature));
    let Ok(Bot::Search(_, Budget::Time(..), set)) = parse("20ms,temperature=1") else {
        panic!("not a searching bot")
    };
    assert_eq!((set.explore, set.width, set.temperature), (normal.explore, normal.width, 1.0));
    for wrong in
        ["70,", "70,width=0", "70,width=2.5", "70,explore=x", "70,depth=3", "x", "70,win=2"]
    {
        assert!(parse(wrong).is_err(), "{wrong}");
    }
    std::fs::remove_file(&path).unwrap();
}

/// A file from before networks predicted who wins still plays as it did, and
/// is refused for playing to win.
#[test]
fn older_networks_still_load() {
    let path = std::env::temp_dir().join(format!("hexterra-old-{}.net", std::process::id()));
    for shape in SHAPES {
        let mut net = lively(shape, &mut Rng::new(8));
        net.save(&path).unwrap();
        // The same file without the third output.
        let mut bytes = std::fs::read(&path).unwrap();
        let bias = bytes.len() - 4 * OUT;
        let row = bias - 4 * shape.h2;
        bytes.truncate(bytes.len() - 4);
        bytes.drain(row..bias);
        bytes[8 + 12..8 + 16].copy_from_slice(&2u32.to_le_bytes());
        std::fs::write(&path, &bytes).unwrap();
        let old = Net::load(&path).unwrap();
        let n = net.w.len();
        net.w[n - OUT - shape.h2..n - OUT].fill(0.0);
        net.w[n - 1] = 0.0;
        assert!(old.w == net.w && old.shape() == shape && !old.knows_wins());
        assert!(Bot::parse(&format!("{},win=0.5", path.display())).is_err());
        assert!(Bot::parse(&path.display().to_string()).is_ok());
    }
    std::fs::remove_file(&path).unwrap();
}

/// The chance of winning can be learned, and what it says at the end of the
/// game is who really won.
#[test]
fn winning_is_learned() {
    let start = Arc::new(Net::new(&mut Rng::new(3)));
    let (mut t, mut samples) = (Thinker::default(), vec![]);
    for seed in 0..30 {
        let from = samples.len();
        self_play(&start, &Play::new(0), &mut Rng::new(seed), &mut t, &mut samples);
        // Every player's last position comes first, and its target is simply
        // who won: together one win per game.
        let mut last = [None; 4];
        for x in &samples[from..] {
            last[x.seat as usize].get_or_insert(x.want[2]);
        }
        let sum: f32 = last.iter().map(|x| x.unwrap()).sum();
        assert!((sum - 1.0).abs() < 1e-5, "{last:?}");
    }
    assert!(samples.iter().all(|x| (0.0..=1.0).contains(&x.want[2])));
    let mut trainer = train::Trainer::new((*start).clone(), 2);
    let batch: Vec<_> = samples.iter().collect();
    let miss = |net: &Net| {
        let mut f = Features::default();
        let off =
            samples.iter().map(|x| net.predict(&x.state, x.seat as usize, &mut f)[2] - x.want[2]);
        off.map(|e| e * e).sum::<f32>() / samples.len() as f32
    };
    let before = miss(&trainer.net);
    (0..80).for_each(|_| {
        trainer.step(&batch, 3e-3);
    });
    let after = miss(&trainer.net);
    println!("{before} to {after}");
    assert!(trainer.net.knows_wins() && after < 0.5 * before, "{before} to {after}");

    // Playing for the win: a finished game is worth all or nothing.
    let mut set = Settings::default();
    set.change("win=1").unwrap();
    let net = Arc::new(trainer.net);
    let mut rng = Rng::new(77);
    let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
    while !s.is_over() {
        s = t.choose(&Bot::Net(net.clone(), set), &s, &mut rng).after;
    }
    let shares: Vec<f32> = (0..4).map(|i| won(&s, i)).collect();
    assert!((shares.iter().sum::<f32>() - 1.0).abs() < 1e-6);
    let value = Value::new(&s, 0, net.predict(&s, 0, &mut Features::default()), &set);
    assert_eq!((value.win, value.worth), (shares[0], 40.0 * shares[0]));
}

/// Spades for workers that do not make a hex one's own colour: one at a time, only
/// when they are cheapest, towards that colour or to take a hex from an opponent. By
/// tunnel or carpet, which give points, always towards that colour.
#[test]
fn digging_halfway_is_offered_when_it_is_cheap() {
    let (mut list, mut closer, mut away, mut skips) = (vec![], 0, 0, [0; 2]);
    for seed in 0..60 {
        let mut rng = Rng::new(seed);
        let extra = Extra::ALL;
        let cfg = Config { extra, landscapes: true, ..config(random_factions(&mut rng)) };
        let mut s = State::new(&cfg, &mut rng);
        while !s.is_over() {
            plans(&s, &mut list);
            let (seat, before) = (s.to_move(), list.len());
            let p = s.players()[seat];
            let digs: Vec<_> = list.iter().filter(|p| p.digs_halfway(&s)).collect();
            assert!(digs.is_empty() || digs.len() < before);
            for plan in digs {
                let dug = |m: &&Move| matches!(m, Move::Transform { .. });
                let Some(&Move::Transform { hex, color, build }) = plan.moves().iter().find(dug)
                else {
                    panic!("no digging")
                };
                let (from, home) = (s.color_of(hex), p.def().color);
                assert!(!build && board::wheel_distance(from, color) == 1 && color != home);
                assert!(plan.after.color_of(hex) == color);
                if p.dig < 2 {
                    assert!(s.skips(hex) && plan.after.players()[seat].vp >= p.vp + 4);
                    assert!(board::wheel_distance(color, home) < board::wheel_distance(from, home));
                    skips
                        [["Dwarves", "Fakirs"].iter().position(|n| *n == p.def().name).unwrap()] +=
                        1;
                    continue;
                }
                if board::wheel_distance(color, home) < board::wheel_distance(from, home) {
                    closer += 1;
                } else {
                    let theirs = |(i, p): (usize, &Player)| i != seat && p.def().color == from;
                    assert!(s.players().iter().enumerate().any(theirs));
                    away += 1;
                }
            }
            // Upgraded digging comes up more often like this.
            let dig = |p: &Plan| p.after.players()[seat].dig > s.players()[seat].dig;
            let upgrade = list.iter().position(dig);
            s = list[upgrade.unwrap_or_else(|| rng.below(list.len()))].after;
        }
    }
    assert!(closer > 1000 && away > 1000, "{closer} {away}");
    assert!(skips[0] > 100 && skips[1] > 100, "{skips:?}");
}
