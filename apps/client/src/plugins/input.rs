use bevy::{
    ecs::system::SystemParam,
    input::touch::Touches,
    prelude::*,
    ui_widgets::{Activate, Button},
    window::PrimaryWindow,
};
use game_shared::{
    BuildKind, BuildRequested, BuildingId, BuildingKind, CityBudget, CreateBuildingRequested,
    DemolishBuildingRequested, DemolitionApproval, LotId, MapResource, RemovalPolicy, RoadGraph,
    RoadSegmentRequested, RoadSurface, RoadType, TileCoord, TileData, ZoneDensity, ZoneKind,
    build_request_changes_zone,
};
use simulation::CommandQueue;

use super::{
    buildings::ClientBuildingIndex,
    camera::{
        CameraRigState, CameraUpdateSet, CameraZoomFrameSuppression, CityCamera, screen_to_tile_3d,
        tile_to_ground_xz,
    },
    map::{ChunkRenderCache, MapUpdateSet, RemovePresentationState, RemoveTarget},
    road_rendering::{
        CpuRoadMesh, CpuRoadMeshLayers, build_local_road_preview, cpu_mesh_to_bevy_persistent,
        replace_bevy_mesh,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildTool {
    Road,
    Zone(ZoneKind, ZoneDensity),
    PlaceBuilding,
    Clear,
}

impl BuildTool {
    const fn command_kind(self) -> Option<BuildKind> {
        match self {
            Self::Road => Some(BuildKind::Road),
            Self::Zone(kind, density) => Some(BuildKind::Zone(kind, density)),
            Self::PlaceBuilding => None,
            Self::Clear => Some(BuildKind::Clear),
        }
    }
}

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectedTool(pub BuildTool);

impl Default for SelectedTool {
    fn default() -> Self {
        Self(BuildTool::Road)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingDemolition {
    pub id: BuildingId,
    pub lot: LotId,
    pub kind: BuildingKind,
}

#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingDemolitionDialog {
    pub pending: Option<PendingDemolition>,
}

#[derive(Resource, Default)]
struct RoadDragStart(Option<TileCoord>);

const COMMAND_QUEUE_FULL_FEEDBACK_SECONDS: f32 = 3.0;

#[derive(Resource, Default)]
struct QueueFullFeedback {
    remaining_seconds: f32,
    visible: bool,
}

impl QueueFullFeedback {
    fn record_enqueue_result(&mut self, accepted: bool) {
        if !accepted {
            self.remaining_seconds = COMMAND_QUEUE_FULL_FEEDBACK_SECONDS;
        }
    }

    fn tick(&mut self, delta_seconds: f32) -> bool {
        self.remaining_seconds = (self.remaining_seconds - delta_seconds.max(0.0)).max(0.0);
        self.visible = self.remaining_seconds > 0.0;
        self.visible
    }
}

#[derive(Resource, Default)]
struct WorldInputGate {
    suppress_world_actions: bool,
    suppress_next: bool,
}

impl WorldInputGate {
    fn suppress_next_world_action(&mut self) {
        self.suppress_next = true;
    }

    fn begin_frame(&mut self, zoom_changed: bool) {
        self.suppress_world_actions = std::mem::take(&mut self.suppress_next) || zoom_changed;
    }
}

#[derive(Resource, Default)]
struct ModalChunkProtection(Option<game_shared::ChunkCoord>);

#[derive(Component)]
struct RoadPreviewVisual;

#[derive(Component, Clone, Copy)]
enum RoadPreviewMeshLayer {
    Surface,
    LaneMarkings,
    BusMarkings,
    BikeMarkings,
    TramMarkings,
}

impl RoadPreviewMeshLayer {
    const fn index(self) -> usize {
        match self {
            Self::Surface => 0,
            Self::LaneMarkings => 1,
            Self::BusMarkings => 2,
            Self::BikeMarkings => 3,
            Self::TramMarkings => 4,
        }
    }

    fn color(self, valid: bool) -> Color {
        if !valid {
            return Color::srgba(0.95, 0.16, 0.14, 0.82);
        }
        match self {
            Self::Surface => Color::srgba(0.18, 0.76, 0.34, 0.68),
            Self::LaneMarkings => Color::srgba(0.96, 0.93, 0.78, 0.94),
            Self::BusMarkings => Color::srgba(0.28, 0.55, 0.96, 0.94),
            Self::BikeMarkings => Color::srgba(0.34, 0.84, 0.48, 0.94),
            Self::TramMarkings => Color::srgba(0.96, 0.72, 0.22, 0.94),
        }
    }
}

#[derive(Component)]
struct PlacementPreviewVisual;

#[derive(Component)]
struct DemolitionModalRoot;

#[derive(Component)]
struct QueueFullFeedbackRoot;

#[derive(Component)]
struct QueueFullFeedbackText;

#[derive(SystemParam)]
struct RoadPreviewResources<'w> {
    map: Res<'w, MapResource>,
    roads: Res<'w, RoadGraph>,
    budget: Res<'w, CityBudget>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKeyAction {
    ToggleRemoveMode,
    SelectTool(BuildTool),
}

pub fn apply_tool_key_action(
    selected_tool: &mut SelectedTool,
    remove_state: &mut RemovePresentationState,
    dialog: &mut PendingDemolitionDialog,
    action: ToolKeyAction,
) {
    match action {
        ToolKeyAction::ToggleRemoveMode => {
            if dialog.pending.is_some() {
                dialog.pending = None;
                remove_state.active = false;
                remove_state.hover_target = None;
            } else {
                remove_state.active = !remove_state.active;
                if !remove_state.active {
                    remove_state.hover_target = None;
                }
            }
        }
        ToolKeyAction::SelectTool(kind) => {
            if dialog.pending.is_some() {
                return;
            }
            selected_tool.0 = kind;
            remove_state.active = false;
            remove_state.hover_target = None;
        }
    }
}

fn enqueue_selected_tool(
    queue: &mut CommandQueue,
    feedback: &mut QueueFullFeedback,
    tool: BuildTool,
    position: TileCoord,
) {
    let accepted = if let Some(kind) = tool.command_kind() {
        queue.enqueue_build(BuildRequested { position, kind })
    } else {
        queue.enqueue_create_building(CreateBuildingRequested {
            lot: LotId::from_tile(position),
        })
    };
    feedback.record_enqueue_result(accepted);
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InputUpdateSet;

pub struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SelectedTool>()
            .init_resource::<PendingDemolitionDialog>()
            .init_resource::<RoadDragStart>()
            .init_resource::<WorldInputGate>()
            .init_resource::<CameraZoomFrameSuppression>()
            .init_resource::<ModalChunkProtection>()
            .init_resource::<QueueFullFeedback>()
            .add_systems(
                Startup,
                (
                    spawn_road_preview,
                    spawn_placement_preview,
                    spawn_queue_full_feedback,
                ),
            )
            .add_systems(
                Update,
                (
                    reset_world_input_gate,
                    handle_keyboard_tool_and_remove,
                    update_remove_hover_target,
                    handle_remove_mode_click,
                    sync_demolition_modal_ui,
                    send_mouse_build_requests,
                    begin_mouse_road_drag,
                    finish_mouse_road_drag,
                    send_touch_build_requests,
                    update_road_preview,
                    update_placement_preview,
                    update_queue_full_feedback,
                )
                    .chain()
                    .in_set(InputUpdateSet)
                    .after(CameraUpdateSet)
                    .before(MapUpdateSet),
            );
    }
}

fn spawn_road_preview(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands
        .spawn((Transform::default(), Visibility::Hidden, RoadPreviewVisual))
        .with_children(|parent| {
            for layer in [
                RoadPreviewMeshLayer::Surface,
                RoadPreviewMeshLayer::LaneMarkings,
                RoadPreviewMeshLayer::BusMarkings,
                RoadPreviewMeshLayer::BikeMarkings,
                RoadPreviewMeshLayer::TramMarkings,
            ] {
                let empty = CpuRoadMesh::new(RoadSurface::Asphalt);
                let mesh = meshes.add(cpu_mesh_to_bevy_persistent(empty));
                let material = materials.add(StandardMaterial {
                    base_color: layer.color(true),
                    unlit: true,
                    alpha_mode: AlphaMode::Blend,
                    ..default()
                });
                parent.spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(material),
                    Transform::default(),
                    Visibility::Inherited,
                    layer,
                ));
            }
        });
}

fn spawn_placement_preview(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(1.0, 0.20, 1.0))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgba(0.2, 0.85, 0.35, 0.28),
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        })),
        Transform::from_xyz(0.0, 0.30, 0.0),
        Visibility::Hidden,
        PlacementPreviewVisual,
    ));
}

fn spawn_queue_full_feedback(mut commands: Commands) {
    commands
        .spawn((
            QueueFullFeedbackRoot,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(24.0),
                left: Val::Percent(50.0),
                margin: UiRect::left(Val::Px(-210.0)),
                width: Val::Px(420.0),
                padding: UiRect::all(Val::Px(12.0)),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                display: Display::None,
                ..default()
            },
            BackgroundColor(Color::srgba(0.58, 0.08, 0.06, 0.96)),
            BorderColor::all(Color::srgb(0.92, 0.32, 0.25)),
        ))
        .with_children(|root| {
            root.spawn((
                QueueFullFeedbackText,
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(15.0),
                    ..default()
                },
                TextColor(Color::WHITE),
            ));
        });
}

fn update_queue_full_feedback(
    time: Res<Time>,
    mut feedback: ResMut<QueueFullFeedback>,
    mut roots: Query<&mut Node, With<QueueFullFeedbackRoot>>,
    mut labels: Query<&mut Text, With<QueueFullFeedbackText>>,
) {
    let was_visible = feedback.visible;
    let is_visible = feedback.tick(time.delta_secs());
    if was_visible == is_visible {
        return;
    }
    for mut node in &mut roots {
        node.display = if is_visible {
            Display::Flex
        } else {
            Display::None
        };
    }
    for mut label in &mut labels {
        *label = if is_visible {
            Text::new("Command queue is full. Wait for pending actions, then retry.")
        } else {
            Text::new("")
        };
    }
}

fn reset_world_input_gate(
    mut gate: ResMut<WorldInputGate>,
    mut zoom_suppression: ResMut<CameraZoomFrameSuppression>,
) {
    gate.begin_frame(std::mem::take(&mut zoom_suppression.suppress_world_actions));
}

#[allow(clippy::too_many_arguments)]
fn handle_keyboard_tool_and_remove(
    keyboard: Res<ButtonInput<KeyCode>>,
    mut selected_tool: ResMut<SelectedTool>,
    mut remove_state: ResMut<RemovePresentationState>,
    mut dialog: ResMut<PendingDemolitionDialog>,
    mut drag_start: ResMut<RoadDragStart>,
    mut cache: ResMut<ChunkRenderCache>,
    map: Res<MapResource>,
    mut gate: ResMut<WorldInputGate>,
) {
    if keyboard.just_pressed(KeyCode::KeyR) {
        gate.suppress_world_actions = true;
        if let Some(start) = drag_start.0.take()
            && let Some(chunk) = map.chunk_of(start)
        {
            cache.road_drag_protected.remove(&chunk);
        }
        apply_tool_key_action(
            &mut selected_tool,
            &mut remove_state,
            &mut dialog,
            ToolKeyAction::ToggleRemoveMode,
        );
        return;
    }

    let chosen = if keyboard.just_pressed(KeyCode::Digit1) {
        Some(BuildTool::Road)
    } else if keyboard.just_pressed(KeyCode::Digit2) {
        Some(BuildTool::Zone(ZoneKind::Residential, ZoneDensity::Low))
    } else if keyboard.just_pressed(KeyCode::Digit3) {
        Some(BuildTool::Zone(ZoneKind::Residential, ZoneDensity::High))
    } else if keyboard.just_pressed(KeyCode::Digit4) {
        Some(BuildTool::Zone(ZoneKind::Commercial, ZoneDensity::Low))
    } else if keyboard.just_pressed(KeyCode::Digit5) {
        Some(BuildTool::Zone(ZoneKind::Commercial, ZoneDensity::High))
    } else if keyboard.just_pressed(KeyCode::Digit6) {
        Some(BuildTool::Zone(ZoneKind::Industrial, ZoneDensity::Low))
    } else if keyboard.just_pressed(KeyCode::Digit7) {
        Some(BuildTool::Zone(ZoneKind::Industrial, ZoneDensity::High))
    } else if keyboard.just_pressed(KeyCode::Digit8) {
        Some(BuildTool::PlaceBuilding)
    } else if keyboard.just_pressed(KeyCode::Digit0) {
        Some(BuildTool::Clear)
    } else {
        None
    };

    if let Some(kind) = chosen {
        gate.suppress_world_actions = true;
        if let Some(start) = drag_start.0.take()
            && let Some(chunk) = map.chunk_of(start)
        {
            cache.road_drag_protected.remove(&chunk);
        }
        apply_tool_key_action(
            &mut selected_tool,
            &mut remove_state,
            &mut dialog,
            ToolKeyAction::SelectTool(kind),
        );
    }
}

fn resolve_remove_target(
    tile: TileCoord,
    map: &MapResource,
    roads: &RoadGraph,
    buildings: &ClientBuildingIndex,
) -> Option<RemoveTarget> {
    let lot = LotId::from_tile(tile);
    if let Some(id) = buildings.id_at_lot(lot)
        && buildings.contains_id(id)
    {
        return Some(RemoveTarget::Building(id));
    }
    if roads.has_road_tile(tile) {
        return Some(RemoveTarget::Road(tile));
    }
    if map.tile(tile).is_some_and(|t| t.zone != ZoneKind::None) {
        return Some(RemoveTarget::Zone(tile));
    }
    None
}

fn update_remove_hover_target(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &Transform), With<CityCamera>>,
    map: Res<MapResource>,
    roads: Res<RoadGraph>,
    buildings: Res<ClientBuildingIndex>,
    dialog: Res<PendingDemolitionDialog>,
    mut remove_state: ResMut<RemovePresentationState>,
) {
    if !remove_state.active {
        if remove_state.hover_target.is_some() {
            remove_state.hover_target = None;
        }
        return;
    }
    if dialog.pending.is_some() {
        if remove_state.hover_target.is_some() {
            remove_state.hover_target = None;
        }
        return;
    }

    let Some(cursor_position) = window.cursor_position() else {
        if remove_state.hover_target.is_some() {
            remove_state.hover_target = None;
        }
        return;
    };
    let (camera_ref, camera_transform) = *camera;
    let camera_global = GlobalTransform::from(*camera_transform);
    let Some(tile) = screen_to_tile_3d(camera_ref, &camera_global, cursor_position, &map) else {
        remove_state.hover_target = None;
        return;
    };

    let target = resolve_remove_target(tile, &map, &roads, &buildings);
    if remove_state.hover_target != target {
        remove_state.hover_target = target;
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_remove_mode_click(
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    touches: Res<Touches>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &Transform), With<CityCamera>>,
    map: Res<MapResource>,
    roads: Res<RoadGraph>,
    buildings: Res<ClientBuildingIndex>,
    remove_state: Res<RemovePresentationState>,
    gate: Res<WorldInputGate>,
    mut dialog: ResMut<PendingDemolitionDialog>,
    mut queue: ResMut<CommandQueue>,
    mut feedback: ResMut<QueueFullFeedback>,
) {
    if gate.suppress_world_actions || !remove_state.active || dialog.pending.is_some() {
        return;
    }

    let pointer = if mouse_buttons.just_pressed(MouseButton::Left) {
        window.cursor_position()
    } else {
        touches
            .iter_just_pressed()
            .next()
            .map(|touch| touch.position())
    };
    let Some(pointer) = pointer else {
        return;
    };
    let (camera_ref, camera_transform) = *camera;
    let camera_global = GlobalTransform::from(*camera_transform);
    let Some(tile) = screen_to_tile_3d(camera_ref, &camera_global, pointer, &map) else {
        return;
    };
    let Some(target) = resolve_remove_target(tile, &map, &roads, &buildings) else {
        return;
    };

    match target {
        RemoveTarget::Road(position) | RemoveTarget::Zone(position) => {
            let accepted = queue.enqueue_build(BuildRequested {
                position,
                kind: BuildKind::Remove,
            });
            feedback.record_enqueue_result(accepted);
        }
        RemoveTarget::Building(id) => {
            let Some(entry) = buildings.get(id).copied() else {
                return;
            };
            match entry.removal_policy {
                RemovalPolicy::Immediate => {
                    let accepted = queue.enqueue_demolish_building(DemolishBuildingRequested {
                        id,
                        approval: DemolitionApproval::NotRequired,
                    });
                    feedback.record_enqueue_result(accepted);
                }
                RemovalPolicy::RequireConfirmation => {
                    dialog.pending = Some(PendingDemolition {
                        id: entry.id,
                        lot: entry.lot,
                        kind: entry.state.kind,
                    });
                }
            }
        }
    }
}

fn sync_demolition_modal_ui(
    mut commands: Commands,
    dialog: Res<PendingDemolitionDialog>,
    map: Res<MapResource>,
    mut cache: ResMut<ChunkRenderCache>,
    mut protection: ResMut<ModalChunkProtection>,
    existing_modals: Query<Entity, With<DemolitionModalRoot>>,
) {
    if !dialog.is_changed() {
        return;
    }

    for entity in &existing_modals {
        commands.entity(entity).despawn();
    }
    if let Some(previous) = protection.0.take() {
        cache.modal_protected.remove(&previous);
    }

    let Some(pending) = dialog.pending else {
        return;
    };

    if let Some(chunk) = map.chunk_of(pending.lot.tile()) {
        cache.modal_protected.insert(chunk);
        protection.0 = Some(chunk);
    }

    commands
        .spawn((
            DemolitionModalRoot,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(24.0),
                left: Val::Percent(50.0),
                margin: UiRect::left(Val::Px(-180.0)),
                width: Val::Px(360.0),
                padding: UiRect::all(Val::Px(16.0)),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(12.0),
                border: UiRect::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.08, 0.09, 0.12, 0.96)),
            BorderColor::all(Color::srgb(0.85, 0.25, 0.22)),
        ))
        .with_children(|root| {
            root.spawn((
                Text::new(format!(
                    "Demolish {:?} Building #{}?",
                    pending.kind,
                    pending.id.get()
                )),
                TextFont {
                    font_size: FontSize::Px(16.0),
                    ..default()
                },
                TextColor(Color::WHITE),
            ));

            root.spawn(Node {
                flex_direction: FlexDirection::Row,
                justify_content: JustifyContent::FlexEnd,
                column_gap: Val::Px(10.0),
                ..default()
            })
            .with_children(|buttons| {
                buttons
                    .spawn((
                        Button,
                        Node {
                            padding: UiRect::axes(Val::Px(14.0), Val::Px(8.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.78, 0.18, 0.16)),
                    ))
                    .observe(confirm_demolition)
                    .with_children(|btn| {
                        btn.spawn((
                            Text::new("Yes, Demolish"),
                            TextFont {
                                font_size: FontSize::Px(14.0),
                                ..default()
                            },
                            TextColor(Color::WHITE),
                        ));
                    });

                buttons
                    .spawn((
                        Button,
                        Node {
                            padding: UiRect::axes(Val::Px(14.0), Val::Px(8.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.24, 0.26, 0.30)),
                    ))
                    .observe(cancel_demolition)
                    .with_children(|btn| {
                        btn.spawn((
                            Text::new("No"),
                            TextFont {
                                font_size: FontSize::Px(14.0),
                                ..default()
                            },
                            TextColor(Color::WHITE),
                        ));
                    });
            });
        });
}

fn confirm_demolition(
    _activate: On<Activate>,
    mut dialog: ResMut<PendingDemolitionDialog>,
    mut gate: ResMut<WorldInputGate>,
    buildings: Res<ClientBuildingIndex>,
    mut queue: ResMut<CommandQueue>,
    mut feedback: ResMut<QueueFullFeedback>,
) {
    gate.suppress_next_world_action();
    let Some(pending) = dialog.pending else {
        return;
    };
    if buildings
        .get(pending.id)
        .is_some_and(|entry| entry.lot == pending.lot)
    {
        let accepted = queue.enqueue_demolish_building(DemolishBuildingRequested {
            id: pending.id,
            approval: DemolitionApproval::Confirmed,
        });
        feedback.record_enqueue_result(accepted);
    }
    dialog.pending = None;
}

fn cancel_demolition(
    _activate: On<Activate>,
    mut dialog: ResMut<PendingDemolitionDialog>,
    mut gate: ResMut<WorldInputGate>,
) {
    gate.suppress_next_world_action();
    dialog.pending = None;
}

#[allow(clippy::too_many_arguments)]
fn send_mouse_build_requests(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<&Camera, With<CityCamera>>,
    rig: Res<CameraRigState>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    selected_tool: Res<SelectedTool>,
    remove_state: Res<RemovePresentationState>,
    dialog: Res<PendingDemolitionDialog>,
    map: Res<MapResource>,
    mut queue: ResMut<CommandQueue>,
    mut feedback: ResMut<QueueFullFeedback>,
    gate: Res<WorldInputGate>,
) {
    if gate.suppress_world_actions {
        return;
    }
    if remove_state.active
        || dialog.pending.is_some()
        || !mouse_buttons.just_pressed(MouseButton::Left)
        || selected_tool.0 == BuildTool::Road
    {
        return;
    }

    let camera_ref = *camera;
    let camera_transform = GlobalTransform::from(rig.compute_transform());
    let Some(cursor_position) = window.cursor_position() else {
        return;
    };
    let Some(position) = screen_to_tile_3d(camera_ref, &camera_transform, cursor_position, &map)
    else {
        return;
    };

    enqueue_selected_tool(&mut queue, &mut feedback, selected_tool.0, position);
}

#[allow(clippy::too_many_arguments)]
fn begin_mouse_road_drag(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<&Camera, With<CityCamera>>,
    rig: Res<CameraRigState>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    selected_tool: Res<SelectedTool>,
    remove_state: Res<RemovePresentationState>,
    dialog: Res<PendingDemolitionDialog>,
    map: Res<MapResource>,
    mut drag_start: ResMut<RoadDragStart>,
    mut cache: ResMut<ChunkRenderCache>,
    gate: Res<WorldInputGate>,
) {
    if gate.suppress_world_actions {
        return;
    }
    if !mouse_buttons.just_pressed(MouseButton::Left) {
        return;
    }

    if let Some(previous) = drag_start.0.take()
        && let Some(chunk) = map.chunk_of(previous)
    {
        cache.road_drag_protected.remove(&chunk);
    }
    if remove_state.active || dialog.pending.is_some() || selected_tool.0 != BuildTool::Road {
        return;
    }

    let camera_ref = *camera;
    let camera_transform = GlobalTransform::from(rig.compute_transform());
    if let Some(position) = window
        .cursor_position()
        .and_then(|cursor| screen_to_tile_3d(camera_ref, &camera_transform, cursor, &map))
    {
        drag_start.0 = Some(position);
        if let Some(chunk) = map.chunk_of(position) {
            cache.road_drag_protected.insert(chunk);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn finish_mouse_road_drag(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<&Camera, With<CityCamera>>,
    rig: Res<CameraRigState>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    remove_state: Res<RemovePresentationState>,
    dialog: Res<PendingDemolitionDialog>,
    map: Res<MapResource>,
    mut drag_start: ResMut<RoadDragStart>,
    mut cache: ResMut<ChunkRenderCache>,
    mut queue: ResMut<CommandQueue>,
    mut feedback: ResMut<QueueFullFeedback>,
    gate: Res<WorldInputGate>,
) {
    if gate.suppress_world_actions {
        return;
    }
    if !mouse_buttons.just_released(MouseButton::Left) {
        return;
    }

    let Some(start) = drag_start.0.take() else {
        return;
    };
    if let Some(chunk) = map.chunk_of(start) {
        cache.road_drag_protected.remove(&chunk);
    }
    if remove_state.active || dialog.pending.is_some() {
        return;
    }

    let camera_ref = *camera;
    let camera_transform = GlobalTransform::from(rig.compute_transform());
    if let Some(end) = window
        .cursor_position()
        .and_then(|cursor| screen_to_tile_3d(camera_ref, &camera_transform, cursor, &map))
    {
        let accepted = queue.enqueue_road_segment(RoadSegmentRequested {
            start,
            end,
            road_type: RoadType::Local,
        });
        feedback.record_enqueue_result(accepted);
    }
}

#[allow(clippy::too_many_arguments)]
fn send_touch_build_requests(
    camera: Single<&Camera, With<CityCamera>>,
    rig: Res<CameraRigState>,
    touches: Res<Touches>,
    selected_tool: Res<SelectedTool>,
    remove_state: Res<RemovePresentationState>,
    dialog: Res<PendingDemolitionDialog>,
    map: Res<MapResource>,
    mut drag_start: ResMut<RoadDragStart>,
    mut cache: ResMut<ChunkRenderCache>,
    mut queue: ResMut<CommandQueue>,
    mut feedback: ResMut<QueueFullFeedback>,
    gate: Res<WorldInputGate>,
) {
    if gate.suppress_world_actions {
        return;
    }
    if remove_state.active || dialog.pending.is_some() {
        if let Some(start) = drag_start.0.take()
            && let Some(chunk) = map.chunk_of(start)
        {
            cache.road_drag_protected.remove(&chunk);
        }
        return;
    }

    let camera_ref = *camera;
    let camera_transform = GlobalTransform::from(rig.compute_transform());
    if selected_tool.0 != BuildTool::Road
        && let Some(start) = drag_start.0.take()
        && let Some(chunk) = map.chunk_of(start)
    {
        cache.road_drag_protected.remove(&chunk);
    }

    for touch in touches.iter_just_pressed() {
        let Some(position) =
            screen_to_tile_3d(camera_ref, &camera_transform, touch.position(), &map)
        else {
            continue;
        };

        if selected_tool.0 == BuildTool::Road {
            if let Some(start) = drag_start.0.take() {
                if let Some(chunk) = map.chunk_of(start) {
                    cache.road_drag_protected.remove(&chunk);
                }
                let accepted = queue.enqueue_road_segment(RoadSegmentRequested {
                    start,
                    end: position,
                    road_type: RoadType::Local,
                });
                feedback.record_enqueue_result(accepted);
            } else {
                drag_start.0 = Some(position);
                if let Some(chunk) = map.chunk_of(position) {
                    cache.road_drag_protected.insert(chunk);
                }
            }
        } else {
            enqueue_selected_tool(&mut queue, &mut feedback, selected_tool.0, position);
        }
    }
}

fn road_preview_is_valid(
    roads: &RoadGraph,
    map: &MapResource,
    budget: &CityBudget,
    start: TileCoord,
    end: TileCoord,
) -> bool {
    if start == end || (start.x != end.x && start.y != end.y) {
        return false;
    }

    roads
        .plan_segment(map, start, end, RoadType::Local)
        .is_ok_and(|plan| plan.cost_minor_units() <= budget.available_minor_units)
}

#[allow(clippy::too_many_arguments)]
fn update_road_preview(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<&Camera, With<CityCamera>>,
    rig: Res<CameraRigState>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    selected_tool: Res<SelectedTool>,
    remove_state: Res<RemovePresentationState>,
    dialog: Res<PendingDemolitionDialog>,
    drag_start: Res<RoadDragStart>,
    world: RoadPreviewResources<'_>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    preview: Single<(&mut Transform, &mut Visibility, &Children), With<RoadPreviewVisual>>,
    preview_layers: Query<(
        &RoadPreviewMeshLayer,
        &Mesh3d,
        &MeshMaterial3d<StandardMaterial>,
    )>,
    mut preview_cache: Local<Option<(TileCoord, TileCoord, bool)>>,
) {
    let (mut transform, mut visibility, children) = preview.into_inner();

    if remove_state.active
        || dialog.pending.is_some()
        || selected_tool.0 != BuildTool::Road
        || !mouse_buttons.pressed(MouseButton::Left)
    {
        visibility.set_if_neq(Visibility::Hidden);
        *preview_cache = None;
        return;
    }

    let Some(start) = drag_start.0 else {
        visibility.set_if_neq(Visibility::Hidden);
        *preview_cache = None;
        return;
    };
    let camera_ref = *camera;
    let camera_transform = GlobalTransform::from(rig.compute_transform());
    let Some(end) = window
        .cursor_position()
        .and_then(|cursor| screen_to_tile_3d(camera_ref, &camera_transform, cursor, &world.map))
    else {
        visibility.set_if_neq(Visibility::Hidden);
        *preview_cache = None;
        return;
    };

    if start == end {
        visibility.set_if_neq(Visibility::Hidden);
        *preview_cache = None;
        return;
    }

    let cached = *preview_cache;
    let endpoints_changed = cached.map(|(old_start, old_end, _)| (old_start, old_end))
        != Some((start, end));
    let validity_inputs_changed =
        world.roads.is_changed() || world.budget.is_changed() || world.map.is_changed();
    let valid = if let Some((old_start, old_end, old_valid))
        = cached.filter(|(old_start, old_end, _)| *old_start == start && *old_end == end)
        && !validity_inputs_changed
    {
        old_valid
    } else {
        road_preview_is_valid(&world.roads, &world.map, &world.budget, start, end)
    };
    let validity_changed = cached.map(|(_, _, old_valid)| old_valid) != Some(valid);

    if endpoints_changed {
        let Ok(geometry) = build_local_road_preview(&world.map, start, end) else {
            visibility.set_if_neq(Visibility::Hidden);
            *preview_cache = None;
            return;
        };
        let mut next_transform = *transform;
        next_transform.translation = geometry.origin;
        next_transform.rotation = Quat::IDENTITY;
        next_transform.scale = Vec3::ONE;
        transform.set_if_neq(next_transform);

        let CpuRoadMeshLayers {
            surface,
            lane_markings,
            bus_markings,
            bike_markings,
            tram_markings,
        } = geometry.layers;
        let mut layer_meshes = [
            Some(surface),
            Some(lane_markings),
            Some(bus_markings),
            Some(bike_markings),
            Some(tram_markings),
        ];

        for child in children.iter() {
            let Ok((layer, mesh_handle, _)) = preview_layers.get(child) else {
                continue;
            };
            if let Some(cpu_mesh) = layer_meshes[layer.index()].take()
                && let Some(mut mesh) = meshes.get_mut(&mesh_handle.0)
            {
                replace_bevy_mesh(&mut mesh, cpu_mesh);
            }
        }
    }

    if validity_changed {
        for child in children.iter() {
            let Ok((layer, _, material_handle)) = preview_layers.get(child) else {
                continue;
            };
            if let Some(mut material) = materials.get_mut(&material_handle.0) {
                material.base_color = layer.color(valid);
            }
        }
    }

    *preview_cache = Some((start, end, valid));
    visibility.set_if_neq(Visibility::Visible);
}

fn occupied_lot_would_reject_preview(has_building: bool, tile: TileData, kind: BuildKind) -> bool {
    has_building && build_request_changes_zone(tile, kind)
}

#[allow(clippy::too_many_arguments)]
fn update_placement_preview(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<&Camera, With<CityCamera>>,
    rig: Res<CameraRigState>,
    selected_tool: Res<SelectedTool>,
    remove_state: Res<RemovePresentationState>,
    dialog: Res<PendingDemolitionDialog>,
    map: Res<MapResource>,
    roads: Res<RoadGraph>,
    buildings: Res<ClientBuildingIndex>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    preview: Single<
        (
            &mut Transform,
            &MeshMaterial3d<StandardMaterial>,
            &mut Visibility,
        ),
        With<PlacementPreviewVisual>,
    >,
) {
    let (mut transform, mat_handle, mut visibility) = preview.into_inner();

    if remove_state.active || dialog.pending.is_some() || selected_tool.0 == BuildTool::Road {
        *visibility = Visibility::Hidden;
        return;
    }

    let Some(cursor_position) = window.cursor_position() else {
        *visibility = Visibility::Hidden;
        return;
    };
    let camera_ref = *camera;
    let camera_transform = GlobalTransform::from(rig.compute_transform());
    let Some(position) = screen_to_tile_3d(camera_ref, &camera_transform, cursor_position, &map)
    else {
        *visibility = Visibility::Hidden;
        return;
    };
    let (Some(xz), Some(tile)) = (tile_to_ground_xz(position, &map), map.tile(position)) else {
        *visibility = Visibility::Hidden;
        return;
    };

    let (valid, valid_color) = match selected_tool.0 {
        BuildTool::Zone(kind, density) => {
            let lot = LotId::from_tile(position);
            let occupied_lot_change = occupied_lot_would_reject_preview(
                buildings.id_at_lot(lot).is_some(),
                tile,
                BuildKind::Zone(kind, density),
            );
            let valid = !tile.has_road
                && (kind == ZoneKind::None || roads.has_road_frontage_for(position, kind))
                && !occupied_lot_change;
            let color = match (kind, density) {
                (ZoneKind::Residential, ZoneDensity::Low) => Color::srgba(0.18, 0.78, 0.34, 0.34),
                (ZoneKind::Residential, ZoneDensity::High) => Color::srgba(0.10, 0.55, 0.22, 0.34),
                (ZoneKind::Commercial, ZoneDensity::Low) => Color::srgba(0.20, 0.48, 0.94, 0.34),
                (ZoneKind::Commercial, ZoneDensity::High) => Color::srgba(0.12, 0.30, 0.65, 0.34),
                (ZoneKind::Industrial, ZoneDensity::Low) => Color::srgba(0.94, 0.66, 0.20, 0.34),
                (ZoneKind::Industrial, ZoneDensity::High) => Color::srgba(0.70, 0.48, 0.14, 0.34),
                (ZoneKind::None, _) => Color::srgba(0.65, 0.65, 0.65, 0.25),
            };
            (valid, color)
        }
        BuildTool::PlaceBuilding => {
            let lot = LotId::from_tile(position);
            let valid =
                lot.developable_zone(&map, &roads).is_ok() && buildings.id_at_lot(lot).is_none();
            (valid, Color::srgba(0.24, 0.86, 0.52, 0.42))
        }
        BuildTool::Clear => {
            let lot = LotId::from_tile(position);
            let occupied_lot_change = occupied_lot_would_reject_preview(
                buildings.id_at_lot(lot).is_some(),
                tile,
                BuildKind::Clear,
            );
            (
                (tile.has_road || tile.zone != ZoneKind::None || tile.density != ZoneDensity::Low)
                    && !occupied_lot_change,
                Color::srgba(0.85, 0.85, 0.88, 0.32),
            )
        }
        BuildTool::Road => (false, Color::srgba(0.0, 0.0, 0.0, 0.0)),
    };

    if let Some(mut mat) = materials.get_mut(&mat_handle.0) {
        mat.base_color = if valid {
            valid_color
        } else {
            Color::srgba(0.95, 0.14, 0.12, 0.60)
        };
    }

    let footprint = (map.tile_size_meters * 0.86).max(1.0);
    transform.translation = Vec3::new(xz.x, 0.30, xz.y);
    transform.scale = Vec3::new(footprint, 1.0, footprint);
    transform.rotation = Quat::IDENTITY;
    *visibility = Visibility::Visible;
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::TileData;

    #[test]
    fn road_preview_keeps_axis_plan_and_budget_validity_rules() {
        let map = MapResource::new(32, 32, 16.0);
        let roads = RoadGraph::default();
        let funded = CityBudget {
            available_minor_units: i64::MAX,
        };
        let start = TileCoord { x: 4, y: 8 };
        let end = TileCoord { x: 8, y: 8 };

        assert!(road_preview_is_valid(&roads, &map, &funded, start, end));
        assert!(!road_preview_is_valid(
            &roads,
            &map,
            &funded,
            start,
            TileCoord { x: 8, y: 12 }
        ));
        assert!(!road_preview_is_valid(&roads, &map, &funded, start, start));

        let unfunded = CityBudget {
            available_minor_units: 0,
        };
        assert!(!road_preview_is_valid(&roads, &map, &unfunded, start, end));
    }

    #[test]
    fn queue_full_feedback_appears_on_rejection_and_expires() {
        let mut feedback = QueueFullFeedback::default();
        assert!(!feedback.tick(0.1));

        feedback.record_enqueue_result(false);
        assert!(feedback.tick(0.0));
        assert!(feedback.tick(COMMAND_QUEUE_FULL_FEEDBACK_SECONDS - 0.1));
        assert!(!feedback.tick(0.2));

        feedback.record_enqueue_result(true);
        assert!(!feedback.tick(0.1));
    }

    #[test]
    fn repeated_queue_rejections_refresh_feedback_but_success_does_not() {
        let mut queue = CommandQueue::default();
        let mut feedback = QueueFullFeedback::default();
        let position = TileCoord { x: 2, y: 3 };
        let duration = COMMAND_QUEUE_FULL_FEEDBACK_SECONDS;

        enqueue_selected_tool(
            &mut queue,
            &mut feedback,
            BuildTool::PlaceBuilding,
            position,
        );
        assert_eq!(queue.len(), 1);
        assert!(!feedback.tick(0.0));
        while queue.len() < simulation::MAX_PENDING_COMMANDS {
            assert!(queue.enqueue_build(BuildRequested {
                position,
                kind: BuildKind::Clear,
            }));
        }

        enqueue_selected_tool(&mut queue, &mut feedback, BuildTool::Clear, position);
        assert!(feedback.tick(duration - 1.0));
        enqueue_selected_tool(
            &mut queue,
            &mut feedback,
            BuildTool::PlaceBuilding,
            position,
        );
        assert_eq!(queue.len(), simulation::MAX_PENDING_COMMANDS);
        assert!(feedback.tick(duration - 1.0));

        let mut available_queue = CommandQueue::default();
        enqueue_selected_tool(
            &mut available_queue,
            &mut feedback,
            BuildTool::Clear,
            position,
        );
        assert_eq!(available_queue.len(), 1);
        assert!(feedback.tick(0.0));
        assert!(!feedback.tick(1.0));
    }

    #[test]
    fn queue_full_feedback_system_shows_and_clears_the_banner() {
        use std::time::Duration;

        fn banner(world: &mut World) -> (Display, String) {
            let display = world
                .query_filtered::<&Node, With<QueueFullFeedbackRoot>>()
                .single(world)
                .expect("one feedback banner")
                .display;
            let label = world
                .query_filtered::<&Text, With<QueueFullFeedbackText>>()
                .single(world)
                .expect("one feedback label");
            (display, label.0.clone())
        }

        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<QueueFullFeedback>()
            .add_systems(Startup, spawn_queue_full_feedback)
            .add_systems(Update, update_queue_full_feedback);
        app.update();
        assert_eq!(banner(app.world_mut()), (Display::None, String::new()));

        app.world_mut()
            .resource_mut::<QueueFullFeedback>()
            .record_enqueue_result(false);
        app.update();
        let (display, label) = banner(app.world_mut());
        assert_eq!(display, Display::Flex);
        assert!(label.contains("Command queue is full"));

        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(COMMAND_QUEUE_FULL_FEEDBACK_SECONDS));
        app.update();
        assert_eq!(banner(app.world_mut()), (Display::None, String::new()));
    }

    #[test]
    fn dialog_activation_suppresses_only_the_world_input_frame_that_closes_it() {
        let mut gate = WorldInputGate::default();
        gate.suppress_next_world_action();
        gate.begin_frame(false);
        assert!(gate.suppress_world_actions);
        gate.begin_frame(false);
        assert!(!gate.suppress_world_actions);
    }

    #[test]
    fn zoom_suppression_is_consumed_by_the_current_world_input_frame() {
        let mut gate = WorldInputGate::default();
        gate.begin_frame(true);
        assert!(gate.suppress_world_actions);
        gate.begin_frame(false);
        assert!(!gate.suppress_world_actions);
    }

    #[test]
    fn occupied_lot_preview_only_rejects_mutations_not_noops() {
        let tile = TileData {
            zone: ZoneKind::Residential,
            density: ZoneDensity::Low,
            ..default()
        };
        assert!(!occupied_lot_would_reject_preview(
            true,
            tile,
            BuildKind::Zone(ZoneKind::Residential, ZoneDensity::Low)
        ));
        assert!(occupied_lot_would_reject_preview(
            true,
            tile,
            BuildKind::Zone(ZoneKind::Commercial, ZoneDensity::High)
        ));
        assert!(occupied_lot_would_reject_preview(
            true,
            tile,
            BuildKind::Clear
        ));
        assert!(!occupied_lot_would_reject_preview(
            false,
            tile,
            BuildKind::Zone(ZoneKind::Commercial, ZoneDensity::High)
        ));
        assert!(!occupied_lot_would_reject_preview(
            true,
            TileData::default(),
            BuildKind::Clear
        ));
    }
    #[test]
    fn r_toggle_preserves_every_selected_tool_across_enter_and_exit() {
        let tools = [
            BuildTool::Road,
            BuildTool::Zone(ZoneKind::Residential, ZoneDensity::Low),
            BuildTool::Zone(ZoneKind::Residential, ZoneDensity::High),
            BuildTool::Zone(ZoneKind::Commercial, ZoneDensity::Low),
            BuildTool::Zone(ZoneKind::Commercial, ZoneDensity::High),
            BuildTool::Zone(ZoneKind::Industrial, ZoneDensity::Low),
            BuildTool::Zone(ZoneKind::Industrial, ZoneDensity::High),
            BuildTool::PlaceBuilding,
            BuildTool::Clear,
        ];

        for tool in tools {
            let mut selected = SelectedTool(tool);
            let mut remove = RemovePresentationState {
                active: false,
                hover_target: None,
            };
            let mut dialog = PendingDemolitionDialog::default();

            apply_tool_key_action(
                &mut selected,
                &mut remove,
                &mut dialog,
                ToolKeyAction::ToggleRemoveMode,
            );
            assert!(remove.active);
            assert_eq!(selected.0, tool);

            remove.hover_target = Some(RemoveTarget::Road(TileCoord { x: 1, y: 2 }));

            apply_tool_key_action(
                &mut selected,
                &mut remove,
                &mut dialog,
                ToolKeyAction::ToggleRemoveMode,
            );
            assert!(!remove.active);
            assert_eq!(remove.hover_target, None);
            assert_eq!(selected.0, tool);
        }
    }

    #[test]
    fn r_while_dialog_open_cancels_pending_demolition_and_exits_remove_mode() {
        let mut selected = SelectedTool(BuildTool::Zone(ZoneKind::Commercial, ZoneDensity::High));
        let mut remove = RemovePresentationState {
            active: true,
            hover_target: Some(RemoveTarget::Building(
                BuildingId::new(3).expect("non-zero building ID"),
            )),
        };
        let mut dialog = PendingDemolitionDialog {
            pending: Some(PendingDemolition {
                id: BuildingId::new(3).expect("non-zero building ID"),
                lot: LotId::from_tile(TileCoord { x: 2, y: 2 }),
                kind: BuildingKind::Commercial,
            }),
        };

        apply_tool_key_action(
            &mut selected,
            &mut remove,
            &mut dialog,
            ToolKeyAction::ToggleRemoveMode,
        );
        assert!(dialog.pending.is_none());
        assert!(!remove.active);
        assert_eq!(remove.hover_target, None);
        assert_eq!(
            selected.0,
            BuildTool::Zone(ZoneKind::Commercial, ZoneDensity::High)
        );
    }

    #[test]
    fn selecting_new_tool_during_remove_mode_updates_tool_and_exits_remove_mode() {
        let mut selected = SelectedTool(BuildTool::Road);
        let mut remove = RemovePresentationState {
            active: true,
            hover_target: Some(RemoveTarget::Zone(TileCoord { x: 0, y: 0 })),
        };
        let mut dialog = PendingDemolitionDialog::default();

        apply_tool_key_action(
            &mut selected,
            &mut remove,
            &mut dialog,
            ToolKeyAction::SelectTool(BuildTool::Zone(ZoneKind::Industrial, ZoneDensity::High)),
        );
        assert!(!remove.active);
        assert_eq!(remove.hover_target, None);
        assert_eq!(
            selected.0,
            BuildTool::Zone(ZoneKind::Industrial, ZoneDensity::High)
        );
    }
}
