use hexterra::board::*;
use hexterra::{builder, Rng};

/// Neighbours worked out from plain coordinates, as a check on the shifts.
fn slow_neighbours(h: u8) -> Mask {
    // Doubled x coordinate: odd rows are shifted right by half a hex.
    let pos = |h: u8| {
        let (r, c) = row_col(h);
        (r as i32, 2 * c as i32 + (r % 2) as i32)
    };
    let (r, x) = pos(h);
    (0..HEXES as u8)
        .filter(|&k| {
            let (r2, x2) = pos(k);
            (r == r2 && (x - x2).abs() == 2) || ((r - r2).abs() == 1 && (x - x2).abs() == 1)
        })
        .fold(0, |m, k| m | 1 << k)
}

#[test]
fn shifts_match_coordinates() {
    for h in 0..HEXES as u8 {
        assert_eq!(ADJ[h as usize], slow_neighbours(h), "{h}");
    }
    // A set's neighbours are the union of its members' neighbours.
    let m = &MAPS[0];
    for m in [m.land, m.river, m.start[0], m.start[3], ALL] {
        assert_eq!(dilate(m), Bits(m).fold(0, |a, h| a | slow_neighbours(h)));
    }
}

#[test]
fn maps_have_what_the_site_says() {
    // Land hexes, and bridges as terra.snellman.net lists them.
    for (key, land, bridges) in [
        ("original", 77, 29),
        ("fire-ice-1", 77, 33),
        ("fire-ice-2", 77, 29),
        ("loon-lakes", 77, 22),
        ("fjords", 80, 33),
    ] {
        let m = &MAPS[find_map(key).unwrap() as usize];
        assert_eq!((m.land.count_ones(), m.bridges().len()), (land, bridges), "{key}");
        assert!(m.start.iter().all(|c| (11..=12).contains(&c.count_ones())));
        assert_eq!(m.start.iter().map(|c| c.count_ones()).sum::<u32>(), land);
        assert_eq!(m.start.iter().fold(0, |a, c| a | c), m.land);
        assert_eq!(m.land & m.river, 0);
        // Nine whole rows, named from A on.
        let rows = m.top..m.top + MAP_ROWS;
        let all = rows.clone().map(|r| ((1 << row_len(r)) - 1) << row_start(r));
        assert_eq!(all.fold(0, |a: Mask, r| a | r), m.land | m.river);
        // Counting only land, or for the river only river.
        for (kind, mark) in [(m.land, ""), (m.river, "R~")] {
            for r in rows.clone() {
                let here = (0..row_len(r)).map(|c| hex_at(r, c)).filter(|&h| kind >> h & 1 == 1);
                for (k, h) in here.enumerate() {
                    let row = (b'A' + (r - m.top) as u8) as char;
                    let name = format!("{mark}{row}{}", k + 1);
                    assert_eq!((m.hex_name(h), m.hex_named(&name)), (name.clone(), Some(h)));
                }
            }
        }
        for wrong in ["", "A", "A0", "A14", "J1", "a1", "R~", "R~A14", "3"] {
            assert_eq!(m.hex_named(wrong), None, "{wrong}");
        }
    }
    assert_eq!(find_map("nowhere"), None);
}

#[test]
fn bridges_span_river_only() {
    for m in &MAPS {
        for &(u, v) in m.bridges() {
            assert!(u < v && m.land >> u & m.land >> v & 1 == 1);
            assert_eq!(ADJ[u as usize] >> v & 1, 0);
            let common = ADJ[u as usize] & ADJ[v as usize];
            assert!(common & m.river != 0 && common & m.land == 0);
        }
    }
}

#[test]
fn wheel_is_a_circle_of_seven() {
    assert_eq!(wheel_distance(YELLOW, RED), 1);
    assert_eq!(wheel_distance(YELLOW, BLUE), 3);
    assert_eq!(wheel_distance(BROWN, RED), 2);
    assert_eq!(wheel_distance(GREEN, GREEN), 0);
}

#[test]
fn real_boards_follow_the_rules() {
    for m in &MAPS {
        assert_eq!(builder::flaw(m), None, "{}", m.name);
    }
}

/// Random boards follow the same rules, one in four has lakes, and no two are
/// the same.
#[test]
fn random_boards_follow_the_rules() {
    let (mut rng, mut lakes, mut seen) = (Rng::new(4), 0, std::collections::HashSet::new());
    for _ in 0..400 {
        let m = builder::random_map(&mut rng);
        assert_eq!(builder::flaw(&m), None);
        lakes += builder::has_lakes(m.river) as u32;
        assert!(seen.insert((m.river, m.start)));
    }
    assert!((70..130).contains(&lakes), "{lakes}");
}
