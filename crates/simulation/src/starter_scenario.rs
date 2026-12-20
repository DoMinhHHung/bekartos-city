use bevy_app::{App, Plugin, Startup};
use bevy_ecs::{
    prelude::{Res, ResMut, Resource},
    schedule::IntoScheduleConfigs,
};
use game_shared::{
    MapResource, RoadCurve, RoadGeometryNetwork, RoadGraph, RoadPoint, RoadProfileId,
    RoadSegmentId, profile_ids,
};

use crate::SimulationStartupSet;

const QUANTA_PER_TILE: i64 = 256;
const CARRIAGEWAY_OFFSET_QUANTA: i64 = 160;
const RAMP_OFFSET_QUANTA: i64 = 640;
const RAMP_TERMINAL_CLEARANCE_QUANTA: i64 = 20;
const MAINLINE_LIMIT_TILES: i64 = 36;
const RAMP_JOIN_TILES: i64 = 18;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighwayGatewayKind {
    Mainline,
    Ramp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighwayTravelDirection {
    Eastbound,
    Westbound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighwayGatewayFlow {
    EnteringMap,
    LeavingMap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighwayGateway {
    pub point: RoadPoint,
    pub kind: HighwayGatewayKind,
    pub direction: HighwayTravelDirection,
    pub flow: HighwayGatewayFlow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighwayRamp {
    /// Segment IDs in the direction vehicles travel along this ramp.
    pub segment_ids: [RoadSegmentId; 2],
    pub direction: HighwayTravelDirection,
    pub flow: HighwayGatewayFlow,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct StarterScenario {
    pub initialized: bool,
    pub mainline_segments: Vec<RoadSegmentId>,
    pub ramps: Vec<HighwayRamp>,
    pub gateways: Vec<HighwayGateway>,
}

pub struct StarterScenarioPlugin;

impl Plugin for StarterScenarioPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<StarterScenario>().add_systems(
            Startup,
            seed_starter_scenario.after(SimulationStartupSet::InitializeWorld),
        );
    }
}

fn point(x_quanta: i64, y_quanta: i64) -> RoadPoint {
    RoadPoint::new(x_quanta, y_quanta).expect("starter highway coordinates are in range")
}

fn tile_point(x_tiles: i64, y_quanta: i64) -> RoadPoint {
    point(x_tiles * QUANTA_PER_TILE, y_quanta)
}

fn stage_scenario_segment(
    map: &MapResource,
    roads: &mut RoadGraph,
    geometry: &mut RoadGeometryNetwork,
    curve: RoadCurve,
    profile_id: RoadProfileId,
) -> Result<RoadSegmentId, String> {
    let segment_id = roads
        .reserve_segment_id()
        .map_err(|error| format!("segment ID reservation failed: {error:?}"))?;
    let plan = geometry
        .prepare_add(map, roads, segment_id, curve, profile_id)
        .map_err(|error| format!("road planning failed: {error:?}"))?;
    geometry
        .commit_add(map, roads, plan)
        .map_err(|error| format!("road commit failed: {error:?}"))?;
    Ok(segment_id)
}

fn seed_starter_scenario(
    map: Res<MapResource>,
    mut roads: ResMut<RoadGraph>,
    mut geometry: ResMut<RoadGeometryNetwork>,
    mut scenario: ResMut<StarterScenario>,
) {
    if scenario.initialized {
        return;
    }
    if roads.segment_count() != 0 || !geometry.is_empty() {
        eprintln!("starter scenario skipped: road network is already populated");
        return;
    }

    let map: &MapResource = &map;
    let mainline_y = CARRIAGEWAY_OFFSET_QUANTA;
    let ramp_y = RAMP_OFFSET_QUANTA;
    let limit = MAINLINE_LIMIT_TILES;
    let join = RAMP_JOIN_TILES;

    let upper_terminal_y = mainline_y + RAMP_TERMINAL_CLEARANCE_QUANTA;
    let lower_terminal_y = -mainline_y - RAMP_TERMINAL_CLEARANCE_QUANTA;

    let mainline_seeds = [
        (
            RoadCurve::line(
                tile_point(-limit, mainline_y),
                tile_point(limit, mainline_y),
            )
            .expect("eastbound highway is non-degenerate"),
            profile_ids::HIGHWAY_ONE_WAY_CARRIAGEWAY,
        ),
        (
            RoadCurve::line(
                tile_point(limit, -mainline_y),
                tile_point(-limit, -mainline_y),
            )
            .expect("westbound highway is non-degenerate"),
            profile_ids::HIGHWAY_ONE_WAY_CARRIAGEWAY,
        ),
    ];

    // Each physical ramp is represented by a broad cubic body and a short,
    // explicit terminal link. Keeping the curved body outside the topology
    // near-contact envelope avoids quantized false contacts at the merge point.
    // The segment ID pair is stored in the order vehicles travel along the ramp.
    let ramp_seeds = [
        (
            RoadCurve::cubic(
                tile_point(-limit, ramp_y),
                tile_point(-32, ramp_y),
                tile_point(-24, upper_terminal_y),
                tile_point(-20, upper_terminal_y),
            )
            .expect("eastbound on-ramp curve is non-degenerate"),
            RoadCurve::line(
                tile_point(-20, upper_terminal_y),
                tile_point(-join, mainline_y),
            )
            .expect("eastbound on-ramp terminal is non-degenerate"),
            HighwayTravelDirection::Eastbound,
            HighwayGatewayFlow::EnteringMap,
            true,
        ),
        (
            RoadCurve::cubic(
                tile_point(20, upper_terminal_y),
                tile_point(24, upper_terminal_y),
                tile_point(32, ramp_y),
                tile_point(limit, ramp_y),
            )
            .expect("eastbound off-ramp curve is non-degenerate"),
            RoadCurve::line(
                tile_point(join, mainline_y),
                tile_point(20, upper_terminal_y),
            )
            .expect("eastbound off-ramp terminal is non-degenerate"),
            HighwayTravelDirection::Eastbound,
            HighwayGatewayFlow::LeavingMap,
            false,
        ),
        (
            RoadCurve::cubic(
                tile_point(limit, -ramp_y),
                tile_point(32, -ramp_y),
                tile_point(24, lower_terminal_y),
                tile_point(20, lower_terminal_y),
            )
            .expect("westbound on-ramp curve is non-degenerate"),
            RoadCurve::line(
                tile_point(20, lower_terminal_y),
                tile_point(join, -mainline_y),
            )
            .expect("westbound on-ramp terminal is non-degenerate"),
            HighwayTravelDirection::Westbound,
            HighwayGatewayFlow::EnteringMap,
            true,
        ),
        (
            RoadCurve::cubic(
                tile_point(-20, lower_terminal_y),
                tile_point(-24, lower_terminal_y),
                tile_point(-32, -ramp_y),
                tile_point(-limit, -ramp_y),
            )
            .expect("westbound off-ramp curve is non-degenerate"),
            RoadCurve::line(
                tile_point(-join, -mainline_y),
                tile_point(-20, lower_terminal_y),
            )
            .expect("westbound off-ramp terminal is non-degenerate"),
            HighwayTravelDirection::Westbound,
            HighwayGatewayFlow::LeavingMap,
            false,
        ),
    ];

    let mut staged_roads = roads.clone();
    let mut staged_geometry = geometry.clone();
    let mut mainline_segments = Vec::with_capacity(2);
    let mut ramps = Vec::with_capacity(4);

    for (curve, profile_id) in mainline_seeds {
        let segment_id = match stage_scenario_segment(
            map,
            &mut staged_roads,
            &mut staged_geometry,
            curve,
            profile_id,
        ) {
            Ok(segment_id) => segment_id,
            Err(error) => {
                eprintln!("starter scenario rejected: {error}");
                return;
            }
        };
        mainline_segments.push(segment_id);
    }

    for (curve, terminal, direction, flow, curve_first) in ramp_seeds {
        let curve_segment_id = match stage_scenario_segment(
            map,
            &mut staged_roads,
            &mut staged_geometry,
            curve,
            profile_ids::HIGHWAY_ONE_WAY_RAMP,
        ) {
            Ok(segment_id) => segment_id,
            Err(error) => {
                eprintln!("starter scenario rejected: {error}");
                return;
            }
        };
        let terminal_segment_id = match stage_scenario_segment(
            map,
            &mut staged_roads,
            &mut staged_geometry,
            terminal,
            profile_ids::HIGHWAY_ONE_WAY_RAMP,
        ) {
            Ok(segment_id) => segment_id,
            Err(error) => {
                eprintln!("starter scenario rejected: {error}");
                return;
            }
        };
        let segment_ids = if curve_first {
            [curve_segment_id, terminal_segment_id]
        } else {
            [terminal_segment_id, curve_segment_id]
        };
        ramps.push(HighwayRamp {
            segment_ids,
            direction,
            flow,
        });
    }

    *roads = staged_roads;
    *geometry = staged_geometry;
    *scenario = StarterScenario {
        initialized: true,
        mainline_segments,
        ramps,
        gateways: vec![
            HighwayGateway {
                point: tile_point(-limit, mainline_y),
                kind: HighwayGatewayKind::Mainline,
                direction: HighwayTravelDirection::Eastbound,
                flow: HighwayGatewayFlow::EnteringMap,
            },
            HighwayGateway {
                point: tile_point(limit, mainline_y),
                kind: HighwayGatewayKind::Mainline,
                direction: HighwayTravelDirection::Eastbound,
                flow: HighwayGatewayFlow::LeavingMap,
            },
            HighwayGateway {
                point: tile_point(limit, -mainline_y),
                kind: HighwayGatewayKind::Mainline,
                direction: HighwayTravelDirection::Westbound,
                flow: HighwayGatewayFlow::EnteringMap,
            },
            HighwayGateway {
                point: tile_point(-limit, -mainline_y),
                kind: HighwayGatewayKind::Mainline,
                direction: HighwayTravelDirection::Westbound,
                flow: HighwayGatewayFlow::LeavingMap,
            },
            HighwayGateway {
                point: tile_point(-limit, ramp_y),
                kind: HighwayGatewayKind::Ramp,
                direction: HighwayTravelDirection::Eastbound,
                flow: HighwayGatewayFlow::EnteringMap,
            },
            HighwayGateway {
                point: tile_point(limit, ramp_y),
                kind: HighwayGatewayKind::Ramp,
                direction: HighwayTravelDirection::Eastbound,
                flow: HighwayGatewayFlow::LeavingMap,
            },
            HighwayGateway {
                point: tile_point(limit, -ramp_y),
                kind: HighwayGatewayKind::Ramp,
                direction: HighwayTravelDirection::Westbound,
                flow: HighwayGatewayFlow::EnteringMap,
            },
            HighwayGateway {
                point: tile_point(-limit, -ramp_y),
                kind: HighwayGatewayKind::Ramp,
                direction: HighwayTravelDirection::Westbound,
                flow: HighwayGatewayFlow::LeavingMap,
            },
        ],
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::App;
    use bevy_time::TimePlugin;
    use game_shared::{RoadProfileCatalog, profile_ids};

    use crate::SimulationPlugin;

    #[test]
    fn starter_scenario_commits_two_one_way_carriageways_and_four_ramps_atomically() {
        let mut app = App::new();
        app.add_plugins((TimePlugin, SimulationPlugin, StarterScenarioPlugin));
        app.update();

        let scenario = app.world().resource::<StarterScenario>();
        let roads = app.world().resource::<RoadGraph>();
        let geometry = app.world().resource::<RoadGeometryNetwork>();

        assert!(scenario.initialized);
        assert_eq!(scenario.mainline_segments.len(), 2);
        assert_eq!(scenario.ramps.len(), 4);
        assert_eq!(scenario.gateways.len(), 8);
        assert_eq!(roads.segment_count(), 0);
        assert_eq!(geometry.segment_count(), 10);

        let catalog = RoadProfileCatalog::builtin();
        for id in &scenario.mainline_segments {
            let segment = geometry.segment(*id).expect("mainline segment exists");
            let profile = catalog.get(segment.profile_id()).expect("profile exists");
            assert_eq!(profile.id, profile_ids::HIGHWAY_ONE_WAY_CARRIAGEWAY);
            assert_eq!(profile.lanes.forward, 3);
            assert_eq!(profile.lanes.reverse, 0);
        }
        for ramp in &scenario.ramps {
            for id in ramp.segment_ids {
                let segment = geometry.segment(id).expect("ramp segment exists");
                let profile = catalog.get(segment.profile_id()).expect("profile exists");
                assert_eq!(profile.id, profile_ids::HIGHWAY_ONE_WAY_RAMP);
                assert_eq!(profile.lanes.forward, 1);
                assert_eq!(profile.lanes.reverse, 0);
            }
        }
        let topology = geometry.topology().expect("starter topology is built");
        assert_eq!(topology.junctions().len(), 8);
        assert!(
            topology
                .junctions()
                .iter()
                .all(|junction| junction.incidents().len() == 2)
        );
        let mainline_ramp_joins = topology
            .junctions()
            .iter()
            .filter(|junction| {
                junction
                    .incidents()
                    .iter()
                    .any(|incident| incident.profile_id() == profile_ids::HIGHWAY_ONE_WAY_CARRIAGEWAY)
                    && junction
                        .incidents()
                        .iter()
                        .any(|incident| incident.profile_id() == profile_ids::HIGHWAY_ONE_WAY_RAMP)
            })
            .count();
        assert_eq!(mainline_ramp_joins, 4);
        assert_eq!(
            scenario
                .ramps
                .iter()
                .filter(|ramp| ramp.flow == HighwayGatewayFlow::EnteringMap)
                .count(),
            2
        );
    }
}
