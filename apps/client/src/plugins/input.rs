use std::collections::BTreeSet;

use bevy::{
    ecs::system::SystemParam,
    input::touch::Touches,
    picking::{
        Pickable,
        pointer::{PointerButton, PointerId},
    },
    prelude::*,
    ui_widgets::{Activate, Button, ScrollArea},
    window::PrimaryWindow,
};
use game_shared::{
    BuildAction, BuildKind, BuildOutcome, BuildOutcomeStatus, BuildRejectionReason, BuildRequested,
    BuildingId, BuildingKind, CityBudget, CreateBuildingRequested, DemolishBuildingRequested,
    DemolitionApproval, LotId, MapResource, ROAD_GEOMETRY_QUANTA_PER_TILE, RemovalPolicy,
    RoadClass, RoadCurve, RoadCurveSegmentRemovalRequested, RoadCurveSegmentRequested,
    RoadGeometryNetwork, RoadGeometryNetworkError, RoadGraph, RoadPoint, RoadPolyline,
    RoadProfileCatalog, RoadProfileId, RoadSurface, TileCoord, TileData, ZoneDensity, ZoneKind,
    build_request_changes_zone, profile_ids,
};
use simulation::CommandQueue;

use super::{
    buildings::ClientBuildingIndex,
    camera::{
        CameraRigState, CameraUpdateSet, CameraZoomFrameSuppression, CityCamera, PointerOverUi,
        screen_to_tile_3d, tile_to_ground_xz,
    },
    map::{ChunkRenderCache, MapUpdateSet, RemovePresentationState, RemoveTarget},
    road_rendering::{
        CpuRoadMesh, CpuRoadMeshLayers, cpu_mesh_to_bevy_persistent, replace_bevy_mesh,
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

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectedRoadProfile(pub RoadProfileId);

impl Default for SelectedRoadProfile {
    fn default() -> Self {
        Self(profile_ids::SMALL_TWO_LANE_TWO_WAY)
    }
}

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
struct RoadProfileClassFilter(RoadClass);

impl Default for RoadProfileClassFilter {
    fn default() -> Self {
        Self(RoadClass::Small)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RoadPointerSource {
    Mouse,
    Touch(u64),
}

impl RoadPointerSource {
    fn pointer_id(self) -> PointerId {
        match self {
            Self::Mouse => PointerId::Mouse,
            Self::Touch(id) => PointerId::Touch(id),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum RoadPlacementState {
    #[default]
    Idle,
    StartCaptured {
        start: RoadPoint,
        source: RoadPointerSource,
    },
    Preview {
        start: RoadPoint,
        end: RoadPoint,
        source: RoadPointerSource,
    },
    Confirmed {
        start: RoadPoint,
        end: RoadPoint,
    },
    Cancelled,
}

#[derive(Resource, Default, Debug)]
struct RoadPlacementSession {
    state: RoadPlacementState,
    protected_chunks: BTreeSet<game_shared::ChunkCoord>,
}

impl RoadPlacementSession {
    fn start(&self) -> Option<(RoadPoint, RoadPointerSource)> {
        match self.state {
            RoadPlacementState::StartCaptured { start, source }
            | RoadPlacementState::Preview { start, source, .. } => Some((start, source)),
            _ => None,
        }
    }

    fn preview(&self) -> Option<(RoadPoint, RoadPoint)> {
        match self.state {
            RoadPlacementState::Preview { start, end, .. } => Some((start, end)),
            _ => None,
        }
    }

    fn capture(&mut self, start: RoadPoint, source: RoadPointerSource) {
        self.state = RoadPlacementState::StartCaptured { start, source };
    }

    fn update_preview(&mut self, end: RoadPoint) {
        if let Some((start, source)) = self.start() {
            self.state = if end == start {
                RoadPlacementState::StartCaptured { start, source }
            } else {
                RoadPlacementState::Preview { start, end, source }
            };
        }
    }

    fn confirm(&mut self, end: RoadPoint) -> Option<(RoadPoint, RoadPoint)> {
        let (start, _) = self.start()?;
        if start == end {
            return None;
        }
        self.state = RoadPlacementState::Confirmed { start, end };
        Some((start, end))
    }

    fn clear_terminal(&mut self) {
        if matches!(
            self.state,
            RoadPlacementState::Confirmed { .. } | RoadPlacementState::Cancelled
        ) {
            self.state = RoadPlacementState::Idle;
        }
    }
}

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
struct RoadSnapSettings {
    max_distance_quanta: u64,
}

impl Default for RoadSnapSettings {
    fn default() -> Self {
        Self {
            max_distance_quanta: 96,
        }
    }
}

type RoadPreviewKey = (RoadPoint, RoadPoint, RoadProfileId);
type RoadPreviewResult = Result<i64, String>;
type RoadPreviewValidityCache = Option<(RoadPoint, RoadPoint, RoadProfileId, RoadPreviewResult)>;

#[derive(Resource, Default, Clone, Debug, PartialEq, Eq)]
struct RoadPlacementPreviewStatus {
    key: Option<(RoadPoint, RoadPoint, RoadProfileId)>,
    result: Option<Result<i64, String>>,
}

#[derive(Component)]
struct RoadProfilePickerRoot;

#[derive(Component)]
struct RoadProfileOption(RoadProfileId);

#[derive(Component)]
struct RoadProfileClassOption(RoadClass);

#[derive(Component)]
struct RoadProfileSummaryText;

#[derive(Component)]
struct RoadPlacementGuideText;

#[derive(Component, Default)]
struct RoadProfileScrollStart {
    pointer: Option<PointerId>,
    scroll: Vec2,
}

impl RoadProfileScrollStart {
    fn capture(&mut self, pointer: PointerId, scroll: Vec2) -> bool {
        if self.pointer.is_some() || matches!(pointer, PointerId::Custom(_)) {
            return false;
        }
        self.pointer = Some(pointer);
        self.scroll = scroll;
        true
    }

    fn owns(&self, pointer: PointerId) -> bool {
        self.pointer == Some(pointer)
    }

    fn release(&mut self, pointer: PointerId) {
        if self.owns(pointer) {
            self.pointer = None;
        }
    }
}

type RoadProfilePickerRootFilter = (
    With<RoadProfilePickerRoot>,
    Without<RoadProfileOption>,
    Without<RoadProfileClassOption>,
);
type RoadProfileOptionFilter = (
    With<RoadProfileOption>,
    Without<RoadProfileClassOption>,
    Without<RoadProfilePickerRoot>,
);
type RoadProfileClassOptionFilter = (
    With<RoadProfileClassOption>,
    Without<RoadProfileOption>,
    Without<RoadProfilePickerRoot>,
);
type RoadProfilePickerRootQuery<'w, 's> =
    Query<'w, 's, &'static mut Node, RoadProfilePickerRootFilter>;
type RoadProfileOptionQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static RoadProfileOption,
        &'static mut Node,
        &'static mut BackgroundColor,
    ),
    RoadProfileOptionFilter,
>;
type RoadProfileClassOptionQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static RoadProfileClassOption,
        &'static mut BackgroundColor,
    ),
    RoadProfileClassOptionFilter,
>;
type RoadProfileButtonQuery<'w, 's> = Query<'w, 's, &'static RoadProfileOption>;
type RoadClassButtonQuery<'w, 's> = Query<'w, 's, &'static RoadProfileClassOption>;

#[derive(SystemParam)]
struct RoadProfileInteractionParams<'w, 's> {
    selected_tool: Res<'w, SelectedTool>,
    remove_state: Res<'w, RemovePresentationState>,
    dialog: Res<'w, PendingDemolitionDialog>,
    profiles: RoadProfileButtonQuery<'w, 's>,
    classes: RoadClassButtonQuery<'w, 's>,
    selected: ResMut<'w, SelectedRoadProfile>,
    class_filter: ResMut<'w, RoadProfileClassFilter>,
    session: ResMut<'w, RoadPlacementSession>,
    cache: ResMut<'w, ChunkRenderCache>,
    gate: ResMut<'w, WorldInputGate>,
}

#[derive(SystemParam)]
struct RoadProfilePickerUiParams<'w, 's> {
    class_filter: Res<'w, RoadProfileClassFilter>,
    selected: Res<'w, SelectedRoadProfile>,
    selected_tool: Res<'w, SelectedTool>,
    remove_state: Res<'w, RemovePresentationState>,
    dialog: Res<'w, PendingDemolitionDialog>,
    roots: RoadProfilePickerRootQuery<'w, 's>,
    profiles: RoadProfileOptionQuery<'w, 's>,
    classes: RoadProfileClassOptionQuery<'w, 's>,
}

const COMMAND_QUEUE_FULL_FEEDBACK_SECONDS: f32 = 3.0;

const QUEUE_FULL_MESSAGE: &str = "Command queue is full. Wait for pending actions, then retry.";

#[derive(Resource, Default)]
struct QueueFullFeedback {
    remaining_seconds: f32,
    visible: bool,
    message: Option<String>,
    dirty: bool,
}

impl QueueFullFeedback {
    fn record_enqueue_result(&mut self, accepted: bool) {
        if !accepted {
            self.remaining_seconds = COMMAND_QUEUE_FULL_FEEDBACK_SECONDS;
            self.message = None;
            self.dirty = true;
        }
    }

    fn record_rejection(&mut self, message: String) {
        self.remaining_seconds = COMMAND_QUEUE_FULL_FEEDBACK_SECONDS;
        self.message = Some(message);
        self.dirty = true;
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
    geometry: Res<'w, RoadGeometryNetwork>,
    budget: Res<'w, CityBudget>,
}

#[derive(SystemParam)]
struct RoadPlacementResources<'w> {
    map: Res<'w, MapResource>,
    roads: Res<'w, RoadGraph>,
    geometry: Res<'w, RoadGeometryNetwork>,
    snap: Res<'w, RoadSnapSettings>,
}

#[derive(SystemParam)]
struct RoadPlacementCommands<'w> {
    queue: ResMut<'w, CommandQueue>,
    feedback: ResMut<'w, QueueFullFeedback>,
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

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RoadPreviewUpdateSet;

pub struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (InputUpdateSet, RoadPreviewUpdateSet)
                .chain()
                .after(CameraUpdateSet)
                .before(MapUpdateSet),
        )
        .init_resource::<SelectedTool>()
        .init_resource::<PendingDemolitionDialog>()
        .init_resource::<SelectedRoadProfile>()
        .init_resource::<RoadProfileClassFilter>()
        .init_resource::<RoadPlacementSession>()
        .init_resource::<RoadSnapSettings>()
        .init_resource::<RoadPlacementPreviewStatus>()
        .init_resource::<WorldInputGate>()
        .init_resource::<CameraZoomFrameSuppression>()
        .init_resource::<ModalChunkProtection>()
        .init_resource::<QueueFullFeedback>()
        .add_observer(handle_road_profile_picker_activate)
        .add_systems(
            Startup,
            (
                spawn_road_preview,
                spawn_placement_preview,
                spawn_road_profile_picker,
                spawn_road_placement_guide,
                spawn_queue_full_feedback,
            ),
        )
        .add_systems(
            Update,
            (
                reset_world_input_gate,
                release_finished_road_profile_scroll,
                handle_keyboard_tool_and_remove,
                handle_road_profile_keyboard,
                update_road_profile_picker_ui,
                update_road_profile_summary,
                update_remove_hover_target,
                handle_remove_mode_click,
                sync_demolition_modal_ui,
                send_mouse_build_requests,
                send_touch_non_road_build_requests,
            )
                .chain()
                .in_set(InputUpdateSet),
        )
        .add_systems(
            Update,
            (
                handle_road_pointer_input,
                update_road_preview,
                update_road_placement_guide,
                update_placement_preview,
                collect_road_rejections,
                update_queue_full_feedback.after(collect_road_rejections),
            )
                .chain()
                .in_set(RoadPreviewUpdateSet),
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
            Pickable::IGNORE,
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
                Pickable::IGNORE,
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(15.0),
                    ..default()
                },
                TextColor(Color::WHITE),
            ));
        });
}

/// Road-related rejections decided by the simulation after the command was queued.
fn road_rejection_message(reason: BuildRejectionReason) -> String {
    match reason {
        BuildRejectionReason::InsufficientFunds => "Not enough funds for this road.".into(),
        BuildRejectionReason::CurvedRoadRequiresSegmentRemoval => {
            "Roads drawn with the road tool are removed with Remove, not Clear.".into()
        }
        BuildRejectionReason::RoadGeometry(error) => match error {
            RoadGeometryNetworkError::WorkLimitExceeded
            | RoadGeometryNetworkError::TooManySegments => {
                "The road network is too complex for this command. Try a shorter road.".into()
            }
            RoadGeometryNetworkError::OutOfBounds => "This road leaves the map.".into(),
            RoadGeometryNetworkError::ZoneOccupiesRoad => {
                "A zoned tile is in the way of this road.".into()
            }
            RoadGeometryNetworkError::Topology(_) | RoadGeometryNetworkError::Geometry(_) => {
                "This road cannot join the existing roads there. Move the end onto a junction or a tile center."
                    .into()
            }
            RoadGeometryNetworkError::Footprint(_) => {
                "This road does not fit here (too close to another road or to water).".into()
            }
            RoadGeometryNetworkError::DuplicateSegmentId
            | RoadGeometryNetworkError::InvalidSegmentReservation
            | RoadGeometryNetworkError::SegmentNotFound
            | RoadGeometryNetworkError::StalePlan
            | RoadGeometryNetworkError::TileSizeChanged
            | RoadGeometryNetworkError::CostOverflow => {
                "The road network changed while this action was being processed. Try again.".into()
            }
            RoadGeometryNetworkError::InvalidProfile(_) => {
                "The selected road profile is unavailable. Choose another profile and try again.".into()
            }
        },
        BuildRejectionReason::InvalidRoadCommand => "This road command is invalid.".into(),
        BuildRejectionReason::NoRoadAccess => "This location does not have road access.".into(),
        BuildRejectionReason::OccupiedByRoad => "A road already occupies this tile.".into(),
        BuildRejectionReason::RoadGraph(_) => {
            "This road conflicts with the existing road network.".into()
        }
        BuildRejectionReason::Lot(_)
        | BuildRejectionReason::InvalidLot
        | BuildRejectionReason::LotOccupied(_)
        | BuildRejectionReason::BuildingNotFound(_)
        | BuildRejectionReason::InvalidBuildingState
        | BuildRejectionReason::BuildingIdExhausted
        | BuildRejectionReason::ConfirmationRequired => {
            "This action cannot be completed here. Check the selected tile and try again.".into()
        }
    }
}

fn collect_road_rejections(
    mut outcomes: MessageReader<BuildOutcome>,
    mut feedback: ResMut<QueueFullFeedback>,
) {
    for outcome in outcomes.read() {
        let BuildOutcomeStatus::Rejected(reason) = outcome.status else {
            continue;
        };
        if matches!(
            outcome.action,
            BuildAction::PlaceRoadCurve { .. }
                | BuildAction::RemoveRoadCurve { .. }
                | BuildAction::ClearTile { .. }
        ) {
            feedback.record_rejection(road_rejection_message(reason));
        }
    }
}

fn update_queue_full_feedback(
    time: Res<Time>,
    mut feedback: ResMut<QueueFullFeedback>,
    mut roots: Query<&mut Node, With<QueueFullFeedbackRoot>>,
    mut labels: Query<&mut Text, With<QueueFullFeedbackText>>,
) {
    let was_visible = feedback.visible;
    let is_visible = feedback.tick(time.delta_secs());
    let changed = std::mem::take(&mut feedback.dirty);
    if was_visible == is_visible && !changed {
        return;
    }
    let message = feedback
        .message
        .clone()
        .unwrap_or_else(|| QUEUE_FULL_MESSAGE.to_string());
    for mut node in &mut roots {
        node.display = if is_visible {
            Display::Flex
        } else {
            Display::None
        };
    }
    for mut label in &mut labels {
        *label = if is_visible {
            Text::new(message.clone())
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
    mut session: ResMut<RoadPlacementSession>,
    mut cache: ResMut<ChunkRenderCache>,
    mut gate: ResMut<WorldInputGate>,
) {
    if keyboard.just_pressed(KeyCode::Escape) && session.start().is_some() {
        gate.suppress_world_actions = true;
        release_road_session(&mut session, &mut cache, RoadPlacementState::Cancelled);
        return;
    }

    if keyboard.just_pressed(KeyCode::KeyR) {
        gate.suppress_world_actions = true;
        release_road_session(&mut session, &mut cache, RoadPlacementState::Cancelled);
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
        release_road_session(&mut session, &mut cache, RoadPlacementState::Cancelled);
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
    geometry: &RoadGeometryNetwork,
    buildings: &ClientBuildingIndex,
) -> Option<RemoveTarget> {
    let lot = LotId::from_tile(tile);
    if let Some(id) = buildings.id_at_lot(lot)
        && buildings.contains_id(id)
    {
        return Some(RemoveTarget::Building(id));
    }
    // Legacy roads keep their `main` behaviour: a tile that also carries a geometry
    // segment never silently turns a legacy removal into a whole-segment removal.
    if roads.has_road_tile(tile) {
        return Some(RemoveTarget::Road(tile));
    }
    if let Some(segment_id) = geometry.first_segment_at_tile(tile) {
        return Some(RemoveTarget::RoadGeometry {
            segment_id,
            position: tile,
        });
    }
    if map.tile(tile).is_some_and(|t| t.zone != ZoneKind::None) {
        return Some(RemoveTarget::Zone(tile));
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn update_remove_hover_target(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &Transform), With<CityCamera>>,
    map: Res<MapResource>,
    roads: Res<RoadGraph>,
    geometry: Res<RoadGeometryNetwork>,
    buildings: Res<ClientBuildingIndex>,
    dialog: Res<PendingDemolitionDialog>,
    over_ui: PointerOverUi,
    mut remove_state: ResMut<RemovePresentationState>,
) {
    if !remove_state.active {
        if remove_state.hover_target.is_some() {
            remove_state.hover_target = None;
        }
        return;
    }
    if dialog.pending.is_some() || over_ui.get(PointerId::Mouse) {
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

    let target = resolve_remove_target(tile, &map, &roads, &geometry, &buildings);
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
    geometry: Res<RoadGeometryNetwork>,
    buildings: Res<ClientBuildingIndex>,
    remove_state: Res<RemovePresentationState>,
    gate: Res<WorldInputGate>,
    over_ui: PointerOverUi,
    mut dialog: ResMut<PendingDemolitionDialog>,
    mut queue: ResMut<CommandQueue>,
    mut feedback: ResMut<QueueFullFeedback>,
) {
    if gate.suppress_world_actions || !remove_state.active || dialog.pending.is_some() {
        return;
    }

    let pointer = if mouse_buttons.just_pressed(MouseButton::Left) {
        window
            .cursor_position()
            .map(|position| (PointerId::Mouse, position))
    } else {
        touches
            .iter_just_pressed()
            .next()
            .map(|touch| (PointerId::Touch(touch.id()), touch.position()))
    };
    let Some((pointer_id, pointer_position)) = pointer else {
        return;
    };
    if over_ui.get(pointer_id) || over_ui.contains_position(pointer_position, window.scale_factor())
    {
        return;
    }

    let (camera_ref, camera_transform) = *camera;
    let camera_global = GlobalTransform::from(*camera_transform);
    let Some(tile) = screen_to_tile_3d(camera_ref, &camera_global, pointer_position, &map) else {
        return;
    };
    let Some(target) = resolve_remove_target(tile, &map, &roads, &geometry, &buildings) else {
        return;
    };

    match target {
        RemoveTarget::RoadGeometry { segment_id, .. } => {
            let accepted =
                queue.enqueue_road_curve_removal(RoadCurveSegmentRemovalRequested { segment_id });
            feedback.record_enqueue_result(accepted);
        }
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
    over_ui: PointerOverUi,
) {
    if gate.suppress_world_actions
        || over_ui.get(PointerId::Mouse)
        || window
            .cursor_position()
            .is_some_and(|position| over_ui.contains_position(position, window.scale_factor()))
    {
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
fn send_touch_non_road_build_requests(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<&Camera, With<CityCamera>>,
    rig: Res<CameraRigState>,
    touches: Res<Touches>,
    selected_tool: Res<SelectedTool>,
    remove_state: Res<RemovePresentationState>,
    dialog: Res<PendingDemolitionDialog>,
    map: Res<MapResource>,
    mut queue: ResMut<CommandQueue>,
    mut feedback: ResMut<QueueFullFeedback>,
    gate: Res<WorldInputGate>,
    over_ui: PointerOverUi,
) {
    if gate.suppress_world_actions
        || remove_state.active
        || dialog.pending.is_some()
        || selected_tool.0 == BuildTool::Road
    {
        return;
    }
    let camera_ref = *camera;
    let camera_transform = GlobalTransform::from(rig.compute_transform());
    for touch in touches.iter_just_pressed() {
        if over_ui.get(PointerId::Touch(touch.id()))
            || over_ui.contains_position(touch.position(), window.scale_factor())
        {
            continue;
        }
        let Some(position) =
            screen_to_tile_3d(camera_ref, &camera_transform, touch.position(), &map)
        else {
            continue;
        };
        enqueue_selected_tool(&mut queue, &mut feedback, selected_tool.0, position);
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_road_profile_keyboard(
    keyboard: Res<ButtonInput<KeyCode>>,
    selected_tool: Res<SelectedTool>,
    remove_state: Res<RemovePresentationState>,
    dialog: Res<PendingDemolitionDialog>,
    mut selected: ResMut<SelectedRoadProfile>,
    mut class_filter: ResMut<RoadProfileClassFilter>,
    mut session: ResMut<RoadPlacementSession>,
    mut cache: ResMut<ChunkRenderCache>,
    mut gate: ResMut<WorldInputGate>,
) {
    if selected_tool.0 != BuildTool::Road || remove_state.active || dialog.pending.is_some() {
        return;
    }
    let direction = if keyboard.just_pressed(KeyCode::PageUp) {
        -1
    } else if keyboard.just_pressed(KeyCode::PageDown) {
        1
    } else {
        return;
    };
    let profiles: Vec<_> = RoadProfileCatalog::builtin().iter().collect();
    let Some(index) = profiles.iter().position(|profile| profile.id == selected.0) else {
        return;
    };
    let next = profiles[(index as isize + direction).rem_euclid(profiles.len() as isize) as usize];
    if selected.0 != next.id {
        selected.0 = next.id;
        class_filter.0 = next.class;
        release_road_session(&mut session, &mut cache, RoadPlacementState::Cancelled);
    }
    gate.suppress_world_actions = true;
}

fn handle_road_profile_picker_activate(
    activate: On<Activate>,
    mut picker: RoadProfileInteractionParams<'_, '_>,
) {
    if picker.selected_tool.0 != BuildTool::Road
        || picker.remove_state.active
        || picker.dialog.pending.is_some()
    {
        return;
    }

    if let Ok(option) = picker.profiles.get(activate.entity) {
        if RoadProfileCatalog::builtin().get(option.0).is_some() && picker.selected.0 != option.0 {
            picker.gate.suppress_next_world_action();
            picker.selected.0 = option.0;
            release_road_session(
                &mut picker.session,
                &mut picker.cache,
                RoadPlacementState::Cancelled,
            );
        }
        return;
    }

    if let Ok(option) = picker.classes.get(activate.entity)
        && picker.class_filter.0 != option.0
    {
        picker.gate.suppress_next_world_action();
        picker.class_filter.0 = option.0;
        if let Some(profile_id) = first_profile_id_in_class(option.0) {
            picker.selected.0 = profile_id;
        }
        release_road_session(
            &mut picker.session,
            &mut picker.cache,
            RoadPlacementState::Cancelled,
        );
    }
}

fn update_road_profile_picker_ui(
    mut picker: RoadProfilePickerUiParams,
    mut initialized: Local<bool>,
) {
    if *initialized
        && !picker.class_filter.is_changed()
        && !picker.selected.is_changed()
        && !picker.selected_tool.is_changed()
        && !picker.remove_state.is_changed()
        && !picker.dialog.is_changed()
    {
        return;
    }
    *initialized = true;
    for mut root in &mut picker.roots {
        root.display = if picker.selected_tool.0 == BuildTool::Road
            && !picker.remove_state.active
            && picker.dialog.pending.is_none()
        {
            Display::Flex
        } else {
            Display::None
        };
    }
    for (option, mut node, mut background) in &mut picker.profiles {
        let class = RoadProfileCatalog::builtin()
            .get(option.0)
            .map(|profile| profile.class);
        node.display = if class == Some(picker.class_filter.0) {
            Display::Flex
        } else {
            Display::None
        };
        background.0 = if option.0 == picker.selected.0 {
            Color::srgb(0.12, 0.38, 0.28)
        } else {
            Color::srgb(0.16, 0.18, 0.22)
        };
    }
    for (option, mut background) in &mut picker.classes {
        background.0 = if option.0 == picker.class_filter.0 {
            Color::srgb(0.12, 0.32, 0.48)
        } else {
            Color::srgb(0.16, 0.18, 0.22)
        };
    }
}

fn first_profile_id_in_class(class: RoadClass) -> Option<RoadProfileId> {
    RoadProfileCatalog::builtin()
        .iter()
        .find(|profile| profile.class == class)
        .map(|profile| profile.id)
}

fn profile_option_label(profile: &game_shared::RoadProfile) -> String {
    let lanes = if profile.lanes.is_non_motorized() {
        match profile.transit {
            game_shared::TransitWay::TramTracks { track_count } => {
                format!("{track_count} tram track(s)")
            }
            game_shared::TransitWay::None => "pedestrian".to_owned(),
        }
    } else if profile.lanes.is_asymmetric() {
        format!(
            "{}+{} asymmetric lanes",
            profile.lanes.forward, profile.lanes.reverse
        )
    } else if profile.lanes.is_one_way() {
        format!("{} one-way lane(s)", profile.lanes.total_motor_lanes())
    } else {
        format!("{}+{} lanes", profile.lanes.forward, profile.lanes.reverse)
    };
    let section = &profile.cross_section;
    let mut facilities = Vec::new();
    if section.sidewalk_any() {
        facilities.push("sidewalk");
    }
    if section.parking_any() {
        facilities.push("parking");
    }
    if section.bike_left_mm > 0 || section.bike_right_mm > 0 {
        facilities.push("bike");
    }
    if !profile.bus_lanes.is_empty() {
        facilities.push("bus");
    }
    if profile.transit.has_tram() {
        facilities.push("tram");
    }
    if section.median_mm > 0 {
        facilities.push("median");
    }
    if section.verge_left_mm > 0 || section.verge_right_mm > 0 {
        facilities.push("verge");
    }
    let access = &profile.access;
    let mut access_modes = Vec::new();
    if access.allows_private_vehicles {
        access_modes.push("private");
    }
    if access.allows_service {
        access_modes.push("service");
    }
    if access.allows_delivery {
        access_modes.push("delivery");
    }
    if access.allows_bus {
        access_modes.push("bus");
    }
    if access.allows_bicycle {
        access_modes.push("bicycle");
    }
    if access.allows_pedestrians {
        access_modes.push("pedestrian");
    }
    if access.allows_tram {
        access_modes.push("tram");
    }
    let frontage = [
        (ZoneKind::Residential, "R"),
        (ZoneKind::Commercial, "C"),
        (ZoneKind::Industrial, "I"),
    ]
    .into_iter()
    .filter_map(|(zone, label)| access.frontage_zones.allows(zone).then_some(label))
    .collect::<Vec<_>>()
    .join("/");
    format!(
        "{}\n{:?} | {:?} | {} | {:.2} m\n{} | Access: {} | Frontage: {}",
        profile.name,
        profile.class,
        profile.surface,
        lanes,
        section.total_width_mm as f32 / 1000.0,
        if facilities.is_empty() {
            "no extra facilities".to_owned()
        } else {
            facilities.join(", ")
        },
        access_modes.join("/"),
        if frontage.is_empty() {
            "none"
        } else {
            &frontage
        }
    )
}

fn spawn_road_profile_picker(mut commands: Commands) {
    let catalog = RoadProfileCatalog::builtin();
    commands
        .spawn((
            RoadProfilePickerRoot,
            ScrollArea,
            RoadProfileScrollStart::default(),
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(12.0),
                right: Val::Px(12.0),
                width: Val::Px(340.0),
                max_width: Val::Percent(55.0),
                max_height: Val::Vh(86.0),
                overflow: Overflow::scroll_y(),
                padding: UiRect::all(Val::Px(10.0)),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.035, 0.045, 0.065, 0.94)),
            BorderColor::all(Color::srgb(0.28, 0.34, 0.42)),
        ))
        .observe(
            |drag: On<PointerDrag>,
             ui_scale: Res<UiScale>,
             mut scroll_areas: Query<
                (
                    &Node,
                    &ComputedNode,
                    &mut ScrollPosition,
                    &RoadProfileScrollStart,
                ),
                With<RoadProfilePickerRoot>,
            >| {
                let Ok((node, computed, mut scroll_position, start)) = scroll_areas.single_mut()
                else {
                    return;
                };
                if drag.button != PointerButton::Primary
                    || !start.owns(drag.pointer.id)
                    || node.overflow.y != OverflowAxis::Scroll
                    || !ui_scale.0.is_finite()
                    || ui_scale.0 <= 0.0
                {
                    return;
                }
                let visible_size = computed.size() * computed.inverse_scale_factor;
                let content_size = computed.content_size() * computed.inverse_scale_factor;
                let max_scroll_y = (content_size.y - visible_size.y).max(0.0);
                scroll_position.y =
                    (start.scroll.y - drag.distance.y / ui_scale.0).clamp(0.0, max_scroll_y);
            },
        )
        .observe(
            |drag: On<PointerDragStart>,
             mut scroll_areas: Query<
                (&ComputedNode, &mut RoadProfileScrollStart),
                With<RoadProfilePickerRoot>,
            >| {
                if drag.button != PointerButton::Primary {
                    return;
                }
                let Ok((computed, mut start)) = scroll_areas.single_mut() else {
                    return;
                };
                let scroll = computed.scroll_position * computed.inverse_scale_factor;
                start.capture(drag.pointer.id, scroll);
            },
        )
        .with_children(|root| {
            root.spawn((
                Text::new(format!(
                    "ROAD PROFILES | {} BUILT-IN",
                    RoadProfileCatalog::builtin().len()
                )),
                TextFont {
                    font_size: FontSize::Px(14.0),
                    ..default()
                },
                TextColor(Color::WHITE),
            ));
            root.spawn(Node {
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                column_gap: Val::Px(4.0),
                row_gap: Val::Px(4.0),
                ..default()
            })
            .with_children(|tabs| {
                for class in [
                    RoadClass::Small,
                    RoadClass::Medium,
                    RoadClass::Large,
                    RoadClass::Highway,
                    RoadClass::Pedestrian,
                    RoadClass::Transit,
                ] {
                    tabs.spawn((
                        Button,
                        RoadProfileClassOption(class),
                        Node {
                            padding: UiRect::axes(Val::Px(7.0), Val::Px(5.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgb(0.12, 0.32, 0.48)),
                    ))
                    .with_children(|button| {
                        button.spawn((
                            Text::new(format!("{class:?}")),
                            TextFont {
                                font_size: FontSize::Px(10.0),
                                ..default()
                            },
                            TextColor(Color::WHITE),
                        ));
                    });
                }
            });
            root.spawn(Node {
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                column_gap: Val::Px(5.0),
                row_gap: Val::Px(5.0),
                ..default()
            })
            .with_children(|options| {
                for profile in catalog.iter() {
                    options
                        .spawn((
                            Button,
                            RoadProfileOption(profile.id),
                            Node {
                                width: Val::Percent(48.0),
                                min_height: Val::Px(66.0),
                                padding: UiRect::all(Val::Px(5.0)),
                                flex_direction: FlexDirection::Column,
                                justify_content: JustifyContent::Center,
                                ..default()
                            },
                            BackgroundColor(Color::srgb(0.16, 0.18, 0.22)),
                        ))
                        .with_children(|button| {
                            button.spawn((
                                Text::new(profile_option_label(profile)),
                                TextFont {
                                    font_size: FontSize::Px(9.0),
                                    ..default()
                                },
                                TextColor(Color::WHITE),
                            ));
                        });
                }
            });
            root.spawn((
                RoadProfileSummaryText,
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(11.0),
                    ..default()
                },
                TextColor(Color::srgb(0.78, 0.86, 0.94)),
            ));
        });
}

fn release_finished_road_profile_scroll(
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    touches: Res<Touches>,
    mut scroll_areas: Query<&mut RoadProfileScrollStart, With<RoadProfilePickerRoot>>,
) {
    let Ok(mut start) = scroll_areas.single_mut() else {
        return;
    };
    let Some(pointer) = start.pointer else {
        return;
    };
    let touch_released = match pointer {
        PointerId::Touch(id) => touches.just_released(id),
        PointerId::Mouse | PointerId::Custom(_) => false,
    };
    let touch_cancelled = match pointer {
        PointerId::Touch(id) => touches.just_canceled(id),
        PointerId::Mouse | PointerId::Custom(_) => false,
    };
    if road_profile_scroll_should_release(
        pointer,
        !mouse_buttons.pressed(MouseButton::Left),
        touch_released,
        touch_cancelled,
    ) {
        start.release(pointer);
    }
}

fn road_profile_scroll_should_release(
    pointer: PointerId,
    mouse_left_up: bool,
    touch_released: bool,
    touch_cancelled: bool,
) -> bool {
    match pointer {
        PointerId::Mouse => mouse_left_up,
        PointerId::Touch(_) => touch_released || touch_cancelled,
        PointerId::Custom(_) => false,
    }
}

fn update_road_profile_summary(
    selected: Res<SelectedRoadProfile>,
    mut initialized: Local<bool>,
    mut labels: Query<&mut Text, With<RoadProfileSummaryText>>,
) {
    if *initialized && !selected.is_changed() {
        return;
    }
    *initialized = true;
    let Some(profile) = RoadProfileCatalog::builtin().get(selected.0) else {
        return;
    };
    let mut text = format!(
        "Selected: {} | {:.2} m | {} minor units/tile | PageUp/PageDown to cycle",
        profile.name,
        profile.cross_section.total_width_mm as f32 / 1000.0,
        profile.cost.cost_per_tile_minor_units
    );
    if profile.lanes.is_one_way() {
        text.push_str(" | one-way follows placement direction");
    } else if profile.lanes.is_asymmetric() {
        text.push_str(" | asymmetric lanes follow placement direction");
    }
    for mut label in &mut labels {
        *label = Text::new(text.clone());
    }
}

fn spawn_road_placement_guide(mut commands: Commands) {
    commands.spawn((
        RoadPlacementGuideText,
        Pickable::IGNORE,
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            left: Val::Px(12.0),
            bottom: Val::Px(12.0),
            max_width: Val::Percent(55.0),
            padding: UiRect::all(Val::Px(9.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.035, 0.045, 0.065, 0.92)),
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(13.0),
            ..default()
        },
        TextColor(Color::WHITE),
    ));
}

fn road_point_to_tile(point: RoadPoint) -> Option<TileCoord> {
    let half_tile = ROAD_GEOMETRY_QUANTA_PER_TILE / 2;
    Some(TileCoord {
        x: i32::try_from(
            point
                .x()
                .checked_add(half_tile)?
                .div_euclid(ROAD_GEOMETRY_QUANTA_PER_TILE),
        )
        .ok()?,
        y: i32::try_from(
            point
                .y()
                .checked_add(half_tile)?
                .div_euclid(ROAD_GEOMETRY_QUANTA_PER_TILE),
        )
        .ok()?,
    })
}

fn refresh_road_chunk_protection(
    session: &mut RoadPlacementSession,
    cache: &mut ChunkRenderCache,
    map: &MapResource,
    start: RoadPoint,
    end: Option<RoadPoint>,
) {
    let mut desired = BTreeSet::new();
    if let Some(tile) = road_point_to_tile(start)
        && let Some(chunk) = map.chunk_of(tile)
    {
        desired.insert(chunk);
    }
    if let Some(end) = end
        && let Some(tile) = road_point_to_tile(end)
        && let Some(chunk) = map.chunk_of(tile)
    {
        desired.insert(chunk);
    }
    for chunk in session.protected_chunks.difference(&desired) {
        cache.road_drag_protected.remove(chunk);
    }
    for chunk in desired.difference(&session.protected_chunks) {
        cache.road_drag_protected.insert(*chunk);
    }
    session.protected_chunks = desired;
}

fn release_road_session(
    session: &mut RoadPlacementSession,
    cache: &mut ChunkRenderCache,
    terminal: RoadPlacementState,
) {
    for chunk in &session.protected_chunks {
        cache.road_drag_protected.remove(chunk);
    }
    session.protected_chunks.clear();
    session.state = terminal;
}

fn nearest_snap_candidate(
    point: RoadPoint,
    candidates: impl IntoIterator<Item = RoadPoint>,
    max_distance_quanta: u64,
) -> Option<RoadPoint> {
    let maximum = i128::from(max_distance_quanta).checked_mul(i128::from(max_distance_quanta))?;
    candidates
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter_map(|candidate| {
            let dx = i128::from(candidate.x()) - i128::from(point.x());
            let dy = i128::from(candidate.y()) - i128::from(point.y());
            let distance = dx.checked_mul(dx)?.checked_add(dy.checked_mul(dy)?)?;
            (distance <= maximum).then_some((distance, candidate))
        })
        .min_by_key(|(distance, candidate)| (*distance, *candidate))
        .map(|(_, candidate)| candidate)
}

fn road_point_is_in_map(point: RoadPoint, map: &MapResource) -> bool {
    road_point_to_tile(point).is_some_and(|tile| map.is_in_bounds(tile))
}

fn round_ratio_ties_even(numerator: i128, denominator: i128) -> Option<i128> {
    if denominator <= 0 {
        return None;
    }
    let quotient = numerator.checked_div(denominator)?;
    let remainder = numerator.checked_rem(denominator)?;
    let twice_remainder = remainder.checked_abs()?.checked_mul(2)?;
    match twice_remainder.cmp(&denominator) {
        std::cmp::Ordering::Less => Some(quotient),
        std::cmp::Ordering::Greater => quotient.checked_add(remainder.signum()),
        std::cmp::Ordering::Equal if quotient % 2 == 0 => Some(quotient),
        std::cmp::Ordering::Equal => quotient.checked_add(remainder.signum()),
    }
}

fn project_point_to_segment(
    point: RoadPoint,
    start: RoadPoint,
    end: RoadPoint,
) -> Option<RoadPoint> {
    let dx = i128::from(end.x().checked_sub(start.x())?);
    let dy = i128::from(end.y().checked_sub(start.y())?);
    let length_squared = dx.checked_mul(dx)?.checked_add(dy.checked_mul(dy)?)?;
    if length_squared == 0 {
        return None;
    }
    let offset_x = i128::from(point.x().checked_sub(start.x())?);
    let offset_y = i128::from(point.y().checked_sub(start.y())?);
    let projection = offset_x
        .checked_mul(dx)?
        .checked_add(offset_y.checked_mul(dy)?)?
        .clamp(0, length_squared);
    let x_numerator = i128::from(start.x())
        .checked_mul(length_squared)?
        .checked_add(dx.checked_mul(projection)?)?;
    let y_numerator = i128::from(start.y())
        .checked_mul(length_squared)?
        .checked_add(dy.checked_mul(projection)?)?;
    let x = round_ratio_ties_even(x_numerator, length_squared)?;
    let y = round_ratio_ties_even(y_numerator, length_squared)?;
    RoadPoint::new(i64::try_from(x).ok()?, i64::try_from(y).ok()?).ok()
}

fn extend_snap_candidates(
    point: RoadPoint,
    points: &[RoadPoint],
    candidates: &mut BTreeSet<RoadPoint>,
) {
    candidates.extend(points.iter().copied());
    for pair in points.windows(2) {
        if let Some(projected) = project_point_to_segment(point, pair[0], pair[1]) {
            candidates.insert(projected);
        }
    }
}

fn nearest_existing_snap(
    point: RoadPoint,
    roads: &RoadGraph,
    geometry: &RoadGeometryNetwork,
    map: &MapResource,
    max_distance_quanta: u64,
) -> Option<RoadPoint> {
    let mut candidates = BTreeSet::new();
    for segment in roads.segments() {
        extend_snap_candidates(point, segment.centerline().points(), &mut candidates);
    }
    for edge in roads.edges() {
        candidates.insert(RoadPoint::from_tile(edge.id.start.0));
        candidates.insert(RoadPoint::from_tile(edge.id.end.0));
    }
    for segment in geometry.segments() {
        extend_snap_candidates(point, segment.centerline().points(), &mut candidates);
    }
    if let Some(topology) = geometry.topology() {
        for junction in topology.junctions() {
            candidates.insert(junction.point());
        }
    }
    nearest_snap_candidate(
        point,
        candidates
            .into_iter()
            .filter(|candidate| road_point_is_in_map(*candidate, map)),
        max_distance_quanta,
    )
}
fn constrain_road_end(
    start: RoadPoint,
    raw_end: RoadPoint,
    raw_on_road: bool,
    max_distance_quanta: u64,
) -> RoadPoint {
    if raw_on_road {
        return raw_end;
    }
    snap_road_angle(start, raw_end)
        .and_then(|angled| nearest_snap_candidate(raw_end, [angled], max_distance_quanta))
        .unwrap_or(raw_end)
}

fn snap_road_angle(start: RoadPoint, end: RoadPoint) -> Option<RoadPoint> {
    const SCALE: i128 = 1_000_000;
    const SCALE_SQUARED: i128 = SCALE * SCALE;
    const DIRECTIONS: [(i64, i64); 24] = [
        (1_000_000, 0),
        (965_926, 258_819),
        (866_025, 500_000),
        (707_107, 707_107),
        (500_000, 866_025),
        (258_819, 965_926),
        (0, 1_000_000),
        (-258_819, 965_926),
        (-500_000, 866_025),
        (-707_107, 707_107),
        (-866_025, 500_000),
        (-965_926, 258_819),
        (-1_000_000, 0),
        (-965_926, -258_819),
        (-866_025, -500_000),
        (-707_107, -707_107),
        (-500_000, -866_025),
        (-258_819, -965_926),
        (0, -1_000_000),
        (258_819, -965_926),
        (500_000, -866_025),
        (707_107, -707_107),
        (866_025, -500_000),
        (965_926, -258_819),
    ];
    let dx = i128::from(end.x().checked_sub(start.x())?);
    let dy = i128::from(end.y().checked_sub(start.y())?);
    if dx == 0 && dy == 0 {
        return None;
    }

    let (ux, uy) = DIRECTIONS
        .iter()
        .copied()
        .enumerate()
        .max_by(|(left_index, left), (right_index, right)| {
            let left_dot = dx * i128::from(left.0) + dy * i128::from(left.1);
            let right_dot = dx * i128::from(right.0) + dy * i128::from(right.1);
            left_dot
                .cmp(&right_dot)
                .then_with(|| right_index.cmp(left_index))
        })?
        .1;
    let projection_dot = dx * i128::from(ux) + dy * i128::from(uy);
    if projection_dot <= 0 {
        return None;
    }

    let round_ratio = |numerator: i128| -> Option<i128> {
        if numerator >= 0 {
            Some(numerator.checked_add(SCALE_SQUARED / 2)? / SCALE_SQUARED)
        } else {
            Some(numerator.checked_sub(SCALE_SQUARED / 2)? / SCALE_SQUARED)
        }
    };
    let offset_x = round_ratio(projection_dot.checked_mul(i128::from(ux))?)?;
    let offset_y = round_ratio(projection_dot.checked_mul(i128::from(uy))?)?;
    let x = i64::try_from(i128::from(start.x()).checked_add(offset_x)?).ok()?;
    let y = i64::try_from(i128::from(start.y()).checked_add(offset_y)?).ok()?;
    RoadPoint::new(x, y).ok()
}

fn road_placement_preview_cost(
    map: &MapResource,
    budget: &CityBudget,
    start: RoadPoint,
    end: RoadPoint,
    profile_id: RoadProfileId,
) -> Result<i64, String> {
    if start == end {
        return Err("Zero-length road".to_owned());
    }
    if !road_point_is_in_map(start, map) || !road_point_is_in_map(end, map) {
        return Err("Road endpoint is outside the map".to_owned());
    }
    let profile = RoadProfileCatalog::builtin()
        .get(profile_id)
        .ok_or_else(|| "Invalid road profile".to_owned())?;
    let dx = i128::from(end.x()) - i128::from(start.x());
    let dy = i128::from(end.y()) - i128::from(start.y());
    let squared_length = dx
        .checked_mul(dx)
        .and_then(|x| dy.checked_mul(dy).and_then(|y| x.checked_add(y)))
        .and_then(|value| u128::try_from(value).ok())
        .ok_or_else(|| "Road length overflow".to_owned())?;
    let floor_length = squared_length.isqrt();
    let length_quanta = floor_length
        .checked_add(u128::from(
            floor_length
                .checked_mul(floor_length)
                .is_none_or(|square| square != squared_length),
        ))
        .ok_or_else(|| "Road length overflow".to_owned())?;
    let tile_count = length_quanta
        .checked_add(255)
        .and_then(|length| length.checked_div(256))
        .and_then(|length_tiles| length_tiles.checked_add(1))
        .ok_or_else(|| "Road cost overflow".to_owned())?;
    let tile_count = i64::try_from(tile_count).map_err(|_| "Road cost overflow".to_owned())?;
    let cost = profile
        .cost
        .cost_per_tile_minor_units
        .checked_mul(tile_count)
        .ok_or_else(|| "Road cost overflow".to_owned())?;
    if cost > budget.available_minor_units {
        return Err(format!(
            "Insufficient funds: estimate {cost}, available {}",
            budget.available_minor_units
        ));
    }
    Ok(cost)
}

#[allow(clippy::too_many_arguments)]
fn handle_road_pointer_input(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<&Camera, With<CityCamera>>,
    rig: Res<CameraRigState>,
    mouse: Res<ButtonInput<MouseButton>>,
    touches: Res<Touches>,
    selected_tool: Res<SelectedTool>,
    selected_profile: Res<SelectedRoadProfile>,
    remove_state: Res<RemovePresentationState>,
    dialog: Res<PendingDemolitionDialog>,
    world: RoadPlacementResources<'_>,
    mut session: ResMut<RoadPlacementSession>,
    mut cache: ResMut<ChunkRenderCache>,
    mut placement_commands: RoadPlacementCommands<'_>,
    mut gate: ResMut<WorldInputGate>,
    over_ui: PointerOverUi,
) {
    session.clear_terminal();
    let session_over_ui = session.start().is_some_and(|(_, source)| {
        let position_over_ui = match source {
            RoadPointerSource::Mouse => window
                .cursor_position()
                .is_some_and(|position| over_ui.contains_position(position, window.scale_factor())),
            RoadPointerSource::Touch(id) => touches
                .get_pressed(id)
                .or_else(|| touches.get_released(id))
                .is_some_and(|touch| {
                    over_ui.contains_position(touch.position(), window.scale_factor())
                }),
        };
        over_ui.get(source.pointer_id()) || position_over_ui
    });
    if gate.suppress_world_actions
        || remove_state.active
        || dialog.pending.is_some()
        || selected_tool.0 != BuildTool::Road
        || session_over_ui
    {
        if session.start().is_some() {
            release_road_session(&mut session, &mut cache, RoadPlacementState::Cancelled);
        }
        if session_over_ui {
            gate.suppress_world_actions = true;
        }
        return;
    }
    if mouse.just_pressed(MouseButton::Right) {
        if session.start().is_some() {
            release_road_session(&mut session, &mut cache, RoadPlacementState::Cancelled);
            gate.suppress_world_actions = true;
        }
        return;
    }

    let camera_transform = GlobalTransform::from(rig.compute_transform());
    let camera_ref = *camera;
    let point_at = |screen: Vec2| {
        screen_to_tile_3d(camera_ref, &camera_transform, screen, &world.map)
            .map(RoadPoint::from_tile)
    };

    if session.start().is_none() {
        if let Some(touch) = touches.iter_just_pressed().next() {
            if over_ui.get(PointerId::Touch(touch.id()))
                || over_ui.contains_position(touch.position(), window.scale_factor())
            {
                gate.suppress_world_actions = true;
                return;
            }
            let Some(point) = point_at(touch.position()) else {
                return;
            };
            if touches.get_released(touch.id()).is_some() {
                return;
            }
            let point = nearest_existing_snap(
                point,
                &world.roads,
                &world.geometry,
                &world.map,
                world.snap.max_distance_quanta,
            )
            .unwrap_or(point);
            session.capture(point, RoadPointerSource::Touch(touch.id()));
            refresh_road_chunk_protection(&mut session, &mut cache, &world.map, point, None);
            return;
        }
        if mouse.just_pressed(MouseButton::Left) {
            let Some(position) = window.cursor_position() else {
                return;
            };
            if over_ui.get(PointerId::Mouse)
                || over_ui.contains_position(position, window.scale_factor())
            {
                gate.suppress_world_actions = true;
                return;
            }
            if mouse.just_released(MouseButton::Left) {
                return;
            }
            if let Some(point) = point_at(position) {
                let point = nearest_existing_snap(
                    point,
                    &world.roads,
                    &world.geometry,
                    &world.map,
                    world.snap.max_distance_quanta,
                )
                .unwrap_or(point);
                session.capture(point, RoadPointerSource::Mouse);
                refresh_road_chunk_protection(&mut session, &mut cache, &world.map, point, None);
            }
            return;
        }
        return;
    }

    let Some((start, source)) = session.start() else {
        return;
    };
    let (pointer, released) = match source {
        RoadPointerSource::Mouse => (
            window.cursor_position(),
            mouse.just_released(MouseButton::Left),
        ),
        RoadPointerSource::Touch(id) => {
            let active = touches.get_pressed(id);
            let up = touches.get_released(id);
            (active.or(up).map(|touch| touch.position()), up.is_some())
        }
    };
    let Some(pointer) = pointer else {
        match source {
            RoadPointerSource::Mouse if released => {
                release_road_session(&mut session, &mut cache, RoadPlacementState::Cancelled);
            }
            RoadPointerSource::Touch(id) if touches.just_canceled(id) => {
                release_road_session(&mut session, &mut cache, RoadPlacementState::Cancelled);
            }
            _ => {
                session.update_preview(start);
                refresh_road_chunk_protection(&mut session, &mut cache, &world.map, start, None);
            }
        }
        return;
    };
    if over_ui.get(source.pointer_id()) || over_ui.contains_position(pointer, window.scale_factor())
    {
        release_road_session(&mut session, &mut cache, RoadPlacementState::Cancelled);
        gate.suppress_world_actions = true;
        return;
    }
    let Some(raw_end) = point_at(pointer) else {
        if released {
            release_road_session(&mut session, &mut cache, RoadPlacementState::Cancelled);
        } else {
            session.update_preview(start);
            refresh_road_chunk_protection(&mut session, &mut cache, &world.map, start, None);
        }
        return;
    };
    let snapped = nearest_existing_snap(
        raw_end,
        &world.roads,
        &world.geometry,
        &world.map,
        world.snap.max_distance_quanta,
    );
    let raw_on_road = road_point_to_tile(raw_end)
        .is_some_and(|tile| world.roads.has_road_tile(tile) || world.geometry.has_road_tile(tile));
    let end = snapped.unwrap_or_else(|| {
        constrain_road_end(start, raw_end, raw_on_road, world.snap.max_distance_quanta)
    });
    session.update_preview(end);
    refresh_road_chunk_protection(&mut session, &mut cache, &world.map, start, Some(end));

    if released {
        if let Some((start, end)) = session.confirm(end) {
            if let Ok(curve) = RoadCurve::line(start, end) {
                let accepted = placement_commands.queue.enqueue_road_curve_segment(
                    RoadCurveSegmentRequested {
                        curve,
                        profile_id: selected_profile.0,
                    },
                );
                placement_commands.feedback.record_enqueue_result(accepted);
            }
            release_road_session(
                &mut session,
                &mut cache,
                RoadPlacementState::Confirmed { start, end },
            );
        } else {
            release_road_session(&mut session, &mut cache, RoadPlacementState::Cancelled);
        }
        gate.suppress_world_actions = true;
    }
}

#[allow(clippy::too_many_arguments)]
fn update_road_preview(
    selected_tool: Res<SelectedTool>,
    selected_profile: Res<SelectedRoadProfile>,
    remove_state: Res<RemovePresentationState>,
    dialog: Res<PendingDemolitionDialog>,
    session: Res<RoadPlacementSession>,
    world: RoadPreviewResources<'_>,
    mut status: ResMut<RoadPlacementPreviewStatus>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    preview: Single<(&mut Transform, &mut Visibility, &Children), With<RoadPreviewVisual>>,
    preview_layers: Query<(
        &RoadPreviewMeshLayer,
        &Mesh3d,
        &MeshMaterial3d<StandardMaterial>,
    )>,
    mut geometry_cache: Local<Option<RoadPreviewKey>>,
    mut validity_cache: Local<RoadPreviewValidityCache>,
) {
    let (mut transform, mut visibility, children) = preview.into_inner();
    let Some((start, end)) = session.preview().filter(|_| {
        selected_tool.0 == BuildTool::Road && !remove_state.active && dialog.pending.is_none()
    }) else {
        visibility.set_if_neq(Visibility::Hidden);
        *geometry_cache = None;
        *validity_cache = None;
        status.key = None;
        status.result = None;
        return;
    };

    let profile_id = selected_profile.0;
    let key = (start, end, profile_id);
    let geometry_changed = *geometry_cache != Some(key) || world.map.is_changed();
    let inputs_changed = world.map.is_changed()
        || world.roads.is_changed()
        || world.geometry.is_changed()
        || world.budget.is_changed();
    let result = if let Some((old_start, old_end, old_profile, cached)) = validity_cache.as_ref()
        && *old_start == start
        && *old_end == end
        && *old_profile == profile_id
        && !inputs_changed
    {
        cached.clone()
    } else {
        road_placement_preview_cost(&world.map, &world.budget, start, end, profile_id)
    };
    let valid = result.is_ok();

    if geometry_changed {
        let preview_geometry = RoadPolyline::new(vec![start, end]).ok().and_then(|line| {
            super::road_rendering::build_road_preview_polyline_at_start(
                &world.map, &line, profile_id,
            )
            .ok()
        });
        let Some(preview_geometry) = preview_geometry else {
            visibility.set_if_neq(Visibility::Hidden);
            *geometry_cache = None;
            *validity_cache = None;
            status.key = Some(key);
            status.result = Some(Err("Preview mesh could not be built".to_owned()));
            return;
        };
        let mut next = *transform;
        next.translation = preview_geometry.origin;
        next.rotation = Quat::IDENTITY;
        next.scale = Vec3::ONE;
        transform.set_if_neq(next);
        let CpuRoadMeshLayers {
            surface,
            lane_markings,
            bus_markings,
            bike_markings,
            tram_markings,
        } = preview_geometry.layers;
        let mut mesh_layers = [
            Some(surface),
            Some(lane_markings),
            Some(bus_markings),
            Some(bike_markings),
            Some(tram_markings),
        ];
        for child in children.iter() {
            let Ok((layer, handle, _)) = preview_layers.get(child) else {
                continue;
            };
            if let Some(cpu_mesh) = mesh_layers[layer.index()].take()
                && let Some(mut mesh) = meshes.get_mut(&handle.0)
            {
                replace_bevy_mesh(&mut mesh, cpu_mesh);
            }
        }
        *geometry_cache = Some(key);
    }

    let cached_valid = validity_cache
        .as_ref()
        .filter(|(a, b, id, _)| *a == start && *b == end && *id == profile_id)
        .is_some_and(|(_, _, _, value)| value.is_ok());
    if geometry_changed || cached_valid != valid || inputs_changed || validity_cache.is_none() {
        for child in children.iter() {
            let Ok((layer, _, handle)) = preview_layers.get(child) else {
                continue;
            };
            if let Some(mut material) = materials.get_mut(&handle.0) {
                material.base_color = layer.color(valid);
            }
        }
    }
    *validity_cache = Some((start, end, profile_id, result.clone()));
    status.key = Some(key);
    status.result = Some(result);
    visibility.set_if_neq(Visibility::Visible);
}

fn update_road_placement_guide(
    session: Res<RoadPlacementSession>,
    selected: Res<SelectedRoadProfile>,
    status: Res<RoadPlacementPreviewStatus>,
    map: Res<MapResource>,
    mut labels: Query<(&mut Text, &mut Node), With<RoadPlacementGuideText>>,
    mut last: Local<Option<String>>,
) {
    let Some((start, end)) = session.preview() else {
        if last.as_deref() != Some("") {
            for (mut label, mut node) in &mut labels {
                *label = Text::new("");
                node.display = Display::None;
            }
            *last = Some(String::new());
        }
        return;
    };
    let Some(profile) = RoadProfileCatalog::builtin().get(selected.0) else {
        return;
    };
    let dx = (end.x() - start.x()) as f64;
    let dy = (end.y() - start.y()) as f64;
    let length = dx.hypot(dy) / ROAD_GEOMETRY_QUANTA_PER_TILE as f64 * map.tile_size_meters as f64;
    let mut angle = dy.atan2(dx).to_degrees();
    if angle < 0.0 {
        angle += 360.0;
    }
    let validity = if status.key == Some((start, end, selected.0)) {
        match &status.result {
            Some(Ok(cost)) => format!("ESTIMATE | cost {cost} minor units"),
            Some(Err(reason)) => format!("ESTIMATE UNAVAILABLE | {reason}"),
            None => "COST ESTIMATE PENDING".to_owned(),
        }
    } else {
        "COST ESTIMATE PENDING".to_owned()
    };
    let text = format!(
        "{}\nLength {:.1} m | Angle {:.1}deg | Width {:.2} m\n{}\nEstimate only; topology and footprint are checked on commit.\nSnap: tile grid, endpoints/junctions, 15deg increments, max 0.375 tile",
        profile.name,
        length,
        angle,
        profile.cross_section.total_width_mm as f32 / 1000.0,
        validity
    );
    if last.as_deref() == Some(text.as_str()) {
        return;
    }
    for (mut label, mut node) in &mut labels {
        *label = Text::new(text.clone());
        node.display = Display::Flex;
    }
    *last = Some(text);
}

fn occupied_lot_would_reject_preview(has_building: bool, tile: TileData, kind: BuildKind) -> bool {
    has_building && build_request_changes_zone(tile, kind)
}

fn clear_preview_is_valid(tile: TileData, has_geometry_road: bool, has_building: bool) -> bool {
    !has_geometry_road
        && (tile.has_road || tile.zone != ZoneKind::None || tile.density != ZoneDensity::Low)
        && !occupied_lot_would_reject_preview(has_building, tile, BuildKind::Clear)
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
    geometry: Res<RoadGeometryNetwork>,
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
                && !geometry.has_road_tile(position)
                && (kind == ZoneKind::None
                    || roads.has_road_frontage_for(position, kind)
                    || geometry.has_frontage_for(position, kind))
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
            let valid = lot
                .developable_zone_with_geometry(&map, &roads, &geometry)
                .is_ok()
                && buildings.id_at_lot(lot).is_none();
            (valid, Color::srgba(0.24, 0.86, 0.52, 0.42))
        }
        BuildTool::Clear => {
            let lot = LotId::from_tile(position);
            (
                clear_preview_is_valid(
                    tile,
                    geometry.has_road_tile(position),
                    buildings.id_at_lot(lot).is_some(),
                ),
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
    fn profile_picker_exposes_all_builtin_profiles_and_uses_local_default() {
        let catalog = RoadProfileCatalog::builtin();
        assert_eq!(catalog.len(), 31);
        assert!(
            catalog
                .get(profile_ids::HIGHWAY_ONE_WAY_CARRIAGEWAY)
                .is_some()
        );
        assert!(catalog.get(profile_ids::HIGHWAY_ONE_WAY_RAMP).is_some());
        assert!(catalog.validate_all().is_ok());
        assert_eq!(
            SelectedRoadProfile::default().0,
            profile_ids::SMALL_TWO_LANE_TWO_WAY
        );
        assert!(catalog.get(SelectedRoadProfile::default().0).is_some());
    }

    #[test]
    fn every_picker_class_resolves_to_a_catalog_profile() {
        for class in [
            RoadClass::Small,
            RoadClass::Medium,
            RoadClass::Large,
            RoadClass::Highway,
            RoadClass::Pedestrian,
            RoadClass::Transit,
        ] {
            let id = first_profile_id_in_class(class).expect("every displayed class has a profile");
            assert_eq!(RoadProfileCatalog::builtin().get(id).unwrap().class, class);
        }
    }

    #[test]
    fn profile_labels_preserve_one_way_asymmetric_and_frontage_metadata() {
        let catalog = RoadProfileCatalog::builtin();
        assert!(
            profile_option_label(catalog.get(profile_ids::SMALL_TWO_LANE_ONE_WAY).unwrap())
                .contains("one-way")
        );
        assert!(
            profile_option_label(catalog.get(profile_ids::MEDIUM_ASYMMETRIC_3_1).unwrap())
                .contains("asymmetric")
        );
        assert!(
            profile_option_label(catalog.get(profile_ids::HIGHWAY_TWO_LANE).unwrap())
                .contains("Frontage: none")
        );
    }

    #[test]
    fn placement_session_allows_only_one_confirmation_for_mouse_and_touch_sources() {
        let start = RoadPoint::from_tile(TileCoord { x: 2, y: 3 });
        let end = RoadPoint::from_tile(TileCoord { x: 8, y: 3 });
        let mut session = RoadPlacementSession::default();
        session.capture(start, RoadPointerSource::Mouse);
        session.update_preview(end);
        assert_eq!(session.preview(), Some((start, end)));
        assert_eq!(session.confirm(end), Some((start, end)));
        assert_eq!(session.confirm(end), None);
        session.clear_terminal();
        assert_eq!(session.state, RoadPlacementState::Idle);

        session.capture(start, RoadPointerSource::Touch(7));
        session.update_preview(end);
        assert!(matches!(
            session.state,
            RoadPlacementState::Preview {
                source: RoadPointerSource::Touch(7),
                ..
            }
        ));
    }

    #[test]
    fn snap_candidates_use_finite_distance_and_stable_tie_breaking() {
        let point = RoadPoint::new(100, 100).unwrap();
        let first = RoadPoint::new(90, 100).unwrap();
        let second = RoadPoint::new(100, 90).unwrap();
        assert_eq!(
            nearest_snap_candidate(point, [first, second], 16),
            Some(first.min(second))
        );
        assert_eq!(nearest_snap_candidate(point, [first, second], 9), None);
    }

    #[test]
    fn angle_snap_uses_fifteen_degree_increments_and_rejects_zero_length() {
        let start = RoadPoint::new(0, 0).unwrap();
        let end = RoadPoint::new(256, 20).unwrap();
        assert_eq!(
            snap_road_angle(start, end),
            Some(RoadPoint::new(256, 0).unwrap())
        );
        assert_eq!(snap_road_angle(start, start), None);
    }

    #[test]
    fn angle_guide_does_not_snap_a_long_endpoint_far_from_the_selected_tile() {
        let start = RoadPoint::new(0, 0).unwrap();
        let end = RoadPoint::new(2_560, 2_000).unwrap();
        assert_eq!(constrain_road_end(start, end, false, 96), end);
    }

    #[test]
    fn centerline_snap_projects_to_the_nearest_interior_point() {
        let point = RoadPoint::new(512, 100).unwrap();
        let start = RoadPoint::new(0, 0).unwrap();
        let end = RoadPoint::new(1_024, 0).unwrap();
        assert_eq!(
            project_point_to_segment(point, start, end),
            Some(RoadPoint::new(512, 0).unwrap())
        );
    }

    #[test]
    fn centerline_snap_quantizes_the_nearest_continuous_projection() {
        let point = RoadPoint::new(1_280, 1_024).unwrap();
        let start = RoadPoint::new(1_024, 1_024).unwrap();
        let end = RoadPoint::new(1_792, 1_280).unwrap();
        assert_eq!(
            project_point_to_segment(point, start, end),
            Some(RoadPoint::new(1_254, 1_101).unwrap())
        );
    }

    #[test]
    fn centerline_snap_preserves_interior_candidates_on_coprime_chords() {
        let start = RoadPoint::new(0, 0).unwrap();
        let end = RoadPoint::new(1_025, 256).unwrap();
        let cursor = RoadPoint::new(512, 128).unwrap();
        let projected = project_point_to_segment(cursor, start, end).unwrap();
        assert_eq!(projected, RoadPoint::new(512, 128).unwrap());
        assert_ne!(projected, start);
        assert_ne!(projected, end);
    }

    #[test]
    fn road_point_tile_uses_the_preview_center_cell_convention() {
        let point = RoadPoint::new(4_066, 1_536).unwrap();
        assert_eq!(road_point_to_tile(point), Some(TileCoord { x: 16, y: 6 }));
        assert_eq!(
            road_point_to_tile(RoadPoint::from_tile(TileCoord { x: 16, y: 6 })),
            Some(TileCoord { x: 16, y: 6 })
        );
    }

    #[test]
    fn preview_cost_estimate_is_fast_and_non_authoritative() {
        let map = MapResource::new(32, 32, 16.0);
        let budget = CityBudget {
            available_minor_units: i64::MAX,
        };
        let start = RoadPoint::from_tile(TileCoord { x: 4, y: 8 });
        let end = RoadPoint::from_tile(TileCoord { x: 7, y: 8 });
        let cost = road_placement_preview_cost(
            &map,
            &budget,
            start,
            end,
            profile_ids::SMALL_TWO_LANE_TWO_WAY,
        )
        .expect("valid cost estimate");
        assert!(cost > 0);
    }

    #[test]
    fn preview_cost_estimate_rejects_zero_length_insufficient_funds_and_out_of_bounds() {
        let map = MapResource::new(32, 32, 16.0);
        let start = RoadPoint::from_tile(TileCoord { x: 4, y: 8 });
        let end = RoadPoint::from_tile(TileCoord { x: 7, y: 8 });
        let funded = CityBudget {
            available_minor_units: i64::MAX,
        };
        let empty = CityBudget {
            available_minor_units: 0,
        };
        assert!(
            road_placement_preview_cost(
                &map,
                &funded,
                start,
                start,
                profile_ids::SMALL_TWO_LANE_TWO_WAY
            )
            .is_err()
        );
        assert!(
            road_placement_preview_cost(
                &map,
                &empty,
                start,
                end,
                profile_ids::SMALL_TWO_LANE_TWO_WAY
            )
            .is_err()
        );
        assert!(
            road_placement_preview_cost(
                &map,
                &funded,
                RoadPoint::from_tile(TileCoord { x: 30, y: 8 }),
                RoadPoint::from_tile(TileCoord { x: 35, y: 8 }),
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .is_err()
        );
    }

    #[test]
    fn clear_preview_rejects_geometry_only_and_accepts_legacy_clearable_tiles() {
        let geometry_only = TileData::default();
        assert!(!clear_preview_is_valid(geometry_only, true, false));

        let legacy_road = TileData {
            has_road: true,
            ..default()
        };
        assert!(clear_preview_is_valid(legacy_road, false, false));
    }

    #[test]
    fn picker_scroll_capture_is_owned_by_one_pointer_until_release() {
        assert!(road_profile_scroll_should_release(
            PointerId::Touch(7),
            false,
            true,
            false
        ));
        assert!(road_profile_scroll_should_release(
            PointerId::Touch(7),
            false,
            false,
            true
        ));
        assert!(!road_profile_scroll_should_release(
            PointerId::Touch(7),
            true,
            false,
            false
        ));
        assert!(!road_profile_scroll_should_release(
            PointerId::Touch(7),
            false,
            false,
            false
        ));
        assert!(road_profile_scroll_should_release(
            PointerId::Mouse,
            true,
            false,
            false
        ));
        assert!(!road_profile_scroll_should_release(
            PointerId::Mouse,
            false,
            true,
            true
        ));
        let mut capture = RoadProfileScrollStart::default();
        assert!(capture.capture(PointerId::Touch(7), Vec2::new(0.0, 24.0)));
        assert!(!capture.capture(PointerId::Touch(9), Vec2::new(0.0, 48.0)));
        assert!(capture.owns(PointerId::Touch(7)));
        assert!(!capture.owns(PointerId::Touch(9)));
        capture.release(PointerId::Touch(9));
        assert!(capture.owns(PointerId::Touch(7)));
        capture.release(PointerId::Touch(7));
        assert!(!capture.owns(PointerId::Touch(7)));
    }

    #[test]
    fn active_placement_releases_all_protected_chunks_on_cancel() {
        let map = MapResource::new(64, 64, 16.0);
        let mut session = RoadPlacementSession::default();
        let mut cache = ChunkRenderCache::default();
        let start = RoadPoint::from_tile(TileCoord { x: 2, y: 3 });
        let end = RoadPoint::from_tile(TileCoord { x: 20, y: 3 });
        session.capture(start, RoadPointerSource::Mouse);
        refresh_road_chunk_protection(&mut session, &mut cache, &map, start, Some(end));
        assert_eq!(session.protected_chunks.len(), 2);
        assert_eq!(cache.road_drag_protected.len(), 2);
        for chunk in &session.protected_chunks {
            assert!(cache.road_drag_protected.contains(chunk));
        }
        release_road_session(&mut session, &mut cache, RoadPlacementState::Cancelled);
        assert!(session.protected_chunks.is_empty());
        assert!(cache.road_drag_protected.is_empty());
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

    #[test]
    fn angle_guide_is_bounded_and_never_moves_a_clicked_road_tile() {
        let start = RoadPoint::from_tile(TileCoord { x: 8, y: 28 });
        let far = RoadPoint::from_tile(TileCoord { x: 20, y: 27 });
        assert_eq!(constrain_road_end(start, far, false, 96), far);
        let near = RoadPoint::new(start.x() + 2_560, start.y() + 30).unwrap();
        let aligned = RoadPoint::new(start.x() + 2_560, start.y()).unwrap();
        assert_eq!(constrain_road_end(start, near, false, 96), aligned);
        assert_eq!(constrain_road_end(start, near, true, 96), near);
    }

    #[test]
    fn ui_features_required_by_the_client_are_compiled_in() {
        let _ = bevy::ui::picking_backend::UiPickingPlugin;
        let _ = bevy::ui_render::UiRenderPlugin;
    }

    #[test]
    fn ui_profile_labels_use_only_ascii_glyphs() {
        for profile in RoadProfileCatalog::builtin().iter() {
            assert!(profile_option_label(profile).is_ascii());
        }
    }

    #[test]
    fn rejected_road_command_is_shown_to_the_player() {
        let mut app = App::new();
        app.init_resource::<Time>()
            .init_resource::<QueueFullFeedback>()
            .add_message::<BuildOutcome>()
            .add_systems(Startup, spawn_queue_full_feedback)
            .add_systems(
                Update,
                (collect_road_rejections, update_queue_full_feedback).chain(),
            );
        app.update();
        app.world_mut().write_message(BuildOutcome {
            action: BuildAction::PlaceRoadCurve {
                segment_id: None,
                profile_id: profile_ids::SMALL_TWO_LANE_TWO_WAY,
                start: RoadPoint::from_tile(TileCoord { x: 1, y: 1 }),
                end: RoadPoint::from_tile(TileCoord { x: 4, y: 1 }),
            },
            status: BuildOutcomeStatus::Rejected(BuildRejectionReason::InsufficientFunds),
        });
        app.update();
        let world = app.world_mut();
        let display = world
            .query_filtered::<&Node, With<QueueFullFeedbackRoot>>()
            .single(world)
            .unwrap()
            .display;
        let text = world
            .query_filtered::<&Text, With<QueueFullFeedbackText>>()
            .single(world)
            .unwrap()
            .0
            .clone();
        assert_eq!(display, Display::Flex);
        assert_eq!(text, "Not enough funds for this road.");
    }

    #[test]
    fn road_rejection_messages_do_not_expose_internal_debug_names() {
        assert_eq!(
            road_rejection_message(BuildRejectionReason::InvalidRoadCommand),
            "This road command is invalid."
        );
        assert_eq!(
            road_rejection_message(BuildRejectionReason::RoadGeometry(
                RoadGeometryNetworkError::InvalidProfile(profile_ids::SMALL_TWO_LANE_TWO_WAY)
            )),
            "The selected road profile is unavailable. Choose another profile and try again."
        );
    }

    #[test]
    fn picker_scroll_owner_is_released_from_input_state_without_drag_end() {
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        world.init_resource::<ButtonInput<MouseButton>>();
        world.init_resource::<Touches>();
        let picker = world
            .spawn((RoadProfilePickerRoot, RoadProfileScrollStart::default()))
            .id();
        assert!(
            world
                .get_mut::<RoadProfileScrollStart>(picker)
                .unwrap()
                .capture(PointerId::Mouse, Vec2::ZERO)
        );
        world
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
        world
            .run_system_once(release_finished_road_profile_scroll)
            .unwrap();
        assert!(
            world
                .get::<RoadProfileScrollStart>(picker)
                .unwrap()
                .pointer
                .is_some()
        );
        world
            .resource_mut::<ButtonInput<MouseButton>>()
            .release(MouseButton::Left);
        world
            .run_system_once(release_finished_road_profile_scroll)
            .unwrap();
        assert!(
            world
                .get::<RoadProfileScrollStart>(picker)
                .unwrap()
                .pointer
                .is_none()
        );
    }
}
