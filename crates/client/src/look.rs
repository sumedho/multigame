//! The scenery's colours and light in one place: ground, sky, sun, ambient light and colour grade.
//! Everything that draws the world takes them from `look()`, which goes by the map. Cosmetic only.

use bevy::prelude::*;

pub struct Look {
    /// Low and high ground, bare rock's two layers, and the sea bed / shore.
    pub grass: Vec3,
    pub high_grass: Vec3,
    pub rock: [Vec3; 2],
    pub sand: Vec3,
    /// Worn earth, and the roads.
    pub dirt: Vec3,
    pub road: Vec3,
    /// How much the ground's facets differ from each other.
    pub facets: f32,
    /// What the ground's colour is multiplied by in its lush and dry patches (linear).
    pub lush: Vec3,
    pub dry: Vec3,
    /// The sky overhead and at the horizon (the fog's colour too, so distant things fade into it).
    pub zenith: Color,
    pub horizon: Color,
    /// Clouds in the sun and shade, and how little of the sky they cover (0.6 = scattered).
    pub cloud: [Color; 2],
    pub clear: f32,
    /// Towards the sun (not normalised; the bases are east and west, so keep a low one mostly to
    /// the north or south, or one team fights into the glare), its colour, brightness (lux), and
    /// its disc (0 = hidden).
    pub sun: Vec3,
    pub sun_color: Color,
    pub sunlight: f32,
    pub disc: f32,
    /// Ambient light from above, the horizon and the ground, and how strong it is.
    pub ambient: [Vec3; 3],
    pub ambient_strength: f32,
    /// Colour grade: saturation overall and in the shadows; contrast in shadows and midtones.
    /// (Contrast works on each colour channel by itself, so much of it turns shaded grass emerald:
    /// it crushes the red out.)
    pub saturation: f32,
    pub shadow_saturation: f32,
    pub contrast: [f32; 2],
    /// Shallow and deep water (sRGB; alpha is how solid it looks).
    pub water: [[f32; 4]; 2],
    /// How deep (m) it is before it's the deep colour, and whether that goes by its real depth even
    /// when looking across it (so shallows stay bright at a distance).
    pub water_depth: f32,
    pub clear_water: bool,
    /// How far up (m) from the water the shore is sand (about half of this), and how much damp
    /// darkens it (1 = not at all).
    pub beach: f32,
    pub damp: f32,
    /// How much of the open ground is thin and bare (0 = patches here and there).
    pub bare: f32,
    /// The mountains beyond the edge: their lower slopes and rock.
    pub mountains: [Vec3; 2],
    /// Scattered low islands out at sea instead of mountains.
    pub islands: bool,
}

const fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// Late summer, late in the day: straw-coloured grass, a low warm sun and long shadows.
const GOLDEN: Look = Look {
    grass: v(0.34, 0.38, 0.25),
    high_grass: v(0.45, 0.42, 0.29),
    rock: [v(0.51, 0.455, 0.40), v(0.41, 0.385, 0.37)],
    sand: v(0.60, 0.55, 0.43),
    dirt: v(0.42, 0.37, 0.295),
    road: v(0.52, 0.475, 0.395),
    facets: 0.02,
    lush: v(0.82, 0.98, 0.84),
    dry: v(1.26, 1.03, 0.82),
    zenith: Color::srgb(0.27, 0.48, 0.66),
    horizon: Color::srgb(0.88, 0.83, 0.72),
    cloud: [Color::srgb(1.0, 0.95, 0.86), Color::srgb(0.73, 0.72, 0.72)],
    clear: 0.6,
    sun: v(16.0, 34.0, 54.0),
    sun_color: Color::srgb(1.0, 0.86, 0.67),
    sunlight: 14_500.0,
    disc: 1.0,
    ambient: [v(0.62, 0.66, 0.80), v(0.84, 0.79, 0.74), v(0.52, 0.45, 0.37)],
    ambient_strength: 1450.0,
    saturation: 1.02,
    shadow_saturation: 0.85,
    contrast: [1.03, 1.16],
    water: [[0.22, 0.6, 0.64, 0.7], [0.04, 0.18, 0.34, 0.94]],
    water_depth: 2.2,
    clear_water: false,
    beach: 2.0,
    damp: 0.62,
    bare: 0.0,
    mountains: [v(0.52, 0.47, 0.35), v(0.52, 0.47, 0.46)],
    islands: false,
};

/// Tropical, in the same late sun: pale beaches, green scrub on sandy soil, coral rock, and clear
/// turquoise shallows, with open sea to the horizon.
const TROPICAL: Look = Look {
    grass: v(0.37, 0.42, 0.27),
    high_grass: v(0.45, 0.46, 0.32),
    rock: [v(0.66, 0.62, 0.55), v(0.55, 0.53, 0.49)],
    sand: v(0.82, 0.76, 0.63),
    dirt: v(0.66, 0.59, 0.46),
    road: v(0.74, 0.68, 0.56),
    lush: v(0.80, 0.95, 0.82),
    dry: v(1.22, 1.05, 0.90),
    zenith: Color::srgb(0.20, 0.47, 0.72),
    horizon: Color::srgb(0.80, 0.86, 0.86),
    clear: 0.64,
    sun_color: Color::srgb(1.0, 0.90, 0.76),
    ambient: [v(0.62, 0.70, 0.84), v(0.80, 0.82, 0.80), v(0.56, 0.50, 0.41)],
    water: [[0.36, 0.80, 0.76, 0.42], [0.02, 0.40, 0.50, 0.93]],
    water_depth: 7.0,
    clear_water: true,
    beach: 6.0,
    damp: 0.80,
    bare: 0.30,
    mountains: [v(0.36, 0.44, 0.30), v(0.55, 0.53, 0.49)],
    islands: true,
    ..GOLDEN
};

/// Overcast: grey-green moor under heavy cloud, soft light and faint shadows.
const OVERCAST: Look = Look {
    grass: v(0.29, 0.35, 0.26),
    high_grass: v(0.37, 0.39, 0.30),
    rock: [v(0.45, 0.44, 0.43), v(0.36, 0.37, 0.39)],
    dirt: v(0.36, 0.33, 0.28),
    road: v(0.43, 0.41, 0.37),
    lush: v(0.84, 0.97, 0.90),
    dry: v(1.28, 1.08, 0.88),
    zenith: Color::srgb(0.42, 0.50, 0.60),
    horizon: Color::srgb(0.68, 0.73, 0.77),
    cloud: [Color::srgb(0.78, 0.81, 0.84), Color::srgb(0.50, 0.56, 0.64)],
    clear: 0.34,
    sun: v(30.0, 60.0, 20.0),
    sun_color: Color::srgb(0.96, 0.96, 1.0),
    sunlight: 8_000.0,
    disc: 0.0,
    ambient: [v(0.80, 0.83, 0.88), v(0.80, 0.81, 0.83), v(0.52, 0.51, 0.48)],
    ambient_strength: 1900.0,
    contrast: [1.05, 1.22],
    water: [[0.36, 0.47, 0.48, 0.7], [0.13, 0.22, 0.28, 0.94]],
    mountains: [v(0.38, 0.43, 0.36), v(0.43, 0.44, 0.47)],
    ..GOLDEN
};

/// The selected map's look.
pub fn look() -> &'static Look {
    of_map(shared::map::selected())
}

fn of_map(id: &str) -> &'static Look {
    match id {
        "narrows" => &OVERCAST,
        "atoll" => &TROPICAL,
        _ => &GOLDEN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bases are at either end of the x axis on every map.
    #[test]
    fn neither_team_fights_into_the_sun() {
        for (id, _) in shared::map::MAPS {
            let look = of_map(id);
            let sun = look.sun.normalize();
            let glare = look.disc > 0.0 && sun.y < 0.7;
            assert!(!glare || sun.x.abs() < 0.3, "{id}: a low sun behind one base ({sun})");
        }
    }
}
