use hexterra::board::*;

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
        assert_eq!(ADJ[h as usize], slow_neighbours(h), "{}", hex_name(h));
    }
    // A set's neighbours are the union of its members' neighbours.
    for m in [LAND, RIVER, START_LAND[0], START_LAND[3], ALL] {
        assert_eq!(dilate(m), Bits(m).fold(0, |a, h| a | slow_neighbours(h)));
    }
}

#[test]
fn board_has_eleven_hexes_per_colour() {
    assert!(START_LAND.iter().all(|m| m.count_ones() == 11));
    assert_eq!(START_LAND.iter().fold(0, |a, m| a | m), LAND);
    assert_eq!(RIVER.count_ones(), 36);
}

#[test]
fn bridges_span_river_only() {
    assert!(!BRIDGES.is_empty());
    for &(u, v) in &BRIDGES {
        assert!(u < v && LAND >> u & LAND >> v & 1 == 1);
        assert_eq!(ADJ[u as usize] >> v & 1, 0);
        let common = ADJ[u as usize] & ADJ[v as usize];
        assert!(common != 0 && common & LAND == 0);
    }
}

#[test]
fn wheel_is_a_circle_of_seven() {
    assert_eq!(wheel_distance(YELLOW, RED), 1);
    assert_eq!(wheel_distance(YELLOW, BLUE), 3);
    assert_eq!(wheel_distance(BROWN, RED), 2);
    assert_eq!(wheel_distance(GREEN, GREEN), 0);
}
