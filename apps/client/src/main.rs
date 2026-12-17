mod plugins;

use bevy::prelude::*;
use bevy::ui_widgets::UiWidgetsPlugins;
use plugins::{BuildingsPlugin, CameraPlugin, InputPlugin, MapPlugin};
use simulation::SimulationPlugin;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Bekartos-City".to_owned(),
                resolution: (1280, 720).into(),
                ..default()
            }),
            ..default()
        }))
        .add_plugins(UiWidgetsPlugins)
        .add_plugins((
            SimulationPlugin,
            CameraPlugin,
            MapPlugin,
            BuildingsPlugin,
            InputPlugin,
        ))
        .run();
}
