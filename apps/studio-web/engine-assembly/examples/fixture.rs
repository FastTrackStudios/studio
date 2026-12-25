//! Write the fixture session for the browser test into a folder:
//! its media, `project.json` (the project as the desktop engine holds it),
//! and `reference.f32` (the desktop engine's render of it from the start,
//! interleaved little-endian `f32`, `FRAMES` frames), and `input.json`
//! (one track taking input channel 2, armed and monitored: the input test);
//! `sampler.json` and `tones.signalpack` (one track on a sampled instrument).
//!
//! `cargo run -p studio-web-engine --example fixture -- web/engine/dist/fixture`

#[path = "../tests/session/tones.rs"]
mod tones;

use project::Project as _;
use transport::{Transport as _, TransportAction};

fn main() {
    let folder = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder to write into"));
    std::fs::create_dir_all(&folder).unwrap();
    song_fixture::write_media(&folder);
    let actions = song_fixture::session();
    let engine = studio_engine::start(studio_engine::Config {
        output: studio_engine::Output::Offline,
        ..Default::default()
    })
    .unwrap();
    engine.new_session(&folder).unwrap();
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.project.execute_all(actions).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let mut samples = Vec::new();
    engine.render_into(song_fixture::FRAMES, &mut samples).unwrap();
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    std::fs::write(folder.join("reference.f32"), bytes).unwrap();
    std::fs::write(folder.join("project.json"), serde_json::to_vec(&engine.project.state()).unwrap()).unwrap();
    std::fs::write(folder.join("input.json"), serde_json::to_vec(&input()).unwrap()).unwrap();
    let sampler = tones::track_on("tones")
        .iter()
        .fold(project::ProjectState::default(), |project, action| project.apply(action).unwrap());
    std::fs::write(folder.join("sampler.json"), serde_json::to_vec(&sampler).unwrap()).unwrap();
    tones::tones(&folder, "tones", 440.0);
    println!("wrote {} ({} frames)", folder.display(), song_fixture::FRAMES);
}

/// One track, "Guitar", on input channel 2, armed, monitoring on.
fn input() -> project::ProjectState {
    use mixer::{Input, MixerAction, Monitoring};
    use project::ProjectAction;
    use track::{Track, TrackAction, TrackId};
    let id = TrackId(1);
    let actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(id, "Guitar"),
        }
        .into(),
        MixerAction::SetInput {
            id,
            input: Some(Input::Audio { channel: 2 }),
            port: None,
        }
        .into(),
        MixerAction::SetRecordArm { id, armed: true }.into(),
        MixerAction::SetMonitoring {
            id,
            monitoring: Monitoring::On,
        }
        .into(),
    ];
    actions
        .iter()
        .fold(project::ProjectState::default(), |project, action| project.apply(action).unwrap())
}
