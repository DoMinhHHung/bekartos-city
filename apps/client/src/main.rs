mod plugins;

use bevy::prelude::*;
use plugins::{
    BuildingsPlugin, CameraPlugin, InputPlugin, MapPlugin, TrafficSignalsPlugin,
    TrafficVehiclesPlugin,
};
use simulation::{SimulationPlugin, StarterScenarioPlugin};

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
        .add_plugins((
            SimulationPlugin,
            StarterScenarioPlugin,
            CameraPlugin,
            MapPlugin,
            TrafficSignalsPlugin,
            TrafficVehiclesPlugin,
            BuildingsPlugin,
            InputPlugin,
        ))
        .run();
}
