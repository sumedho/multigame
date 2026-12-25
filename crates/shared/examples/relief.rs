//! A map's relief, for shaping hills: the ground height at each point, height profiles between
//! neighbouring points (every 8 m), the steepest dry ground, and a coarse height map.
//!
//! ```text
//! cargo run -p shared --example relief -- narrows
//! ROW=5,-72,-26 cargo run -p shared --example relief -- narrows   # ground every 2 m along z = 5
//! ```
fn main() {
    let id = std::env::args().nth(1).unwrap_or("highlands".into());
    if let Err(e) = shared::map::select(&id) {
        eprintln!("{e}");
        std::process::exit(2);
    }
    let g = shared::terrain::grid();
    if let Ok(row) = std::env::var("ROW") {
        // ROW=z,x0,x1: the ground (and any water over it) every 2 m along x.
        let v: Vec<f32> = row.split(',').map(|s| s.trim().parse().expect("ROW=z,x0,x1")).collect();
        let mut x = v[1];
        while x <= v[2] {
            let water = g.water_level(x, v[0]).map_or(String::new(), |w| format!(" (water {w:.1})"));
            println!("x {x:.0}: {:.1}{water}", g.height(x, v[0]));
            x += 2.0;
        }
        return;
    }

    let pts = shared::conquest::points();
    for p in pts.iter() {
        println!("{} ({:.0}, {:.0}): ground {:.1}", p.name, p.pos.x, p.pos.z, g.height(p.pos.x, p.pos.z));
    }
    for w in pts.windows(2) {
        let (a, b) = (w[0].pos, w[1].pos);
        let n = ((b - a).length() / 8.0).max(1.0) as usize;
        let heights: Vec<String> = (0..=n)
            .map(|i| {
                let p = a.lerp(b, i as f32 / n as f32);
                format!("{:.0}", g.height(p.x, p.z))
            })
            .collect();
        println!("{} -> {}: {}", w[0].name, w[1].name, heights.join(" "));
    }

    // The steepest dry ground (sampled every 4 m, slope over 4 m): building and road edges show
    // up here too, so look at where they are.
    let mut slopes = vec![];
    let half = shared::map::map().half_size - 10.0;
    let mut x = -half;
    while x < half {
        let mut z = -half;
        while z < half {
            let h = g.height(x, z);
            if g.water_level(x, z).is_none_or(|w| w < h) {
                let sx = (g.height(x + 2.0, z) - g.height(x - 2.0, z)) / 4.0;
                let sz = (g.height(x, z + 2.0) - g.height(x, z - 2.0)) / 4.0;
                slopes.push(((sx * sx + sz * sz).sqrt(), x, z));
            }
            z += 4.0;
        }
        x += 4.0;
    }
    slopes.sort_by(|a, b| b.0.total_cmp(&a.0));
    let steep = slopes.iter().filter(|s| s.0 > 0.35).count();
    println!("dry ground: {} samples, {steep} steeper than 0.35; steepest:", slopes.len());
    for s in slopes.iter().take(8) {
        println!("  {:.2} at ({:.0}, {:.0})", s.0, s.1, s.2);
    }

    // Height map, 8 m a character, north (-z) up: metres above 0 in base 36, '.' for water.
    for zi in -26..=26 {
        let row: String = (-26..=26)
            .map(|xi| {
                let (x, z) = (xi as f32 * 8.0, zi as f32 * 8.0);
                let h = g.height(x, z);
                if g.water_level(x, z).is_some_and(|w| w > h) {
                    '.'
                } else {
                    char::from_digit((h.max(0.0) as u32).min(35), 36).unwrap()
                }
            })
            .collect();
        println!("{row}");
    }
}
