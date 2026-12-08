mod plugins;

use bevy::prelude::*;
use plugins::{CameraPlugin, InputPlugin, MapPlugin};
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
        .add_plugins((SimulationPlugin, MapPlugin, CameraPlugin, InputPlugin))
        .run();
}
