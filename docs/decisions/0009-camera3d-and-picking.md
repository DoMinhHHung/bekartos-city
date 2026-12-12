# ADR-0009: Camera3d Migration, Ground-Plane Picking, and CAPS LOCK Orientation Reset

- Status: Accepted
- Date: 2026-12-10

## Context

`Camera2d` cannot pitch (`Z`/`C`). Additionally, the earlier `Q`/`E` 2D rotation rotated `WASD` movement but broke middle-mouse drag panning and cursor-anchored zoom.

## Decision

- Migrate `CityCamera` to `Camera3d` with `Projection::Orthographic` (`ScalingMode::WindowSize`), controlled by `CameraRigState` (`focus`, `yaw`, `pitch`, `zoom_scale`).
- `WASD`/Arrows and middle-mouse drag pan in the camera's ground-plane orientation (`right_xz`, `forward_xz`).
- `Q`/`E` rotate yaw; `Z`/`C` adjust pitch clamped within `[-1.48, -0.35]` rad to prevent camera flipping or underground clipping.
- `MouseWheel` zoom anchors the `y = 0` ground-plane ray hit under the cursor.
- Mouse picking casts a `Ray3d` via `viewport_to_world` onto `y = 0`, converting `(x, z)` to `TileCoord` (`(x, -z)` -> `world_to_tile`) and resolving logical targets deterministically (`BuildingId > Road > Zone`).
- Double-pressing `CapsLock` (`just_pressed` edge-triggered, ignoring OS repeats) within `450 ms` resets `yaw` and `pitch` only, without altering `focus`, `zoom_scale`, `SelectedTool`, or `RemovePresentationState`.

## Consequences

- Cargo.toml enables 3d_bevy_render, bevy_ui, bevy_ui_widgets, and bevy_picking alongside 2d_bevy_render; Bevy 0.20.1 dependencies are resolved in Cargo.lock.
- Confirmation controls use ui_widgets::Button with Activate observers. Deprecated Interaction and ui::widget::Button aliases are not used.
