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
