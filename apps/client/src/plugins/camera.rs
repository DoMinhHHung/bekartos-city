use bevy::{
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollPixelsPerLine},
    prelude::*,
    window::PrimaryWindow,
};
use game_shared::MapResource;

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_camera).add_systems(
            Update,
            (move_camera, zoom_camera, clamp_camera_to_map).chain(),
        );
    }
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn(Camera2d);
}

fn move_camera(
    input: Res<ButtonInput<KeyCode>>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    mouse_motion: Res<AccumulatedMouseMotion>,
    time: Res<Time>,
    camera: Single<(&mut Transform, &Projection), With<Camera2d>>,
) {
    let (mut transform, projection) = camera.into_inner();
    let zoom_scale = match projection {
        Projection::Orthographic(orthographic) => orthographic.scale,
        _ => 1.0,
    };

    let mut direction = Vec2::ZERO;

    if input.pressed(KeyCode::KeyW) || input.pressed(KeyCode::ArrowUp) {
        direction.y += 1.0;
    }
    if input.pressed(KeyCode::KeyS) || input.pressed(KeyCode::ArrowDown) {
        direction.y -= 1.0;
    }
    if input.pressed(KeyCode::KeyA) || input.pressed(KeyCode::ArrowLeft) {
        direction.x -= 1.0;
    }
    if input.pressed(KeyCode::KeyD) || input.pressed(KeyCode::ArrowRight) {
        direction.x += 1.0;
    }

    if direction != Vec2::ZERO {
        let movement = direction.normalize() * 700.0 * zoom_scale * time.delta_secs();
        transform.translation.x += movement.x;
        transform.translation.y += movement.y;
    }

    if mouse_buttons.pressed(MouseButton::Middle) && mouse_motion.delta != Vec2::ZERO {
        transform.translation.x -= mouse_motion.delta.x * zoom_scale;
        transform.translation.y += mouse_motion.delta.y * zoom_scale;
    }
}

fn zoom_camera(
    mouse_scroll: Res<AccumulatedMouseScroll>,
    scroll_conversion: Res<MouseScrollPixelsPerLine>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&mut Transform, &mut Projection), With<Camera2d>>,
) {
    let (mut transform, mut projection) = camera.into_inner();
    let scroll = mouse_scroll.to_lines(&scroll_conversion).delta.y;

    if scroll.abs() <= f32::EPSILON {
        return;
    }

    let Projection::Orthographic(orthographic) = &mut *projection else {
        return;
    };

    let previous_scale = orthographic.scale;
    let next_scale = (previous_scale * (-scroll * 0.12).exp()).clamp(0.35, 4.0);

    if let Some(cursor_position) = window.cursor_position() {
        let cursor_offset = Vec2::new(
            cursor_position.x - window.width() * 0.5,
            window.height() * 0.5 - cursor_position.y,
        );
        let world_before = transform.translation.truncate() + cursor_offset * previous_scale;
        let world_after = transform.translation.truncate() + cursor_offset * next_scale;

        orthographic.scale = next_scale;
        transform.translation += (world_before - world_after).extend(0.0);
    } else {
        orthographic.scale = next_scale;
    }
}

fn clamp_camera_to_map(
    window: Single<&Window, With<PrimaryWindow>>,
    map: Res<MapResource>,
    camera: Single<(&mut Transform, &Projection), With<Camera2d>>,
) {
    let (mut transform, projection) = camera.into_inner();
    clamp_camera_bounds(&mut transform, projection, *window, &map);
}

fn clamp_camera_bounds(
    transform: &mut Transform,
    projection: &Projection,
    window: &Window,
    map: &MapResource,
) {
    if map.width_tiles == 0 || map.height_tiles == 0 {
        return;
    }

    let scale = match projection {
        Projection::Orthographic(orthographic) => orthographic.scale,
        _ => return,
    };
    let map_half_size = Vec2::new(
        map.width_tiles as f32 * map.tile_size_meters * 0.5,
        map.height_tiles as f32 * map.tile_size_meters * 0.5,
    );
    let viewport_half_size = Vec2::new(window.width(), window.height()) * scale * 0.5;
    let camera_limit = (map_half_size - viewport_half_size).max(Vec2::ZERO);

    transform.translation.x = transform
        .translation
        .x
        .clamp(-camera_limit.x, camera_limit.x);
    transform.translation.y = transform
        .translation
        .y
        .clamp(-camera_limit.y, camera_limit.y);
}
