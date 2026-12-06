use std::env;

use player::{engine::Engine, error::PlayerError};

fn main() -> Result<(), PlayerError> {
    let args: Vec<String> = env::args().collect();
    let dir = args.get(1).ok_or(PlayerError::MissingArgument)?;

    let mut app = Engine::default();
    let _ = app.load_library(dir.to_string());
    let _ = ratatui::run(|terminal| app.run(terminal));
    Ok(())
}
