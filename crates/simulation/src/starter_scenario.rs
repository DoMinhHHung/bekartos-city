use bevy_app::{App, Plugin, Startup};
use bevy_ecs::{
    prelude::{Res, ResMut, Resource},
    schedule::IntoScheduleConfigs,
};
use game_shared::{
    MapResource, RoadCurve, RoadGeometryNetwork, RoadGraph, RoadPoint, RoadSegmentId, profile_ids,
};

use crate::SimulationStartupSet;

const QUANTA_PER_TILE: i64 = 256;
const CARRIAGEWAY_OFFSET_QUANTA: i64 = 160;
const RAMP_OFFSET_QUANTA: i64 = 640;
const RAMP_TERMINAL_APPROACH_OFFSET_QUANTA: i64 = 96;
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

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct StarterScenario {
    pub initialized: bool,
    pub mainline_segments: Vec<RoadSegmentId>,
    pub ramp_segments: Vec<RoadSegmentId>,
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

    let seeds = [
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
        (
            RoadCurve::cubic(
                tile_point(-limit, ramp_y),
                tile_point(-30, ramp_y),
                tile_point(-24, mainline_y + RAMP_TERMINAL_APPROACH_OFFSET_QUANTA),
                tile_point(-join, mainline_y),
            )
            .expect("eastbound on-ramp is non-degenerate"),
            profile_ids::HIGHWAY_ONE_WAY_RAMP,
        ),
        (
            RoadCurve::cubic(
                tile_point(join, mainline_y),
                tile_point(24, mainline_y + RAMP_TERMINAL_APPROACH_OFFSET_QUANTA),
                tile_point(30, ramp_y),
                tile_point(limit, ramp_y),
            )
            .expect("eastbound off-ramp is non-degenerate"),
            profile_ids::HIGHWAY_ONE_WAY_RAMP,
        ),
        (
            RoadCurve::cubic(
                tile_point(limit, -ramp_y),
                tile_point(30, -ramp_y),
                tile_point(24, -mainline_y - RAMP_TERMINAL_APPROACH_OFFSET_QUANTA),
                tile_point(join, -mainline_y),
            )
            .expect("westbound on-ramp is non-degenerate"),
            profile_ids::HIGHWAY_ONE_WAY_RAMP,
        ),
        (
            RoadCurve::cubic(
                tile_point(-join, -mainline_y),
                tile_point(-24, -mainline_y - RAMP_TERMINAL_APPROACH_OFFSET_QUANTA),
                tile_point(-30, -ramp_y),
                tile_point(-limit, -ramp_y),
            )
            .expect("westbound off-ramp is non-degenerate"),
            profile_ids::HIGHWAY_ONE_WAY_RAMP,
        ),
    ];

    let mut staged_roads = roads.clone();
    let mut staged_geometry = geometry.clone();
    let mut mainline_segments = Vec::with_capacity(2);
    let mut ramp_segments = Vec::with_capacity(4);

    for (index, (curve, profile_id)) in seeds.into_iter().enumerate() {
        let segment_id = match staged_roads.reserve_segment_id() {
            Ok(id) => id,
            Err(error) => {
                eprintln!("starter scenario rejected: segment ID reservation failed: {error:?}");
                return;
            }
        };
        let plan =
            match staged_geometry.prepare_add(map, &staged_roads, segment_id, curve, profile_id) {
                Ok(plan) => plan,
                Err(error) => {
                    eprintln!("starter scenario rejected: road planning failed: {error:?}");
                    return;
                }
            };
        if let Err(error) = staged_geometry.commit_add(map, &staged_roads, plan) {
            eprintln!("starter scenario rejected: road commit failed: {error:?}");
            return;
        }

        if index < 2 {
            mainline_segments.push(segment_id);
        } else {
            ramp_segments.push(segment_id);
        }
    }

    *roads = staged_roads;
    *geometry = staged_geometry;
    *scenario = StarterScenario {
        initialized: true,
        mainline_segments,
        ramp_segments,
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
        assert_eq!(scenario.ramp_segments.len(), 4);
        assert_eq!(scenario.gateways.len(), 8);
        assert_eq!(roads.segment_count(), 0);
        assert_eq!(geometry.segment_count(), 6);

        let catalog = RoadProfileCatalog::builtin();
        for id in &scenario.mainline_segments {
            let segment = geometry.segment(*id).expect("mainline segment exists");
            let profile = catalog.get(segment.profile_id()).expect("profile exists");
            assert_eq!(profile.id, profile_ids::HIGHWAY_ONE_WAY_CARRIAGEWAY);
            assert_eq!(profile.lanes.forward, 3);
            assert_eq!(profile.lanes.reverse, 0);
        }
        for id in &scenario.ramp_segments {
            let segment = geometry.segment(*id).expect("ramp segment exists");
            let profile = catalog.get(segment.profile_id()).expect("profile exists");
            assert_eq!(profile.id, profile_ids::HIGHWAY_ONE_WAY_RAMP);
            assert_eq!(profile.lanes.forward, 1);
            assert_eq!(profile.lanes.reverse, 0);
        }
        let topology = geometry.topology().expect("starter topology is built");
        assert_eq!(topology.junctions().len(), 4);
        assert!(
            topology
                .junctions()
                .iter()
                .all(|junction| junction.incidents().len() == 2)
        );
    }
}
