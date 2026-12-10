//! Write the fixture session for the browser test into a folder:
//! its media, `project.json` (the project as the desktop engine holds it),
//! and `reference.f32` (the desktop engine's render of it from the start,
//! interleaved little-endian `f32`, `FRAMES` frames).
//!
//! `cargo run -p studio-web-engine --example fixture -- web/engine/dist/fixture`

#[path = "../tests/session/mod.rs"]
mod session;

use project::Project as _;
use transport::{Transport as _, TransportAction};

fn main() {
    let folder = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder to write into"));
    std::fs::create_dir_all(&folder).unwrap();
    let actions = session::make(&folder);
    let engine = studio_engine::start(studio_engine::Config { output: studio_engine::Output::Offline, ..Default::default() }).unwrap();
    engine.new_session(&folder).unwrap();
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.project.execute_all(actions).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let mut samples = Vec::new();
    engine.render_into(session::FRAMES, &mut samples).unwrap();
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    std::fs::write(folder.join("reference.f32"), bytes).unwrap();
    std::fs::write(folder.join("project.json"), serde_json::to_vec(&engine.project.state()).unwrap()).unwrap();
    println!("wrote {} ({} frames)", folder.display(), session::FRAMES);
}
