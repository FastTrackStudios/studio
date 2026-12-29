//! The files a chain's blocks load.

use crate::signal::chain;
use effect_making::{Making, Rendering};
use signal::{AssetRef, Block, Chain};

const MAKING: Making = Making {
    rate: time::SampleRate::constant(48_000),
    max_frames: 512,
    channels: 2,
    rendering: Rendering::Live,
};

fn cabinet(path: &str) -> Result<(), String> {
    let block = Block::signal("1", "cab").asset(AssetRef::path(path));
    chain(&Chain::serial("Guitar", vec![block]), MAKING).map(drop)
}

/// A window's list of files names them by their place in the Signal home:
/// they are looked for there, not under the folder the app was started in.
#[test]
fn a_file_named_by_its_place_in_the_signal_home_is_looked_for_there() {
    let why = cabinet("rig-library/guitar/cabs/No such cabinet.wav").expect_err("no such file");
    assert!(why.contains("Studio/Signal/rig-library/guitar/cabs/No such cabinet.wav"), "{why}");
}

#[test]
fn a_file_named_by_its_path_is_read_there() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("2x12.wav");
    std::fs::write(&path, signal_dsp::wav::write_mono_f32(&[1.0, 0.5, 0.25], 48_000)).expect("written");
    cabinet(&path.display().to_string()).expect("it loads");
    cabinet(&dir.path().join("gone.wav").display().to_string()).expect_err("no such file");
}
