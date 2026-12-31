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
    // Written, and the window told so: an undo before that is refused.
    while trim() == 0.0 || window.does(|screen| screen.still_working().0) != 0 {
        assert!(std::time::Instant::now() < until, "nothing was staged");
        room.pump();
        window.tick();
    }
    assert!((trim() + 3.0).abs() < 0.1, "{}", trim());
    window.does(|screen| screen.run_named("history.undo"));
    // A long song's undo is written apart from the window, as its edits are.
    while trim() != 0.0 {
        assert!(std::time::Instant::now() < until, "this window's own step: {}", trim());
        room.pump();
        window.tick();
    }
}

#[test]
fn staging_preview_and_lock() {
    use super::common::{advance, run};
    use super::toolbars::drawn::click;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("signal.wav");
    sine(&file);
    let mut room = Room::new(engine(), 0);
    let studio = room.join(1, "Mixer");
    studio.borrow_mut().set_recorder(room.engine.clone());
    room.pump();
    run(
        &studio,
        TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Drums"),
        },
    )
    .unwrap();
    for i in 0..2 {
        run(
            &studio,
            ItemAction::AddItem {
                item: AudioItem::new(file.display().to_string()).item(ItemId(i + 1), TrackId(1), i as f64 * 2., 2.),
            },
        )
        .unwrap();
    }
    room.pump();
    let (mut window, screen) = super::window_point::draw_at(studio.clone(), "Mix", Some(room.hub.clone()), None, (402, 874));
    window.in_runtime(|| {
        screen.stage_gains(MatchLoudness {
            tracks: [TrackId(1)].into(),
            span: None,
            target: Target::default(),
            control: Where::LockShortTerm,
            together: false,
            dry_run: true,
        })
    });
    let mut at = 1000.;
    let start = std::time::Instant::now();
    while window.find("[data-level-lock]").is_none() {
        assert!(start.elapsed().as_secs() < 60, "{:?}", screen.refused.peek().clone());
        room.pump();
        advance(80.);
        at += 80.;
        window.in_runtime(|| screen.tick());
        window.settle(at);
    }
    let strip = || studio.borrow().project().mixer.strip(TrackId(1));
    assert!(!strip().volume_locked && strip().gain == 1.);
    super::strip_lists::settle(&mut window, at);
    headless_window::write_png(
        &std::path::Path::new(crate::tests::target_tmpdir()).join("a66-preview-phone.png"),
        &window.pixels(),
    )
    .unwrap();
    click(&mut window, "[data-level-lock]", at + 100.);
    assert!(strip().volume_locked && (20. * strip().gain.log10() + 3.).abs() < 0.1);
    // An upstream trim changes the signal even though the fader is locked.
    window.in_runtime(|| screen.run_action(mixer::MixerAction::SetTrim { id: TrackId(1), db: 2. }.into()));
    room.pump();
    window.in_runtime(|| {
        screen.stage_gains(MatchLoudness {
            tracks: [TrackId(1)].into(),
            span: None,
            target: Target::default(),
            control: Where::Fader,
            together: false,
            dry_run: true,
        })
    });
    while window.find("[data-level-track]").is_none() {
        assert!(start.elapsed().as_secs() < 60, "{:?}", screen.refused.peek().clone());
        room.pump();
        advance(80.);
        at += 80.;
        window.in_runtime(|| screen.tick());
        window.settle(at);
    }
    super::strip_lists::settle(&mut window, at);
    headless_window::write_png(
        &std::path::Path::new(crate::tests::target_tmpdir()).join("a66-levels.png"),
        &window.pixels(),
    )
    .unwrap();
    assert!(window.find("[data-level-drift=yes]").is_some());
    assert!(strip().volume_locked);
    click(&mut window, "[data-level-close]", at + 100.);
    for expected_lock in [true, false] {
        window.in_runtime(|| screen.run_named("history.undo"));
        loop {
            room.pump();
            advance(80.);
            at += 80.;
            window.in_runtime(|| screen.tick());
            window.settle(at);
            // The next undo is refused until this one is written.
            let written = window.in_runtime(|| screen.still_working().0) == 0;
            if written && strip().trim == 0. && strip().volume_locked == expected_lock {
                break;
            }
            assert!(
                start.elapsed().as_secs() < 60,
                "expected lock {expected_lock}, got {:?}, refusal {:?}",
                strip(),
                screen.refused.peek().clone()
            );
        }
    }
    assert_eq!(strip().gain, 1.);
}
