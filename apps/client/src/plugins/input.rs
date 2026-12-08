use bevy::{input::touch::Touches, prelude::*, window::PrimaryWindow};
use game_shared::{
    BuildKind, BuildRequested, MapResource, RoadSegmentRequested, RoadType, TileCoord, ZoneKind,
};
use simulation::SimulationSet;

#[derive(Resource)]
struct ActiveBuildTool(BuildKind);

impl Default for ActiveBuildTool {
    fn default() -> Self {
        Self(BuildKind::Road)
    }
}

#[derive(Resource, Default)]
struct RoadDragStart(Option<TileCoord>);

#[derive(Component)]
struct RoadPreviewVisual;

pub struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ActiveBuildTool>()
            .init_resource::<RoadDragStart>()
            .add_systems(Startup, spawn_road_preview)
            .add_systems(
                Update,
                (
                    select_build_tool,
                    send_mouse_zone_requests,
                    begin_mouse_road_drag,
                    finish_mouse_road_drag,
                    send_touch_build_requests,
                    update_road_preview,
                )
                    .chain()
                    .before(SimulationSet::ApplyCommands),
            );
    }
}

fn spawn_road_preview(mut commands: Commands) {
    commands.spawn((
        Sprite::from_color(Color::srgba(0.2, 0.85, 0.35, 0.45), Vec2::ONE),
        Transform::from_xyz(0.0, 0.0, 2.0),
        Visibility::Hidden,
        RoadPreviewVisual,
    ));
}

fn select_build_tool(
    keyboard: Res<ButtonInput<KeyCode>>,
    mut active_tool: ResMut<ActiveBuildTool>,
) {
    if keyboard.just_pressed(KeyCode::Digit1) {
        active_tool.0 = BuildKind::Road;
    } else if keyboard.just_pressed(KeyCode::Digit2) {
        active_tool.0 = BuildKind::Zone(ZoneKind::Residential);
    } else if keyboard.just_pressed(KeyCode::Digit3) {
        active_tool.0 = BuildKind::Zone(ZoneKind::Commercial);
    } else if keyboard.just_pressed(KeyCode::Digit4) {
        active_tool.0 = BuildKind::Zone(ZoneKind::Industrial);
    } else if keyboard.just_pressed(KeyCode::Digit5) {
        active_tool.0 = BuildKind::Clear;
    }
}

fn send_mouse_zone_requests(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<Camera2d>>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    active_tool: Res<ActiveBuildTool>,
    map: Res<MapResource>,
    mut requests: MessageWriter<BuildRequested>,
) {
    if !mouse_buttons.just_pressed(MouseButton::Left) || active_tool.0 == BuildKind::Road {
        return;
    }

    let (camera, camera_transform) = *camera;
    let Some(cursor_position) = window.cursor_position() else {
        return;
    };
    let Some(position) = screen_to_tile(camera, camera_transform, cursor_position, &map) else {
        return;
    };

    requests.write(BuildRequested {
        position,
        kind: active_tool.0,
    });
}

fn begin_mouse_road_drag(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<Camera2d>>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    active_tool: Res<ActiveBuildTool>,
    map: Res<MapResource>,
    mut drag_start: ResMut<RoadDragStart>,
) {
    if !mouse_buttons.just_pressed(MouseButton::Left) {
        return;
    }

    drag_start.0 = None;
    if active_tool.0 != BuildKind::Road {
        return;
    }

    let (camera, camera_transform) = *camera;
    if let Some(position) = window
        .cursor_position()
        .and_then(|cursor| screen_to_tile(camera, camera_transform, cursor, &map))
    {
        drag_start.0 = Some(position);
    }
}

fn finish_mouse_road_drag(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<Camera2d>>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    map: Res<MapResource>,
    mut drag_start: ResMut<RoadDragStart>,
    mut requests: MessageWriter<RoadSegmentRequested>,
) {
    if !mouse_buttons.just_released(MouseButton::Left) {
        return;
    }

    let Some(start) = drag_start.0.take() else {
        return;
    };
    let (camera, camera_transform) = *camera;
    if let Some(end) = window
        .cursor_position()
        .and_then(|cursor| screen_to_tile(camera, camera_transform, cursor, &map))
    {
        requests.write(RoadSegmentRequested {
            start,
            end,
            road_type: RoadType::Local,
        });
    }
}

fn send_touch_build_requests(
    camera: Single<(&Camera, &GlobalTransform), With<Camera2d>>,
    touches: Res<Touches>,
    active_tool: Res<ActiveBuildTool>,
    map: Res<MapResource>,
    mut drag_start: ResMut<RoadDragStart>,
    mut build_requests: MessageWriter<BuildRequested>,
    mut road_requests: MessageWriter<RoadSegmentRequested>,
) {
    let (camera, camera_transform) = *camera;

    if active_tool.0 != BuildKind::Road {
        drag_start.0 = None;
    }

    for touch in touches.iter_just_pressed() {
        let Some(position) = screen_to_tile(camera, camera_transform, touch.position(), &map)
        else {
            continue;
        };

        if active_tool.0 == BuildKind::Road {
            if let Some(start) = drag_start.0.take() {
                road_requests.write(RoadSegmentRequested {
                    start,
                    end: position,
                    road_type: RoadType::Local,
                });
            } else {
                drag_start.0 = Some(position);
            }
        } else {
            build_requests.write(BuildRequested {
                position,
                kind: active_tool.0,
            });
        }
    }
}

fn update_road_preview(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<Camera2d>>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    active_tool: Res<ActiveBuildTool>,
    drag_start: Res<RoadDragStart>,
    map: Res<MapResource>,
    preview: Single<(&mut Transform, &mut Sprite, &mut Visibility), With<RoadPreviewVisual>>,
) {
    let (mut transform, mut sprite, mut visibility) = preview.into_inner();

    if active_tool.0 != BuildKind::Road || !mouse_buttons.pressed(MouseButton::Left) {
        *visibility = Visibility::Hidden;
        return;
    }

    let Some(start) = drag_start.0 else {
        *visibility = Visibility::Hidden;
        return;
    };
    let (camera, camera_transform) = *camera;
    let Some(end) = window
        .cursor_position()
        .and_then(|cursor| screen_to_tile(camera, camera_transform, cursor, &map))
    else {
        *visibility = Visibility::Hidden;
        return;
    };
    let (Some(start_center), Some(end_center)) = (map.tile_center(start), map.tile_center(end))
    else {
        *visibility = Visibility::Hidden;
        return;
    };

    let delta = end_center - start_center;
    if delta.length_squared() <= f32::EPSILON {
        *visibility = Visibility::Hidden;
        return;
    }

    let aligned = start.x == end.x || start.y == end.y;
    let length = delta.length() + map.tile_size_meters * 0.5;
    sprite.custom_size = Some(Vec2::new(length, (map.tile_size_meters * 0.35).max(2.0)));
    sprite.color = if aligned {
        Color::srgba(0.2, 0.85, 0.35, 0.45)
    } else {
        Color::srgba(0.95, 0.2, 0.15, 0.55)
    };
    transform.translation = ((start_center + end_center) * 0.5).extend(2.0);
    transform.rotation = Quat::from_rotation_z(delta.y.atan2(delta.x));
    *visibility = Visibility::Visible;
}

fn screen_to_tile(
    camera: &Camera,
    camera_transform: &GlobalTransform,
    screen_position: Vec2,
    map: &MapResource,
) -> Option<TileCoord> {
    let world_position = camera
        .viewport_to_world_2d(camera_transform, screen_position)
        .ok()?;
    map.world_to_tile(world_position)
}
