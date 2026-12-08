use bevy_app::App;
use bevy_time::TimePlugin;
use game_shared::MapResource;
use simulation::SimulationPlugin;

fn main() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, SimulationPlugin));
    app.update();

    let map = app.world().resource::<MapResource>();
    println!(
        "Bekartos-City headless simulation initialized: {} x {} tiles",
        map.width_tiles, map.height_tiles
    );
}
