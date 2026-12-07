use bevy::{
    input::touch::Touches,
    prelude::*,
    window::PrimaryWindow,
};
use game_shared::{BuildKind, BuildRequested, MapResource, TileCoord, ZoneKind};
use simulation::SimulationSet;

#[derive(Resource)]
struct ActiveBuildTool(BuildKind);

impl Default for ActiveBuildTool {
    fn default() -> Self {
        Self(BuildKind::Road)
    }
}

pub struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ActiveBuildTool>().add_systems(
            Update,
            (select_build_tool, send_pointer_build_requests)
                .chain()
                .before(SimulationSet::ApplyCommands),
        );
    }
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
    }
}

fn send_pointer_build_requests(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<Camera2d>>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    touches: Res<Touches>,
    active_tool: Res<ActiveBuildTool>,
    map: Res<MapResource>,
    mut requests: MessageWriter<BuildRequested>,
) {
    let (camera, camera_transform) = *camera;

    if mouse_buttons.just_pressed(MouseButton::Left)
        && let Some(cursor_position) = window.cursor_position()
        && let Some(position) =
            screen_to_tile(camera, camera_transform, cursor_position, &map)
    {
        requests.write(BuildRequested {
            position,
            kind: active_tool.0,
        });
    }

    for touch in touches.iter_just_pressed() {
        if let Some(position) =
            screen_to_tile(camera, camera_transform, touch.position(), &map)
        {
            requests.write(BuildRequested {
                position,
                kind: active_tool.0,
            });
        }
    }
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
