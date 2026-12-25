//! A map's timings and sightlines, for judging its layout without playing it:
//! - how far each team walks from its base to each point (and between points), and how long that
//!   takes at a sprint: a point one team reaches sooner is that team's;
//! - how far you can see: from spots all over the dry land, the longest clear line in 16
//!   directions (eye to chest). Long lines are sniper ground; short ones are close quarters.
//!
//! ```text
//! cargo run --release -p shared --example routes -- atoll
//! ```
use bevy::math::Vec3;
use shared::conquest::{Team, points};
use shared::nav;

const SPRINT: f32 = 9.5;

fn main() {
    let id = std::env::args().nth(1).unwrap_or("highlands".into());
    if let Err(e) = shared::map::select(&id) {
        eprintln!("{e}");
        std::process::exit(2);
    }
    let grid = shared::terrain::grid();
    let nav = nav::nav();
    let pts = points();

    println!("== {id}: walking distance (m) and sprint time (s) to each point");
    let fields: Vec<_> = pts.iter().map(|p| nav.field(&nav.nodes_near(p.pos, p.radius * 0.6), None, |_| false)).collect();
    let to = |from: Vec3, i: usize| nav.node_at(from).map(|n| fields[i].dist[n as usize]).filter(|d| d.is_finite());
    print!("{:>12}", "from \\ to");
    for p in pts.iter() {
        print!("{:>14}", p.name);
    }
    println!();
    for from in pts.iter() {
        let who = match from.home {
            Some(Team::Cobalt) => " (Cobalt)",
            Some(Team::Ember) => " (Ember)",
            None => "",
        };
        print!("{:>12}", format!("{}{who}", from.name));
        for i in 0..pts.len() {
            match to(from.pos, i) {
                Some(d) => print!("{:>14}", format!("{d:.0} m {:.0} s", d / SPRINT)),
                None => print!("{:>14}", "-"),
            }
        }
        println!();
    }
    let homes: Vec<usize> = (0..pts.len()).filter(|&i| pts[i].home.is_some()).collect();
    if let [a, b] = homes[..] {
        println!("-- who gets there first (Cobalt's walk minus Ember's; 0 is fair)");
        let (c, e) = if pts[a].home == Some(Team::Cobalt) { (a, b) } else { (b, a) };
        for i in (0..pts.len()).filter(|i| pts[*i].home.is_none()) {
            if let (Some(dc), Some(de)) = (to(pts[c].pos, i), to(pts[e].pos, i)) {
                println!("   {}: {:+.0} m ({:+.1} s)", pts[i].name, dc - de, (dc - de) / SPRINT);
            }
        }
    }

    // Sightlines.
    let half = shared::map::arena_half();
    let index = nav::block_index();
    let dirs: Vec<Vec3> = (0..16)
        .map(|i| {
            let a = i as f32 * std::f32::consts::TAU / 16.0;
            Vec3::new(a.cos(), 0.0, a.sin())
        })
        .collect();
    let stand = |x: f32, z: f32| {
        (x.abs() < half && z.abs() < half && grid.water_level(x, z).is_none()).then(|| Vec3::new(x, grid.height(x, z), z))
    };
    let longest_from = |feet: Vec3| -> (f32, f32) {
        let eye = feet + Vec3::Y * 1.6;
        let mut lines = Vec::new();
        for d in &dirs {
            let mut reach = 0.0;
            let mut r = 6.0;
            while r <= 300.0 {
                let Some(there) = stand(feet.x + d.x * r, feet.z + d.z * r) else {
                    r += 6.0;
                    continue;
                };
                let chest = there + Vec3::Y * 1.1;
                if grid.segment_hit_surface(eye, chest).is_none() && index.ray_clear(eye, chest) {
                    reach = r;
                }
                r += 6.0;
            }
            lines.push(reach);
        }
        lines.sort_by(f32::total_cmp);
        (lines[lines.len() - 1], lines[lines.len() / 2])
    };
    let (mut longest, mut typical) = (Vec::new(), Vec::new());
    let mut x = -half + 4.0;
    while x < half {
        let mut z = -half + 4.0;
        while z < half {
            if let Some(feet) = stand(x, z).filter(|f| nav.node_at(*f).is_some()) {
                let (l, t) = longest_from(feet);
                longest.push(l);
                typical.push(t);
            }
            z += 8.0;
        }
        x += 8.0;
    }
    let q = |v: &mut Vec<f32>, p: f32| {
        v.sort_by(f32::total_cmp);
        v[((v.len() - 1) as f32 * p) as usize]
    };
    let share = |v: &[f32], lo: f32, hi: f32| 100.0 * v.iter().filter(|x| **x >= lo && **x < hi).count() as f32 / v.len() as f32;
    println!("== sightlines from {} spots on dry land (longest of 16 directions; and the middle one)", longest.len());
    println!(
        "   longest: p10 {:.0}  median {:.0}  p90 {:.0} m     middle direction: median {:.0} m",
        q(&mut longest, 0.1),
        q(&mut longest, 0.5),
        q(&mut longest, 0.9),
        q(&mut typical, 0.5)
    );
    println!(
        "   spots whose longest line is under 40 m: {:.0}%   40-100 m: {:.0}%   100-200 m: {:.0}%   over 200 m: {:.0}%",
        share(&longest, 0.0, 40.0),
        share(&longest, 40.0, 100.0),
        share(&longest, 100.0, 200.0),
        share(&longest, 200.0, 1e9)
    );
    println!("-- at the points (flag's foot): longest line, middle direction");
    for p in pts.iter() {
        let feet = Vec3::new(p.pos.x, grid.height(p.pos.x, p.pos.z), p.pos.z);
        let (l, t) = longest_from(feet);
        // From 12 m out on each side, the approaches.
        let around: Vec<f32> =
            dirs.iter().step_by(2).filter_map(|d| stand(p.pos.x + d.x * 30.0, p.pos.z + d.z * 30.0)).map(|f| longest_from(f).0).collect();
        let mean = around.iter().sum::<f32>() / around.len().max(1) as f32;
        println!("   {}: {l:.0} m, {t:.0} m;  30 m out, the longest lines average {mean:.0} m", p.name);
    }
}
