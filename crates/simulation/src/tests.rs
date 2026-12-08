use super::*;
use bevy_app::App;
use bevy_time::{Fixed, Time, TimePlugin, TimeUpdateStrategy};
use game_shared::{
    AppConfig, DEFAULT_CITY_BUDGET_MINOR_UNITS, DEFAULT_SIMULATION_TICK_HZ, MAX_SIMULATION_TICK_HZ,
    MIN_SIMULATION_TICK_HZ, ROAD_COST_PER_TILE_MINOR_UNITS, RoadType, TileCoord, TimeResource,
    ZoneKind,
};
use std::time::Duration;

fn test_map() -> MapResource {
    MapResource::from_config(&AppConfig {
        map_width_tiles: 12,
        map_height_tiles: 12,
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
    let before = map.tiles.clone();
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
    assert_eq!(map.tiles, before);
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
                kind: BuildKind::Zone(ZoneKind::Residential),
            },
        ),
        Err(BuildRejectionReason::NoRoadAccess)
    );
    let _ = apply_road_segment(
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
            kind: BuildKind::Zone(ZoneKind::Residential),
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
fn clearing_road_or_zone_preserves_generated_elevation() {
    let mut map = test_map();
    let mut roads = RoadGraph::default();
    let mut budget = CityBudget::default();
    let pos = TileCoord { x: 3, y: 3 };
    let elev = map.get(pos).unwrap().elevation;
    let _ = apply_road_segment(
        &mut map,
        &mut roads,
        &mut budget,
        RoadSegmentRequested {
            start: pos,
            end: pos,
            road_type: RoadType::Local,
        },
    )
    .expect("road");
    let _ = apply_build_request(
        &mut map,
        &mut roads,
        BuildRequested {
            position: pos,
            kind: BuildKind::Clear,
        },
    )
    .expect("clear road");
    assert_eq!(map.get(pos).unwrap().elevation, elev);
    assert!(!map.get(pos).unwrap().has_road);
}

#[test]
fn explicit_clear_removes_zone_while_road_removal_keeps_it() {
    let mut map = test_map();
    let mut roads = RoadGraph::default();
    let mut budget = CityBudget::default();
    let road_start = TileCoord { x: 2, y: 2 };
    let road_end = TileCoord { x: 5, y: 2 };
    let zone_pos = TileCoord { x: 3, y: 3 };
    let _ = apply_road_segment(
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
    let _ = apply_build_request(
        &mut map,
        &mut roads,
        BuildRequested {
            position: zone_pos,
            kind: BuildKind::Zone(ZoneKind::Commercial),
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
    let _ = apply_build_request(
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

fn command_test_app(tick_hz: f64, frame_ms: u64) -> App {
    let mut app = App::new();
    app.insert_resource(AppConfig {
        simulation_tick_hz: tick_hz,
        map_width_tiles: 12,
        map_height_tiles: 12,
        ..AppConfig::default()
    });
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        frame_ms,
    )));
    app.add_plugins((TimePlugin, SimulationPlugin));
    app.update();
    app
}

#[test]
fn command_survives_frames_without_fixed_tick() {
    let mut app = command_test_app(10.0, 20);
    assert_eq!(app.world().resource::<TimeResource>().tick, 0);
    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_road_segment(RoadSegmentRequested {
            start: TileCoord { x: 2, y: 2 },
            end: TileCoord { x: 5, y: 2 },
            road_type: RoadType::Local,
        });
    assert_eq!(app.world().resource::<CommandQueue>().len(), 1);
    for _ in 0..4 {
        app.update();
        assert_eq!(app.world().resource::<TimeResource>().tick, 0);
        assert_eq!(app.world().resource::<CommandQueue>().len(), 1);
    }
    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 0);
    assert_eq!(
        app.world().resource::<CityBudget>().available_minor_units,
        DEFAULT_CITY_BUDGET_MINOR_UNITS
    );
}

#[test]
fn command_applies_exactly_once_on_fixed_tick() {
    let mut app = command_test_app(10.0, 20);
    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_road_segment(RoadSegmentRequested {
            start: TileCoord { x: 2, y: 2 },
            end: TileCoord { x: 5, y: 2 },
            road_type: RoadType::Local,
        });
    for _ in 0..6 {
        app.update();
    }
    assert!(app.world().resource::<TimeResource>().tick >= 1);
    assert!(app.world().resource::<CommandQueue>().is_empty());
    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 4);
    assert_eq!(
        app.world().resource::<CityBudget>().available_minor_units,
        DEFAULT_CITY_BUDGET_MINOR_UNITS - 4 * ROAD_COST_PER_TILE_MINOR_UNITS
    );
}

#[test]
fn commands_apply_in_fifo_order_affecting_acceptance() {
    let zone_pos = TileCoord { x: 4, y: 4 };
    let road_start = TileCoord { x: 2, y: 3 };
    let road_end = TileCoord { x: 6, y: 3 };

    let mut app = command_test_app(10.0, 100);
    {
        let mut q = app.world_mut().resource_mut::<CommandQueue>();
        q.enqueue_build(BuildRequested {
            position: zone_pos,
            kind: BuildKind::Zone(ZoneKind::Residential),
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

    let mut app2 = command_test_app(10.0, 100);
    {
        let mut q = app2.world_mut().resource_mut::<CommandQueue>();
        q.enqueue_road_segment(RoadSegmentRequested {
            start: road_start,
            end: road_end,
            road_type: RoadType::Local,
        });
        q.enqueue_build(BuildRequested {
            position: zone_pos,
            kind: BuildKind::Zone(ZoneKind::Residential),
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
fn multiple_fixed_ticks_in_one_frame_do_not_duplicate_command() {
    let mut app = command_test_app(10.0, 250);
    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_road_segment(RoadSegmentRequested {
            start: TileCoord { x: 1, y: 1 },
            end: TileCoord { x: 3, y: 1 },
            road_type: RoadType::Local,
        });
    app.update();
    assert!(app.world().resource::<TimeResource>().tick >= 2);
    assert!(app.world().resource::<CommandQueue>().is_empty());
    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 3);
    assert_eq!(app.world().resource::<RoadGraph>().edge_count(), 2);
    assert_eq!(
        app.world().resource::<CityBudget>().available_minor_units,
        DEFAULT_CITY_BUDGET_MINOR_UNITS - 3 * ROAD_COST_PER_TILE_MINOR_UNITS
    );
}

#[test]
fn fixed_tick_outputs_tile_and_outcome_messages() {
    use bevy_ecs::prelude::MessageReader;
    use bevy_ecs::system::SystemState;

    let mut app = command_test_app(10.0, 100);
    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_road_segment(RoadSegmentRequested {
            start: TileCoord { x: 2, y: 2 },
            end: TileCoord { x: 4, y: 2 },
            road_type: RoadType::Local,
        });
    app.update();

    let mut state: SystemState<(
        MessageReader<TileChanged>,
        MessageReader<RoadGraphChanged>,
        MessageReader<BuildOutcome>,
    )> = SystemState::new(app.world_mut());
    let (mut tiles, mut graphs, mut outcomes) = state.get_mut(app.world_mut());
    let tile_count = tiles.read().count();
    let graph_count = graphs.read().count();
    let outcome_list: Vec<_> = outcomes.read().copied().collect();
    assert!(tile_count >= 3, "expected TileChanged");
    assert!(graph_count >= 3, "expected RoadGraphChanged");
    assert_eq!(outcome_list.len(), 1);
    match &outcome_list[0].status {
        BuildOutcomeStatus::Accepted { cost_minor_units } => {
            assert_eq!(*cost_minor_units, 3 * ROAD_COST_PER_TILE_MINOR_UNITS);
        }
        other => panic!("expected Accepted, got {:?}", other),
    }
}

#[test]
fn pause_still_freezes_clock_but_commands_apply_on_fixed_schedule() {
    let mut app = command_test_app(10.0, 100);
    app.world_mut().resource_mut::<TimeResource>().paused = true;
    app.world_mut()
        .resource_mut::<CommandQueue>()
        .enqueue_road_segment(RoadSegmentRequested {
            start: TileCoord { x: 0, y: 0 },
            end: TileCoord { x: 2, y: 0 },
            road_type: RoadType::Local,
        });
    app.update();
    assert_eq!(app.world().resource::<TimeResource>().tick, 0);
    assert!(app.world().resource::<CommandQueue>().is_empty());
    assert_eq!(app.world().resource::<RoadGraph>().node_count(), 3);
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
            kind: BuildKind::Zone(ZoneKind::Residential),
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
    assert!(!roads.has_road_frontage(zone_pos));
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
            kind: BuildKind::Zone(ZoneKind::Industrial),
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

#[test]
fn bevy_app_configures_fixed_timestep_from_app_config() {
    let mut app = command_test_app(20.0, 50);
    let fixed = app.world().resource::<Time<Fixed>>();
    let expected = 1.0 / 20.0;
    assert!((fixed.delta_secs_f64() - expected).abs() < 1e-9);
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
