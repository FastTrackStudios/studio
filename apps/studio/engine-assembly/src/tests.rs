#[allow(dead_code, reason = "shared with follow.rs: preloaded.rs uses one of its songs")]
mod follow_support;
#[allow(dead_code)] // each old suite's port uses part of it
mod heard_first;
mod old_support;
// Shared with the examples (`rig_levels`, `rig_soak`), which include it by path as an outside user of this crate.
#[path = "../tests/studio_parts/mod.rs"]
mod studio_parts;
// Shared with the `ignition` bench, which includes it by path as an outside user of this crate.
mod arranging;
mod audition;
mod automation;
mod automation_timing;
mod chains;
mod chart;
mod chart_piano;
mod clips;
mod connect_ableton;
mod device;
mod device_hosts;
mod drum_hits;
mod ears;
mod editing;
mod effect_keys;
mod effect_settings;
mod effects;
mod engine;
mod export;
mod follow;
mod gain_staging;
mod graph;
mod grouped_comp;
mod guide;
mod history;
mod hosted_latency;
mod input_monitoring;
mod instruments;
mod jsfx;
mod kit;
mod leaving;
mod let_go;
mod levels;
mod lighting;
mod lighting_arrangement;
mod lighting_busk_playback;
mod lighting_no_allocation;
mod live_taps;
mod loading;
mod mastering;
mod media_pin;
mod midi;
mod midi_in;
mod midi_out;
mod midi_record;
mod midi_replug;
mod missing_media;
mod mix_check;
mod mix_check_large;
mod no_allocation;
mod note_effects;
mod offline;
mod old_ahead;
mod old_locate_pdc;
mod old_parallel;
mod old_pdc;
mod old_perf;
mod old_render;
mod old_render_graph;
mod old_sessions;
mod old_sleep;
mod on_its_frame;
mod other_programs;
mod other_song;
mod outside;
mod passages;
mod peaks;
mod perf;
mod pitch_correction;
mod playback_position;
mod plugin_scan;
mod plugins;
mod preloaded;
mod prepare;
mod presets;
mod preview;
mod project;
mod readings;
mod recording;
mod recording_latency;
mod reference;
mod reference_compare;
mod reference_mode;
mod render;
mod render_copies;
mod resting;
mod review;
mod rooms;
mod same_recording_name;
mod score;
mod seek_preroll;
mod sends;
mod served;
mod session;
mod set_patches;
mod setlist;
mod show_plays;
mod signal;
mod signal_clap;
mod signal_live;
mod signal_view;
mod song_analysis;
mod sound_path;
mod standby;
mod streaming;
mod strips_there;
#[path = "../tests/lighting_support/mod.rs"]
mod support;
mod surface_meters;
mod surfaces;
mod taken_back;
mod template;
mod trial;
mod tuning;
mod video;
mod video_capture;
mod video_linked;
mod view_switch;
mod virtual_keyboard;
mod watching;
mod web_fixtures;

/// What `env!("CARGO_TARGET_TMPDIR")` is to an integration test (cargo defines it for those only): `target/tmp`.
fn target_tmpdir() -> &'static str {
    let exe = std::env::current_exe().expect("the test program's own path");
    let target = exe.ancestors().nth(3).expect("target/<profile>/deps/<test program>");
    Box::leak(target.join("tmp").to_string_lossy().into_owned().into_boxed_str())
}

/// The engines these tests open look for no plug-in installed on this
/// machine, and leave the person's own scan alone: the one that did
/// started a Wine process for each Windows plug-in, for each engine.
#[test]
fn a_tests_engine_never_looks_at_the_installed_plug_ins() {
    use studio_parts::built_in_effects::{jsfx_folders, vst3_folders};
    let of_tests = |folder: &std::path::PathBuf| {
        folder.starts_with(std::env::temp_dir()) || folder.components().any(|part| part.as_os_str() == "target")
    };
    assert!(
        vst3_folders().iter().chain(&jsfx_folders()).all(of_tests),
        "{:?} {:?}",
        vst3_folders(),
        jsfx_folders()
    );
}

/// Host the plug-ins in `folders` and wait until their scan has found them
/// all: the scan runs in the background (a project opens without waiting),
/// so a test that adds a plug-in straight after would find it still being
/// scanned, and its slot passing its sound through.
fn host_and_find(engine: &crate::Engine, folders: Vec<std::path::PathBuf>) {
    engine.host_plugins(folders);
    engine
        .wait_for_plugins(std::time::Duration::from_secs(120))
        .expect("the plug-ins are found within two minutes");
}

/// The transport `config` starts with, playing from 0 on its first block
/// with the metronome off, as a render's copy starts (`mixdown.rs`): no
/// play is started, so nothing fades in (play's fade-in,
/// `transport::DECLICK_FRAMES`, is for what's heard live) and what's
/// rendered is the song's samples from its first frame.
fn already_playing(config: &crate::Config) -> Option<transport::TransportState> {
    use transport::TransportAction;
    let state = transport::TransportState::new(config.rate, config.bpm)
        .apply(TransportAction::SetMetronome { on: false }, 0)
        .and_then(|state| state.apply(TransportAction::Play, 0))
        .expect("a stopped transport plays");
    Some(state)
}

/// The same input from the same song position must yield the same stream
/// however the device or Guard divides it. Include a size that doesn't
/// divide an FFT hop, MIDI beat or video frame.
fn across_blocks<T: Eq>(name: &str, render: impl Fn(u32) -> Vec<T>) {
    let reference = render(128);
    assert!(!reference.is_empty(), "{name}: no output");
    for block in [32, 137, 1024] {
        let other = render(block);
        assert_eq!(other.len(), reference.len(), "{name} at {block} frames");
        if let Some(first) = reference.iter().zip(other).position(|(a, b)| *a != b) {
            panic!("{name} first differs at output {first}, 128 versus {block} frames");
        }
    }
}

/// Compare both channels, including signed zeros. A missing processor
/// passing dry audio through mustn't count as an effect passing the test.
fn audio_across_blocks(name: &str, make: impl Fn(u32) -> crate::Engine) {
    compare_with_export(name, make(128));
    across_blocks(name, |block| {
        let engine = make(block);
        instruments::play(&engine);
        let mut samples = Vec::new();
        engine.render_into(72_000, &mut samples).unwrap();
        assert_eq!(samples.len(), 144_000);
        assert!(samples.iter().all(|s| s.is_finite()), "{name}: non-finite output");
        assert!(samples.iter().any(|s| *s != 0.0), "{name}: silent");
        samples.into_iter().map(f32::to_bits).collect()
    });
}

/// Use the real mixdown copy, including its reconstruction of the effect
/// and its parameters. The fixtures use synthetic audio.
fn compare_with_export(name: &str, engine: crate::Engine) {
    use ::render::{self, Listening as _};

    let folder = tempfile::tempdir().unwrap();
    let song = folder.path();
    engine.use_media_of(song);
    let files = engine
        .listening
        .render_mix(render::RenderMix {
            request: render::RenderRequest {
                range: render::Range::Span { from: 0., to: 1.5 },
                naming: render::Naming {
                    folder: "Renders".into(),
                    pattern: "master".into(),
                },
                ..Default::default()
            },
            change: Vec::new(),
            bypass_signal: false,
            exact: true,
            full: false,
        })
        .unwrap();
    let mut reference = old_support::both(&std::fs::read(song.join(&files[0].path)).unwrap());
    let latency = u64::from(engine.latency().unwrap());
    // Play alone ramps the master in. Check those frames too.
    for (frame, pair) in reference
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .take(transport::DECLICK_FRAMES as usize)
        .enumerate()
    {
        for sample in pair {
            *sample *= frame as f32 / transport::DECLICK_FRAMES as f32;
        }
    }
    instruments::play(&engine);
    let mut played = Vec::new();
    engine.render_into(72_000 + latency, &mut played).unwrap();
    let played = &played[2 * latency as usize..];
    assert_eq!(played.len(), reference.len(), "{name}");
    assert!(played.iter().any(|s| *s != 0.), "{name} silent");
    assert_eq!(
        played.iter().zip(&reference).position(|(a, b)| a.to_bits() != b.to_bits()),
        None,
        "{name} first different interleaved sample after compensating {latency} frames"
    );
}
