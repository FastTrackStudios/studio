//! An effect on the phone's own page while the song plays: what it shows
//! there is what this device's engine measures.

use dioxus::prelude::ReadableExt as _;
use effect_chains::Owner;
use item::{ItemAction, ItemId};
use session_touch::effect::Shown;
use track::{Track, TrackAction, TrackId};

use super::*;

/// Thirty seconds of a 1 kHz tone, written to `path`.
fn tone(path: &Path) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("the wav made");
    for n in 0..30 * 48_000 {
        let at = (f64::from(n) / 48.0 * std::f64::consts::TAU).sin();
        writer.write_sample((at * 3_000.0) as i16).expect("a sample written");
    }
    writer.finalize().expect("the wav finished");
}

/// A compressor on the master, set to turn everything down, is opened and
/// heard. The set was listened to by its references, where no effect runs:
/// its tracks are asked for as a finger would.
pub(super) fn is_seen_at_work(run: &mut Run, setlist: &str) {
    run.go(&format!("setlist={setlist},set=session,tab=mixer,song=0"));
    run.until("the master's fader", Duration::from_secs(20), |run| run.has("[data-touch-master]"));
    assert!(
        run.has("[data-touch-heard-by=reference]"),
        "the set was listened to: the page says so"
    );
    run.tap("[data-touch-hear=Tracks]");
    run.until("the tracks heard", Duration::from_secs(20), |run| {
        !run.has("[data-touch-heard-by]") && !run.harness.engine.hearing().is_reference()
    });
    // The made-up songs have charts and no sound: a tone from where it stands.
    let file = run.follow.with_file_name("tone.wav");
    tone(&file);
    let phone = &mut run.harness.people[0];
    let screen = phone.screen.clone();
    let block = phone.window.in_runtime(|| {
        let from = f64::from(screen.playhead.peek().floor());
        let sound = audio_item::AudioItem::new(file.display().to_string());
        screen.run_actions(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(9_001), "Tone"),
            }
            .into(),
            ItemAction::AddItem {
                item: sound.item(ItemId(9_001), TrackId(9_001), from, 30.0),
            }
            .into(),
        ]);
        let edit = mixer_view_model::inserts::add(&screen.project.peek(), Owner::Master, "fts:comp");
        let (id, edit) = edit.expect("a compressor is offered");
        screen.run(edit.into());
        let controls = |_: &str| {
            let compressor = signal_view::builtin::for_panel("comp").processors.pop();
            compressor.expect("its controls").parameters
        };
        let shown = Shown::of(&screen.project.peek(), id, controls).expect("it's on the master");
        screen.run(shown.set("threshold", -60.0).into());
        id
    });
    run.tap("[data-touch-master] [data-touch=effects]");
    run.until("its macros", Duration::from_secs(5), |run| {
        run.has("[data-session-touch=Fx] [data-macro-page=master] [data-macro]")
    });
    run.tap("[data-touch-side=Effects]");
    run.until("its effects", Duration::from_secs(5), |run| {
        run.has("[data-session-touch=Fx] [data-touch-effect]")
    });
    run.tap("[data-touch-effect]");
    run.until("the compressor's picture", Duration::from_secs(5), |run| {
        run.has("[data-phone-picture]") && run.has("[data-phone-knob=comp/threshold]") || run.has("[data-touch-turned]")
    });
    let before = picture(run);
    if !run.playing() {
        run.tap("[data-touch=play]");
    }
    run.until("how far it turns the song down", Duration::from_secs(20), |run| {
        // The factory face paints the trace into a widget. Check the trace
        // it receives and that the picture itself changes during playback.
        if let Some(before) = &before {
            let Ok(Some(feeds)) = run.harness.engine.effect_feeds(block.0) else {
                return false;
            };
            return session_touch::live::Turned::of(&feeds).is_some_and(|levels| levels.now < -0.05)
                && picture(run).is_some_and(|now| &now != before);
        }
        let shown = run.window().tree();
        let figure = headless_window::find_in(&shown, "[data-touch-turned-by]", SCREEN);
        figure.is_some_and(|figure| figure.text.starts_with('-'))
    });
}

/// Just the graph, without the changing transport or the knobs.
fn picture(run: &mut Run) -> Option<Vec<u8>> {
    let (x, y, w, h) = run.window().find("[data-phone-picture]")?;
    let image = run.harness.people[0].window.pixels();
    let left = x.max(0.) as usize;
    let right = ((x + w) as usize).min(image.width as usize);
    let rows = image.rgba.chunks_exact(image.width as usize * 4);
    let pixels = rows
        .skip(y.max(0.) as usize)
        .take(h as usize)
        .flat_map(|row| &row[left * 4..right * 4]);
    Some(pixels.copied().collect())
}

/// A strip's effects end with a way to add one: the browser comes up over the
/// page for it, and goes once it's added; opened from an effect, it stays, to
/// try another in its place.
#[test]
#[ignore = "sets the phone window's process environment, run alone"]
fn the_browser_comes_up_for_a_strips_effects() {
    let root = tempfile::tempdir().expect("a folder");
    let (folders, setlist) = library(root.path(), None);
    let mut run = Run::open(root.path(), &folders, &setlist);
    run.go(&format!("setlist={setlist},set=session,tab=mixer,song=0"));
    run.until("the master", Duration::from_secs(20), |run| run.has("[data-touch-master]"));
    run.tap("[data-touch-master] [data-touch=effects]");
    run.until("its sides", Duration::from_secs(5), |run| run.has("[data-touch-side=Effects]"));
    run.tap("[data-touch-side=Effects]");
    run.until("a way to add one", Duration::from_secs(5), |run| run.has("[data-touch=add-effect]"));
    run.shot("a63-910-phone-effects");
    run.tap("[data-touch=add-effect]");
    run.until("the browser", Duration::from_secs(5), |run| {
        run.has("[data-browser-sheet] [data-browser-item=EQ]") && run.has("[data-browser-choice=effects]")
    });
    let row = run.window().find("[data-browser-item=EQ]").expect("a row");
    run.shot("a63-calm-phone");
    assert!(row.3 >= 44.0 && row.2 > 400.0, "a finger's, from edge to edge: {row:?}");
    assert!(!run.has("[data-browser-add]") && !run.has("[data-browser-heading]"));
    let close = run.window().find("[data-browser-target-leave]").expect("a way out");
    assert!(close.2 >= 44.0 && close.3 >= 44.0, "{close:?}");
    // What else there is, by name.
    run.tap("[data-browser-choice=effects]");
    run.until("the kinds", Duration::from_secs(5), |run| run.has("[data-browser-sources=choice]"));
    run.shot("a63-calm-phone-kinds");
    run.tap("[data-browser-source=effects]");
    run.until("the effects again", Duration::from_secs(5), |run| run.has("[data-browser-item=EQ]"));
    run.tap("[data-browser-item=EQ]");
    run.until("it's added, the sheet gone", Duration::from_secs(5), |run| {
        run.has("[data-touch-effect=EQ]") && !run.has("[data-browser-sheet]")
    });
    run.tap("[data-touch-effect=EQ]");
    run.until("a way to change it", Duration::from_secs(5), |run| {
        run.has("[data-touch=change-effect]")
    });
    run.tap("[data-touch=change-effect]");
    run.until("the browser for its place", Duration::from_secs(5), |run| {
        run.has("[data-browser-target=In\u{a0}place\u{a0}of\u{a0}EQ\u{a0}on\u{a0}the\u{a0}master]")
    });
    assert!(run.has("[data-browser-heading=Recently\u{a0}used]"), "the one added is first now");
    run.tap("[data-browser-item=Compressor]");
    run.until("a button that keeps it", Duration::from_secs(5), |run| {
        run.has("[data-browser-use]")
    });
    run.shot("a63-calm-phone-change");
    run.tap("[data-browser-use]");
    run.until("the compressor there", Duration::from_secs(5), |run| {
        run.has("[data-browser-target=In\u{a0}place\u{a0}of\u{a0}Compressor\u{a0}on\u{a0}the\u{a0}master]")
    });
    run.tap("[data-browser-target-leave]");
    run.until("away", Duration::from_secs(5), |run| !run.has("[data-browser-sheet]"));
}
