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

    // A flag dragged down plays its sample softer, and the marker stays
    // where it is; two presses have it as it was played.
    let on = event("late").unwrap();
    let flag = |down: f64| place(&format!("t={},track=Kick In,down={down}", on.at));
    let press = |clicks| PointerInput::Press {
        at: flag(0.05),
        held: Held::NONE,
        button: Button::Left,
        clicks,
    };
    let moved = |down| PointerInput::Move {
        to: flag(down),
        held: Held::NONE,
    };
    let release = || PointerInput::Release {
        at: None,
        held: Held::NONE,
    };
    window.in_runtime(|| screen.run_named("command.toggle_no_hit_markers"));
    let mut at = until(&mut window, "the list away", &|window| !listed(window, 0));
    for input in [press(1), moved(0.3), moved(0.6)] {
        at += 20.0;
        step(&mut window, &screen, input, at);
    }
    window.settle(at + 1.0);
    picture(&mut window, "softer-as-dragged.png");
    let words = window.tree().snapshot();
    let (_, said) = words.split_once("Strength ").expect("said beside the pointer");
    let numbers = said.split(|c: char| !c.is_ascii_digit()).filter(|part| !part.is_empty());
    let [was, now]: [u8; 2] = std::array::from_fn({
        let mut numbers = numbers.map(|number| number.parse().expect("a strength"));
        move |_| numbers.next().expect("as it was and as it gets")
    });
    step(&mut window, &screen, release(), at + 20.0);
    let set = || event("late").unwrap().velocity;
    until(&mut window, "softer", &|_| set().is_some());
    assert!(now < was && set() == Some(now), "{was} to {now}, {:?}", set());
    assert_eq!(event("late").unwrap().at, on.at, "no move in time");
    picture(&mut window, "softer.png");
    undo(&mut window);
    until(&mut window, "one step back", &|_| set().is_none());
    window.in_runtime(|| screen.run_action(actions::Action::History(project::HistoryAction::Redo)));
    let at = until(&mut window, "softer again", &|_| set().is_some());
    step(&mut window, &screen, press(2), at + 400.0);
    until(&mut window, "as it was played", &|_| set().is_none());
}

#[test]
fn kit_on_hits_from_the_align_window() {
    kit_window((1600, 900), "kit-on-hits.png");
}
#[test]
fn kit_on_hits_at_phone_width() {
    kit_window((402, 874), "kit-on-hits-phone.png");
}
fn kit_window(size: (u32, u32), picture: &str) {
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
    fs::write(&spec,"name Hit\narticulations ( { id Hit, label Hit, kind @OneShot, rr 1 } )\nzones ( { file sample.wav, key_min 36, key_max 41, root_key 36, articulation Hit } )\n").unwrap();
    sample_stream::cache::create_signal_pack(&folder.join("hit.signalpack"), &spec, &folder, std::iter::once(hit.as_path())).unwrap();
    fs::write(folder.join("kick.signalengine"), "name Kick\nblock { pack hit.signalpack }\n").unwrap();
    let preset = r#"name Studio
engines (
    { id Punch, engine kick.signalengine }
    { id Maple, engine kick.signalengine }
    { id Floor, engine kick.signalengine }
)
note_routing (
    { note 36, targets (Punch) }
    { note 38, targets (Maple) }
    { note 41, targets (Floor) }
)
routing (
    { from Punch, to master }
    { from Maple, to main2 }
    { from Floor, to main3 }
)
"#;
    fs::write(folder.join("Studio.signalpreset"), preset).unwrap();
    fs::write(
        folder.join("Soft.signalpreset"),
        preset.replace("Studio", "Soft").replace("Punch", "Felt"),
    )
    .unwrap();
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
    for (id, name, note) in [(2, "Snare", 38), (3, "Tom", 41)] {
        let class = ClassLabel::new(name);
        group.tracks.push(GroupTrack::new(TrackId(id), [class.clone()]));
        group.note_map.insert(class.clone(), note);
        for (i, at) in STRUCK.iter().enumerate().skip(id as usize) {
            group
                .events
                .push(Event::new(EventId::new(format!("{name}{i}")), class.clone(), *at));
        }
        run(
            &studio,
            TrackAction::AddTrack {
                track: Track::new(TrackId(id), name),
            },
        )
        .unwrap();
        let item = audio_item::AudioItem::new(&*wav.to_string_lossy()).item(ItemId(id), TrackId(id), 0., 3.);
        run(&studio, ItemAction::AddItem { item }).unwrap();
    }
    group.events.sort_by(|a, b| a.at.total_cmp(&b.at));
    run(&studio, EditingAction::AddEditGroup { group }).unwrap();
    room.pump();
    let (mut window, screen) = super::window_point::draw_at(studio.clone(), "Session", Some(room.hub.clone()), None, size);
    let mut shown = screen.align;
    window.in_runtime(|| shown.set(true));
    let mut now = 1000.;
    let mut until = |room: &mut Room, window: &mut headless_window::Headless, selector: &str| {
        let start = Instant::now();
        loop {
            assert!(
                start.elapsed() < Duration::from_secs(60),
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
        let at = until(&mut room, &mut window, selector);
        click(&mut window, selector, at);
    }
    let at = until(&mut room, &mut window, "[data-kit-apply]");
    assert!(window.find("[data-kit-drum]").is_some(), "one editable drum row");
    assert!(window.find("[data-kit-listen]").is_some());
    assert!(window.find("[data-kit-details]").is_none());
    let out = Path::new(crate::tests::target_tmpdir());
    fs::create_dir_all(out).unwrap();
    headless_window::write_png(&out.join(picture), &window.pixels()).unwrap();
    click(&mut window, "[data-kit-next]", at);
    let at = until(&mut room, &mut window, "[data-kit-level]");
    click(&mut window, "[data-kit-level]", at);
    let at = until(&mut room, &mut window, "[data-kit-level=\"-12\"]");
    click(&mut window, "[data-kit-toggle=\"1\"]", at);
    let at = until(&mut room, &mut window, "[data-kit-apply]");
    click(&mut window, "[data-kit-apply]", at);
    until(&mut room, &mut window, "[data-kit-applied=\"true\"]");
    assert_eq!(studio.borrow().state().tracks.all().len(), 4);
    let current = studio.borrow().state().clone();
    let block = current
        .effects
        .chains()
        .iter()
        .flat_map(|c| &c.chain.lanes)
        .flat_map(|l| &l.blocks)
        .find(|b| b.key.as_deref() == Some("hits:1"))
        .unwrap();
    let saved = sampler_bank::PresetSpec::from_file(Path::new(block.state.as_ref().unwrap())).unwrap();
    assert!(!saved.note_routing.iter().any(|r| r.note == 38));
    assert!(saved.routing.iter().any(|r| r.gain_db == -12.));
    assert_eq!(fs::read_to_string(folder.join("Studio.signalpreset")).unwrap(), preset);
    // Samples are there now: others are offered, and one press puts one in.
    window.in_runtime(|| shown.set(false));
    until(&mut room, &mut window, "[data-pointer-capture=lanes]");
    while window.in_runtime(|| screen.still_working().0) != 0 {
        advance(80.);
        window.in_runtime(|| screen.tick());
        room.pump();
    }
    window.in_runtime(|| shown.set(true));
    for selector in ["[data-kit-open]", "[data-testid=swap-drum-0]"] {
        let at = until(&mut room, &mut window, selector);
        click(&mut window, selector, at);
    }
    let at = until(&mut room, &mut window, "[data-testid=swap-to-0]");
    headless_window::write_png(&out.join(format!("swap-{picture}")), &window.pixels()).unwrap();
    if let Some(shots) = std::env::var_os("STUDIO_SHOTS") {
        headless_window::write_png(&Path::new(&shots).join(format!("swap-{picture}")), &window.pixels()).unwrap();
    }
    let (_, _, _, high) = window.find("[data-testid=swap-to-0]").unwrap();
    assert!(high >= 44., "a finger's: {high}");
    click(&mut window, "[data-testid=swap-to-0]", at);
    let start = Instant::now();
    while studio.borrow().state().effects == current.effects {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "swapped: {:?}",
            screen.refused.peek().clone()
        );
        until(&mut room, &mut window, "[data-testid=swap-drums]");
    }
    let swapped = studio.borrow().state().clone();
    assert_eq!(
        (&swapped.tracks, &swapped.routing, &swapped.mixer),
        (&current.tracks, &current.routing, &current.mixer)
    );
    let back = Instant::now();
    let mut asked = false;
    while studio.borrow().state().effects != current.effects {
        assert!(
            back.elapsed() < Duration::from_secs(60),
            "one step back: {:?}",
            screen.refused.peek().clone()
        );
        if !asked && window.in_runtime(|| screen.still_working().0) == 0 {
            window.in_runtime(|| screen.run_action(actions::Action::History(project::HistoryAction::Undo)));
            asked = true;
        }
        until(&mut room, &mut window, "[data-testid=swap-drums]");
    }
    // An undo is refused until the kit is written, and is itself written
    // apart from the window.
    let mut undone = false;
    let start = Instant::now();
    while !undone || studio.borrow().state().tracks.all().len() != 3 {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "one step back: {} tracks, refusal {:?}",
            studio.borrow().state().tracks.all().len(),
            screen.refused.peek().clone()
        );
        if !undone && window.in_runtime(|| screen.still_working().0) == 0 {
            window.in_runtime(|| screen.run_action(actions::Action::History(project::HistoryAction::Undo)));
            undone = true;
        }
        advance(80.);
        window.in_runtime(|| screen.tick());
        room.pump();
    }
    assert_eq!(studio.borrow().state().editing.groups()[0].events[1].at, 1.005);
}

#[test]
fn folding_the_kit_keeps_one_marker_per_attack() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine();
    engine.new_session(&dir.path().join("Song")).unwrap();
    let wav = dir.path().join("close.wav");
    kick(&wav);
    let trigger = dir.path().join("key.wav");
    let mut writer = hound::WavWriter::create(
        &trigger,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for n in 0..144_000 {
        writer
            .write_sample(if n >= 24_000 && n % 24_000 < 1600 { i16::MAX } else { 0 })
            .unwrap();
    }
    writer.finalize().unwrap();
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Editor");
    studio.borrow_mut().set_recorder(engine.clone());
    room.pump();
    let folder = TrackId(1);
    let mut kit = EditGroup::new(KIT, "Drums", edit_classes_dsp::presets::drums());
    run(
        &studio,
        TrackAction::AddTrack {
            track: Track::new(folder, "Drums"),
        },
    )
    .unwrap();
    for (n, name, file) in [(2, "Kick In", wav), (3, "Kick Trig", trigger)] {
        let track = TrackId(n);
        run(
            &studio,
            TrackAction::AddTrack {
                track: Track {
                    parent: Some(folder),
                    ..Track::new(track, name)
                },
            },
        )
        .unwrap();
        let item = audio_item::AudioItem::new(&*file.to_string_lossy()).item(ItemId(n), track, 0., 3.);
        run(&studio, ItemAction::AddItem { item }).unwrap();
        let mut source = GroupTrack::new(track, [ClassLabel::new("Kick")]);
        source.key = n == 3;
        kit.tracks.push(source);
    }
    kit.events = STRUCK
        .iter()
        .enumerate()
        .map(|(n, at)| Event::new(EventId(format!("kick-{n}")), ClassLabel::new("Kick"), *at))
        .collect();
    run(&studio, EditingAction::AddEditGroup { group: kit }).unwrap();
    room.pump();
    let (mut window, screen) = draw_with_hub(studio.clone(), "Session", Some(room.hub.clone()));
    for (n, folded) in [false, true].into_iter().enumerate() {
        window.in_runtime(|| screen.run_action(timeline::TimelineAction::FoldTrack { track: folder, folded }.into()));
        for frame in 1..=12 {
            advance(16.7);
            room.pump();
            window.in_runtime(|| screen.tick());
            window.settle((n as f64 * 12. + f64::from(frame)) * 16.7);
        }
        let marks = timeline_view_model::hits::hit_marks(&studio.borrow().project());
        assert_eq!(
            marks
                .iter()
                .filter(|mark| mark.track == folder)
                .map(|mark| mark.at)
                .collect::<Vec<_>>(),
            STRUCK
        );
        let name = if folded { "folded-kit.png" } else { "kit-mics.png" };
        std::fs::create_dir_all(crate::tests::target_tmpdir()).unwrap();
        headless_window::write_png(&Path::new(crate::tests::target_tmpdir()).join(name), &window.pixels()).unwrap();
    }
}
