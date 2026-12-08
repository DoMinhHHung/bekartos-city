use std::collections::VecDeque;

use bevy_app::{App, FixedUpdate, Plugin, Startup};
use bevy_ecs::{
    prelude::{MessageWriter, Res, ResMut, Resource, SystemSet},
    schedule::IntoScheduleConfigs,
};
use bevy_time::{Fixed, Time};
use game_shared::{
    AppConfig, BuildAction, BuildKind, BuildOutcome, BuildOutcomeStatus, BuildRejectionReason,
    BuildRequested, CityBudget, MapResource, RoadGraph, RoadGraphChanged, RoadGraphError,
    RoadSegmentRemovalRequested, RoadSegmentRequested, TileChanged, TileCoord, TimeResource,
};

/// Ordered FixedUpdate stages for the simulation tick.
///
/// Contract (stable for future demand/growth systems):
/// 1. [`SimulationFixedSet::ApplyCommands`] — drain the persistent FIFO command queue
///    and apply each command exactly once. Mutates authoritative world state and emits
///    output messages (`TileChanged`, `RoadGraphChanged`, `BuildOutcome`).
/// 2. [`SimulationFixedSet::AdvanceClock`] — advance `TimeResource` by one fixed step
///    when the clock is not paused and was configured with a valid tick rate.
///
/// Commands are never applied in Update. Client input enqueues into [`CommandQueue`]
/// during Update; the queue survives frames with zero FixedUpdate runs and is drained
/// only at the ApplyCommands boundary. If a render frame runs N fixed ticks, the queue
/// is drained once per tick in FIFO order (commands enqueued mid-frame still wait for
/// the next ApplyCommands if they arrived after the drain for that tick).
///
/// Future demand/growth systems should be scheduled after AdvanceClock (or in a new
/// set ordered after it) so they observe the post-command world and the updated clock.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimulationFixedSet {
    ApplyCommands,
    AdvanceClock,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimulationStartupSet {
    InitializeWorld,
}

/// Typed authoritative construction command. Client input enqueues these; FixedUpdate applies them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimulationCommand {
    RoadSegment(RoadSegmentRequested),
    RoadRemoval(RoadSegmentRemovalRequested),
    Build(BuildRequested),
}

/// Persistent FIFO queue of construction commands owned by the simulation layer.
///
/// Commands survive Update frames that do not run FixedUpdate. Each command is applied
/// exactly once when drained in [`SimulationFixedSet::ApplyCommands`]. Order is strict
/// FIFO enqueue order; the queue is never unordered.
#[derive(Resource, Debug, Default)]
pub struct CommandQueue {
    pending: VecDeque<SimulationCommand>,
}

impl CommandQueue {
    pub fn enqueue(&mut self, command: SimulationCommand) {
        self.pending.push_back(command);
    }

    pub fn enqueue_road_segment(&mut self, request: RoadSegmentRequested) {
        self.enqueue(SimulationCommand::RoadSegment(request));
    }

    pub fn enqueue_road_removal(&mut self, request: RoadSegmentRemovalRequested) {
        self.enqueue(SimulationCommand::RoadRemoval(request));
    }

    pub fn enqueue_build(&mut self, request: BuildRequested) {
        self.enqueue(SimulationCommand::Build(request));
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    fn drain_all(&mut self) -> VecDeque<SimulationCommand> {
        std::mem::take(&mut self.pending)
    }
}

/// Locked simulation clock policy after Startup.
///
/// `AppConfig.simulation_tick_hz` is read once when the fixed clock is configured.
/// Changing `AppConfig` afterward does not update Bevy's fixed timestep or this policy;
/// the simulation clock is intentionally immutable after startup.
#[derive(Resource, Clone, Copy, Debug)]
struct SimulationClockState {
    /// When false, FixedUpdate may still run at the fallback rate but game time stays frozen.
    advances_game_time: bool,
}

pub struct SimulationPlugin;

impl Plugin for SimulationPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AppConfig>()
            .init_resource::<MapResource>()
            .init_resource::<RoadGraph>()
            .init_resource::<CityBudget>()
            .init_resource::<TimeResource>()
            .init_resource::<CommandQueue>()
            .insert_resource(SimulationClockState {
                advances_game_time: true,
            })
            // Output messages for presentation; input no longer relies on request messages
            // as the durable queue (they may still be registered for tests/compatibility).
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
            .configure_sets(
                FixedUpdate,
                (
                    SimulationFixedSet::ApplyCommands,
                    SimulationFixedSet::AdvanceClock,
                )
                    .chain(),
            )
            .add_systems(
                Startup,
                (
                    configure_fixed_timestep,
                    initialize_map.in_set(SimulationStartupSet::InitializeWorld),
                ),
            )
            .add_systems(
                FixedUpdate,
                process_command_queue.in_set(SimulationFixedSet::ApplyCommands),
            )
            .add_systems(
                FixedUpdate,
                advance_simulation_time.in_set(SimulationFixedSet::AdvanceClock),
            );
    }
}

/// Applies `AppConfig.simulation_tick_hz` to Bevy's fixed clock exactly once at Startup.
///
/// The effective rate is locked into [`Time<Fixed>`] and [`SimulationClockState`].
/// Later mutations of `AppConfig` are ignored for both schedule cadence and game time.
fn configure_fixed_timestep(
    mut fixed: ResMut<Time<Fixed>>,
    mut clock: ResMut<SimulationClockState>,
    config: Res<AppConfig>,
) {
    let valid = config.has_valid_simulation_tick_hz();
    let hz = config.effective_simulation_tick_hz();
    if !valid {
        // One-shot warning at configuration time; never spam FixedUpdate.
        eprintln!(
            "warning: invalid AppConfig.simulation_tick_hz={}; using default {} Hz for the fixed clock and freezing game time",
            config.simulation_tick_hz, hz
        );
    }
    *fixed = Time::<Fixed>::from_hz(hz);
    clock.advances_game_time = valid;
}

fn initialize_map(mut map: ResMut<MapResource>, config: Res<AppConfig>) {
    if map.tiles.is_empty() {
        *map = MapResource::from_config(&config);
    }
}

/// Drain the entire pending FIFO queue once per fixed tick and apply each command.
///
/// Commands enqueued during this tick's drain are not applied until a later tick
/// (they are pushed after the snapshot taken by `drain_all`).
fn process_command_queue(
    mut queue: ResMut<CommandQueue>,
    mut map: ResMut<MapResource>,
    mut roads: ResMut<RoadGraph>,
    mut budget: ResMut<CityBudget>,
    mut changes: MessageWriter<TileChanged>,
    mut graph_changes: MessageWriter<RoadGraphChanged>,
    mut outcomes: MessageWriter<BuildOutcome>,
) {
    let pending = queue.drain_all();
    for command in pending {
        match command {
            SimulationCommand::RoadSegment(request) => {
                apply_one_road_segment(
                    request,
                    &mut map,
                    &mut roads,
                    &mut budget,
                    &mut changes,
                    &mut graph_changes,
                    &mut outcomes,
                );
            }
            SimulationCommand::RoadRemoval(request) => {
                apply_one_road_removal(
                    request,
                    &mut map,
                    &mut roads,
                    &mut changes,
                    &mut graph_changes,
                    &mut outcomes,
                );
            }
            SimulationCommand::Build(request) => {
                apply_one_build(
                    request,
                    &mut map,
                    &mut roads,
                    &mut changes,
                    &mut graph_changes,
                    &mut outcomes,
                );
            }
        }
    }
}

fn apply_one_road_segment(
    request: RoadSegmentRequested,
    map: &mut MapResource,
    roads: &mut RoadGraph,
    budget: &mut CityBudget,
    changes: &mut MessageWriter<TileChanged>,
    graph_changes: &mut MessageWriter<RoadGraphChanged>,
    outcomes: &mut MessageWriter<BuildOutcome>,
) {
    let action = BuildAction::PlaceRoadSegment {
        start: request.start,
        end: request.end,
        road_type: request.road_type,
    };

    match apply_road_segment(map, roads, budget, request) {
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

fn apply_one_road_removal(
    request: RoadSegmentRemovalRequested,
    map: &mut MapResource,
    roads: &mut RoadGraph,
    changes: &mut MessageWriter<TileChanged>,
    graph_changes: &mut MessageWriter<RoadGraphChanged>,
    outcomes: &mut MessageWriter<BuildOutcome>,
) {
    let action = BuildAction::RemoveRoadSegment {
        start: request.start,
        end: request.end,
    };

    match roads.remove_segment(map, request.start, request.end) {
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

fn apply_one_build(
    request: BuildRequested,
    map: &mut MapResource,
    roads: &mut RoadGraph,
    changes: &mut MessageWriter<TileChanged>,
    graph_changes: &mut MessageWriter<RoadGraphChanged>,
    outcomes: &mut MessageWriter<BuildOutcome>,
) {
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

    match apply_build_request(map, roads, request) {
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

fn advance_simulation_time(
    mut game_time: ResMut<TimeResource>,
    fixed: Res<Time<Fixed>>,
    clock: Res<SimulationClockState>,
) {
    // Invalid startup config freezes game time while the fixed schedule may still run
    // at the fallback rate. Step length always comes from Time<Fixed>, not AppConfig.
    if game_time.paused || !clock.advances_game_time {
        return;
    }
    game_time.tick = game_time.tick.saturating_add(1);
    game_time.game_seconds += fixed.delta_secs_f64() * f64::from(game_time.speed_multiplier);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::App;
    use bevy_time::{TimePlugin, TimeUpdateStrategy};
    use game_shared::{
        AppConfig, DEFAULT_CITY_BUDGET_MINOR_UNITS, DEFAULT_SIMULATION_TICK_HZ,
        MAX_SIMULATION_TICK_HZ, MIN_SIMULATION_TICK_HZ, ROAD_COST_PER_TILE_MINOR_UNITS, RoadType,
        TileCoord, TimeResource, ZoneKind,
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
    fn command_survives_frames_without_fixed_tick() {
        let mut app = App::new();
        app.insert_resource(AppConfig {
            simulation_tick_hz: 10.0,
            map_width_tiles: 12,
            map_height_tiles: 12,
            ..AppConfig::default()
        });
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(20)));
        app.add_plugins((TimePlugin, SimulationPlugin));
        app.update();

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
    }

    #[test]
    fn command_applies_exactly_once_on_fixed_tick() {
        let mut app = App::new();
        app.insert_resource(AppConfig {
            simulation_tick_hz: 10.0,
            map_width_tiles: 12,
            map_height_tiles: 12,
            ..AppConfig::default()
        });
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(20)));
        app.add_plugins((TimePlugin, SimulationPlugin));
        app.update();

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
        let mut app = App::new();
        app.insert_resource(AppConfig {
            simulation_tick_hz: 10.0,
            map_width_tiles: 12,
            map_height_tiles: 12,
            ..AppConfig::default()
        });
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(100)));
        app.add_plugins((TimePlugin, SimulationPlugin));
        app.update();

        let zone_pos = TileCoord { x: 4, y: 4 };
        let road_start = TileCoord { x: 2, y: 3 };
        let road_end = TileCoord { x: 6, y: 3 };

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

        let mut app2 = App::new();
        app2.insert_resource(AppConfig {
            simulation_tick_hz: 10.0,
            map_width_tiles: 12,
            map_height_tiles: 12,
            ..AppConfig::default()
        });
        app2.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(100)));
        app2.add_plugins((TimePlugin, SimulationPlugin));
        app2.update();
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
}
