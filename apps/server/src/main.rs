use bevy_app::App;
use bevy_time::TimePlugin;
use game_shared::MapResource;
use simulation::SimulationPlugin;

fn main() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, SimulationPlugin));
    app.update();

    let map = app.world().resource::<MapResource>();
    if map.is_infinite() {
        println!(
            "Bekartos-City headless simulation initialized: sparse infinite world ({} resident chunks, {}x{} chunk tiles)",
            map.chunks.len(),
            map.chunk_size_tiles,
            map.chunk_size_tiles
        );
    } else {
        println!(
            "Bekartos-City headless simulation initialized: {} x {} tiles",
            map.width_tiles, map.height_tiles
        );
    }
}
