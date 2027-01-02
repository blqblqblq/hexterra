use hexterra::ai::arena::{compete, config, play_out, random_factions};
use hexterra::ai::big::*;
use hexterra::ai::bot::*;
use hexterra::ai::features::*;
use hexterra::ai::net::*;
use hexterra::ai::plan::{is_about, plans};
use hexterra::ai::search::*;
use hexterra::ai::train::Play;
use hexterra::board::*;
use hexterra::*;
use std::io::{Read, Write};
use std::sync::Arc;

/// Every building, bridge and colour can be read back from the inputs.
#[test]
fn inputs_show_the_board() {
    let (mut list, mut bridges, mut towns) = (vec![], 0, 0);
    let (mut wider, mut ranks) = (0, 0);
    let mut f = Features::default();
    for seed in 0..40 {
        let mut rng = Rng::new(seed);
        let mut s = State::new(
            &Config { map: (seed % 5) as u32, ..config(random_factions(&mut rng)) },
            &mut rng,
        );
        let land: Vec<u8> = Bits(s.map().land).collect();
        let (lands, mut x) = (land.len(), vec![0u8; input_on(s.map_number())]);
        let mut t = Thinker::default();
        while !s.is_over() {
            let seat = rng.below(4);
            encode(&s, seat, &mut x);
            let dense = &x[3 * lands + 4..];
            for k in 0..4 {
                let p = &s.players()[(seat + k) % 4];
                assert_eq!(x[3 * lands + k], p.def().color);
                let mine = |i: usize| x[i] >> 3 == k as u8;
                let kinds = [0, p.dwellings(), p.trading, p.temples];
                for (i, &h) in land.iter().enumerate() {
                    let kind = x[lands + i] & 7;
                    assert_eq!(mine(i), p.all >> h & 1 == 1);
                    if mine(i) {
                        let town = x[lands + i] >> 3 & 1;
                        assert_eq!(town as u128, p.towned >> h & 1);
                        towns += town as u32;
                        match kind {
                            1..=3 => assert_eq!(kinds[kind as usize] >> h & 1, 1),
                            4 => assert_eq!(p.stronghold, h),
                            5 => assert_eq!(p.sanctuary, h),
                            _ => panic!("building {kind}"),
                        }
                    }
                }
                let mut ends = 0;
                for &b in &p.bridges[..p.bridge_count as usize] {
                    let (u, v) = s.map().links()[b as usize];
                    ends |= 1u128 << u | 1 << v;
                    bridges += 1;
                }
                for (i, &h) in land.iter().enumerate() {
                    assert_eq!((x[lands + i] >> (4 + k) & 1) as u128, ends >> h & 1);
                }
                assert_eq!(dense[k * PER_PLAYER + 14] as i16, p.vp.clamp(0, 255));
                assert_eq!(dense[k * PER_PLAYER + 16], p.workers);
                // Who passed, and in which order.
                let rank = s.passed_after((seat + k) % 4).map_or(0, |n| n as u8 + 2);
                assert_eq!(dense[k * PER_PLAYER + 58], if p.passed { rank } else { 0 });
                ranks |= 1 << rank;
                // The largest area with one more building, by trying them all.
                let near = (0..HEXES).filter(|&h| {
                    x[2 * lands..3 * lands]
                        .iter()
                        .zip(&land)
                        .any(|(m, &l)| l as usize == h && m >> k & 1 == 1)
                });
                let (mut any, mut home) = (p.network_size(), p.network_size());
                for h in near {
                    let mut more = *p;
                    more.all |= 1 << h;
                    any = any.max(more.network_size());
                    if s.land[p.def().color as usize] >> h & 1 == 1 {
                        home = home.max(more.network_size());
                    }
                }
                assert_eq!([any as u8, home as u8], dense[DENSE + 2 * k..][..2]);
                wider += (any > p.network_size() + 1) as u32;
            }
            for (i, &h) in land.iter().enumerate() {
                assert_eq!(s.land[(x[i] & 7) as usize] >> h & 1, 1);
            }
            // The same facts as the small network gets, only not scaled.
            extract(&s, seat, &mut f);
            for (raw, scaled) in dense.iter().zip(f.dense) {
                assert_eq!(*raw == 0, scaled <= 0.0);
            }
            plans(&s, &mut list);
            s = t.choose(&Bot::Greedy, &s, &mut rng).after;
        }
    }
    assert!(bridges > 0 && towns > 0 && wider > 0, "{bridges} {towns} {wider}");
    assert_eq!(ranks & 0b111101, 0b111101);
}

/// The tiles of the small expansions, the special landscapes and the turn order
/// can be read back too, and in a base game there is nothing to see of them.
#[test]
fn inputs_show_the_news() {
    let mut rng = Rng::new(8);
    let (mut t, mut seen) = (Thinker::default(), [0; 10]);
    for seed in 0..80 {
        let mut cfg = mixed(random_factions(&mut rng), &mut rng);
        cfg.map = (seed % 5) as u32;
        let plain = !cfg.extra.card && !cfg.landscapes && cfg.pass_order;
        let mut s = State::new(&cfg, &mut rng);
        let land: Vec<u8> = Bits(s.map().land).collect();
        let mut x = vec![0u8; input_on(s.map_number())];
        while !s.is_over() {
            let seat = rng.below(4);
            encode(&s, seat, &mut x);
            let news = &x[x.len() - NEWS - towns_with(land.len())..][..NEWS];
            assert!(!plain || news.iter().all(|&b| b == 0));
            let mut shore = 0;
            for k in 0..4 {
                let (p, me) = (&s.players()[(seat + k) % 4], &news[5 * k..][..5]);
                assert_eq!(me[..3], [(p.bonus == 9) as u8, p.carpet, p.has_landscape() as u8]);
                assert!(me[3] == 0 || cfg.landscapes && !p.has_landscape());
                assert!(me[4] == 0 || p.has_landscape() && p.towns >= me[4]);
                (0..5).for_each(|j| seen[j] += (me[j] > 0) as u32);
                if p.has_landscape() && s.map().river >> p.landscape & 1 == 1 {
                    shore |= ADJ[p.landscape as usize] & s.map().land;
                }
                for (i, &h) in land.iter().enumerate().filter(|_| p.has_landscape()) {
                    let here = x[i] & 64 != 0 && x[i] >> 3 & 7 == k as u8;
                    assert_eq!(here, p.landscape == h);
                }
            }
            for (i, &h) in land.iter().enumerate() {
                assert_eq!(x[i] & 128 != 0, shore >> h & 1 == 1);
                assert_eq!(s.land[(x[i] & 7) as usize] >> h & 1, 1);
            }
            seen[5] += (shore != 0) as u32;
            let shared = &news[20..];
            // The round tile for temples, by looking for it.
            let round = s.round.max(1) as usize - 1;
            let at = s.scoring.iter().position(|&t| t == 8).filter(|&r| r >= round);
            let want =
                at.map_or([0; 3], |r| [r == round, r == round + 1, r > round + 1].map(u8::from));
            assert_eq!(shared[..3], want);
            assert_eq!(shared[3], (s.bonus_free >> 9 & 1) as u8);
            assert_eq!(
                [shared[4], shared[5], shared[6], shared[7]],
                [s.bonus_coins[9], s.towns_left[5], s.towns_left[6], s.towns_left[7]]
            );
            let flags = [cfg.extra.card, cfg.landscapes, !cfg.pass_order];
            assert_eq!(shared[8..], flags.map(u8::from));
            (0..4).for_each(|j| seen[6 + j] += (shared[[0, 3, 4, 10][j]] > 0) as u32);
            s = t.choose(&Bot::Random, &s, &mut rng).after;
        }
    }
    // The carpet and a second tile for the same town are rare with random play.
    assert!(seen.iter().enumerate().all(|(j, &n)| n > 0 || j == 1 || j == 4), "{seen:?}");
}

#[test]
fn games_give_records() {
    let mut rng = Rng::new(3);
    let net = Arc::new(Net::new(&mut rng));
    for search in [0, 30] {
        let play = Play { every: 20, ..Play::new(search) };
        let (mut out, mut t) = (vec![], Thinker::default());
        let how = Practice::default();
        let n = play_game(&net, &play, &how, &mut rng, &mut t, 1, &mut out);
        assert_eq!(out.len(), n * RECORD);
        let mut plain = 0;
        for r in out.chunks(RECORD) {
            assert_eq!(r[INPUT], 1);
            let v: Vec<f32> = r[INPUT + 1..]
                .as_chunks()
                .0
                .iter()
                .map(|&b| i16::from_le_bytes(b) as f32)
                .collect();
            if v[2] > i16::MIN as f32 {
                // This network knows nothing about winning, so only results count.
                assert!([0.0, 2500.0, 3333.0, 5000.0, 10000.0].contains(&v[5]));
                plain += 1;
                assert!((v[1] - (v[2] + v[3] + v[4]) / 3.0).abs() < 2.0 || search > 0);
                assert!(v[8] > i16::MIN as f32);
                // All area points go to someone; sizes are whole numbers.
                assert_eq!(v[10..14].iter().sum::<f32>(), 36.0 * 64.0);
                assert!(v[18..].iter().all(|x| x % 64.0 == 0.0 && *x > 0.0));
            }
        }
        assert!(plain > 50 && (plain == n || search > 0), "{plain} of {n}");
    }
}

/// Options that lead to different positions look different, but for a few that
/// only differ far away, such as in which town key is used.
#[test]
fn options_can_be_told_apart() {
    let (mut t, mut same, mut all) = (Thinker::default(), 0, 0);
    for seed in 0..30 {
        let mut rng = Rng::new(seed);
        let factions = if seed % 3 == 0 { vec![] } else { random_factions(&mut rng) };
        let mut s = State::new(&config(factions), &mut rng);
        while !s.is_over() {
            let k = {
                t.think(&Bot::Greedy, &s, &mut rng);
                t.sample(&mut rng, 3.0, 0.1)
            };
            let about = |p| {
                let mut x = [0u8; OPTION];
                describe(&s, p, &mut x);
                x
            };
            let mut seen = std::collections::HashMap::new();
            for p in &t.plans {
                let other = seen.entry(about(p)).or_insert(p.after);
                same += (*other != p.after) as u32;
                all += 1;
            }
            s = t.plans[k].after;
        }
    }
    println!("{same} of {all}");
    assert!(all > 50_000 && same * 200 < all, "{same} of {all}");
}

/// Forced strongholds are there in the first position that is learned from.
#[test]
fn openings_are_forced() {
    let mut rng = Rng::new(4);
    let net = Arc::new(Net::new(&mut rng));
    let mut t = Thinker::default();
    let mut early = |openings: f32| {
        let how = Practice { openings, ..Practice::default() };
        let (mut games, mut real) = (0, 0);
        for _ in 0..60 {
            let mut out = vec![];
            play_game(&net, &Play::new(0), &how, &mut rng, &mut t, 0, &mut out);
            // Records start at the end of the game.
            let first = out.chunks(RECORD).last().unwrap();
            games += first[LANDS..2 * LANDS].iter().any(|b| b & 7 == 4) as u32;
            // After a forced opening only the real result counts for a while.
            real += out.chunks(RECORD).all(|x| {
                let word =
                    |k: usize| i16::from_le_bytes([x[INPUT + 1 + 2 * k], x[INPUT + 2 + 2 * k]]);
                let round = x[INPUT - towns_with(LANDS) - NEWS - 8 - 88..]
                    .iter()
                    .position(|&b| b == 1)
                    .unwrap();
                round > 3 || [word(0), word(1)] == [word(8), word(9)]
            }) as u32;
        }
        (games, real)
    };
    assert_eq!(early(0.0), (0, 0));
    // Players who pick their own factions, in a quarter of the games, are free.
    let (n, real) = early(1.0);
    // 32 to 47 of the 60 with other seeds.
    assert!(n > 15 && (28..56).contains(&real), "{n} {real}");
}

/// Answers like a network that expects nothing further for anyone.
struct Zeros(usize);
impl Write for Zeros {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl Read for Zeros {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        b.fill(0);
        self.0 += b.len();
        Ok(b.len())
    }
}

/// With every option on the list, that is what an untrained small network
/// does too, so both ways of playing a match must agree.
#[test]
fn contests_agree_with_the_arena() {
    let net = Arc::new(Net::new(&mut Rng::new(1)));
    let (helper, rival) = (net.clone(), Bot::Greedy);
    let duel = false;
    let (top, look) = (0, [0; 2]);
    let o = Contest {
        helper,
        duel,
        top,
        look,
        rival,
        boards: false,
        setups: 6,
        seed: 9,
        threads: 2,
        tables: 10,
    };
    let mut zeros = Zeros(0);
    let (a, areas) = contest(&o, &mut Zeros(0), &mut zeros).unwrap();
    assert!(areas.iter().all(|&x| x > 1.0 && x < 18.0));
    let b = compete(&Bot::Net(net, Default::default()), &Bot::Greedy, 6, 9, 2);
    // Making its own shortlist in one look changes nothing if all fit on it.
    let (own, _) =
        contest(&Contest { look: [1000, 0], ..o }, &mut Zeros(0), &mut Zeros(0)).unwrap();
    assert_eq!((a.wins, a.points), (own.wins, own.points));
    assert!(zeros.0 > 0);
    assert!((a.wins - b.wins).abs() < 1e-9 && (a.points[0] - b.points[0]).abs() < 1e-9);
}

/// The search in groups finds the same endings as the ordinary one, which is
/// tested against trying everything, and asks from the right seats.
#[test]
fn groups_read_the_endgame_exactly() {
    let net = Arc::new(Net::new(&mut Rng::new(2)));
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = asked.clone();
    // Nobody gets more points, so what counts is what is on the board.
    let big = Big::new(Some(net.clone()), move |_, size| {
        count.fetch_add(size / 16, std::sync::atomic::Ordering::Relaxed);
        Ok(vec![0; size])
    });
    let wide = Settings { width: 1000, temperature: 1e6, explore: 40.0, ..Settings::default() };
    let (mut t, mut tried) = (Thinker::default(), 0);
    for seed in 0..40 {
        let mut rng = Rng::new(seed);
        let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
        while !s.is_over() {
            let last = s.round == 6 && s.players().iter().filter(|p| p.passed).count() == 3;
            if last && s.pending().is_none() {
                let budget = Budget::Nodes(2000);
                let a = study(&net, &s, budget, wide);
                let b = study_as(Mind::Big(&big), &s, budget, wide);
                assert_eq!(a.len(), b.len());
                if a.len() > 1 && a.iter().chain(&b).all(|v| v.exact) {
                    assert!((pick(&a).value.lead - pick(&b).value.lead).abs() < 0.01);
                    tried += 1;
                }
            }
            s = t.choose(&Bot::Greedy, &s, &mut rng).after;
        }
    }
    println!("{tried} endings");
    assert!(tried >= 5 && asked.load(std::sync::atomic::Ordering::Relaxed) > 0, "{tried}");
}

/// What was read before a move is kept after it, if it was about that move, and
/// the options stay those of the position.
#[test]
fn memory_follows_the_game() {
    let big = Big::new(Some(Arc::new(Net::new(&mut Rng::new(2)))), |_, size| Ok(vec![0; size]));
    let set = Settings { width: 4, ..Settings::default() };
    let (mut list, mut kept, mut lost, mut decisions) = (vec![], 0, 0, 0);
    for seed in 0..3 {
        let mut rng = Rng::new(seed);
        let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
        let mut m = Memory::new(&big, &s, set, false);
        let mut person = false;
        while !s.is_over() {
            plans(&s, &mut list);
            m.follow(&big, &s, person);
            let before = m.size();
            if before > 1 {
                kept += 1;
            } else {
                lost += 1;
            }
            let until = std::cell::Cell::new(0);
            m.read(&big, || until.replace(until.get() + 1) < 150);
            assert!(m.size() >= before && m.size() <= before + 150);
            let all = m.verdicts();
            let mut seen: Vec<usize> = all.iter().map(|v| v.plan).collect();
            seen.sort();
            seen.dedup();
            assert_eq!(seen.len(), all.len());
            let most = if person { 16 } else { 2 * set.width };
            assert_eq!(all.len(), list.len().min(most));
            // A person may do many things, so each gets a share.
            if person && m.size() > 100 {
                assert!(all.iter().all(|v| v.exact || v.visits >= 2.0));
            }
            // Every line but the first look went through one of the options.
            let lines: f32 = all.iter().map(|v| v.visits).sum();
            assert_eq!(lines as usize, m.size() - 1 + all.len());
            // Mostly the favourite, sometimes one that was hardly looked at.
            let k = if rng.below(8) == 0 { rng.below(list.len()) } else { pick(&all).plan };
            s = list[k].after;
            person = !s.is_over() && s.to_move() == 1;
            decisions += 1;
        }
    }
    println!("{decisions} decisions, kept something {kept} times, nothing {lost}");
    println!("{} bytes per state", std::mem::size_of::<State>());
    assert!(kept > 4 * lost, "{kept} {lost}");
}

/// Advice from the memory starts with what was read, keeps what it reads, and
/// also works halfway a decision.
#[test]
fn memory_gives_advice() {
    let big = Big::new(Some(Arc::new(Net::new(&mut Rng::new(2)))), |_, size| Ok(vec![0; size]));
    let set = Settings { width: 4, ..Settings::default() };
    let stop = std::sync::atomic::AtomicBool::new(false);
    let time = Some(std::time::Duration::from_millis(60));
    let (mut list, mut t, mut tried, mut halfway) = (vec![], Thinker::default(), 0, 0);
    let mut rng = Rng::new(7);
    let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
    while !s.is_over() {
        plans(&s, &mut list);
        if list.len() > 20 && tried < 12 {
            tried += 1;
            let mut m = Memory::new(&big, &s, set, true);
            let left = std::cell::Cell::new(3000);
            m.read(&big, || left.replace(left.get() - 1) > 0);
            let (before, mut first) = (m.size(), vec![]);
            assert!(before > 1000);
            let room = 50_000;
            let (all, _) = m.advise(&big, &s, About::Best, time, room, &stop, |a| {
                if first.is_empty() {
                    first = a.to_vec();
                }
            });
            assert_eq!(all.len(), 16);
            assert!(first.iter().map(|a| a.lines).sum::<f32>() >= before as f32 - 1.0);
            assert!(all.iter().all(|a| list.iter().any(|p| p.after == a.plan.after)));
            assert!(m.size() > before);
            let lines: f32 = all.iter().map(|a| a.lines).sum();
            assert_eq!(lines as usize, m.size() - 1);
            // Any move can be asked about, also one the network never looks at.
            let k = rng.below(list.len());
            let asked = &list[k].moves()[..1];
            let (some, _) = m.advise(&big, &s, About::Doing(asked), time, room, &stop, |_| ());
            assert!(is_about(some[0].plan.moves(), asked), "{asked:?}");
            assert!(some[0].exact || some[0].lines > 0.0);
            let others = some.iter().filter(|a| !is_about(a.plan.moves(), asked)).count();
            assert!((1..=3).contains(&others) && some.len() <= 9);
            // So can one that was played: that one and the best are read equally far.
            let about = About::Played(&list[k]);
            let (some, _) = m.advise(&big, &s, about, time, room, &stop, |_| ());
            let own = some.iter().filter(|a| a.plan.after == list[k].after).count();
            assert!(own == 1 && some.len() >= 16);
            // Forgetting keeps what was found out, and reading can go on.
            let (was, size) = (m.verdicts(), m.size());
            m.make_room(size / 2, &[0, 1]);
            assert!(m.size() < size);
            for (a, b) in was.iter().zip(m.verdicts()) {
                assert!(a.visits == b.visits && a.value == b.value);
            }
            let (left, size) = (std::cell::Cell::new(500), m.size());
            m.read(&big, || left.replace(left.get() - 1) > 0);
            assert!(m.size() > size);
            // The game goes on with all that was read about a move that was kept. Only
            // about those that were not, nothing may be left.
            let mut kept = Memory::new(&big, &s, set, true);
            std::mem::swap(&mut kept, &mut m);
            kept.follow(&big, &list[was[0].plan].after, false);
            assert!(kept.size() as f32 >= was[0].visits - 1.0 && kept.size() > 1);

            // After the first of several moves only what fits is compared.
            let part = list.iter().find(|p| p.moves().len() > 1);
            let Some(part) = part else { continue };
            let mut then = s;
            then.apply(part.moves()[0]);
            if then.to_move() == s.to_move() {
                let mut fits = vec![];
                plans(&then, &mut fits);
                let (some, _) = m.advise(&big, &then, About::Best, time, room, &stop, |_| ());
                assert!(!some.is_empty());
                assert!(some.iter().all(|a| fits.iter().any(|p| p.after == a.plan.after)));
                halfway += 1;
            }
        }
        s = t.choose(&Bot::Greedy, &s, &mut rng).after;
    }
    assert!(tried == 12 && halfway > 3, "{tried} {halfway}");
}

/// Without a time limit advice goes on until its room is full, and never takes more
/// than that. What was read about the best ones and the one that was played is kept.
#[test]
fn advice_ends_when_its_room_is_full() {
    let big = Big::new(Some(Arc::new(Net::new(&mut Rng::new(2)))), |_, size| Ok(vec![0; size]));
    let set = Settings { width: 4, ..Settings::default() };
    let stop = std::sync::atomic::AtomicBool::new(false);
    let (mut list, mut t, mut tried) = (vec![], Thinker::default(), 0);
    let mut rng = Rng::new(7);
    let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
    while tried < 3 {
        plans(&s, &mut list);
        if list.len() > 20 && s.round > tried {
            tried += 1;
            let (room, played) = (6000, &list[0]);
            let mut m = Memory::new(&big, &s, set, true);
            let (some, end) = m.advise(&big, &s, About::Played(played), None, room, &stop, |_| ());
            // A group of lines that had begun is still added.
            assert!(end == End::Full && m.size() < room + 200, "{end:?} {}", m.size());
            let own = some.iter().position(|a| a.plan.after == played.after).unwrap();
            let least = some[own].lines.min(some[0].lines);
            assert!(least > room as f32 / 20.0, "{least}");
            for best in [&some[0], &some[own]] {
                let mut kept = Memory::new(&big, &s, set, true);
                std::mem::swap(&mut kept, &mut m);
                let size = kept.size();
                kept.follow(&big, &best.plan.after, false);
                assert!(kept.size() > 1 && kept.size() < size);
                m = Memory::new(&big, &s, set, true);
                m.advise(&big, &s, About::Played(played), None, room, &stop, |_| ());
            }
        }
        s = t.choose(&Bot::Greedy, &s, &mut rng).after;
    }
    // That room is 2 GB, and a position takes at least a `State` for every option.
    for width in [1, 4, 12] {
        let most = positions_kept(&Settings { width, ..set });
        assert!(most * width * std::mem::size_of::<State>() < MEMORY && most > 100_000);
    }
}

/// Answers come seen from the asking seat and are turned back.
#[test]
fn seats_are_turned_back() {
    let net = Arc::new(Net::new(&mut Rng::new(2)));
    let numbers = |size| (0..size / 4).flat_map(|k| ((k % 4) as f32).to_le_bytes()).collect();
    let big = Big::new(Some(net), move |_, size| Ok(numbers(size)));
    let mut rng = Rng::new(1);
    let s = State::new(&config(random_factions(&mut rng)), &mut rng);
    // And nobody gets anything after the end of the game.
    let end = play_out(s, [&Bot::Greedy; 4], &mut rng, &mut Thinker::default());
    let out = big.further(&[(&s, 0), (&end, 1), (&s, 3)]);
    assert_eq!(out, [[0.0, 1.0, 2.0, 3.0], [0.0; 4], [1.0, 2.0, 3.0, 0.0]]);
    assert_eq!(Mind::Big(&big).predict(&end, 2), [0.0; 3]);
}

/// With `strong` a point for the leader weighs more than one for the last, at a
/// glance, when reading ahead and at the end of the game. What is shown stays the lead.
#[test]
fn the_leader_counts_more() {
    use hexterra::ai::taste::Taste;
    let net = Arc::new(Net::new(&mut Rng::new(2)));
    // Seen from a seat, the ones after it still get 30, 20 and 0 points.
    let numbers = |size| -> Vec<u8> {
        (0..size / 4).flat_map(|k| [10f32, 30.0, 20.0, 0.0][k % 4].to_le_bytes()).collect()
    };
    let big = Arc::new(Big::new(Some(net), move |_, size| Ok(numbers(size))));
    let mut rng = Rng::new(1);
    let s = State::new(&config(random_factions(&mut rng)), &mut rng);
    let end = play_out(s, [&Bot::Greedy; 4], &mut rng, &mut Thinker::default());
    let usual = Settings::default();
    let strong = Settings { strong: 20.0, ..usual };
    let taste = Taste { strong: 20.0, ..Taste::default() };
    for seat in 0..4 {
        let old = Mind::Big(&big).values(&[s, end], seat, &usual);
        let new = Mind::Big(&big).values(&[s, end], seat, &strong);
        for (k, (x, further)) in [(s, [10.0, 30.0, 20.0, 0.0]), (end, [0.0; 4])].iter().enumerate()
        {
            let further = std::array::from_fn(|q| further[(q + 4 - seat) % 4]);
            assert_eq!(old[k].worth, old[k].lead);
            assert_eq!((new[k].lead, new[k].own), (old[k].lead, old[k].own));
            assert!((new[k].worth - taste.worth(x, seat, further, 0.0)).abs() < 1e-3);
            assert!(new[k].worth < new[k].lead);
        }
    }
    let bot = |strong| Bot::Big(big.clone(), Budget::Nodes(30), usual).against_strong(strong);
    let think = |bot: &Bot| {
        let Bot::Big(big, budget, set) = bot else { unreachable!() };
        pick(&study_as(Mind::Big(big), &s, *budget, *set)).value
    };
    let (old, new) = (think(&bot(0.0)), think(&bot(20.0)));
    assert!((old.worth - old.lead).abs() < 1e-3);
    assert!(new.worth < new.lead - 1.0);
    assert!(Bot::parse("nets/run3/stopped.net,strong=20").is_err());
}

/// The network hears once what another map looks like, before the first
/// question about it, and every question says which map it is about.
#[test]
fn other_maps_are_announced() {
    use std::sync::Mutex;
    let heard = Arc::new(Mutex::new(vec![]));
    let log = heard.clone();
    let big = Big::new(None, move |question, size| {
        let word = |at: usize| u32::from_le_bytes(question[at..at + 4].try_into().unwrap());
        let (map, n) = (word(0) >> 26 & 15, (word(0) & 0x3ff_ffff) as usize);
        log.lock().unwrap().push((map, n, word(0) & LOOK != 0));
        if n == 0 {
            assert_eq!(size, 4);
            assert_eq!(&question[8..], layout(map).as_bytes());
            assert_eq!(word(4) as usize, layout(map).len());
        } else if word(0) & LOOK == 0 {
            assert_eq!(question.len(), 4 + n * input_on(map));
        } else {
            assert_eq!(question.len(), 4 + n * (input_on(map) + 4) + size / 4 * OPTION);
        }
        Ok(vec![0; size])
    });
    let mut rng = Rng::new(3);
    let mut list = vec![];
    for map in [0, 4, 4, 1, 0] {
        let s = State::new(&Config { map, ..config(random_factions(&mut rng)) }, &mut rng);
        big.further(&[(&s, 0), (&s, 1)]);
        plans(&s, &mut list);
        big.look(&[(&s, &list)], 1);
    }
    let ask = |map| [(map, 2, false), (map, 1, true)];
    let new = |map| [[(map, 0, false)].to_vec(), ask(map).to_vec()].concat();
    let want = [ask(0).to_vec(), new(4), ask(4).to_vec(), new(1), ask(0).to_vec()].concat();
    assert_eq!(*heard.lock().unwrap(), want);
}

/// Without a helper the network's look at all options decides which ones it
/// judges: at the start, when reading ahead, and in advice.
#[test]
fn own_shortlists_decide() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (looks, judged) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (a, b) = (looks.clone(), judged.clone());
    // Likes the last option best, the one before it next, and so on.
    let big = Big::new(None, move |question, size| {
        let word = |at: usize| u32::from_le_bytes(question[at..at + 4].try_into().unwrap());
        if word(0) & LOOK == 0 {
            b.fetch_add(size / 16, Ordering::Relaxed);
            return Ok(vec![0; size]);
        }
        let n = (word(0) - LOOK) as usize;
        a.fetch_add(n, Ordering::Relaxed);
        let counts = (0..n).map(|k| word(4 + n * INPUT + 4 * k));
        assert_eq!(counts.clone().sum::<u32>() as usize * 4, size);
        assert_eq!(question.len(), 4 + n * (INPUT + 4) + size / 4 * OPTION);
        Ok(counts.flat_map(|m| (0..m).flat_map(|k| (k as f32).to_le_bytes())).collect())
    });
    let set = Settings { width: 2, ..Settings::default() };
    let mut rng = Rng::new(4);
    let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
    let (mut t, mut list, mut tried) = (Thinker::default(), vec![], 0);
    while !s.is_over() {
        plans(&s, &mut list);
        let n = list.len();
        let mut got: Vec<usize> =
            study_as(Mind::Big(&big), &s, Budget::Nodes(0), set).iter().map(|v| v.plan).collect();
        got.sort();
        assert_eq!(got, (n - n.min(4)..n).collect::<Vec<_>>());
        if n > 20 && tried < 5 {
            let before = [looks.load(Ordering::Relaxed), judged.load(Ordering::Relaxed)];
            study_as(Mind::Big(&big), &s, Budget::Nodes(50), set);
            assert!(looks.load(Ordering::Relaxed) - before[0] <= 51);
            assert!(judged.load(Ordering::Relaxed) - before[1] <= 4 + 50 * 2);
            assert_eq!(Mind::Big(&big).shortlist(&s, &list, 3), [n - 1, n - 2, n - 3]);
            let stop = std::sync::atomic::AtomicBool::new(false);
            let time = Some(std::time::Duration::from_millis(50));
            let (advice, _) = advise(Mind::Big(&big), &s, None, time, 1, set, &stop, |_| ());
            assert_eq!(advice.len(), n);
            assert!(advice[12..].iter().all(|a| a.lines == 0.0));
            tried += 1;
        }
        s = t.choose(&Bot::Greedy, &s, &mut rng).after;
    }
    assert_eq!(tried, 5);
}

/// Two equal networks draw a match exactly: every setup is played both ways.
#[test]
fn duels_are_fair() {
    let helper = Arc::new(Net::new(&mut Rng::new(1)));
    let rival = Bot::Greedy;
    let (duel, top, look) = (true, 0, [0; 2]);
    let o = Contest {
        helper,
        duel,
        top,
        look,
        rival,
        boards: false,
        setups: 4,
        seed: 5,
        threads: 2,
        tables: 7,
    };
    // Also if both make their own shortlists, or play what comes first.
    for look in [[0; 2], [4; 2], [1; 2]] {
        let o = Contest { look, helper: o.helper.clone(), rival: Bot::Greedy, ..o };
        let (r, areas) = contest(&o, &mut Zeros(0), &mut Zeros(0)).unwrap();
        assert!((r.wins - 0.5).abs() < 1e-9 && (areas[0] - areas[1]).abs() < 1e-9);
    }
}

/// Self-play saves whole positions, and ends when nobody answers any more.
#[test]
fn solo_games_are_saved() {
    assert_eq!(solo_games(0.0, 1, 0, false, false), 0);
    let n = solo_games(0.5, 1, 0, false, false);
    assert!(n > 2, "{n}");
    // Most moves after one look, and with others.
    let n = solo_games(0.5, 6, 2, false, false);
    assert!(n > 2, "{n}");
    // One that plays, one that judges and guests. The last position judged in
    // a game has only the result, now and then in round 4 or 5 as well.
    let n = solo_games(0.0, 10, 2, true, false);
    assert!(n < 20, "{n}");
}

/// The same with extra tiles, landscapes and both turn orders mixed.
#[test]
fn mixed_games_are_saved() {
    solo_games(0.0, 5, 0, false, true);
}

/// Plays some and returns how many saved positions began a game again.
fn solo_games(again: f32, sparse: usize, rivals: usize, guests: bool, mix: bool) -> usize {
    /// Stops after so many bytes.
    struct Some(Zeros, usize);
    impl Read for Some {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            if self.0 .0 > self.1 {
                Ok(0)
            } else {
                self.0.read(b)
            }
        }
    }
    let dir = std::env::temp_dir()
        .join(format!("hexterra-solo-{}-{again}-{sparse}-{mix}", std::process::id()));
    let o = Solo {
        helper: Arc::new(Net::new(&mut Rng::new(1))),
        top: 4,
        extra: 2,
        look_from: std::time::Duration::from_millis(300),
        look: 3,
        sparse,
        rivals,
        guests: guests.then(|| vec![Arc::new(Net::new(&mut Rng::new(2)))]),
        human: None,
        how: Practice {
            area: 1.0,
            keep: 3,
            openings: 0.5,
            again,
            mix,
            tries: 0.5,
            trace: 0.96,
            maps: None,
            lessons: false,
            ..Practice::default()
        },
        fade: [std::time::Duration::from_secs(0), std::time::Duration::from_secs(60)],
        chunk: 200,
        seed: 1,
        threads: 2,
        tables: 20,
    };
    let mut again = 0;
    // How many games begin again in this differs from run to run, as it depends on the
    // clock what is asked: with half of it sometimes only 2.
    let bytes = if o.how.again > 0.0 { 3_000_000 } else { 1_500_000 };
    let e = solo(&o, &dir, "solo", &mut Zeros(0), &mut Some(Zeros(0), bytes)).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::UnexpectedEof);
    let files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path()).collect();
    for (kind, size) in [("pos", RECORD), ("look", DECISION)] {
        let mut some = files.iter().filter(|f| f.extension().is_some_and(|e| e == kind)).peekable();
        assert!(some.peek().is_some(), "{kind}");
        for f in some {
            let x = std::fs::read(f).unwrap();
            assert!(x.len() >= 200 * size && x.len() % size == 0);
            // Where a game started again only the real result counts, so late in
            // the game such records give it away.
            again += x
                .chunks(size)
                .filter(|_| kind == "pos")
                .filter(|d| {
                    let word =
                        |k: usize| i16::from_le_bytes([d[INPUT + 1 + 2 * k], d[INPUT + 2 + 2 * k]]);
                    let round = d[INPUT - towns_with(LANDS) - NEWS - 8 - 88..]
                        .iter()
                        .position(|&b| b == 1)
                        .unwrap();
                    (4..6).contains(&round) && (0..2).all(|k| word(k) == word(8 + k))
                })
                .count();
            for d in x.chunks(size).filter(|_| kind == "look") {
                let n = d[INPUT + 1] as usize;
                // Five, or six with the small network, and a stronghold.
                // With the new things up to three more.
                assert!((2..=if mix { 10 } else { 7 }).contains(&n));
                for (k, v) in d[INPUT + 2 + MOST * OPTION..].chunks(2).enumerate() {
                    assert_eq!(i16::from_le_bytes([v[0], v[1]]) == i16::MIN, k >= n);
                }
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
    again
}

/// Games in which a small network plays and a big one says what it thinks of
/// some positions, now and after the best move. This one expects nothing.
#[test]
fn lessons_are_saved() {
    let dir = std::env::temp_dir().join(format!("hexterra-lessons-{}", std::process::id()));
    let how = Practice {
        mix: true,
        tries: 0.3,
        openings: 0.5,
        lessons: true,
        starts: 0.5,
        ..Practice::default()
    };
    let o = Solo {
        helper: Arc::new(Net::new(&mut Rng::new(1))),
        top: 4,
        extra: 2,
        look_from: std::time::Duration::ZERO,
        look: 3,
        sparse: 6,
        rivals: 1,
        guests: Some(vec![]),
        human: None,
        how,
        fade: [std::time::Duration::ZERO; 2],
        chunk: 200,
        seed: 1,
        threads: 2,
        tables: 20,
    };
    /// Stops after so many questions' worth of zeros.
    struct Few(Zeros);
    impl Read for Few {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            if self.0 .0 > 3_000_000 {
                Ok(0)
            } else {
                self.0.read(b)
            }
        }
    }
    solo(&o, &dir, "solo", &mut std::io::sink(), &mut Few(Zeros(0))).unwrap_err();
    let (mut n, mut well, mut judged, mut scored) = (0, 0, 0, 0);
    for f in std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path()) {
        assert!(f.extension().is_none_or(|e| e != "pos"));
        if f.extension().is_none_or(|e| e != "les") {
            continue;
        }
        let x = std::fs::read(f).unwrap();
        assert!(x.len() % (RECORD + 20) == 0);
        for d in x.chunks(RECORD + 20) {
            let word = |k: usize| i16::from_le_bytes([d[INPUT + 1 + 2 * k], d[INPUT + 2 + 2 * k]]);
            // The real result is the target, and nothing was expected.
            assert_eq!([word(0), word(1)], [word(8), word(9)]);
            assert_eq!([word(6), word(7)], [0, 0]);
            assert!((22..27).all(|k| word(k) == 0));
            // One move later there are the points of that move.
            assert!((27..31).all(|k| word(k) % 64 == 0), "whole points");
            scored += (27..31).any(|k| word(k) != 0) as usize;
            n += 1;
            well += (d[INPUT] & 4 != 0) as usize;
            judged += (d[INPUT] & 1) as usize;
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
    assert!(n > 1000 && well > n / 4 && well < n && judged < n / 5, "{n} {well} {judged}");
    assert!(scored > n / 20, "{scored} of {n}");
}

/// Positions judged by the big network can be learned from by a small one.
#[test]
fn judgements_can_be_copied() {
    let path = std::env::temp_dir().join(format!("hexterra-label-{}", std::process::id()));
    let players = vec![Arc::new(Net::new(&mut Rng::new(1))), Arc::new(Net::new(&mut Rng::new(2)))];
    let o = Label { players, positions: 4000, threads: 3, seed: 1, tables: 20 };
    let n = label(&o, &path, &mut Zeros(0), &mut Zeros(0)).unwrap();
    let data = hexterra::ai::dataset::Dataset::load(&path).unwrap();
    assert!(n >= 4000 && data.learn.len() + data.judge.len() == n);
    let mut f = Features::default();
    let mut played = 0;
    for &at in data.learn.iter().chain(&data.judge) {
        assert_eq!(data.read(at, &mut f), [0.0; 3]);
        played += data.played(at) as usize;
    }
    assert!(played * 10 > n * 4 && played * 10 < n * 8, "{played} of {n}");
    std::fs::remove_file(path).unwrap();
}

/// Both kinds of games give decisions and positions with what was answered.
#[test]
fn imitating_asks_about_many_games() {
    struct Some(Zeros, usize);
    impl Read for Some {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            if self.0 .0 > self.1 {
                Ok(0)
            } else {
                self.0.read(b)
            }
        }
    }
    for full in [false, true] {
        let base =
            std::env::temp_dir().join(format!("hexterra-imitate-{full}-{}", std::process::id()));
        let dirs = [base.join("helped"), base.join("own")];
        let o = Imitate {
            helpers: vec![Arc::new(Net::new(&mut Rng::new(1)))],
            helped: 30,
            own: 30,
            own_from: std::time::Duration::ZERO,
            every: [10, 3],
            full,
            openings: 0.3,
            chunk: 100,
            seed: 1,
            threads: 2,
        };
        let e = imitate(
            &o,
            [&dirs[0], &dirs[1]],
            "copy",
            &mut Zeros(0),
            &mut Some(Zeros(0), 2_000_000),
        );
        assert_eq!(e.unwrap_err().kind(), std::io::ErrorKind::UnexpectedEof);
        // The points so far only count in positions after the options.
        let mut points = 0;
        for dir in dirs {
            let files: Vec<_> =
                std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path()).collect();
            for (kind, size) in [("pos", RECORD), ("look", DECISION)] {
                let mut n = 0;
                for f in files.iter().filter(|f| f.extension().is_some_and(|e| e == kind)) {
                    let x = std::fs::read(f).unwrap();
                    assert_eq!(x.len() % size, 0);
                    n += x.len() / size;
                    for d in x.chunks(size).filter(|_| kind == "look") {
                        let n = d[INPUT + 1] as usize;
                        assert!((2..=MOST).contains(&n));
                        let worth = &d[DECISION - 2 * MOST..][..2 * n];
                        points += worth.iter().any(|&b| b != 0) as usize;
                    }
                }
                assert!(n >= 100, "{dir:?} {kind} {n}");
            }
        }
        assert_eq!(points > 0, full);
        std::fs::remove_dir_all(base).unwrap();
    }
}
