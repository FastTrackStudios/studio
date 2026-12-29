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
    phone.window.in_runtime(|| {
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
        run.has("[data-touch-turned]")
    });
    if !run.playing() {
        run.tap("[data-touch=play]");
    }
    run.until("how far it turns the song down", Duration::from_secs(20), |run| {
        let shown = run.window().tree();
        let figure = headless_window::find_in(&shown, "[data-touch-turned-by]", SCREEN);
        figure.is_some_and(|figure| figure.text.starts_with('-'))
    });
}
