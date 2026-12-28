//! Gain staging asked for in a window: the engine listens, the window sets
//! what it proposes as its own step, so its undo takes it back.

use audio_item::AudioItem;
use dioxus::prelude::ReadableExt as _;
use gain_staging::{MatchLoudness, Target, Where};
use item::{ItemAction, ItemId};
use track::{Track, TrackAction, TrackId};

use super::common::{Room, Window, engine};

/// Two seconds of a 1 kHz sine, -20 LUFS on both sides.
fn sine(path: &std::path::Path) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for k in 0..96_000 {
        writer
            .write_sample(((f64::from(k) / 48.0 * std::f64::consts::TAU).sin() * 0.1) as f32)
            .unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn a_track_staged_in_a_window_is_the_windows_own_step() {
    staged(false);
}

#[test]
fn a_track_staged_by_command_is_the_windows_own_step() {
    staged(true);
}

fn staged(command: bool) {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("sine.wav");
    sine(&file);
    let mut room = Room::new(engine(), 0);
    let studio = room.join(1, "Someone");
    studio.borrow_mut().set_recorder(room.engine.clone());
    room.pump();
    let mut window = Window::open_on(studio.clone(), Some(room.hub.clone()), "Session");
    window.does(|screen| {
        screen.run_actions(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Sine"),
            }
            .into(),
            ItemAction::AddItem {
                item: AudioItem::new(file.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 2.0),
            }
            .into(),
        ]);
    });
    room.pump();
    let trim = || studio.borrow().project().mixer.strip(TrackId(1)).trim;

    window.does(|screen| {
        let request = MatchLoudness {
            tracks: [TrackId(1)].into(),
            span: None,
            target: Target {
                lufs: -23.0,
                max_true_peak: -6.0,
            },
            control: Where::Trim,
            together: false,
            dry_run: false,
        };
        if command {
            screen.run_action(gain_staging::GainStagingAction::MatchLoudness(request).into());
            return;
        }
        screen.stage_gains(request.clone());
        screen.run_named("history.undo");
        assert_eq!(screen.still_working().0, 0);
        assert!(screen.project.peek().tracks.get(TrackId(1)).is_some());
        screen.stage_gains(request);
    });
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while trim() == 0.0 {
        assert!(std::time::Instant::now() < until, "nothing was staged");
        room.pump();
        window.tick();
    }
    assert!((trim() + 3.0).abs() < 0.1, "{}", trim());
    window.does(|screen| screen.run_named("history.undo"));
    assert_eq!(trim(), 0.0, "this window's own step");
}
