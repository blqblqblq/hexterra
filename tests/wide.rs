//! Positions of one size for all maps, and games on random boards. A file of
//! its own, because both are settings of the whole program.
use hexterra::ai::arena::{config, random_factions};
use hexterra::ai::big::*;
use hexterra::ai::net::Net;
use hexterra::ai::plan::plans;
use hexterra::board::*;
use hexterra::builder::random_map;
use hexterra::*;
use std::collections::HashSet;
use std::io::Read;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

struct Zeros(usize);
impl Read for Zeros {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        self.0 = self.0.saturating_sub(b.len());
        b.fill(0);
        Ok(if self.0 == 0 { 0 } else { b.len() })
    }
}

#[test]
fn games_on_all_maps() {
    let mut rng = Rng::new(4);
    let dir = std::env::temp_dir().join(format!("hexterra-wide-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Boards come back from a file as they were.
    let built: Vec<Map> = (0..20).map(|_| random_map(&mut rng)).collect();
    let bytes: Vec<u8> = built.iter().flat_map(board_bytes).collect();
    std::fs::write(dir.join("boards"), bytes).unwrap();
    assert_eq!(load_boards(&dir.join("boards")).unwrap(), 20);
    assert!(load_boards(&dir.join("boards")).is_err());
    for (k, a) in built.iter().enumerate() {
        let b = map_of(5 + k as u32);
        assert_eq!((a.top, a.river, a.land, a.start), (b.top, b.river, b.land, b.start));
        assert_eq!((a.links(), b.number), (b.links(), 5 + k as u32));
    }

    // The same as for one map, but filled up.
    let mut list = vec![];
    for map in 0..25 {
        let mut s = State::new(&Config { map, ..config(random_factions(&mut rng)) }, &mut rng);
        while !s.is_over() {
            let seat = rng.below(4);
            WIDE.store(false, Ordering::Relaxed);
            let mut a = vec![1; input_on(map)];
            encode(&s, seat, &mut a);
            WIDE.store(true, Ordering::Relaxed);
            let mut b = vec![1; input_on(map)];
            encode(&s, seat, &mut b);
            let n = s.map().land.count_ones() as usize;
            for plane in 0..3 {
                let (x, y) = b[plane * SLOTS..][..SLOTS].split_at(n);
                assert_eq!(x, &a[plane * n..][..n]);
                assert!(y.iter().all(|&y| y == if plane == 0 { 32 } else { 0 }));
            }
            let end = b.len() - 4;
            let (towns, narrow) = (end - towns_with(SLOTS), a.len() - towns_with(n));
            assert_eq!(b[3 * SLOTS..towns + n], a[3 * n..narrow + n]);
            assert!(b[towns + n..towns + SLOTS].iter().all(|&y| y == 0));
            assert_eq!(b[towns + SLOTS..end], a[narrow + n..]);
            assert_eq!(b[end..], map.to_le_bytes());
            plans(&s, &mut list);
            s = list[rng.below(list.len())].after;
        }
    }

    // Practice is on every map; ten of the boards are only for judging.
    let how = Practice { mix: true, maps: Some(0.5), ..Practice::default() };
    let o = Solo {
        helper: Arc::new(Net::new(&mut Rng::new(1))),
        top: 4,
        extra: 2,
        look_from: Duration::ZERO,
        look: 3,
        sparse: 10,
        rivals: 0,
        guests: None,
        human: None,
        how,
        fade: [Duration::ZERO, Duration::from_secs(60)],
        chunk: 200,
        seed: 1,
        threads: 2,
        tables: 200,
    };
    solo(&o, &dir, "solo", &mut std::io::sink(), &mut Zeros(8_000_000)).unwrap_err();
    let input = input_on(0);
    let (mut learned, mut judged) = (HashSet::new(), HashSet::new());
    for f in std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path()) {
        let size = match f.extension().and_then(|e| e.to_str()) {
            Some("pos") => RECORD - INPUT + input,
            Some("look") => DECISION - INPUT + input,
            _ => continue,
        };
        let x = std::fs::read(f).unwrap();
        assert!(x.len() % size == 0);
        for r in x.chunks(size) {
            let map = u32::from_le_bytes(r[input - 4..input].try_into().unwrap());
            if r[input] & 1 == 1 { &mut judged } else { &mut learned }.insert(map);
            let n = map_of(map).land.count_ones() as usize;
            assert!(r[n..SLOTS].iter().all(|&g| g == 32));
        }
    }
    assert!(
        (0..15).all(|m| learned.contains(&m)) && learned.iter().all(|&m| m < 15),
        "{learned:?}"
    );
    assert!(judged.iter().any(|&m| m >= 15), "{judged:?}");
    std::fs::remove_dir_all(dir).unwrap();
}
