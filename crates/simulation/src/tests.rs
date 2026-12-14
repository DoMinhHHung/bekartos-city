use super::*;
use bevy_app::{App, Update};
use bevy_ecs::prelude::{MessageReader, Resource};
use bevy_time::{Fixed, Time, TimePlugin, TimeUpdateStrategy};
use game_shared::{
    AppConfig, DEFAULT_CITY_BUDGET_MINOR_UNITS, DEFAULT_SIMULATION_TICK_HZ, MAX_SIMULATION_TICK_HZ,
    MIN_SIMULATION_TICK_HZ, ROAD_COST_PER_TILE_MINOR_UNITS, RoadCurve,
    RoadCurveSegmentRemovalRequested, RoadCurveSegmentRequested, RoadPoint, RoadProfileId,
    RoadProfileSegmentRequested, RoadType, TileCoord, TimeResource, ZoneKind, profile_ids,
};
use std::time::Duration;

fn test_map() -> MapResource {
    MapResource::from_config(&AppConfig {
        map_width_tiles: 12,
        map_height_tiles: 12,
        infinite_world: false,
        ..AppConfig::default()
    })
}

#[test]
fn road_build_spends_budget_only_after_successful_validation() {
    let mut map = test_map();
    let mut roads = RoadGraph::default();
    let mut budget = CityBudget::default();
    let request = RoadSegmentRequested {
        start: TileCoord { x: 2, y: 2 },
        end: TileCoord { x: 5, y: 2 },
        road_type: RoadType::Local,
    };
    let (changes, cost) =
        apply_road_segment(&mut map, &mut roads, &mut budget, request).expect("valid road");
    assert_eq!(changes.len(), 4);
    assert_eq!(cost, 4 * ROAD_COST_PER_TILE_MINOR_UNITS);
    assert_eq!(
        budget.available_minor_units,
        DEFAULT_CITY_BUDGET_MINOR_UNITS - cost
    );
    let after_build = budget.available_minor_units;
    assert_eq!(
        apply_road_segment(&mut map, &mut roads, &mut budget, request),
        Err(BuildRejectionReason::RoadGraph(
            RoadGraphError::AlreadyExists
        ))
    );
    assert_eq!(budget.available_minor_units, after_build);
    assert!(roads.is_valid_for_map(&map));
}

#[test]
fn insufficient_budget_does_not_mutate_graph_or_map() {
    let mut map = test_map();
    let mut roads = RoadGraph::default();
    let mut budget = CityBudget {
        available_minor_units: 1,
    };
    let before = map.clone();
    let result = apply_road_segment(
        &mut map,
        &mut roads,
        &mut budget,
        RoadSegmentRequested {
            start: TileCoord { x: 2, y: 3 },
            end: TileCoord { x: 7, y: 3 },
            road_type: RoadType::Local,
        },
    );
    assert_eq!(result, Err(BuildRejectionReason::InsufficientFunds));
    assert_eq!(map, before);
    assert_eq!(roads.node_count(), 0);
    assert_eq!(roads.edge_count(), 0);
    assert_eq!(budget.available_minor_units, 1);
}

#[test]
fn zoning_requires_adjacent_road_and_rejects_without_mutation() {
    let mut map = test_map();
    let mut roads = RoadGraph::default();
    let mut budget = CityBudget::default();
    let zone_pos = TileCoord { x: 4, y: 4 };
    assert_eq!(
        apply_build_request(
            &mut map,
            &mut roads,
            BuildRequested {
                position: zone_pos,
                kind: BuildKind::Zone(ZoneKind::Residential, Default::default()),
            },
        ),
        Err(BuildRejectionReason::NoRoadAccess)
    );
    apply_road_segment(
        &mut map,
        &mut roads,
        &mut budget,
        RoadSegmentRequested {
            start: TileCoord { x: 2, y: 3 },
            end: TileCoord { x: 6, y: 3 },
            road_type: RoadType::Local,
        },
    )
    .expect("road");
    let changes = apply_build_request(
        &mut map,
        &mut roads,
        BuildRequested {
            position: zone_pos,
            kind: BuildKind::Zone(ZoneKind::Residential, Default::default()),
        },
    )
    .expect("zone with frontage");
    assert_eq!(changes.len(), 1);
    assert_eq!(
        map.get(zone_pos).map(|t| t.zone),
        Some(ZoneKind::Residential)
    );
}

#[test]
fn zoning_requests_respect_profile_specific_pedestrian_frontage() {
    let mut map = test_map();
    let mut roads = RoadGraph::default();
    let mut budget = CityBudget::default();
    apply_road_profile_segment(
        &mut map,
        &mut roads,
        &mut budget,
        RoadProfileSegmentRequested {
            start: TileCoord { x: 2, y: 4 },
            end: TileCoord { x: 6, y: 4 },
            profile_id: profile_ids::PEDESTRIAN_PATH,
        },
    )
    .expect("pedestrian path should be placed");

    let zone_position = TileCoord { x: 4, y: 3 };
    let unchanged_map = map.clone();
    for zone in [ZoneKind::Commercial, ZoneKind::Industrial] {
        assert_eq!(
            apply_build_request(
                &mut map,
                &mut roads,
                BuildRequested {
                    position: zone_position,
                    kind: BuildKind::Zone(zone, Default::default()),
                },
            ),
            Err(BuildRejectionReason::NoRoadAccess)
        );
        assert_eq!(
            map, unchanged_map,
            "rejected {zone:?} zoning must be atomic"
        );
    }

    let changes = apply_build_request(
        &mut map,
        &mut roads,
        BuildRequested {
            position: zone_position,
            kind: BuildKind::Zone(ZoneKind::Residential, Default::default()),
        },
    )
    .expect("pedestrian paths retain Residential frontage");
    assert_eq!(changes.len(), 1);
    assert_eq!(
        map.get(zone_position).map(|tile| tile.zone),
        Some(ZoneKind::Residential)
    );
}

#[test]
fn clearing_road_preserves_generated_elevation() {
    let mut map = test_map();
    let mut roads = RoadGraph::default();
    let mut budget = CityBudget::default();
    let pos = TileCoord { x: 3, y: 3 };
    let elev = map.get(pos).unwrap().elevation_meters;
    apply_road_segment(
        &mut map,
        &mut roads,
        &mut budget,
        RoadSegmentRequested {
            start: pos,
            end: TileCoord {
                x: pos.x + 1,
                y: pos.y,
            },
            road_type: RoadType::Local,
        },
    )
    .expect("road");
    apply_build_request(
        &mut map,
        &mut roads,
        BuildRequested {
            position: pos,
            kind: BuildKind::Clear,
        },
    )
    .expect("clear road");
    assert_eq!(map.get(pos).unwrap().elevation_meters, elev);
    assert!(!map.get(pos).unwrap().has_road);
}

#[test]
fn clearing_zone_preserves_generated_elevation() {
    let mut map = test_map();
    let mut roads = RoadGraph::default();
    let mut budget = CityBudget::default();
    let road_pos = TileCoord { x: 3, y: 2 };
    let zone_pos = TileCoord { x: 3, y: 3 };
    let elev = map.get(zone_pos).unwrap().elevation_meters;
    apply_road_segment(
        &mut map,
        &mut roads,
        &mut budget,
        RoadSegmentRequested {
            start: road_pos,
            end: TileCoord {
                x: road_pos.x + 1,
                y: road_pos.y,
            },
            road_type: RoadType::Local,
        },
    )
    .expect("road");
    apply_build_request(
        &mut map,
        &mut roads,
        BuildRequested {
            position: zone_pos,
            kind: BuildKind::Zone(ZoneKind::Residential, Default::default()),
        },
    )
    .expect("zone");
    apply_build_request(
        &mut map,
        &mut roads,
        BuildRequested {
            position: zone_pos,
            kind: BuildKind::Clear,
        },
    )
    .expect("clear zone");
    assert_eq!(map.get(zone_pos).unwrap().elevation_meters, elev);
    assert_eq!(map.get(zone_pos).map(|t| t.zone), Some(ZoneKind::None));
}

#[test]
fn explicit_clear_removes_zone_while_road_removal_keeps_it() {
    let mut map = test_map();
    let mut roads = RoadGraph::default();
    let mut budget = CityBudget::default();
    let road_start = TileCoord { x: 2, y: 2 };
    let road_end = TileCoord { x: 5, y: 2 };
    let zone_pos = TileCoord { x: 3, y: 3 };
    apply_road_segment(
        &mut map,
        &mut roads,
        &mut budget,
        RoadSegmentRequested {
            start: road_start,
            end: road_end,
            road_type: RoadType::Local,
        },
    )
    .expect("road");
    apply_build_request(
        &mut map,
        &mut roads,
        BuildRequested {
            position: zone_pos,
            kind: BuildKind::Zone(ZoneKind::Commercial, Default::default()),
        },
    )
    .expect("zone");
    roads
        .remove_segment(&mut map, road_start, road_end)
        .expect("remove road");
    assert_eq!(
        map.get(zone_pos).map(|t| t.zone),
        Some(ZoneKind::Commercial)
    );
    apply_build_request(
        &mut map,
        &mut roads,
        BuildRequested {
            position: zone_pos,
            kind: BuildKind::Clear,
        },
    )
    .expect("clear zone");
    assert_eq!(map.get(zone_pos).map(|t| t.zone), Some(ZoneKind::None));
}

#[test]
fn zone_none_high_normalizes_density_and_clear_emits_tile_changes_for_stale_density() {
    let mut map = test_map();
    let mut roads = RoadGraph::default();
    let position = TileCoord { x: 4, y: 4 };
    {
        let mut tile = map.get_mut(position).expect("tile resident");
        tile.zone = ZoneKind::Residential;
        tile.density = game_shared::ZoneDensity::High;
    }

    let unzone = apply_build_request(
        &mut map,
        &mut roads,
        BuildRequested {
            position,
            kind: BuildKind::Zone(ZoneKind::None, game_shared::ZoneDensity::High),
        },
    )
    .expect("unzone should succeed");
    assert_eq!(unzone.len(), 1, "unzone must publish TileChanged");
    assert_eq!(unzone[0].after.zone, ZoneKind::None);
    assert_eq!(unzone[0].after.density, game_shared::ZoneDensity::Low);

    {
        let mut tile = map.get_mut(position).expect("tile resident");
        tile.density = game_shared::ZoneDensity::High;
    }
    let clear = apply_build_request(
        &mut map,
        &mut roads,
        BuildRequested {
            position,
            kind: BuildKind::Clear,
        },
    )
    .expect("clear stale density");
    assert_eq!(clear.len(), 1, "clearing None/High must emit TileChanged");
    assert_eq!(clear[0].before.density, game_shared::ZoneDensity::High);
    assert_eq!(clear[0].after.density, game_shared::ZoneDensity::Low);
}

#[test]
fn tick_rate_bounds_reject_sub_min_super_max_and_non_finite() {
    assert!(
        !AppConfig {
            simulation_tick_hz: 0.0,
            ..AppConfig::default()
        }
        .has_valid_simulation_tick_hz()
    );
    assert!(
        !AppConfig {
            simulation_tick_hz: f64::NAN,
            ..AppConfig::default()
        }
        .has_valid_simulation_tick_hz()
    );
    assert!(
        !AppConfig {
            simulation_tick_hz: MIN_SIMULATION_TICK_HZ - 0.1,
            ..AppConfig::default()
        }
        .has_valid_simulation_tick_hz()
    );
    assert!(
        !AppConfig {
            simulation_tick_hz: MAX_SIMULATION_TICK_HZ + 0.1,
            ..AppConfig::default()
        }
        .has_valid_simulation_tick_hz()
    );
    assert!(
        AppConfig {
            simulation_tick_hz: DEFAULT_SIMULATION_TICK_HZ,
            ..AppConfig::default()
        }
        .has_valid_simulation_tick_hz()
    );
}

#[test]
fn zone_remains_after_adjacent_road_segment_removal() {
    let mut map = test_map();
    let mut roads = RoadGraph::default();
    let mut budget = CityBudget::default();
    let road_start = TileCoord { x: 1, y: 2 };
    let road_end = TileCoord { x: 5, y: 2 };
    let zone_pos = TileCoord { x: 3, y: 3 };
    apply_road_segment(
        &mut map,
        &mut roads,
        &mut budget,
        RoadSegmentRequested {
            start: road_start,
            end: road_end,
            road_type: RoadType::Local,
        },
    )
    .expect("road");
    apply_build_request(
        &mut map,
        &mut roads,
        BuildRequested {
            position: zone_pos,
            kind: BuildKind::Zone(ZoneKind::Residential, Default::default()),
        },
    )
    .expect("zone");
    roads
        .remove_segment(&mut map, road_start, road_end)
        .expect("remove");
    assert_eq!(
        map.get(zone_pos).map(|t| t.zone),
        Some(ZoneKind::Residential)
    );
    assert!(!roads.has_road_frontage_for(zone_pos, ZoneKind::Residential));
}

#[test]
fn zone_remains_after_adjacent_road_tile_clear() {
    let mut map = test_map();
    let mut roads = RoadGraph::default();
    let mut budget = CityBudget::default();
    let road_start = TileCoord { x: 1, y: 2 };
    let road_end = TileCoord { x: 5, y: 2 };
    let zone_pos = TileCoord { x: 3, y: 3 };
    let frontage = TileCoord { x: 3, y: 2 };
    apply_road_segment(
        &mut map,
        &mut roads,
        &mut budget,
        RoadSegmentRequested {
            start: road_start,
            end: road_end,
            road_type: RoadType::Local,
        },
    )
    .expect("road");
    apply_build_request(
        &mut map,
        &mut roads,
        BuildRequested {
            position: zone_pos,
            kind: BuildKind::Zone(ZoneKind::Industrial, Default::default()),
        },
    )
    .expect("zone");
    apply_build_request(
        &mut map,
        &mut roads,
        BuildRequested {
            position: frontage,
            kind: BuildKind::Clear,
        },
    )
    .expect("clear frontage");
    assert_eq!(
        map.get(zone_pos).map(|t| t.zone),
        Some(ZoneKind::Industrial)
    );
}

#[derive(Resource, Default, Clone)]
struct PendingTestEnqueue(Option<SimulationCommand>);

#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
struct OutputMessageCounts {
    tile_changed: usize,
    road_graph_changed: usize,
    building_changed: usize,
    build_outcome: usize,
    last_accepted_cost: Option<i64>,
    last_rejection: Option<BuildRejectionReason>,
}

fn enqueue_from_update(mut pending: ResMut<PendingTestEnqueue>, mut queue: ResMut<CommandQueue>) {
    if let Some(cmd) = pending.0.take() {
        queue.enqueue(cmd);
    }
}

fn collect_output_messages(
    mut tiles: MessageReader<TileChanged>,
    mut graphs: MessageReader<RoadGraphChanged>,
    mut buildings: MessageReader<game_shared::BuildingChanged>,
    mut outcomes: MessageReader<BuildOutcome>,
    mut counts: ResMut<OutputMessageCounts>,
) {
    counts.tile_changed += tiles.read().count();
    counts.road_graph_changed += graphs.read().count();
    counts.building_changed += buildings.read().count();
    for outcome in outcomes.read() {
        counts.build_outcome += 1;
        match outcome.status {
            BuildOutcomeStatus::Accepted { cost_minor_units } => {
                counts.last_accepted_cost = Some(cost_minor_units);
            }
            BuildOutcomeStatus::Rejected(reason) => counts.last_rejection = Some(reason),
            BuildOutcomeStatus::NoChange => {}
        }
    }
}

fn schedule_test_app(tick_hz: f64, frame_ms: u64) -> App {
    schedule_test_app_with_dimensions(tick_hz, frame_ms, 12, 12)
}

fn schedule_test_app_with_dimensions(
    tick_hz: f64,
    frame_ms: u64,
    map_width_tiles: usize,
    map_height_tiles: usize,
) -> App {
    let mut app = App::new();
    app.insert_resource(AppConfig {
        simulation_tick_hz: tick_hz,
        map_width_tiles,
        map_height_tiles,
        infinite_world: false,
        ..AppConfig::default()
    });
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    app.init_resource::<PendingTestEnqueue>();
    app.init_resource::<OutputMessageCounts>();
    app.add_plugins((TimePlugin, SimulationPlugin));
    app.add_systems(Update, (enqueue_from_update, collect_output_messages));
    app.update();
    app.world_mut()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            frame_ms,
        )));
    app
}

fn road_cmd(start: TileCoord, end: TileCoord) -> SimulationCommand {
    SimulationCommand::RoadSegment(RoadSegmentRequested {
        start,
        end,
        road_type: RoadType::Local,
    })
}

fn profile_road_cmd(
    start: TileCoord,
    end: TileCoord,
    profile_id: RoadProfileId,
) -> SimulationCommand {
    SimulationCommand::RoadProfileSegment(RoadProfileSegmentRequested {
        start,
        end,
        profile_id,
    })
}

#[test]
fn update_enqueue_is_not_applied_in_same_frame_fixed_loop() {
    let mut app = schedule_test_app(10.0, 100);
    let start = TileCoord { x: 2, y: 2 };
    let end = TileCoord { x: 5, y: 2 };
    app.world_mut().resource_mut::<PendingTestEnqueue>().0 = Some(road_cmd(start, end));
    app.update();
    assert_eq!(app.world().resource::<CommandQueue>().len(), 1);
    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 0);
    assert_eq!(
        app.world().resource::<CityBudget>().available_minor_units,
        DEFAULT_CITY_BUDGET_MINOR_UNITS
    );
    assert_eq!(
        app.world().resource::<OutputMessageCounts>().build_outcome,
        0
    );
}

#[test]
fn command_applies_on_next_eligible_fixed_tick() {
    let mut app = schedule_test_app(10.0, 100);
    let start = TileCoord { x: 2, y: 2 };
    let end = TileCoord { x: 5, y: 2 };
    app.world_mut().resource_mut::<PendingTestEnqueue>().0 = Some(road_cmd(start, end));
    app.update();
    assert_eq!(app.world().resource::<CommandQueue>().len(), 1);
    app.update();
    assert!(app.world().resource::<CommandQueue>().is_empty());
    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 4);
    assert_eq!(
        app.world().resource::<CityBudget>().available_minor_units,
        DEFAULT_CITY_BUDGET_MINOR_UNITS - 4 * ROAD_COST_PER_TILE_MINOR_UNITS
    );
    let counts = app.world().resource::<OutputMessageCounts>();
    assert!(counts.tile_changed >= 4);
    assert!(counts.road_graph_changed >= 4);
    assert_eq!(counts.build_outcome, 1);
    assert_eq!(
        counts.last_accepted_cost,
        Some(4 * ROAD_COST_PER_TILE_MINOR_UNITS)
    );
}

#[test]
fn profile_road_rejection_for_insufficient_budget_is_atomic() {
    let mut map = test_map();
    let mut roads = RoadGraph::default();
    let mut budget = CityBudget {
        available_minor_units: 1,
    };
    let before_map = map.clone();
    let before_roads = roads.clone();
    let result = apply_road_profile_segment(
        &mut map,
        &mut roads,
        &mut budget,
        RoadProfileSegmentRequested {
            start: TileCoord { x: 2, y: 3 },
            end: TileCoord { x: 7, y: 3 },
            profile_id: profile_ids::SMALL_TWO_LANE_TWO_WAY,
        },
    );

    assert_eq!(result, Err(BuildRejectionReason::InsufficientFunds));
    assert_eq!(map, before_map);
    assert_eq!(roads, before_roads);
    assert_eq!(budget.available_minor_units, 1);
}

#[test]
fn profile_command_applies_on_fixed_tick_and_uses_catalog_cost() {
    let mut app = schedule_test_app(10.0, 100);
    let start = TileCoord { x: 2, y: 2 };
    let end = TileCoord { x: 5, y: 2 };
    app.world_mut().resource_mut::<PendingTestEnqueue>().0 = Some(profile_road_cmd(
        start,
        end,
        profile_ids::DIRT_LOCAL_TWO_WAY,
    ));
    app.update();
    assert_eq!(app.world().resource::<CommandQueue>().len(), 1);
    app.update();
    let graph = app.world().resource::<RoadGraph>();
    assert_eq!(graph.node_count(), 4);
    assert_eq!(graph.edge_count(), 3);
    assert!(
        graph
            .edges()
            .all(|edge| edge.profile_id == profile_ids::DIRT_LOCAL_TWO_WAY)
    );
    let expected_cost = 4 * 5_000;
    assert_eq!(
        app.world().resource::<CityBudget>().available_minor_units,
        DEFAULT_CITY_BUDGET_MINOR_UNITS - expected_cost
    );
    assert_eq!(
        app.world()
            .resource::<OutputMessageCounts>()
            .last_accepted_cost,
        Some(expected_cost)
    );
}

#[test]
fn unknown_profile_command_is_rejected_without_mutating_world_or_budget() {
    let mut map = test_map();
    let mut roads = RoadGraph::default();
    let mut budget = CityBudget::default();
    let before = map.clone();
    let id = RoadProfileId(u16::MAX);
    assert_eq!(
        apply_road_profile_segment(
            &mut map,
            &mut roads,
            &mut budget,
            RoadProfileSegmentRequested {
                start: TileCoord { x: 2, y: 2 },
                end: TileCoord { x: 5, y: 2 },
                profile_id: id,
            }
        ),
        Err(BuildRejectionReason::RoadGraph(
            RoadGraphError::UnknownRoadProfile(id)
        ))
    );
    assert_eq!(map, before);
    assert_eq!(roads.node_count(), 0);
    assert_eq!(roads.edge_count(), 0);
    assert_eq!(
        budget.available_minor_units,
        DEFAULT_CITY_BUDGET_MINOR_UNITS
    );
}

#[test]
fn command_survives_frames_without_fixed_tick() {
    let mut app = schedule_test_app(10.0, 20);
    assert_eq!(app.world().resource::<TimeResource>().tick, 0);
    app.world_mut().resource_mut::<PendingTestEnqueue>().0 =
        Some(road_cmd(TileCoord { x: 2, y: 2 }, TileCoord { x: 5, y: 2 }));

    app.update();
    for _ in 0..3 {
        app.update();
        assert_eq!(app.world().resource::<TimeResource>().tick, 0);
        assert_eq!(app.world().resource::<CommandQueue>().len(), 1);
    }
    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 0);
    assert_eq!(
        app.world().resource::<CityBudget>().available_minor_units,
        DEFAULT_CITY_BUDGET_MINOR_UNITS
    );

    app.update();
    assert_eq!(app.world().resource::<TimeResource>().tick, 1);
    assert!(app.world().resource::<CommandQueue>().is_empty());
    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 4);
    assert_eq!(
        app.world().resource::<CityBudget>().available_minor_units,
        DEFAULT_CITY_BUDGET_MINOR_UNITS - 4 * ROAD_COST_PER_TILE_MINOR_UNITS
    );
}

#[test]
fn command_applies_exactly_once() {
    let mut app = schedule_test_app(10.0, 100);
    app.world_mut().resource_mut::<PendingTestEnqueue>().0 =
        Some(road_cmd(TileCoord { x: 2, y: 2 }, TileCoord { x: 5, y: 2 }));
    app.update();
    app.update();
    let budget_after = app.world().resource::<CityBudget>().available_minor_units;
    assert_eq!(
        budget_after,
        DEFAULT_CITY_BUDGET_MINOR_UNITS - 4 * ROAD_COST_PER_TILE_MINOR_UNITS
    );
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(
        app.world().resource::<CityBudget>().available_minor_units,
        budget_after
    );
    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 4);
    assert_eq!(
        app.world().resource::<OutputMessageCounts>().build_outcome,
        1
    );
}

#[test]
fn multiple_fixed_ticks_in_one_frame_do_not_duplicate_command() {
    let mut app = schedule_test_app(10.0, 250);
    app.world_mut().resource_mut::<PendingTestEnqueue>().0 =
        Some(road_cmd(TileCoord { x: 1, y: 1 }, TileCoord { x: 3, y: 1 }));
    app.update();
    app.update();
    assert!(app.world().resource::<TimeResource>().tick >= 2);
    assert!(app.world().resource::<CommandQueue>().is_empty());
    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 3);
    assert_eq!(app.world().resource::<RoadGraph>().edge_count(), 2);
    assert_eq!(
        app.world().resource::<CityBudget>().available_minor_units,
        DEFAULT_CITY_BUDGET_MINOR_UNITS - 3 * ROAD_COST_PER_TILE_MINOR_UNITS
    );
    assert_eq!(
        app.world().resource::<OutputMessageCounts>().build_outcome,
        1
    );
}

#[test]
fn commands_apply_in_fifo_order_affecting_acceptance() {
    let zone_pos = TileCoord { x: 4, y: 4 };
    let road_start = TileCoord { x: 2, y: 3 };
    let road_end = TileCoord { x: 6, y: 3 };
    let mut app = schedule_test_app(10.0, 100);
    {
        let mut q = app.world_mut().resource_mut::<CommandQueue>();
        q.enqueue_build(BuildRequested {
            position: zone_pos,
            kind: BuildKind::Zone(ZoneKind::Residential, Default::default()),
        });
        q.enqueue_road_segment(RoadSegmentRequested {
            start: road_start,
            end: road_end,
            road_type: RoadType::Local,
        });
    }
    app.update();
    assert_eq!(
        app.world()
            .resource::<MapResource>()
            .get(zone_pos)
            .map(|t| t.zone),
        Some(ZoneKind::None)
    );
    let mut app2 = schedule_test_app(10.0, 100);
    {
        let mut q = app2.world_mut().resource_mut::<CommandQueue>();
        q.enqueue_road_segment(RoadSegmentRequested {
            start: road_start,
            end: road_end,
            road_type: RoadType::Local,
        });
        q.enqueue_build(BuildRequested {
            position: zone_pos,
            kind: BuildKind::Zone(ZoneKind::Residential, Default::default()),
        });
    }
    app2.update();
    assert_eq!(
        app2.world()
            .resource::<MapResource>()
            .get(zone_pos)
            .map(|t| t.zone),
        Some(ZoneKind::Residential)
    );
}

#[test]
fn fixed_tick_outputs_are_visible_to_update_consumers() {
    let mut app = schedule_test_app(10.0, 100);
    app.world_mut().resource_mut::<PendingTestEnqueue>().0 =
        Some(road_cmd(TileCoord { x: 2, y: 2 }, TileCoord { x: 4, y: 2 }));
    app.update();
    assert_eq!(
        app.world().resource::<OutputMessageCounts>().build_outcome,
        0
    );
    app.update();
    let counts = app.world().resource::<OutputMessageCounts>().clone();
    assert!(
        counts.tile_changed >= 3,
        "expected TileChanged for road tiles"
    );
    assert!(counts.road_graph_changed >= 3, "expected RoadGraphChanged");
    assert_eq!(counts.build_outcome, 1);
    assert_eq!(
        counts.last_accepted_cost,
        Some(3 * ROAD_COST_PER_TILE_MINOR_UNITS)
    );
}

#[test]
fn pause_freezes_clock_but_commands_still_apply() {
    let mut app = schedule_test_app(10.0, 100);
    app.world_mut().resource_mut::<TimeResource>().paused = true;
    app.world_mut().resource_mut::<PendingTestEnqueue>().0 =
        Some(road_cmd(TileCoord { x: 0, y: 0 }, TileCoord { x: 2, y: 0 }));
    app.update();
    app.update();
    assert_eq!(app.world().resource::<TimeResource>().tick, 0);
    assert!(app.world().resource::<CommandQueue>().is_empty());
    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 3);
}

#[test]
fn bevy_app_configures_fixed_timestep_from_app_config() {
    let app = schedule_test_app(20.0, 50);
    let fixed = app.world().resource::<Time<Fixed>>();
    assert_eq!(fixed.timestep(), Duration::from_millis(50));
}

#[test]
fn bevy_app_invalid_tick_rate_freezes_game_time_at_default_fixed_clock() {
    let mut app = App::new();
    app.insert_resource(AppConfig {
        simulation_tick_hz: 0.0,
        map_width_tiles: 12,
        map_height_tiles: 12,
        ..AppConfig::default()
    });
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        200,
    )));
    app.add_plugins((TimePlugin, SimulationPlugin));
    app.update();
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(app.world().resource::<TimeResource>().tick, 0);
}

#[test]
fn queued_road_removal_applies_and_emits_presentation_messages() {
    let mut app = schedule_test_app(10.0, 100);
    let start = TileCoord { x: 2, y: 2 };
    let end = TileCoord { x: 4, y: 2 };
    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_road_segment(RoadSegmentRequested {
            start,
            end,
            road_type: RoadType::Local,
        });

    app.update();
    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 3);
    assert_eq!(app.world().resource::<RoadGraph>().edge_count(), 2);
    assert_eq!(
        app.world().resource::<OutputMessageCounts>().build_outcome,
        1
    );

    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_road_removal(RoadSegmentRemovalRequested { start, end });
    app.update();

    assert!(app.world().resource::<CommandQueue>().is_empty());
    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 0);
    assert_eq!(app.world().resource::<RoadGraph>().edge_count(), 0);
    for x in start.x..=end.x {
        assert!(
            !app.world()
                .resource::<MapResource>()
                .get(TileCoord { x, y: start.y })
                .expect("road tile remains in map")
                .has_road
        );
    }

    let counts = app.world().resource::<OutputMessageCounts>();
    assert_eq!(counts.build_outcome, 2);
    assert_eq!(counts.tile_changed, 6);
    assert_eq!(counts.road_graph_changed, 6);
    assert_eq!(counts.last_accepted_cost, Some(0));
}

#[test]
fn segment_position_traversal_is_inclusive_and_order_independent() {
    let mut horizontal = Vec::new();
    for_each_segment_position(
        TileCoord { x: 4, y: 3 },
        TileCoord { x: 1, y: 3 },
        |position| horizontal.push(position),
    );
    assert_eq!(
        horizontal,
        [
            TileCoord { x: 1, y: 3 },
            TileCoord { x: 2, y: 3 },
            TileCoord { x: 3, y: 3 },
            TileCoord { x: 4, y: 3 },
        ]
    );

    let mut vertical = Vec::new();
    for_each_segment_position(
        TileCoord { x: 2, y: 5 },
        TileCoord { x: 2, y: 2 },
        |position| vertical.push(position),
    );
    assert_eq!(
        vertical,
        [
            TileCoord { x: 2, y: 2 },
            TileCoord { x: 2, y: 3 },
            TileCoord { x: 2, y: 4 },
            TileCoord { x: 2, y: 5 },
        ]
    );

    let mut diagonal = Vec::new();
    for_each_segment_position(
        TileCoord { x: 1, y: 1 },
        TileCoord { x: 2, y: 2 },
        |position| diagonal.push(position),
    );
    assert!(diagonal.is_empty());
}

#[test]
fn queue_capacity_is_preserved_across_drains() {
    let mut app = schedule_test_app(10.0, 100);
    {
        let mut queue = app.world_mut().resource_mut::<CommandQueue>();
        for y in 0_i32..8 {
            queue.enqueue_road_segment(RoadSegmentRequested {
                start: TileCoord { x: 0, y },
                end: TileCoord { x: 1, y },
                road_type: RoadType::Local,
            });
        }
    }

    let capacity_before = app.world().resource::<CommandQueue>().pending.capacity();
    assert_eq!(app.world().resource::<CommandQueue>().len(), 8);
    assert!(capacity_before >= 8);

    app.update();
    {
        let queue = app.world().resource::<CommandQueue>();
        assert!(queue.is_empty());
        assert_eq!(queue.pending.capacity(), capacity_before);
    }
    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 16);
    assert_eq!(app.world().resource::<RoadGraph>().edge_count(), 8);
    assert_eq!(
        app.world().resource::<CityBudget>().available_minor_units,
        DEFAULT_CITY_BUDGET_MINOR_UNITS - 16 * ROAD_COST_PER_TILE_MINOR_UNITS
    );
    assert_eq!(
        app.world().resource::<OutputMessageCounts>().build_outcome,
        8
    );
    assert_eq!(
        app.world().resource::<OutputMessageCounts>().tile_changed,
        16
    );
    assert_eq!(
        app.world()
            .resource::<OutputMessageCounts>()
            .road_graph_changed,
        16
    );

    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_road_segment(RoadSegmentRequested {
            start: TileCoord { x: 3, y: 10 },
            end: TileCoord { x: 4, y: 10 },
            road_type: RoadType::Local,
        });
    {
        let queue = app.world().resource::<CommandQueue>();
        assert_eq!(queue.len(), 1);
        assert_eq!(queue.pending.capacity(), capacity_before);
    }

    app.update();
    {
        let queue = app.world().resource::<CommandQueue>();
        assert!(queue.is_empty());
        assert_eq!(queue.pending.capacity(), capacity_before);
    }
    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 18);
    assert_eq!(app.world().resource::<RoadGraph>().edge_count(), 9);
    assert_eq!(
        app.world().resource::<CityBudget>().available_minor_units,
        DEFAULT_CITY_BUDGET_MINOR_UNITS - 18 * ROAD_COST_PER_TILE_MINOR_UNITS
    );
    assert_eq!(
        app.world().resource::<OutputMessageCounts>().build_outcome,
        9
    );
}

#[test]
fn command_queue_processes_at_most_64_commands_per_tick_in_fifo_order() {
    use game_shared::{BuildKind, BuildRequested, ZoneDensity};

    let mut app = schedule_test_app(10.0, 100);
    for index in 0..200 {
        app.world_mut()
            .resource_mut::<CommandQueue>()
            .enqueue_build(BuildRequested {
                position: TileCoord {
                    x: 1_000 + index,
                    y: 0,
                },
                kind: BuildKind::Zone(ZoneKind::Residential, ZoneDensity::Low),
            });
    }

    app.update();
    {
        let queue = app.world().resource::<CommandQueue>();
        let metrics = app.world().resource::<CommandQueueMetrics>();
        assert_eq!(queue.len(), 136);
        assert_eq!(metrics.command_queue_depth, 136);
        assert_eq!(metrics.commands_processed_last_tick, 64);
        assert_eq!(
            queue.pending.front(),
            Some(&SimulationCommand::Build(BuildRequested {
                position: TileCoord { x: 1_064, y: 0 },
                kind: BuildKind::Zone(ZoneKind::Residential, ZoneDensity::Low),
            }))
        );
    }

    app.update();
    {
        let queue = app.world().resource::<CommandQueue>();
        let metrics = app.world().resource::<CommandQueueMetrics>();
        assert_eq!(queue.len(), 72);
        assert_eq!(metrics.command_queue_depth, 72);
        assert_eq!(metrics.commands_processed_last_tick, 64);
        assert_eq!(
            queue.pending.front(),
            Some(&SimulationCommand::Build(BuildRequested {
                position: TileCoord { x: 1_128, y: 0 },
                kind: BuildKind::Zone(ZoneKind::Residential, ZoneDensity::Low),
            }))
        );
    }

    app.update();
    assert_eq!(app.world().resource::<CommandQueue>().len(), 8);
    assert_eq!(
        app.world()
            .resource::<CommandQueueMetrics>()
            .command_queue_depth,
        8
    );
    app.update();

    let queue = app.world().resource::<CommandQueue>();
    let metrics = app.world().resource::<CommandQueueMetrics>();
    assert!(queue.is_empty());
    assert_eq!(metrics.command_queue_depth, 0);
    assert_eq!(metrics.commands_processed_last_tick, 8);
    assert_eq!(
        app.world().resource::<OutputMessageCounts>().build_outcome,
        200
    );
}

#[test]
fn command_queue_rejects_enqueues_after_4096_pending_commands() {
    let mut app = schedule_test_app(10.0, 100);
    {
        let mut queue = app.world_mut().resource_mut::<CommandQueue>();
        for index in 0..MAX_PENDING_COMMANDS {
            assert!(queue.enqueue_build(BuildRequested {
                position: TileCoord {
                    x: 1_000 + index as i32,
                    y: 0,
                },
                kind: BuildKind::Zone(ZoneKind::Residential, Default::default()),
            }));
        }
        assert!(!queue.enqueue_build(BuildRequested {
            position: TileCoord { x: 9_999, y: 0 },
            kind: BuildKind::Zone(ZoneKind::Residential, Default::default()),
        }));
        assert_eq!(queue.len(), MAX_PENDING_COMMANDS);
        assert_eq!(queue.commands_rejected_queue_full, 1);
    }

    app.update();
    let queue = app.world().resource::<CommandQueue>();
    let metrics = app.world().resource::<CommandQueueMetrics>();
    assert_eq!(queue.len(), MAX_PENDING_COMMANDS - MAX_COMMANDS_PER_TICK);
    assert_eq!(metrics.command_queue_depth, queue.len());
    assert_eq!(metrics.commands_processed_last_tick, MAX_COMMANDS_PER_TICK);
    assert_eq!(metrics.commands_rejected_queue_full, 1);
}

#[test]
fn command_queue_work_budget_limits_long_road_segments_and_preserves_fifo() {
    let mut app = schedule_test_app_with_dimensions(10.0, 100, 1_025, 12);
    app.world_mut()
        .resource_mut::<CityBudget>()
        .available_minor_units = i64::MAX;
    let requests = [1, 3, 5, 7, 9].map(|y| RoadProfileSegmentRequested {
        start: TileCoord { x: 0, y },
        end: TileCoord { x: 1_024, y },
        profile_id: profile_ids::DIRT_LOCAL_TWO_WAY,
    });
    {
        let mut queue = app.world_mut().resource_mut::<CommandQueue>();
        for request in requests {
            assert!(queue.enqueue_road_profile_segment(request));
        }
    }

    app.update();
    {
        let queue = app.world().resource::<CommandQueue>();
        let metrics = app.world().resource::<CommandQueueMetrics>();
        assert_eq!(metrics.commands_processed_last_tick, 3);
        assert_eq!(queue.len(), 2);
        assert_eq!(
            queue.pending.front(),
            Some(&SimulationCommand::RoadProfileSegment(requests[3]))
        );
    }
    assert_eq!(app.world().resource::<RoadGraph>().edge_count(), 3 * 1_024);

    app.update();
    assert!(app.world().resource::<CommandQueue>().is_empty());
    assert_eq!(app.world().resource::<RoadGraph>().edge_count(), 5 * 1_024);
}

#[test]
fn command_queue_processes_first_oversized_command_to_avoid_starvation() {
    let mut app = schedule_test_app_with_dimensions(10.0, 100, 5_000, 4);
    app.world_mut()
        .resource_mut::<CityBudget>()
        .available_minor_units = i64::MAX;
    let oversized = RoadProfileSegmentRequested {
        start: TileCoord { x: 0, y: 1 },
        end: TileCoord { x: 4_999, y: 1 },
        profile_id: profile_ids::DIRT_LOCAL_TWO_WAY,
    };
    let short = RoadProfileSegmentRequested {
        start: TileCoord { x: 0, y: 3 },
        end: TileCoord { x: 1, y: 3 },
        profile_id: profile_ids::DIRT_LOCAL_TWO_WAY,
    };
    {
        let mut queue = app.world_mut().resource_mut::<CommandQueue>();
        assert!(queue.enqueue_road_profile_segment(oversized));
        assert!(queue.enqueue_road_profile_segment(short));
    }

    app.update();
    assert_eq!(
        app.world()
            .resource::<CommandQueueMetrics>()
            .commands_processed_last_tick,
        1
    );
    // This command exceeds the scheduler budget but also exceeds the road domain's
    // 1,024-tile segment limit, so it is processed and rejected before the short one.
    assert_eq!(app.world().resource::<RoadGraph>().edge_count(), 0);
    assert_eq!(
        app.world().resource::<OutputMessageCounts>().build_outcome,
        1
    );
    assert_eq!(
        app.world().resource::<CommandQueue>().pending.front(),
        Some(&SimulationCommand::RoadProfileSegment(short))
    );

    app.update();
    assert!(app.world().resource::<CommandQueue>().is_empty());
    assert_eq!(app.world().resource::<RoadGraph>().edge_count(), 1);
    assert_eq!(
        app.world().resource::<OutputMessageCounts>().build_outcome,
        2
    );
}

#[test]
fn command_queue_accepts_exact_work_budget_and_reports_the_next_idle_tick() {
    let mut app = schedule_test_app_with_dimensions(10.0, 100, 1_025, 12);
    let point = |x, y| TileCoord { x, y };
    // Three 1,025-tile commands and one 1,021-tile removal use exactly 4,096 units.
    {
        let mut queue = app.world_mut().resource_mut::<CommandQueue>();
        for y in [1, 3, 5] {
            assert!(queue.enqueue(profile_road_cmd(
                point(0, y),
                point(1_024, y),
                profile_ids::DIRT_LOCAL_TWO_WAY,
            )));
        }
        assert!(queue.enqueue_road_removal(RoadSegmentRemovalRequested {
            start: point(0, 1),
            end: point(1_020, 1),
        }));
        assert!(queue.enqueue_build(BuildRequested {
            position: point(0, 0),
            kind: BuildKind::Clear,
        }));
    }
    app.world_mut()
        .resource_mut::<CityBudget>()
        .available_minor_units = i64::MAX;

    app.update();
    let metrics = app.world().resource::<CommandQueueMetrics>();
    assert_eq!(metrics.commands_processed_last_tick, 4);
    assert_eq!(metrics.command_queue_depth, 1);
    let roads = app.world().resource::<RoadGraph>();
    assert!(!roads.has_road_tile(point(0, 1)));
    assert!(roads.has_road_tile(point(1_024, 1)));

    app.update();
    let metrics = app.world().resource::<CommandQueueMetrics>();
    assert_eq!(metrics.commands_processed_last_tick, 1);
    assert_eq!(metrics.command_queue_depth, 0);

    app.update();
    let metrics = app.world().resource::<CommandQueueMetrics>();
    assert_eq!(metrics.commands_processed_last_tick, 0);
    assert_eq!(metrics.command_queue_depth, 0);
}

#[test]
fn simulation_plugin_initializes_an_empty_building_registry_headlessly() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, SimulationPlugin));
    app.update();

    let registry = app.world().resource::<BuildingRegistry>();
    assert!(registry.is_empty());
    assert_eq!(
        registry.allocator(),
        game_shared::BuildingIdAllocator::default()
    );
}

#[test]
fn existing_construction_commands_do_not_create_or_change_buildings() {
    let mut app = schedule_test_app(10.0, 100);
    let road = TileCoord { x: 2, y: 2 };
    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_road_segment(RoadSegmentRequested {
            start: road,
            end: TileCoord { x: 6, y: 2 },
            road_type: RoadType::Local,
        });
    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_build(BuildRequested {
            position: TileCoord { x: 3, y: 3 },
            kind: BuildKind::Zone(ZoneKind::Residential, Default::default()),
        });
    for _ in 0..3 {
        app.update();
    }

    let map = app.world().resource::<MapResource>();
    assert_eq!(
        map.get(TileCoord { x: 3, y: 3 }).map(|tile| tile.zone),
        Some(ZoneKind::Residential)
    );
    let registry = app.world().resource::<BuildingRegistry>();
    assert!(registry.is_empty());
    assert_eq!(
        registry.allocator(),
        game_shared::BuildingIdAllocator::default()
    );
}

#[test]
fn density_is_stored_and_changed_independently() {
    use game_shared::ZoneDensity;

    let zone_pos = TileCoord { x: 3, y: 3 };
    let road_start = TileCoord { x: 2, y: 2 };
    let road_end = TileCoord { x: 4, y: 2 };

    let mut app = schedule_test_app(10.0, 100);

    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_road_segment(RoadSegmentRequested {
            start: road_start,
            end: road_end,
            road_type: RoadType::Local,
        });
    app.update();

    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_build(BuildRequested {
            position: zone_pos,
            kind: BuildKind::Zone(ZoneKind::Residential, ZoneDensity::Low),
        });
    app.update();

    let tile_low = app
        .world()
        .resource::<MapResource>()
        .get(zone_pos)
        .copied()
        .expect("tile exists");
    assert_eq!(tile_low.zone, ZoneKind::Residential);
    assert_eq!(tile_low.density, ZoneDensity::Low);

    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_build(BuildRequested {
            position: zone_pos,
            kind: BuildKind::Zone(ZoneKind::Residential, ZoneDensity::High),
        });
    app.update();

    let tile_high = app
        .world()
        .resource::<MapResource>()
        .get(zone_pos)
        .copied()
        .expect("tile exists");
    assert_eq!(tile_high.zone, ZoneKind::Residential);
    assert_eq!(tile_high.density, ZoneDensity::High);

    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_build(BuildRequested {
            position: zone_pos,
            kind: BuildKind::Zone(ZoneKind::Residential, ZoneDensity::High),
        });
    app.update();

    let tile_unchanged = app
        .world()
        .resource::<MapResource>()
        .get(zone_pos)
        .copied()
        .expect("tile exists");
    assert_eq!(tile_unchanged, tile_high);
}

#[test]
fn create_and_demolish_building_commands_are_authoritative_and_atomic() {
    use game_shared::{
        BuildingId, CreateBuildingRequested, DemolishBuildingRequested, DemolitionApproval, LotId,
        RemovalPolicy, ZoneDensity,
    };

    let mut app = schedule_test_app(10.0, 100);
    let road_start = TileCoord { x: 2, y: 2 };
    let road_end = TileCoord { x: 6, y: 2 };
    let lot_pos = TileCoord { x: 4, y: 3 };
    let lot = LotId::from_tile(lot_pos);

    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_create_building(CreateBuildingRequested { lot });
    app.update();
    assert!(app.world().resource::<BuildingRegistry>().is_empty());
    assert_eq!(
        app.world()
            .resource::<BuildingRegistry>()
            .allocator()
            .next_id(),
        1
    );

    {
        let mut q = app.world_mut().resource_mut::<CommandQueue>();
        q.enqueue_road_segment(RoadSegmentRequested {
            start: road_start,
            end: road_end,
            road_type: RoadType::Local,
        });
        q.enqueue_build(BuildRequested {
            position: lot_pos,
            kind: BuildKind::Zone(ZoneKind::Residential, ZoneDensity::High),
        });
        q.enqueue_create_building(CreateBuildingRequested { lot });
    }
    app.update();

    let created_id: BuildingId = {
        let registry = app.world().resource::<BuildingRegistry>();
        let record = registry.get(lot).expect("building created on valid lot");
        assert_eq!(record.removal_policy, RemovalPolicy::RequireConfirmation);
        assert_eq!(record.state.capacity, 24);
        assert!(registry.has_consistent_indices());
        record.id
    };

    let next_before = app
        .world()
        .resource::<BuildingRegistry>()
        .allocator()
        .next_id();
    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_create_building(CreateBuildingRequested { lot });
    app.update();
    assert_eq!(
        app.world()
            .resource::<BuildingRegistry>()
            .allocator()
            .next_id(),
        next_before
    );

    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_build(BuildRequested {
            position: lot_pos,
            kind: BuildKind::Clear,
        });
    app.update();
    assert!(
        app.world()
            .resource::<BuildingRegistry>()
            .find(created_id)
            .is_some()
    );

    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_build(BuildRequested {
            position: TileCoord { x: 4, y: 2 },
            kind: BuildKind::Remove,
        });
    app.update();
    assert!(
        app.world()
            .resource::<BuildingRegistry>()
            .find(created_id)
            .is_some(),
        "removing the adjacent road must not implicitly demolish the building"
    );

    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_demolish_building(DemolishBuildingRequested {
            id: created_id,
            approval: DemolitionApproval::NotRequired,
        });
    app.update();
    assert!(
        app.world()
            .resource::<BuildingRegistry>()
            .find(created_id)
            .is_some(),
        "confirmation-required buildings must survive an unconfirmed demolition"
    );

    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_demolish_building(DemolishBuildingRequested {
            id: created_id,
            approval: DemolitionApproval::Confirmed,
        });
    app.update();
    {
        let registry = app.world().resource::<BuildingRegistry>();
        assert!(registry.is_empty());
        assert!(registry.find(created_id).is_none());
        assert!(registry.has_consistent_indices());
    }

    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_demolish_building(DemolishBuildingRequested {
            id: created_id,
            approval: DemolitionApproval::Confirmed,
        });
    app.update();
    assert!(app.world().resource::<BuildingRegistry>().is_empty());

    assert_eq!(
        app.world()
            .resource::<OutputMessageCounts>()
            .building_changed,
        2
    );
}

#[test]
fn occupied_building_lot_rejects_rezone_and_clear_commands() {
    use game_shared::{CreateBuildingRequested, LotId, ZoneDensity};

    let mut app = schedule_test_app(10.0, 100);
    let road_start = TileCoord { x: 2, y: 2 };
    let road_end = TileCoord { x: 6, y: 2 };
    let lot_pos = TileCoord { x: 4, y: 3 };
    let lot = LotId::from_tile(lot_pos);

    {
        let mut queue = app.world_mut().resource_mut::<CommandQueue>();
        queue.enqueue_road_segment(RoadSegmentRequested {
            start: road_start,
            end: road_end,
            road_type: RoadType::Local,
        });
        queue.enqueue_build(BuildRequested {
            position: lot_pos,
            kind: BuildKind::Zone(ZoneKind::Residential, ZoneDensity::Low),
        });
        queue.enqueue_create_building(CreateBuildingRequested { lot });
    }
    app.update();

    let (id, record, tile) = {
        let registry = app.world().resource::<BuildingRegistry>();
        let record = *registry.get(lot).expect("building created");
        let tile = *app
            .world()
            .resource::<MapResource>()
            .get(lot_pos)
            .expect("tile exists");
        (record.id, record, tile)
    };

    for kind in [
        BuildKind::Zone(ZoneKind::Commercial, ZoneDensity::High),
        BuildKind::Clear,
        BuildKind::Remove,
    ] {
        app.world_mut()
            .resource_mut::<OutputMessageCounts>()
            .last_rejection = None;
        app.world_mut()
            .resource_mut::<CommandQueue>()
            .enqueue_build(BuildRequested {
                position: lot_pos,
                kind,
            });
        app.update();
        assert_eq!(
            app.world().resource::<MapResource>().get(lot_pos),
            Some(&tile)
        );
        assert_eq!(
            app.world().resource::<BuildingRegistry>().find(id).copied(),
            Some(record)
        );
        assert_eq!(
            app.world().resource::<OutputMessageCounts>().last_rejection,
            Some(BuildRejectionReason::LotOccupied(id))
        );
    }
}

#[test]
fn immediate_building_policy_allows_unconfirmed_demolition() {
    use game_shared::{
        DemolishBuildingRequested, DemolitionApproval, LotId, RemovalPolicy, ZoneDensity,
    };

    let mut app = schedule_test_app(10.0, 100);
    let road_start = TileCoord { x: 2, y: 2 };
    let road_end = TileCoord { x: 6, y: 2 };
    let lot_pos = TileCoord { x: 4, y: 3 };
    let lot = LotId::from_tile(lot_pos);

    {
        let mut queue = app.world_mut().resource_mut::<CommandQueue>();
        queue.enqueue_road_segment(RoadSegmentRequested {
            start: road_start,
            end: road_end,
            road_type: RoadType::Local,
        });
        queue.enqueue_build(BuildRequested {
            position: lot_pos,
            kind: BuildKind::Zone(ZoneKind::Residential, ZoneDensity::Low),
        });
    }
    app.update();

    let id = {
        let map = app.world().resource::<MapResource>().clone();
        let roads = app.world().resource::<RoadGraph>().clone();
        let mut registry = app.world_mut().resource_mut::<BuildingRegistry>();
        registry
            .insert_new_with_policy(
                lot,
                game_shared::BuildingState::for_zone(ZoneKind::Residential, ZoneDensity::Low)
                    .unwrap(),
                RemovalPolicy::Immediate,
                &map,
                &roads,
            )
            .unwrap()
    };
    assert_eq!(
        app.world()
            .resource::<BuildingRegistry>()
            .find(id)
            .unwrap()
            .removal_policy,
        RemovalPolicy::Immediate
    );
    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_demolish_building(DemolishBuildingRequested {
            id,
            approval: DemolitionApproval::NotRequired,
        });
    app.update();
    assert!(app.world().resource::<BuildingRegistry>().is_empty());
}

#[test]
fn remove_kind_on_road_emits_road_graph_changed_and_works_across_negative_chunks() {
    let mut app = App::new();
    app.insert_resource(AppConfig::default());
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    app.init_resource::<OutputMessageCounts>();
    app.add_plugins((TimePlugin, SimulationPlugin));
    app.add_systems(Update, collect_output_messages);
    app.update();
    app.world_mut()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )));

    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_road_segment(RoadSegmentRequested {
            start: TileCoord { x: -2, y: 0 },
            end: TileCoord { x: 2, y: 0 },
            road_type: RoadType::Local,
        });
    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_build(BuildRequested {
            position: TileCoord { x: -1, y: 1 },
            kind: BuildKind::Zone(ZoneKind::Commercial, game_shared::ZoneDensity::Low),
        });
    app.update();

    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 5);
    assert_eq!(
        app.world()
            .resource::<MapResource>()
            .tile(TileCoord { x: -1, y: 1 })
            .map(|t| t.zone),
        Some(ZoneKind::Commercial)
    );

    let before_graph_msgs = app
        .world()
        .resource::<OutputMessageCounts>()
        .road_graph_changed;
    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_build(BuildRequested {
            position: TileCoord { x: 0, y: 0 },
            kind: BuildKind::Remove,
        });
    app.update();

    assert!(
        app.world()
            .resource::<OutputMessageCounts>()
            .road_graph_changed
            > before_graph_msgs,
        "BuildKind::Remove on a road tile must emit RoadGraphChanged"
    );
}

fn test_quadratic_road_curve() -> RoadCurve {
    RoadCurve::quadratic(
        RoadPoint::from_tile(TileCoord { x: 2, y: 4 }),
        RoadPoint::from_tile(TileCoord { x: 5, y: 7 }),
        RoadPoint::from_tile(TileCoord { x: 8, y: 4 }),
    )
    .expect("valid test curve")
}

#[test]
fn curved_road_command_commits_geometry_and_budget_on_fixed_tick() {
    let mut app = schedule_test_app(10.0, 100);
    let curve = test_quadratic_road_curve();
    assert!(
        app.world_mut()
            .resource_mut::<CommandQueue>()
            .enqueue_road_curve_segment(RoadCurveSegmentRequested {
                curve,
                profile_id: profile_ids::SMALL_TWO_LANE_TWO_WAY,
            })
    );

    app.update();

    let geometry = app.world().resource::<RoadGeometryNetwork>();
    assert_eq!(geometry.segment_count(), 1);
    assert!(geometry.topology().is_some());
    assert!(geometry.occupied_tiles().next().is_some());
    assert!(geometry.frontage_tiles().next().is_some());
    assert_eq!(app.world().resource::<RoadGraph>().segment_count(), 0);
    assert!(app.world().resource::<CommandQueue>().is_empty());
    assert!(
        app.world().resource::<CityBudget>().available_minor_units
            < DEFAULT_CITY_BUDGET_MINOR_UNITS
    );
    let counts = app.world().resource::<OutputMessageCounts>();
    assert_eq!(counts.build_outcome, 1);
    assert!(counts.last_accepted_cost.unwrap_or_default() > 0);
    assert!(counts.road_graph_changed > 0);
}

#[test]
fn incompatible_curve_junction_is_rejected_without_mutating_any_state() {
    let mut app = schedule_test_app(10.0, 100);
    assert!(
        app.world_mut()
            .resource_mut::<CommandQueue>()
            .enqueue_road_profile_segment(RoadProfileSegmentRequested {
                start: TileCoord { x: 2, y: 6 },
                end: TileCoord { x: 8, y: 6 },
                profile_id: profile_ids::SMALL_TWO_LANE_TWO_WAY,
            })
    );
    app.update();

    let budget_before = app.world().resource::<CityBudget>().available_minor_units;
    let road_segments_before = app.world().resource::<RoadGraph>().segment_count();
    assert_eq!(road_segments_before, 1);

    let crossing = RoadCurve::line(
        RoadPoint::from_tile(TileCoord { x: 5, y: 2 }),
        RoadPoint::from_tile(TileCoord { x: 5, y: 10 }),
    )
    .expect("valid crossing line");
    assert!(
        app.world_mut()
            .resource_mut::<CommandQueue>()
            .enqueue_road_curve_segment(RoadCurveSegmentRequested {
                curve: crossing,
                profile_id: profile_ids::HIGHWAY_TWO_LANE,
            })
    );
    app.update();

    assert_eq!(
        app.world().resource::<RoadGraph>().segment_count(),
        road_segments_before
    );
    assert_eq!(
        app.world()
            .resource::<RoadGeometryNetwork>()
            .segment_count(),
        0
    );
    assert_eq!(
        app.world().resource::<CityBudget>().available_minor_units,
        budget_before
    );
    assert!(matches!(
        app.world().resource::<OutputMessageCounts>().last_rejection,
        Some(BuildRejectionReason::RoadGeometry(_))
    ));
}

#[test]
fn curved_road_footprint_blocks_tile_clear_and_removes_by_logical_id() {
    let mut app = schedule_test_app(10.0, 100);
    let curve = test_quadratic_road_curve();
    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_road_curve_segment(RoadCurveSegmentRequested {
            curve,
            profile_id: profile_ids::SMALL_TWO_LANE_TWO_WAY,
        });
    app.update();

    let occupied = app
        .world()
        .resource::<RoadGeometryNetwork>()
        .occupied_tiles()
        .map(|(position, _)| *position)
        .next()
        .expect("curve must have an occupied tile");
    let segment_id = app
        .world()
        .resource::<RoadGeometryNetwork>()
        .segments()
        .next()
        .expect("curve segment")
        .id();

    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_build(BuildRequested {
            position: occupied,
            kind: BuildKind::Clear,
        });
    app.update();
    assert_eq!(
        app.world()
            .resource::<RoadGeometryNetwork>()
            .segment_count(),
        1
    );
    assert!(matches!(
        app.world().resource::<OutputMessageCounts>().last_rejection,
        Some(BuildRejectionReason::CurvedRoadRequiresSegmentRemoval)
    ));

    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_road_curve_removal(RoadCurveSegmentRemovalRequested { segment_id });
    app.update();
    assert_eq!(
        app.world()
            .resource::<RoadGeometryNetwork>()
            .segment_count(),
        0
    );
    assert!(app.world().resource::<CommandQueue>().is_empty());
}

#[test]
fn zoning_and_building_creation_can_use_curved_road_frontage() {
    let mut app = schedule_test_app(10.0, 100);
    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_road_curve_segment(RoadCurveSegmentRequested {
            curve: test_quadratic_road_curve(),
            profile_id: profile_ids::SMALL_TWO_LANE_TWO_WAY,
        });
    app.update();

    let frontage_tile = {
        let geometry = app.world().resource::<RoadGeometryNetwork>();
        let map = app.world().resource::<MapResource>();
        geometry
            .frontage_tiles()
            .find_map(|(position, contacts)| {
                (map.is_in_bounds(*position)
                    && contacts
                        .iter()
                        .any(|contact| contact.allows(ZoneKind::Residential)))
                .then_some(*position)
            })
            .expect("curve should provide in-bounds residential frontage")
    };
    {
        let mut map = app.world_mut().resource_mut::<MapResource>();
        let mut tile = map.get_mut(frontage_tile).expect("frontage tile");
        tile.zone = ZoneKind::Residential;
    }

    let lot = game_shared::LotId::from_tile(frontage_tile);
    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_create_building(game_shared::CreateBuildingRequested { lot });
    app.update();

    assert!(
        app.world()
            .resource::<BuildingSnapshot>()
            .records
            .values()
            .any(|record| record.lot == lot),
        "building registry snapshot should contain the developed lot"
    );
    assert_eq!(
        app.world().resource::<OutputMessageCounts>().last_rejection,
        None
    );
}
