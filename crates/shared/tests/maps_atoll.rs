//! The map checks for atoll.json (see `common`, and `nav::checks` for the ones shared with the
//! game's default map).

mod common;

const MAP: &str = "atoll";

#[test]
fn everything_stands_on_land() {
    common::select(MAP);
    common::everything_stands_on_land();
}

#[test]
fn the_map_is_symmetric() {
    common::select(MAP);
    common::the_map_is_symmetric();
}

#[test]
fn the_land_stops_short_of_the_edge() {
    common::select(MAP);
    common::the_land_stops_short_of_the_edge();
}

#[test]
fn the_level_builds() {
    common::select(MAP);
    common::the_level_builds();
}

#[test]
fn the_middle_point_is_as_far_for_both_teams() {
    common::select(MAP);
    shared::nav::checks::the_middle_point_is_as_far_for_both_teams();
}

#[test]
fn everything_meant_to_be_reachable_is() {
    common::select(MAP);
    shared::nav::checks::everything_meant_to_be_reachable_is();
}

#[test]
fn rooms_have_two_ways_in() {
    common::select(MAP);
    shared::nav::checks::rooms_have_two_ways_in();
}

#[test]
fn flow_fields_lead_to_their_points() {
    common::select(MAP);
    shared::nav::checks::flow_fields_lead_to_their_points();
}

#[test]
fn every_contested_point_has_posts_for_both_teams() {
    common::select(MAP);
    shared::nav::checks::every_contested_point_has_posts_for_both_teams();
}

#[test]
fn vehicles_can_get_from_the_bases_to_every_point() {
    common::select(MAP);
    shared::nav::checks::vehicles_can_get_from_the_bases_to_every_point();
}

#[test]
fn reefs_can_be_waded() {
    common::select(MAP);
    common::reefs_can_be_waded();
}

#[test]
fn reefs_have_cover() {
    common::select(MAP);
    common::reefs_have_cover(0.5);
}

/// The bases are down by the sea and the way between them goes over proper hills: the villages
/// on shoulders, the middle point high on the big hill at the bottom of the horseshoe.
#[test]
fn the_bases_are_low_with_hills_between() {
    common::select(MAP);
    let h = |name: char| {
        let p = shared::conquest::points().iter().find(|p| p.name == name).unwrap().pos;
        shared::terrain::height(p.x, p.z)
    };
    assert!(h('A') < 3.5 && h('E') < 3.5, "the bases: {} and {}", h('A'), h('E'));
    assert!(h('B') > h('A') + 5.0 && h('D') > h('E') + 5.0, "the villages: {} and {}", h('B'), h('D'));
    assert!(h('C') > h('A') + 9.0, "the middle point: {}", h('C'));
    let top = (0..40).map(|i| shared::terrain::height(0.0, 90.0 + i as f32 * 2.0)).fold(0.0, f32::max);
    assert!(top > h('C') + 1.5, "the hill's top is above the flag: {top}");
    // The hills don't fill in the lagoon or the mouth.
    for (x, z) in [(0.0, 40.0), (0.0, -100.0), (-40.0, 30.0), (40.0, 30.0)] {
        assert!(shared::terrain::grid().water_depth(x, z) > 3.0, "deep water at ({x}, {z})");
    }
}

/// Neither base can be seen from the other (they're 280 m apart across the mouth, in rifle
/// reach): each has a hill on that side. Checked from all over each base, standing up.
#[test]
fn the_bases_are_hidden_from_each_other() {
    common::select(MAP);
    let grid = shared::terrain::grid();
    let blocks = shared::level::blocks();
    let blocks: Vec<&shared::level::Block> = blocks.iter().collect();
    let pts = shared::conquest::points();
    let base = |name: char| pts.iter().find(|p| p.name == name).unwrap().pos;
    let spots = |c: bevy::math::Vec3| {
        let mut v = Vec::new();
        for dx in -3..=3 {
            for dz in -3..=3 {
                let (x, z) = (c.x + dx as f32 * 8.0, c.z + dz as f32 * 8.0);
                // On the base's flat ground (not out on the beach, or up on the hill itself).
                if shared::terrain::water_level(x, z).is_none() && (shared::terrain::height(x, z) - shared::terrain::height(c.x, c.z)).abs() < 1.5 {
                    v.push(bevy::math::Vec3::new(x, shared::terrain::height(x, z) + 1.6, z));
                }
            }
        }
        v
    };
    let (a, e) = (spots(base('A')), spots(base('E')));
    assert!(a.len() > 20 && e.len() > 20);
    let seen = a.iter().flat_map(|p| e.iter().map(move |q| (*p, *q))).filter(|(p, q)| shared::analysis::can_see(grid, &blocks, *p, *q)).count();
    assert_eq!(seen, 0, "{seen} of {} sightlines between the bases are open", a.len() * e.len());
}

#[test]
fn both_teams_start_in_matching_spots() {
    common::select(MAP);
    common::both_teams_start_in_matching_spots();
}
