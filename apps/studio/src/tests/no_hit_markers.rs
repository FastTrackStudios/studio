//! The drum markers with no hit under them, from the menu's list to the
//! arrangement, in a window drawn by Blitz: what's listed, a press that goes
//! there, the buttons, a drag of the flag itself, and one undo for each.
//! The pictures are in `target/tmp/no-hit-markers`.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use dioxus::prelude::ReadableExt as _;
use editing::{ClassLabel, EditGroup, EditGroupId, EditingAction, Event, EventId, GroupTrack, Origin};
use item::{ItemAction, ItemId};
use timeline_view::PointerInput;
use tool::{Button, Held};
use track::{Track, TrackAction, TrackId};

use super::common::{Room, advance, engine, run};
use super::toolbars::drawn::click;
use super::window_point::{draw_with_hub, place, step};

const KIT: EditGroupId = EditGroupId(1);
const KICK: TrackId = TrackId(1);
const STRUCK: [f64; 5] = [0.5, 1.0, 1.5, 2.0, 2.5];

/// Three seconds of a kick mic, a stroke at each of [`STRUCK`].
fn kick(path: &Path) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..144_000 {
        let t = f64::from(n) / 48_000.0;
        let since = STRUCK.iter().map(|at| t - at).rfind(|since| *since >= 0.0);
        let sounds = since.map_or(0.0, |since| {
            0.8 * (-18.0 * since).exp() * (since * 70.0 * std::f64::consts::TAU).cos()
        });
        writer.write_sample(sounds as f32).unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn markers_with_no_hit_are_listed_gone_to_put_right_and_dragged_in_the_arrangement() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine();
    engine.new_session(&dir.path().join("Song")).unwrap();
    let wav = dir.path().join("kick.wav");
    kick(&wav);
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Someone");
    studio.borrow_mut().set_recorder(engine.clone());
    room.pump();
    let mut kit = EditGroup::new(KIT, "Drums", edit_classes_dsp::presets::drums());
    kit.tracks = vec![GroupTrack::new(KICK, [ClassLabel::new("Kick")])];
    // The third is 14 ms late, the last on nothing.
    let marked = [("a", 0.5), ("b", 1.0), ("late", 1.514), ("d", 2.0), ("e", 2.5), ("nothing", 1.75)];
    kit.events = marked
        .iter()
        .map(|(id, at)| Event::new(EventId::new(*id), ClassLabel::new("Kick"), *at))
        .collect();
    run(
        &studio,
        TrackAction::AddTrack {
            track: Track::new(KICK, "Kick In"),
        },
    )
    .unwrap();
    let item = audio_item::AudioItem::new(&*wav.to_string_lossy()).item(ItemId(1), KICK, 0.0, 3.0);
    run(&studio, ItemAction::AddItem { item }).unwrap();
    run(&studio, EditingAction::AddEditGroup { group: kit }).unwrap();
    room.pump();

    let (mut window, screen) = draw_with_hub(studio.clone(), "Session", Some(room.hub.clone()));
    let mut at_ms = 1_000.0;
    let mut until = |window: &mut headless_window::Headless, what: &str, there: &dyn Fn(&headless_window::Headless) -> bool| {
        let begun = Instant::now();
        let mut after = 30;
        while after > 0 {
            assert!(
                begun.elapsed() < Duration::from_secs(20),
                "{what}: {:?}",
                screen.refused.peek().clone()
            );
            at_ms += 16.7;
            advance(16.7);
            window.in_runtime(|| screen.tick());
            room.pump();
            window.settle(at_ms);
            std::thread::sleep(Duration::from_millis(1));
            // Some more once it's there: nothing is still on its way.
            after = if there(window) { after - 1 } else { 30 };
        }
        let _ = window.pixels();
        at_ms
    };
    let event = |id: &str| {
        studio
            .borrow()
            .state()
            .editing
            .group(KIT)
            .unwrap()
            .event(&EventId::new(id))
            .cloned()
    };
    let listed = |window: &headless_window::Headless, count: usize| window.find(&format!("[data-no-hit=\"{count}\"]")).is_some();
    let picture = |window: &mut headless_window::Headless, name: &str| {
        let out = Path::new(crate::tests::target_tmpdir()).join("no-hit-markers");
        std::fs::create_dir_all(&out).unwrap();
        headless_window::write_png(&out.join(name), &window.pixels()).unwrap();
    };
    let row = |id: &str, press: &str| {
        // A plain space separates selector steps in the headless window.
        let press = press.replace(' ', "\u{a0}");
        format!("[data-no-hit-row=\"{id}\"] [data-press=\"{press}\"]")
    };
    let undo = |window: &mut headless_window::Headless| {
        window.in_runtime(|| screen.run_action(actions::Action::History(project::HistoryAction::Undo)));
    };

    window.in_runtime(|| screen.run_named("command.toggle_no_hit_markers"));
    let at = until(&mut window, "listed", &|window| listed(window, 2));
    click(&mut window, "[data-no-hit-row=\"late\"]", at);
    let at = until(&mut window, "gone to", &|_| {
        screen.hit_selection.peek().ids == [EventId::new("late")]
    });
    assert!(screen.timeline.peek().view.zoom >= 400.0, "near enough to see it off");
    picture(&mut window, "listed.png");

    click(&mut window, &row("late", "Move to its hit"), at);
    until(&mut window, "on its hit", &|window| listed(window, 1));
    assert!((event("late").unwrap().at - 1.5).abs() < 0.002, "{:?}", event("late"));
    undo(&mut window);
    let mut at = until(&mut window, "off it again", &|window| listed(window, 2));
    assert!((event("late").unwrap().at - 1.514).abs() < 1e-9);

    // The flag itself, dragged: the marker alone, and onto the hit.
    let to = |seconds: f64| place(&format!("t={seconds},track=Kick In,down=0.05"));
    for input in [
        PointerInput::Press {
            at: to(1.514),
            held: Held::NONE,
            button: Button::Left,
            clicks: 1,
        },
        PointerInput::Move {
            to: to(1.508),
            held: Held::NONE,
        },
        PointerInput::Move {
            to: to(1.505),
            held: Held::NONE,
        },
        PointerInput::Release {
            at: None,
            held: Held::NONE,
        },
    ] {
        at += 20.0;
        step(&mut window, &screen, input, at);
    }
    until(&mut window, "dragged onto its hit", &|window| listed(window, 1));
    assert!((event("late").unwrap().at - 1.5).abs() < 0.002, "{:?}", event("late"));
    let project = studio.borrow().state();
    assert_eq!(project.items.on(KICK).count(), 1, "nothing heard was cut");
    let at = until(&mut window, "settled", &|window| listed(window, 1));

    click(&mut window, &row("nothing", "Keep marker"), at);
    until(&mut window, "kept", &|window| listed(window, 0));
    assert_eq!(event("nothing").unwrap().origin, Origin::Approved);
    picture(&mut window, "none-left.png");
    undo(&mut window);
    let at = until(&mut window, "listed again", &|window| listed(window, 1));
    click(&mut window, &row("nothing", "Remove marker"), at);
    until(&mut window, "taken out", &|window| listed(window, 0));
    assert_eq!(event("nothing"), None);
}

#[test]
fn kit_on_hits_from_the_align_window() {
    use dioxus::prelude::WritableExt as _;
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let engine = engine();
    engine.new_session(&dir.path().join("Song")).unwrap();
    let folder = engine.session_folder().unwrap();
    let wav = folder.join("kick.wav");
    kick(&wav);
    let hit = folder.join("sample.wav");
    let mut reader = hound::WavReader::open(&wav).unwrap();
    let mut writer = hound::WavWriter::create(&hit, reader.spec()).unwrap();
    for sample in reader.samples::<f32>().skip(23928).take(4800) {
        writer.write_sample(-sample.unwrap()).unwrap();
    }
    writer.finalize().unwrap();
    let spec = folder.join("kit.styx");
    fs::write(&spec,"name Hit\narticulations ( { id Hit, label Hit, kind @OneShot, rr 1 } )\nzones ( { file sample.wav, key_min 36, key_max 36, root_key 36, articulation Hit } )\n").unwrap();
    sample_stream::cache::create_signal_pack(&folder.join("hit.signalpack"), &spec, &folder, std::iter::once(hit.as_path())).unwrap();
    fs::write(folder.join("kick.signalengine"), "name Kick\nblock { pack hit.signalpack }\n").unwrap();
    fs::write(folder.join("Studio.signalpreset"),"name Studio\nengines ( { id kick, engine kick.signalengine } )\nnote_routing ( { note 36, targets (kick) } )\nrouting ( { from kick, to master } )\n").unwrap();
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Someone");
    studio.borrow_mut().set_recorder(engine.clone());
    room.pump();
    let mut group = EditGroup::new(KIT, "Drums", edit_classes_dsp::presets::drums());
    let drum = ClassLabel::new("Kick");
    group.tracks.push(GroupTrack::new(KICK, [drum.clone()]));
    group.note_map.insert(drum.clone(), 36);
    for (i, at) in STRUCK.iter().enumerate() {
        group.events.push(Event::new(
            EventId::new(i.to_string()),
            drum.clone(),
            at + if i == 1 { 0.005 } else { 0. },
        ));
    }
    run(
        &studio,
        TrackAction::AddTrack {
            track: Track::new(KICK, "Kick In"),
        },
    )
    .unwrap();
    let item = audio_item::AudioItem::new(&*wav.to_string_lossy()).item(ItemId(1), KICK, 0., 3.);
    run(&studio, ItemAction::AddItem { item }).unwrap();
    run(&studio, EditingAction::AddEditGroup { group }).unwrap();
    room.pump();
    let (mut window, mut screen) = draw_with_hub(studio.clone(), "Session", Some(room.hub.clone()));
    window.in_runtime(|| screen.align.set(true));
    let mut now = 1000.;
    let mut until = |window: &mut headless_window::Headless, selector: &str| {
        let start = Instant::now();
        loop {
            assert!(
                start.elapsed() < Duration::from_secs(12),
                "missing {selector}, tracks {}, refusal {:?}",
                studio.borrow().state().tracks.all().len(),
                screen.refused.peek().clone()
            );
            now += 80.;
            advance(80.);
            window.in_runtime(|| screen.tick());
            room.pump();
            window.settle(now);
            if window.find(selector).is_some() {
                let _ = window.pixels();
                return now;
            }
        }
    };
    for selector in ["[data-kit-open]", "[data-kit-file=\"Studio.signalpreset\"]", "[data-kit-review]"] {
        let at = until(&mut window, selector);
        click(&mut window, selector, at);
    }
    let at = until(&mut window, "[data-kit-apply]");
    let out = Path::new(crate::tests::target_tmpdir());
    fs::create_dir_all(out).unwrap();
    headless_window::write_png(&out.join("kit-on-hits.png"), &window.pixels()).unwrap();
    click(&mut window, "[data-kit-apply]", at);
    until(&mut window, "[data-kit-applied=\"true\"]");
    assert_eq!(studio.borrow().state().tracks.all().len(), 2);
    window.in_runtime(|| screen.run_action(actions::Action::History(project::HistoryAction::Undo)));
    assert_eq!(studio.borrow().state().tracks.all().len(), 1);
    assert_eq!(studio.borrow().state().editing.groups()[0].events[1].at, 1.005);
}
