use hexterra::ai::arena::{compete, config, play_out, random_factions};
use hexterra::ai::big::*;
use hexterra::ai::bot::*;
use hexterra::ai::features::*;
use hexterra::ai::net::*;
use hexterra::ai::plan::plans;
use hexterra::ai::search::*;
use hexterra::ai::train::Play;
use hexterra::board::*;
use hexterra::*;
use std::io::{Read, Write};
use std::sync::Arc;

/// Every building, bridge and colour can be read back from the inputs.
#[test]
fn inputs_show_the_board() {
    let land: Vec<u8> = Bits(LAND).collect();
    let (mut x, mut list, mut bridges, mut towns) = (vec![0u8; INPUT], vec![], 0, 0);
    let (mut wider, mut ranks) = (0, 0);
    let mut f = Features::default();
    for seed in 0..40 {
        let mut rng = Rng::new(seed);
        let mut s = State::new(&config(random_factions(&mut rng)), &mut rng);
        let mut t = Thinker::default();
        while !s.is_over() {
            let seat = rng.below(4);
            encode(&s, seat, &mut x);
            let dense = &x[3 * LANDS + 4..];
            for k in 0..4 {
                let p = &s.players()[(seat + k) % 4];
                assert_eq!(x[3 * LANDS + k], p.def().color);
                let mine = |i: usize| x[i] >> 3 == k as u8;
                let kinds = [0, p.dwellings(), p.trading, p.temples];
                for (i, &h) in land.iter().enumerate() {
                    let kind = x[LANDS + i] & 7;
                    assert_eq!(mine(i), p.all >> h & 1 == 1);
                    if mine(i) {
                        let town = x[LANDS + i] >> 3 & 1;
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
                    let (u, v) = BRIDGES[b as usize];
                    ends |= 1u128 << u | 1 << v;
                    bridges += 1;
                }
                for (i, &h) in land.iter().enumerate() {
                    assert_eq!((x[LANDS + i] >> (4 + k) & 1) as u128, ends >> h & 1);
                }
                assert_eq!(dense[k * PER_PLAYER + 14] as i16, p.vp.clamp(0, 255));
                assert_eq!(dense[k * PER_PLAYER + 16], p.workers);
                // Who passed, and in which order.
                let rank = s.passed_after((seat + k) % 4).map_or(0, |n| n as u8 + 2);
                assert_eq!(dense[k * PER_PLAYER + 58], if p.passed { rank } else { 0 });
                ranks |= 1 << rank;
                // The largest area with one more building, by trying them all.
                let near = (0..HEXES).filter(|&h| {
                    x[2 * LANDS..3 * LANDS]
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

#[test]
fn games_give_records() {
    let mut rng = Rng::new(3);
    let net = Arc::new(Net::new(&mut rng));
    for search in [0, 30] {
        let play = Play { every: 20, ..Play::new(search) };
        let (mut out, mut t) = (vec![], Thinker::default());
        let how = Practice { area: 0.0, keep: 1, openings: 0.0, again: 0.0 };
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
        let how = Practice { area: 0.0, keep: 1, openings, again: 0.0 };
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
                let round = x[INPUT - 8 - 88..].iter().position(|&b| b == 1).unwrap();
                round > 3 || [word(0), word(1)] == [word(8), word(9)]
            }) as u32;
        }
        (games, real)
    };
    assert_eq!(early(0.0), (0, 0));
    // Players who pick their own factions, in a quarter of the games, are free.
    let (n, real) = early(1.0);
    assert!(n > 15 && (35..56).contains(&real), "{n} {real}");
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
    let o = Contest { helper, duel, top, look, rival, setups: 6, seed: 9, threads: 2, tables: 10 };
    let mut zeros = Zeros(0);
    let (a, areas) = contest(&o, &mut Zeros(0), &mut zeros).unwrap();
    assert!(areas.iter().all(|&x| x > 1.0 && x < 18.0));
    let b = compete(&Bot::Net(net, Default::default()), &Bot::Greedy, 6, 9, 2);
    // Making its own shortlist in one look changes nothing if all fit on it.
    let (own, _) = contest(&Contest { look: [1000, 0], ..o }, &mut Zeros(0), &mut Zeros(0)).unwrap();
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
    let wide = Settings { width: 1000, temperature: 1e6, explore: 40.0, win: 0.0, area: 0.0 };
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
            let time = std::time::Duration::from_millis(50);
            let advice = advise(Mind::Big(&big), &s, time, 1, set, &stop, |_| ());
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
    let o = Contest { helper, duel, top, look, rival, setups: 4, seed: 5, threads: 2, tables: 7 };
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
    assert_eq!(solo_games(0.0, 1, 0), 0);
    let n = solo_games(0.5, 1, 0);
    assert!(n > 2, "{n}");
    // Most moves after one look, and with others.
    let n = solo_games(0.5, 6, 2);
    assert!(n > 2, "{n}");
}

/// Plays some and returns how many saved positions began a game again.
fn solo_games(again: f32, sparse: usize, rivals: usize) -> usize {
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
    let dir = std::env::temp_dir().join(format!("hexterra-solo-{}-{again}-{sparse}", std::process::id()));
    let o = Solo {
        helper: Arc::new(Net::new(&mut Rng::new(1))),
        top: 4,
        extra: 2,
        look_from: std::time::Duration::from_millis(300),
        look: 3,
        sparse,
        rivals,
        how: Practice { area: 1.0, keep: 3, openings: 0.5, again },
        fade: [std::time::Duration::from_secs(0), std::time::Duration::from_secs(60)],
        chunk: 200,
        seed: 1,
        threads: 2,
        tables: 20,
    };
    let mut again = 0;
    let e = solo(&o, &dir, "solo", &mut Zeros(0), &mut Some(Zeros(0), 1_500_000)).unwrap_err();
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
                    let round = d[INPUT - 8 - 88..].iter().position(|&b| b == 1).unwrap();
                    (4..6).contains(&round) && (0..2).all(|k| word(k) == word(8 + k))
                })
                .count();
            for d in x.chunks(size).filter(|_| kind == "look") {
                let n = d[INPUT + 1] as usize;
                // Five, or six with the small network, and a stronghold.
                assert!((2..=7).contains(&n));
                for (k, v) in d[INPUT + 2 + MOST * OPTION..].chunks(2).enumerate() {
                    assert_eq!(i16::from_le_bytes([v[0], v[1]]) == i16::MIN, k >= n);
                }
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
    again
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
