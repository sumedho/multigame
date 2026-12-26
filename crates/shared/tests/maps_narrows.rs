//! The map checks for narrows.json (see `common`, and `nav::checks` for the ones shared with the
//! game's default map).

mod common;

const MAP: &str = "narrows";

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

/// Fall through a hole blown in one of the bridges (they're barely above the water) and you can
/// climb back out onto the deck: once you were shut in by the deck round your head.
#[test]
fn you_can_climb_out_of_a_hole_in_a_bridge() {
    use bevy::prelude::*;
    use shared::protocol::{Look, PlayerInput, Position, Velocity};
    common::select(MAP);
    let blocks = shared::level::blocks();
    let deck = |b: &shared::level::Block| b.palette == shared::level::PALETTE_FLOOR && b.destructible();
    let mut holes = 0;
    for (i, b) in blocks.iter().enumerate().filter(|(_, b)| deck(b)) {
        let a = b.aabb();
        let middle = (a.min + a.max) / 2.0;
        let deep = [a.min.x, a.max.x].iter().all(|x| shared::terrain::grid().water_depth(*x, middle.z) > 1.8);
        if !deep || middle.y > shared::terrain::water_level(middle.x, middle.z).unwrap() + 1.5 {
            continue;
        }
        holes += 1;
        let mut rubble = shared::level::NO_RUBBLE.clone();
        rubble.destroy(i);
        // (Along the bridge, both ways: the sides may have a railing.)
        for yaw in [std::f32::consts::FRAC_PI_2, -std::f32::consts::FRAC_PI_2] {
            let mut pos = Position(middle.with_y(a.max.y));
            let (mut vel, mut look) = (Velocity::default(), Look::default());
            let mut step = |pos: &mut Position, input: PlayerInput| {
                shared::movement::step_player(pos, &mut vel, &mut look, &input, true, &[], None, &rubble);
            };
            for _ in 0..64 {
                step(&mut pos, PlayerInput::default());
            }
            assert!(shared::terrain::is_swimming(pos.0), "should have fallen in at {middle}: {:?}", pos.0);
            let out = (0..64 * 3).any(|_| {
                step(&mut pos, PlayerInput { forward: 1, jump: true, look: Look { yaw, pitch: 0.0 }, ..default() });
                pos.y > a.max.y - 0.05 && shared::movement::is_grounded(pos.0, &rubble)
            });
            assert!(out, "still in the hole at {middle}, going {yaw}: {:?}", pos.0);
        }
    }
    assert!(holes > 10, "only {holes} holes tried");
}

#[test]
fn both_teams_start_in_matching_spots() {
    common::select(MAP);
    common::both_teams_start_in_matching_spots();
}
