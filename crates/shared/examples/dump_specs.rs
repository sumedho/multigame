//! Prints the dimensions the 3D models have to match (collision boxes, seats, gun pivots, hover
//! pads, the player's size) as JSON, for the Blender scripts in `art/`. Run by `scripts/build-art.sh`.
use shared::movement::{EYE_HEIGHT, PLAYER_HALF_EXTENTS};
use shared::vehicle::{Seat, Vehicle};

fn v(v: bevy::math::Vec3) -> serde_json::Value {
    serde_json::json!([v.x, v.y, v.z])
}

fn main() {
    let vehicles: serde_json::Map<String, serde_json::Value> = Vehicle::ALL
        .iter()
        .map(|&kind| {
            let s = kind.spec();
            let seat = |seat| v(kind.seat_local_feet(seat));
            let gun = s.gun.map(|g| serde_json::json!({"pivot": v(g.pivot), "barrel": g.barrel}));
            (
                s.name.to_lowercase(),
                serde_json::json!({
                    "half": v(s.half),
                    "pads": s.pads.iter().map(|p| v(*p)).collect::<Vec<_>>(),
                    "driver": seat(Seat::Driver),
                    "gunner": seat(Seat::Gunner),
                    "weapons": seat(Seat::Weapons),
                    "gun": gun,
                    "mount": s.mount.map(|g| serde_json::json!({"pivot": v(g.pivot), "barrel": g.barrel, "ring": g.ring})),
                    "pylons": if kind == Vehicle::Gunship {
                        shared::vehicle::MISSILE_PYLONS.iter().map(|p| v(*p)).collect::<Vec<_>>()
                    } else {
                        Vec::new()
                    },
                }),
            )
        })
        .collect();
    let out = serde_json::json!({
        "vehicles": vehicles,
        "pad_radius": shared::supply::PAD_RADIUS,
        "player": {"half": v(PLAYER_HALF_EXTENTS), "eye": EYE_HEIGHT},
    });
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
}
