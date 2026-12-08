use bevy_app::{App, FixedUpdate, Plugin, Startup, Update};
use bevy_ecs::{
    prelude::{MessageReader, MessageWriter, Res, ResMut, SystemSet},
    schedule::IntoScheduleConfigs,
};
use bevy_time::{Fixed, Time};
use game_shared::{
    AppConfig, BuildAction, BuildKind, BuildOutcome, BuildOutcomeStatus, BuildRejectionReason,
    BuildRequested, CityBudget, MapResource, RoadGraph, RoadGraphChanged, RoadGraphError,
    RoadSegmentRemovalRequested, RoadSegmentRequested, TileChanged, TileCoord, TimeResource,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimulationSet {
    ApplyCommands,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimulationStartupSet {
    InitializeWorld,
}

pub struct SimulationPlugin;

impl Plugin for SimulationPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AppConfig>()
            .init_resource::<MapResource>()
            .init_resource::<RoadGraph>()
            .init_resource::<CityBudget>()
            .init_resource::<TimeResource>()
            .add_message::<BuildRequested>()
            .add_message::<RoadSegmentRequested>()
            .add_message::<RoadSegmentRemovalRequested>()
            .add_message::<RoadGraphChanged>()
            .add_message::<BuildOutcome>()
            .add_message::<TileChanged>()
            // Placeholder; configure_fixed_timestep overwrites this from AppConfig at Startup.
            .insert_resource(Time::<Fixed>::from_hz(
                AppConfig::default().simulation_tick_hz,
            ))
            .configure_sets(Startup, SimulationStartupSet::InitializeWorld)
            .configure_sets(Update, SimulationSet::ApplyCommands)
            .add_systems(
                Startup,
                (
                    configure_fixed_timestep,
                    initialize_map.in_set(SimulationStartupSet::InitializeWorld),
                ),
            )
            .add_systems(
                Update,
                (
                    apply_road_segment_requests,
                    apply_road_segment_removal_requests,
                    apply_build_requests,
                )
                    .chain()
                    .in_set(SimulationSet::ApplyCommands),
            )
            .add_systems(FixedUpdate, advance_simulation_time);
    }
}

/// Applies the configured simulation tick rate to Bevy's fixed clock.
///
/// Uses [`AppConfig::effective_simulation_tick_hz`] so invalid rates never reach
/// the scheduler. Runs at Startup so a custom `AppConfig` inserted before the
/// plugin still controls the fixed timestep.
fn configure_fixed_timestep(mut fixed: ResMut<Time<Fixed>>, config: Res<AppConfig>) {
    *fixed = Time::<Fixed>::from_hz(config.effective_simulation_tick_hz());
}

fn initialize_map(mut map: ResMut<MapResource>, config: Res<AppConfig>) {
    if map.tiles.is_empty() {
        *map = MapResource::from_config(&config);
    }
}

fn apply_road_segment_requests(
    mut requests: MessageReader<RoadSegmentRequested>,
    mut map: ResMut<MapResource>,
    mut roads: ResMut<RoadGraph>,
    mut budget: ResMut<CityBudget>,
    mut changes: MessageWriter<TileChanged>,
    mut graph_changes: MessageWriter<RoadGraphChanged>,
    mut outcomes: MessageWriter<BuildOutcome>,
) {
    for request in requests.read().copied() {
        let action = BuildAction::PlaceRoadSegment {
            start: request.start,
            end: request.end,
            road_type: request.road_type,
        };

        match apply_road_segment(&mut map, &mut roads, &mut budget, request) {
            Ok((tile_changes, cost_minor_units)) => {
                for change in tile_changes {
                    changes.write(change);
                }
                for position in segment_positions(request.start, request.end) {
                    graph_changes.write(RoadGraphChanged { position });
                }
                outcomes.write(BuildOutcome {
                    action,
                    status: BuildOutcomeStatus::Accepted { cost_minor_units },
                });
            }
            Err(reason) => {
                outcomes.write(BuildOutcome {
                    action,
                    status: BuildOutcomeStatus::Rejected(reason),
                });
            }
        }
    }
}

pub fn apply_road_segment(
    map: &mut MapResource,
    roads: &mut RoadGraph,
    budget: &mut CityBudget,
    request: RoadSegmentRequested,
) -> Result<(Vec<TileChanged>, i64), BuildRejectionReason> {
    let plan = roads
        .plan_segment(map, request.start, request.end, request.road_type)
        .map_err(BuildRejectionReason::RoadGraph)?;
    let cost = plan.cost_minor_units();

    if budget.available_minor_units < cost {
        return Err(BuildRejectionReason::InsufficientFunds);
    }

    let changes = roads.apply_segment(map, plan);
    budget.available_minor_units -= cost;
    Ok((changes, cost))
}

fn apply_road_segment_removal_requests(
    mut requests: MessageReader<RoadSegmentRemovalRequested>,
    mut map: ResMut<MapResource>,
    mut roads: ResMut<RoadGraph>,
    mut changes: MessageWriter<TileChanged>,
    mut graph_changes: MessageWriter<RoadGraphChanged>,
    mut outcomes: MessageWriter<BuildOutcome>,
) {
    for request in requests.read().copied() {
        let action = BuildAction::RemoveRoadSegment {
            start: request.start,
            end: request.end,
        };

        match roads.remove_segment(&mut map, request.start, request.end) {
            Ok(tile_changes) => {
                for change in tile_changes {
                    changes.write(change);
                }
                for position in segment_positions(request.start, request.end) {
                    graph_changes.write(RoadGraphChanged { position });
                }
                outcomes.write(BuildOutcome {
                    action,
                    status: BuildOutcomeStatus::Accepted {
                        cost_minor_units: 0,
                    },
                });
            }
            Err(error) => {
                outcomes.write(BuildOutcome {
                    action,
                    status: BuildOutcomeStatus::Rejected(BuildRejectionReason::RoadGraph(error)),
                });
            }
        }
    }
}

fn apply_build_requests(
    mut requests: MessageReader<BuildRequested>,
    mut map: ResMut<MapResource>,
    mut roads: ResMut<RoadGraph>,
    mut changes: MessageWriter<TileChanged>,
    mut graph_changes: MessageWriter<RoadGraphChanged>,
    mut outcomes: MessageWriter<BuildOutcome>,
) {
    for request in requests.read().copied() {
        let clearing_road = request.kind == BuildKind::Clear
            && map.get(request.position).is_some_and(|tile| tile.has_road);
        let action = match request.kind {
            BuildKind::Road => BuildAction::PlaceRoadSegment {
                start: request.position,
                end: request.position,
                road_type: Default::default(),
            },
            BuildKind::Zone(kind) => BuildAction::PaintZone {
                position: request.position,
                kind,
            },
            BuildKind::Clear => BuildAction::ClearTile {
                position: request.position,
            },
        };

        match apply_build_request(&mut map, &mut roads, request) {
            Ok(tile_changes) if tile_changes.is_empty() => {
                outcomes.write(BuildOutcome {
                    action,
                    status: BuildOutcomeStatus::NoChange,
                });
            }
            Ok(tile_changes) => {
                for change in tile_changes {
                    changes.write(change);
                }
                if clearing_road {
                    let position = request.position;
                    let neighbors = [
                        position
                            .x
                            .checked_sub(1)
                            .map(|x| TileCoord { x, y: position.y }),
                        position
                            .x
                            .checked_add(1)
                            .map(|x| TileCoord { x, y: position.y }),
                        position
                            .y
                            .checked_sub(1)
                            .map(|y| TileCoord { x: position.x, y }),
                        position
                            .y
                            .checked_add(1)
                            .map(|y| TileCoord { x: position.x, y }),
                        Some(position),
                    ];
                    for neighbor in neighbors.into_iter().flatten() {
                        if map.get(neighbor).is_some() {
                            graph_changes.write(RoadGraphChanged { position: neighbor });
                        }
                    }
                }
                outcomes.write(BuildOutcome {
                    action,
                    status: BuildOutcomeStatus::Accepted {
                        cost_minor_units: 0,
                    },
                });
            }
            Err(reason) => {
                outcomes.write(BuildOutcome {
                    action,
                    status: BuildOutcomeStatus::Rejected(reason),
                });
            }
        }
    }
}

pub fn apply_build_request(
    map: &mut MapResource,
    roads: &mut RoadGraph,
    request: BuildRequested,
) -> Result<Vec<TileChanged>, BuildRejectionReason> {
    let before = *map
        .get(request.position)
        .ok_or(BuildRejectionReason::RoadGraph(RoadGraphError::OutOfBounds))?;

    match request.kind {
        BuildKind::Road => Err(BuildRejectionReason::InvalidRoadCommand),
        BuildKind::Zone(kind) => {
            if before.has_road {
                return Err(BuildRejectionReason::OccupiedByRoad);
            }
            if kind != Default::default() && !roads.has_road_frontage(request.position) {
                return Err(BuildRejectionReason::NoRoadAccess);
            }
            if before.zone == kind {
                return Ok(Vec::new());
            }

            let tile = map
                .get_mut(request.position)
                .ok_or(BuildRejectionReason::RoadGraph(RoadGraphError::OutOfBounds))?;
            tile.zone = kind;
            Ok(vec![TileChanged {
                position: request.position,
                before,
                after: *tile,
            }])
        }
        BuildKind::Clear => {
            if before.has_road {
                return roads
                    .remove_road_tile(map, request.position)
                    .map_err(BuildRejectionReason::RoadGraph);
            }
            if before.zone == Default::default() {
                return Ok(Vec::new());
            }

            let tile = map
                .get_mut(request.position)
                .ok_or(BuildRejectionReason::RoadGraph(RoadGraphError::OutOfBounds))?;
            tile.zone = Default::default();
            Ok(vec![TileChanged {
                position: request.position,
                before,
                after: *tile,
            }])
        }
    }
}

fn segment_positions(start: TileCoord, end: TileCoord) -> Vec<TileCoord> {
    if start.x == end.x {
        (start.y.min(end.y)..=start.y.max(end.y))
            .map(|y| TileCoord { x: start.x, y })
            .collect()
    } else if start.y == end.y {
        (start.x.min(end.x)..=start.x.max(end.x))
            .map(|x| TileCoord { x, y: start.y })
            .collect()
    } else {
        Vec::new()
    }
}

fn advance_simulation_time(mut game_time: ResMut<TimeResource>, config: Res<AppConfig>) {
    // Invalid rates do not advance game time; the fixed clock still runs at the
    // substituted effective rate for schedule cadence only.
    if game_time.paused || !config.has_valid_simulation_tick_hz() {
        return;
    }
    game_time.tick = game_time.tick.saturating_add(1);
    game_time.game_seconds +=
        (1.0 / config.simulation_tick_hz) * f64::from(game_time.speed_multiplier);
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::{
        AppConfig, DEFAULT_CITY_BUDGET_MINOR_UNITS, DEFAULT_SIMULATION_TICK_HZ,
        ROAD_COST_PER_TILE_MINOR_UNITS, RoadType, TileCoord, TimeResource, ZoneKind,
    };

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

        let (changes, cost) = apply_road_segment(&mut map, &mut roads, &mut budget, request)
            .expect("valid road should build");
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
        let position = TileCoord { x: 4, y: 4 };

        assert_eq!(
            apply_build_request(
                &mut map,
                &mut roads,
                BuildRequested {
                    position,
                    kind: BuildKind::Zone(ZoneKind::Residential),
                }
            ),
            Err(BuildRejectionReason::NoRoadAccess)
        );
        assert_eq!(
            map.get(position).map(|tile| tile.zone),
            Some(ZoneKind::None)
        );

        let plan = roads
            .plan_segment(
                &map,
                TileCoord { x: 2, y: 3 },
                TileCoord { x: 6, y: 3 },
                RoadType::Local,
            )
            .expect("road should validate");
        roads.apply_segment(&mut map, plan);

        let changes = apply_build_request(
            &mut map,
            &mut roads,
            BuildRequested {
                position,
                kind: BuildKind::Zone(ZoneKind::Residential),
            },
        )
        .expect("zone should have road frontage");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].after.zone, ZoneKind::Residential);
    }

    #[test]
    fn clearing_road_or_zone_preserves_generated_elevation() {
        let mut map = test_map();
        let mut roads = RoadGraph::default();
        let plan = roads
            .plan_segment(
                &map,
                TileCoord { x: 2, y: 3 },
                TileCoord { x: 6, y: 3 },
                RoadType::Local,
            )
            .expect("road should validate");
        roads.apply_segment(&mut map, plan);

        let zone_position = TileCoord { x: 4, y: 4 };
        apply_build_request(
            &mut map,
            &mut roads,
            BuildRequested {
                position: zone_position,
                kind: BuildKind::Zone(ZoneKind::Residential),
            },
        )
        .expect("zone should be adjacent");

        let road_position = TileCoord { x: 3, y: 3 };
        let elevation = map
            .get(road_position)
            .expect("tile exists")
            .elevation_meters;
        let changes = apply_build_request(
            &mut map,
            &mut roads,
            BuildRequested {
                position: road_position,
                kind: BuildKind::Clear,
            },
        )
        .expect("road should be cleared");
        let change = changes
            .iter()
            .find(|change| change.position == road_position)
            .expect("selected road tile should change");

        assert!(!change.after.has_road);
        assert_eq!(
            map.get(road_position).map(|tile| tile.elevation_meters),
            Some(elevation)
        );
        assert!(roads.is_valid_for_map(&map));
    }

    #[test]
    fn effective_simulation_tick_hz_rejects_invalid_rates() {
        let valid = AppConfig {
            simulation_tick_hz: 20.0,
            ..AppConfig::default()
        };
        assert!(valid.has_valid_simulation_tick_hz());
        assert_eq!(valid.effective_simulation_tick_hz(), 20.0);

        for invalid in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let config = AppConfig {
                simulation_tick_hz: invalid,
                ..AppConfig::default()
            };
            assert!(!config.has_valid_simulation_tick_hz());
            assert_eq!(
                config.effective_simulation_tick_hz(),
                DEFAULT_SIMULATION_TICK_HZ
            );
        }
    }

    fn advance_once(game_time: &mut TimeResource, config: &AppConfig) {
        if game_time.paused || !config.has_valid_simulation_tick_hz() {
            return;
        }
        game_time.tick = game_time.tick.saturating_add(1);
        game_time.game_seconds +=
            (1.0 / config.simulation_tick_hz) * f64::from(game_time.speed_multiplier);
    }

    #[test]
    fn non_default_tick_rate_advances_game_seconds_accordingly() {
        let mut game_time = TimeResource::default();
        let config = AppConfig {
            simulation_tick_hz: 5.0,
            ..AppConfig::default()
        };

        advance_once(&mut game_time, &config);
        assert_eq!(game_time.tick, 1);
        assert!((game_time.game_seconds - 0.2).abs() < 1e-12);

        advance_once(&mut game_time, &config);
        assert_eq!(game_time.tick, 2);
        assert!((game_time.game_seconds - 0.4).abs() < 1e-12);
    }

    #[test]
    fn invalid_tick_rate_does_not_advance_game_time() {
        let mut game_time = TimeResource::default();
        for invalid in [0.0, -5.0, f64::NAN, f64::INFINITY] {
            let config = AppConfig {
                simulation_tick_hz: invalid,
                ..AppConfig::default()
            };
            advance_once(&mut game_time, &config);
            assert_eq!(game_time.tick, 0);
            assert_eq!(game_time.game_seconds, 0.0);
        }
    }

    #[test]
    fn zone_remains_after_adjacent_road_segment_removal() {
        let mut map = test_map();
        let mut roads = RoadGraph::default();
        let mut budget = CityBudget::default();
        let road_start = TileCoord { x: 2, y: 3 };
        let road_end = TileCoord { x: 6, y: 3 };
        let zone_position = TileCoord { x: 4, y: 4 };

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
        .expect("road should build");

        apply_build_request(
            &mut map,
            &mut roads,
            BuildRequested {
                position: zone_position,
                kind: BuildKind::Zone(ZoneKind::Residential),
            },
        )
        .expect("zone should place with frontage");

        assert!(roads.has_road_frontage(zone_position));
        assert_eq!(
            map.get(zone_position).map(|t| t.zone),
            Some(ZoneKind::Residential)
        );

        let changes = roads
            .remove_segment(&mut map, road_start, road_end)
            .expect("segment removal should succeed");
        assert!(!changes.is_empty());
        assert!(!roads.has_road_frontage(zone_position));
        // Player-placed zones are preserved; lost frontage leaves them unserved.
        assert_eq!(
            map.get(zone_position).map(|t| t.zone),
            Some(ZoneKind::Residential)
        );
        assert!(roads.is_valid_for_map(&map));
    }

    #[test]
    fn zone_remains_after_adjacent_road_tile_clear() {
        let mut map = test_map();
        let mut roads = RoadGraph::default();
        let mut budget = CityBudget::default();
        let road_start = TileCoord { x: 2, y: 3 };
        let road_end = TileCoord { x: 6, y: 3 };
        let zone_position = TileCoord { x: 4, y: 4 };
        // Tile that provides frontage to the zone (directly south of zone).
        let frontage_tile = TileCoord { x: 4, y: 3 };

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
        .expect("road should build");

        apply_build_request(
            &mut map,
            &mut roads,
            BuildRequested {
                position: zone_position,
                kind: BuildKind::Zone(ZoneKind::Commercial),
            },
        )
        .expect("zone should place with frontage");

        assert!(roads.has_road_frontage(zone_position));

        let changes = apply_build_request(
            &mut map,
            &mut roads,
            BuildRequested {
                position: frontage_tile,
                kind: BuildKind::Clear,
            },
        )
        .expect("frontage road tile should clear");
        assert!(
            changes
                .iter()
                .any(|c| c.position == frontage_tile && !c.after.has_road)
        );
        assert!(!roads.has_road_frontage(zone_position));
        assert_eq!(
            map.get(zone_position).map(|t| t.zone),
            Some(ZoneKind::Commercial)
        );
        assert!(roads.is_valid_for_map(&map));
    }
}
