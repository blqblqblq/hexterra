//! A page with the five real boards and random ones, to see whether those could
//! be real. `cargo run --release --example boards -- 24 1 > images/random-boards.html`: how
//! many, and the seed.
use hexterra::board::*;
use hexterra::builder::*;
use hexterra::Rng;

fn draw(m: &Map, title: &str) -> String {
    const FILL: [&str; 7] =
        ["#d9b64a", "#a5714a", "#5b5a6e", "#4a86c5", "#58a066", "#a3adb5", "#cf6257"];
    let mut svg = String::new();
    for h in Bits(m.land | m.river) {
        let (r, c) = row_col(h);
        let (x, y) = (10.0 * (2 * c + r % 2) as f32 + 10.0, 17.3 * (r - m.top) as f32 + 11.5);
        let colour = m.start.iter().position(|s| s >> h & 1 == 1);
        let fill = colour.map_or("#b9dcef", |c| FILL[c]);
        let p = [(0.0, -11.5), (10.0, -5.8), (10.0, 5.8), (0.0, 11.5), (-10.0, 5.8), (-10.0, -5.8)];
        let p: Vec<_> = p.iter().map(|(a, b)| format!("{:.1},{:.1}", x + a, y + b)).collect();
        svg += &format!("<polygon points='{}' fill='{fill}'/>", p.join(" "));
    }
    let facts = format!(
        "{} land, {} bridges, {}% own colour near",
        m.land.count_ones(),
        m.bridges().len(),
        100 * own_near(m.river, &m.start) / m.land.count_ones()
    );
    let kind = if has_lakes(m.river) { "lakes" } else { "rivers" };
    format!(
        "<figure><figcaption><b>{title}</b> {kind}</figcaption>\
         <svg viewBox='0 0 260 162' role='img' aria-label='{title}'>{svg}</svg><small>{facts}</small></figure>\n"
    )
}

fn main() {
    let mut args = std::env::args().skip(1).map(|a| a.parse().expect("a number"));
    let (n, seed) = (args.next().unwrap_or(24), args.next().unwrap_or(1));
    let mut rng = Rng::new(seed);
    println!(
        "<!DOCTYPE html><html lang='en'><meta charset='utf-8'><title>Random boards</title>\
         <meta name='viewport' content='width=device-width'><style>\
         body{{font:15px system-ui,sans-serif;margin:24px;background:#f4f2ec;color:#222}}\
         h2{{margin:28px 0 10px}} div{{display:grid;gap:18px;grid-template-columns:repeat(auto-fill,minmax(300px,1fr))}}\
         figure{{margin:0;background:#fff;border-radius:8px;padding:10px 12px}} svg{{display:block;width:100%;margin:6px 0}}\
         polygon{{stroke:#fff;stroke-width:.8}} small{{color:#666}}</style>"
    );
    println!("<h2>Random boards</h2><div>");
    for k in 1..=n {
        println!("{}", draw(&random_map(&mut rng), &format!("Nr. {k}")));
    }
    println!("</div><h2>The five real boards, to compare</h2><div>");
    MAPS.iter().for_each(|m| println!("{}", draw(m, m.name)));
    println!("</div></html>");
}
