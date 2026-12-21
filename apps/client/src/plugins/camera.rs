use std::f32::consts::FRAC_PI_4;

use bevy::{
    camera::ScalingMode,
    ecs::system::SystemParam,
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollPixelsPerLine},
    picking::{Pickable, hover::HoverMap, pointer::PointerId},
    prelude::*,
    window::PrimaryWindow,
};
use game_shared::{MapResource, TileCoord};

pub const DEFAULT_CAMERA_YAW_RAD: f32 = 0.0;
pub const DEFAULT_CAMERA_PITCH_RAD: f32 = -FRAC_PI_4;
pub const MIN_CAMERA_PITCH_RAD: f32 = -1.48;
pub const MAX_CAMERA_PITCH_RAD: f32 = -0.35;
pub const MIN_CAMERA_ZOOM_SCALE: f32 = 0.35;
pub const MAX_CAMERA_ZOOM_SCALE: f32 = 4.0;
pub const CAMERA_NEAR: f32 = -2000.0;
pub const CAMERA_FAR: f32 = 4000.0;
pub const CAMERA_ORBIT_DISTANCE: f32 = 500.0;
pub const CAPS_LOCK_DOUBLE_PRESS_WINDOW_SECS: f64 = 0.45;

#[derive(Resource, Clone, Copy, Debug)]
pub struct CameraRigState {
    pub focus: Vec2,
    pub yaw: f32,
    pub pitch: f32,
    pub zoom_scale: f32,
}

impl Default for CameraRigState {
    fn default() -> Self {
        Self {
            focus: Vec2::ZERO,
            yaw: DEFAULT_CAMERA_YAW_RAD,
            pitch: DEFAULT_CAMERA_PITCH_RAD,
            zoom_scale: 1.0,
        }
    }
}

impl CameraRigState {
    pub fn reset_orientation(&mut self) {
        self.yaw = DEFAULT_CAMERA_YAW_RAD;
        self.pitch = DEFAULT_CAMERA_PITCH_RAD;
    }

    pub fn forward_xz(&self) -> Vec2 {
        Vec2::new(-self.yaw.sin(), -self.yaw.cos())
    }

    pub fn right_xz(&self) -> Vec2 {
        Vec2::new(self.yaw.cos(), -self.yaw.sin())
    }

    pub fn compute_transform(&self) -> Transform {
        let forward_2d = self.forward_xz();
        let pitch_cos = self.pitch.cos();
        let pitch_sin = self.pitch.sin();
        let look_dir = Vec3::new(
            forward_2d.x * pitch_cos,
            pitch_sin,
            forward_2d.y * pitch_cos,
        )
        .normalize();
        let target = Vec3::new(self.focus.x, 0.0, self.focus.y);
        let eye = target - look_dir * CAMERA_ORBIT_DISTANCE;
        Transform::from_translation(eye).looking_at(target, Vec3::Y)
    }
}

#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct CameraZoomFrameSuppression {
    pub suppress_world_actions: bool,
}

#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct CapsLockResetTracker {
    pub last_press_secs: Option<f64>,
}

impl CapsLockResetTracker {
    pub fn register_just_pressed(&mut self, now_secs: f64) -> bool {
        if !now_secs.is_finite() {
            return false;
        }
        if let Some(prev) = self.last_press_secs
            && (now_secs - prev) >= 0.0
            && (now_secs - prev) <= CAPS_LOCK_DOUBLE_PRESS_WINDOW_SECS
        {
            self.last_press_secs = None;
            return true;
        }
        self.last_press_secs = Some(now_secs);
        false
    }
}

#[derive(Component)]
pub struct CityCamera;

type PointerUiNodeData = (
    &'static Node,
    &'static ComputedNode,
    &'static UiGlobalTransform,
    Option<&'static CalculatedClip>,
    Option<&'static Pickable>,
);
type PointerUiNodeQuery<'w, 's> = Query<'w, 's, PointerUiNodeData>;

/// UI hit testing scoped to the pointer performing the action.
#[derive(SystemParam)]
pub struct PointerOverUi<'w, 's> {
    hover_map: Option<Res<'w, HoverMap>>,
    nodes: PointerUiNodeQuery<'w, 's>,
}

impl PointerOverUi<'_, '_> {
    pub fn get(&self, pointer_id: PointerId) -> bool {
        self.hover_map
            .as_ref()
            .and_then(|map| map.get(&pointer_id))
            .is_some_and(|hits| hits.keys().any(|entity| self.nodes.get(*entity).is_ok()))
    }

    /// Tests position directly to cover same-frame touch releases.
    pub fn contains_position(&self, position: Vec2, scale_factor: f32) -> bool {
        let scale_factor = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        let position = position * scale_factor;
        self.nodes
            .iter()
            .any(|(node, computed, transform, clip, pickable)| {
                node.display != Display::None
                    && pickable
                        .is_none_or(|pickable| pickable.is_hoverable || pickable.should_block_lower)
                    && computed.contains_point(*transform, position)
                    && clip.is_none_or(|clip| clip.contains_point(position))
            })
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CameraUpdateSet;

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CameraRigState>()
            .init_resource::<CameraZoomFrameSuppression>()
            .init_resource::<CapsLockResetTracker>()
            .configure_sets(Update, CameraUpdateSet)
            .add_systems(Startup, spawn_camera)
            .add_systems(
                Update,
                (
                    handle_caps_lock_reset,
                    move_and_orbit_camera,
                    zoom_camera,
                    sync_camera_transform,
                )
                    .chain()
                    .in_set(CameraUpdateSet),
            );
    }
}

fn spawn_camera(mut commands: Commands, rig: Res<CameraRigState>) {
    commands.spawn((
        Camera3d::default(),
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::WindowSize,
            scale: rig.zoom_scale,
            near: CAMERA_NEAR,
            far: CAMERA_FAR,
            ..OrthographicProjection::default_3d()
        }),
        rig.compute_transform(),
        CityCamera,
    ));
}

fn handle_caps_lock_reset(
    input: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    mut tracker: ResMut<CapsLockResetTracker>,
    mut rig: ResMut<CameraRigState>,
) {
    if input.just_pressed(KeyCode::CapsLock)
        && tracker.register_just_pressed(time.elapsed_secs_f64())
    {
        rig.reset_orientation();
    }
}

fn move_and_orbit_camera(
    input: Res<ButtonInput<KeyCode>>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    mouse_motion: Res<AccumulatedMouseMotion>,
    time: Res<Time>,
    mut rig: ResMut<CameraRigState>,
) {
    let dt = time.delta_secs();
    let zoom_scale = rig.zoom_scale;

    let mut local_move = Vec2::ZERO;
    if input.pressed(KeyCode::KeyW) || input.pressed(KeyCode::ArrowUp) {
        local_move.y += 1.0;
    }
    if input.pressed(KeyCode::KeyS) || input.pressed(KeyCode::ArrowDown) {
        local_move.y -= 1.0;
    }
    if input.pressed(KeyCode::KeyA) || input.pressed(KeyCode::ArrowLeft) {
        local_move.x -= 1.0;
    }
    if input.pressed(KeyCode::KeyD) || input.pressed(KeyCode::ArrowRight) {
        local_move.x += 1.0;
    }

    if local_move != Vec2::ZERO {
        let dir = local_move.normalize();
        let world_delta =
            (rig.right_xz() * dir.x + rig.forward_xz() * dir.y) * 700.0 * zoom_scale * dt;
        rig.focus += world_delta;
    }

    if mouse_buttons.pressed(MouseButton::Middle) && mouse_motion.delta != Vec2::ZERO {
        let right = rig.right_xz();
        let forward = rig.forward_xz();
        let pitch_comp = (-rig.pitch.sin()).max(0.35);
        rig.focus -= right * (mouse_motion.delta.x * zoom_scale);
        rig.focus += forward * (mouse_motion.delta.y * zoom_scale / pitch_comp);
    }

    let yaw_speed = 1.5 * dt;
    if input.pressed(KeyCode::KeyQ) {
        rig.yaw += yaw_speed;
    }
    if input.pressed(KeyCode::KeyE) {
        rig.yaw -= yaw_speed;
    }

    let pitch_speed = 1.1 * dt;
    if input.pressed(KeyCode::KeyZ) {
        rig.pitch = (rig.pitch + pitch_speed).clamp(MIN_CAMERA_PITCH_RAD, MAX_CAMERA_PITCH_RAD);
    }
    if input.pressed(KeyCode::KeyC) {
        rig.pitch = (rig.pitch - pitch_speed).clamp(MIN_CAMERA_PITCH_RAD, MAX_CAMERA_PITCH_RAD);
    }
}

#[allow(clippy::too_many_arguments)]
fn zoom_camera(
    mouse_scroll: Res<AccumulatedMouseScroll>,
    scroll_conversion: Res<MouseScrollPixelsPerLine>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut rig: ResMut<CameraRigState>,
    mut zoom_suppression: ResMut<CameraZoomFrameSuppression>,
    camera: Single<(&Camera, &mut Projection), With<CityCamera>>,
    pointer_over_ui: PointerOverUi,
) {
    if pointer_over_ui.get(PointerId::Mouse)
        || window.cursor_position().is_some_and(|position| {
            pointer_over_ui.contains_position(position, window.scale_factor())
        })
    {
        return;
    }
    let scroll = mouse_scroll.to_lines(&scroll_conversion).delta.y;
    if scroll.abs() <= f32::EPSILON {
        return;
    }

    let (camera_ref, mut projection) = camera.into_inner();
    let current_global = GlobalTransform::from(rig.compute_transform());
    let Projection::Orthographic(orthographic) = &mut *projection else {
        return;
    };

    let previous_scale = rig.zoom_scale;
    let next_scale = (previous_scale * (-scroll * 0.12).exp())
        .clamp(MIN_CAMERA_ZOOM_SCALE, MAX_CAMERA_ZOOM_SCALE);
    if (next_scale - previous_scale).abs() > f32::EPSILON {
        zoom_suppression.suppress_world_actions = true;
    }

    if let Some(cursor_position) = window.cursor_position()
        && let Some(hit_before) = screen_to_ground_xz(camera_ref, &current_global, cursor_position)
    {
        let ratio = next_scale / previous_scale;
        rig.focus = hit_before + (rig.focus - hit_before) * ratio;
    }

    rig.zoom_scale = next_scale;
    orthographic.scale = next_scale;
}

fn sync_camera_transform(
    rig: Res<CameraRigState>,
    camera: Single<(&mut Transform, &mut Projection), With<CityCamera>>,
) {
    let (mut transform, mut projection) = camera.into_inner();
    *transform = rig.compute_transform();
    if let Projection::Orthographic(orthographic) = &mut *projection {
        orthographic.scale = rig.zoom_scale;
    }
}

pub fn screen_to_ground_xz(
    camera: &Camera,
    camera_transform: &GlobalTransform,
    screen_position: Vec2,
) -> Option<Vec2> {
    let ray = camera
        .viewport_to_world(camera_transform, screen_position)
        .ok()?;
    ray_to_ground_xz(ray)
}

pub fn ray_to_ground_xz(ray: Ray3d) -> Option<Vec2> {
    let denom = ray.direction.y;
    if denom.abs() <= 1e-5 {
        return None;
    }
    let t = -ray.origin.y / denom;
    if !(0.0..=CAMERA_FAR - CAMERA_NEAR).contains(&t) || !t.is_finite() {
        return None;
    }
    let hit = ray.origin + ray.direction.as_vec3() * t;
    if !hit.x.is_finite() || !hit.z.is_finite() {
        return None;
    }
    Some(Vec2::new(hit.x, hit.z))
}

pub fn ground_xz_to_tile(ground_xz: Vec2, map: &MapResource) -> Option<TileCoord> {
    map.world_to_tile(Vec2::new(ground_xz.x, -ground_xz.y))
}

pub fn tile_to_ground_xz(position: TileCoord, map: &MapResource) -> Option<Vec2> {
    let c = map.tile_center(position)?;
    Some(Vec2::new(c.x, -c.y))
}

pub fn screen_to_tile_3d(
    camera: &Camera,
    camera_transform: &GlobalTransform,
    screen_position: Vec2,
    map: &MapResource,
) -> Option<TileCoord> {
    let xz = screen_to_ground_xz(camera, camera_transform, screen_position)?;
    ground_xz_to_tile(xz, map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_lock_double_press_only_triggers_within_window_and_resets_orientation_only() {
        let mut tracker = CapsLockResetTracker::default();
        let mut rig = CameraRigState {
            focus: Vec2::new(120.0, -85.0),
            yaw: 1.2,
            pitch: -0.6,
            zoom_scale: 1.75,
        };

        assert!(!tracker.register_just_pressed(1.0));
        assert_eq!(rig.yaw, 1.2);

        assert!(!tracker.register_just_pressed(1.6));
        assert_eq!(rig.yaw, 1.2);

        assert!(tracker.register_just_pressed(1.9));
        rig.reset_orientation();
        assert_eq!(rig.yaw, DEFAULT_CAMERA_YAW_RAD);
        assert_eq!(rig.pitch, DEFAULT_CAMERA_PITCH_RAD);
        assert_eq!(rig.focus, Vec2::new(120.0, -85.0));
        assert_eq!(rig.zoom_scale, 1.75);
    }

    #[test]
    fn ground_picking_rejects_hits_beyond_the_far_plane() {
        let ray = Ray3d::new(
            Vec3::new(0.0, 1.0, 0.0),
            Dir3::new(Vec3::new(1.0, -0.0001, 0.0)).expect("direction"),
        );
        assert!(ray_to_ground_xz(ray).is_none());
    }

    #[test]
    fn camera_3d_ray_picks_focus_tile_after_yaw_and_pitch() {
        let map = MapResource::default();
        let rig = CameraRigState {
            focus: Vec2::new(24.0, -40.0),
            yaw: 0.75,
            pitch: -0.95,
            zoom_scale: 1.5,
        };
        let transform = rig.compute_transform();
        let forward = transform.forward().as_vec3();
        let ray = Ray3d::new(transform.translation, Dir3::new(forward).unwrap());
        let hit = ray_to_ground_xz(ray).expect("center ray hits ground plane");
        assert!((hit - rig.focus).length() < 1e-2);

        let expected_tile = ground_xz_to_tile(rig.focus, &map);
        let hit_tile = ground_xz_to_tile(hit, &map);
        assert_eq!(hit_tile, expected_tile);
    }
}
