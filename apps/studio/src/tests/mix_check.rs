//! The mix check's page in a window: a muted track with audio is listed with
//! why, its press unmutes it as one step, and one marked as intended stays
//! quiet.

use std::time::{Duration, Instant};

use dioxus::prelude::ReadableExt as _;
use item::{ItemAction, ItemId};
use mixer::{MixerAction, StripId};
use track::{Track, TrackAction, TrackId};

use super::common::{Room, advance, engine, run};
use super::toolbars::drawn::click;
use super::window_point::draw_with_hub;

const KICK: TrackId = TrackId(1);

#[test]
fn a_muted_track_is_listed_with_why_unmuted_by_its_press_or_kept_as_intended() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine();
    engine.new_session(&dir.path().join("Song")).unwrap();
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Someone");
    studio.borrow_mut().set_recorder(engine.clone());
    room.pump();
    let track = Track::new(KICK, "Kick In");
    run(&studio, TrackAction::AddTrack { track }).unwrap();
    let item = audio_item::AudioItem::new("kick.wav").item(ItemId(1), KICK, 0.0, 3.0);
    run(&studio, ItemAction::AddItem { item }).unwrap();
    let mute = MixerAction::SetMute {
        id: StripId::Track(KICK),
        muted: true,
    };
    run(&studio, mute).unwrap();
    room.pump();

    let (mut window, screen) = draw_with_hub(studio.clone(), "Session", Some(room.hub.clone()));
    let mut at_ms = 1_000.0;
    let mut until = |window: &mut headless_window::Headless, what: &str, there: &dyn Fn(&headless_window::Headless) -> bool| {
        let begun = Instant::now();
        let mut after = 30;
        while after > 0 {
            let why = (screen.refused.peek().clone(), screen.mix_check_said.peek().clone());
            assert!(begun.elapsed() < Duration::from_secs(20), "{what}: {why:?}");
            at_ms += 16.7;
            advance(16.7);
            window.in_runtime(|| screen.tick());
            room.pump();
            window.settle(at_ms);
            std::thread::sleep(Duration::from_millis(1));
            after = if there(window) { after - 1 } else { 30 };
        }
        let _ = window.pixels();
        at_ms
    };
    let listed = |window: &headless_window::Headless, count: usize| window.find(&format!("[data-mix-check=\"{count}\"]")).is_some();
    let muted = || {
        let state = studio.borrow().state();
        state.mixer.strip(KICK).muted
    };
    let undo = |window: &mut headless_window::Headless| {
        window.in_runtime(|| screen.run_action(actions::Action::History(project::HistoryAction::Undo)));
    };

    window.in_runtime(|| screen.run_named("command.toggle_mix_check"));
    let at = until(&mut window, "listed", &|window| listed(window, 1));
    assert!(muted(), "looking changes nothing");
    let out = std::path::Path::new(crate::tests::target_tmpdir()).join("mix-check");
    std::fs::create_dir_all(&out).unwrap();
    headless_window::write_png(&out.join("listed.png"), &window.pixels()).unwrap();

    click(&mut window, "[data-finding] [data-press=\"fix\"]", at);
    until(&mut window, "unmuted", &|window| listed(window, 0));
    assert!(!muted());
    undo(&mut window);
    let at = until(&mut window, "listed again", &|window| listed(window, 1));
    assert!(muted(), "one step");

    click(&mut window, "[data-finding] [data-press=\"intend\"]", at);
    until(&mut window, "intended", &|window| listed(window, 0));
    assert!(muted(), "a mark changes nothing heard");
}
