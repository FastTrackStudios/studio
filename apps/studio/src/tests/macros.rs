//! Macros in a window: run as one undo step, taken back whole when a step
//! is refused, recorded on one selection and run on another, and the drum
//! editing that comes with the app the same as its steps by hand.

use super::common;

use std::path::Path;

use action_call::{Call, Value};
use actions::Action;
use common::{Room, Window, engine};
use item::{ItemAction, ItemId};
use key_bindings::{Command, CursorStep};
use macros::{Macro, MacroAction, OnRefusal, Step, Target};
use project::{Project as _, ProjectState};
use timeline::{Pick, TimelineAction};
use track::{Track, TrackId};

const DRUMS: TrackId = TrackId(1);

/// Strokes near the sixteenths of 120 bpm, none on one.
const STRUCK: [f64; 7] = [0.512, 1.018, 1.491, 2.021, 2.388, 3.014, 3.485];

fn drum(path: &Path, hz: f64, every: usize) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..192_000 {
        let t = f64::from(n) / 48_000.0;
        let since = STRUCK.iter().step_by(every).map(|at| t - at).rfind(|since| *since >= 0.0);
        let sounds = since.map_or(0.0, |since| {
            0.8 * (-18.0 * since).exp() * (since * hz * std::f64::consts::TAU).cos()
        });
        writer.write_sample(sounds as f32).unwrap();
    }
    writer.finalize().unwrap();
}

/// A kit of two mics in a folder, nothing found in it yet.
fn kit(dir: &Path) -> (Room, Window) {
    let engine = engine();
    engine.new_session(&dir.join("Song")).unwrap();
    let inside = |id: u64, name: &str| Track {
        parent: Some(DRUMS),
        ..Track::new(TrackId(id), name)
    };
    let recorded = |id: u64, name: &str, hz: f64, every: usize| {
        let wav = dir.join(name);
        drum(&wav, hz, every);
        audio_item::AudioItem::new(&*wav.to_string_lossy()).item(ItemId(id), TrackId(id), 0.0, 4.0)
    };
    let song = ProjectState::from_parts(
        [Track::new(DRUMS, "Drums"), inside(2, "Kick In"), inside(3, "Snare Top")],
        [recorded(2, "kick.wav", 70.0, 1), recorded(3, "snare.wav", 190.0, 2)],
    );
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Someone");
    studio.borrow_mut().set_recorder(engine);
    room.pump();
    let window = Window::open(studio, Some(room.hub.clone()));
    (room, window)
}

fn song(window: &mut Window) -> ProjectState {
    window.does(|screen| screen.studio().borrow().project())
}

fn ask(window: &mut Window, action: impl Into<Action>) {
    let action = action.into();
    window.does(|screen| screen.run_action(action));
}

/// Frames until nothing is worked out, and what was refused.
fn done(window: &mut Window) -> Option<String> {
    for _ in 0..20_000 {
        window.tick();
        window.settle();
        let (working, refused) = window.does(|screen| screen.still_working());
        if working == 0 {
            return refused;
        }
        std::thread::park_timeout(std::time::Duration::from_millis(1));
    }
    panic!("it never finished");
}

fn run(window: &mut Window, name: &str) -> Option<String> {
    ask(
        window,
        MacroAction::RunMacro {
            name: name.into(),
            with: Default::default(),
        },
    );
    done(window)
}

fn save(window: &mut Window, name: &str, steps: Vec<Step>) {
    let saved = Macro {
        name: name.into(),
        says: String::new(),
        params: Vec::new(),
        steps,
        on_refusal: OnRefusal::TakeBack,
    };
    ask(window, MacroAction::SaveMacro { saved });
    assert_eq!(done(window), None);
}

fn undo(window: &mut Window) {
    ask(window, project::HistoryAction::Undo);
    assert_eq!(done(window), None);
}

fn step(run: Call, target: Target) -> Step {
    Step { run, target }
}

fn select(window: &mut Window, item: u64) {
    ask(
        window,
        TimelineAction::SelectItems {
            items: vec![ItemId(item)],
            how: Pick::Only,
        },
    );
}

fn gain(item: &item::Item) -> f64 {
    audio_item::AudioItem::from_data(&item.data).unwrap().gain
}

/// What each track plays, whatever its items are numbered.
fn plays(song: &ProjectState) -> Vec<String> {
    let mut plays: Vec<String> = song
        .items
        .all()
        .iter()
        .map(|item| {
            format!(
                "{} {:?} {:.6} {:.6} {:.6} {:?} {:?}",
                item.track.0, item.lane, item.position, item.length, item.offset, item.fade_in, item.fade_out
            )
        })
        .collect();
    plays.sort();
    plays
}

#[test]
fn the_kit_is_quantized_as_its_steps_by_hand_would_and_one_undo_takes_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let (_room, mut window) = kit(dir.path());
    ask(
        &mut window,
        TimelineAction::SelectTracks {
            tracks: vec![DRUMS],
            how: Pick::Only,
        },
    );
    let before = song(&mut window);
    assert_eq!(run(&mut window, "Quantize the kit"), None);
    let after = song(&mut window);
    let group = &after.editing.groups()[0];
    assert!(group.events.len() >= STRUCK.len(), "{} hits", group.events.len());
    assert_ne!(plays(&after), plays(&before));

    let other = tempfile::tempdir().unwrap();
    let (_other_room, mut by_hand) = kit(other.path());
    ask(
        &mut by_hand,
        TimelineAction::SelectTracks {
            tracks: vec![DRUMS],
            how: Pick::Only,
        },
    );
    let find = timeline_view_model::editing_ui::find_hits(&song(&mut by_hand), DRUMS, false);
    by_hand.does(|screen| screen.run(find));
    assert_eq!(done(&mut by_hand), None);
    let id = after.editing.groups()[0].id;
    for request in [
        serde_json::json!({"action": "set_up_lanes", "group": id.0}),
        serde_json::json!({"action": "quantize_events", "group": id.0, "settings": {"grid": 16}}),
        serde_json::json!({"action": "fill_gaps", "group": id.0}),
    ] {
        ask(&mut by_hand, Action::Edit(serde_json::from_value(request).unwrap()));
        assert_eq!(done(&mut by_hand), None);
    }
    assert_eq!(plays(&after), plays(&song(&mut by_hand)));

    undo(&mut window);
    assert_eq!(song(&mut window), before, "all of it, in one");
}

#[test]
fn half_strength_moves_less_and_silence_is_cut_then_levelled() {
    let dir = tempfile::tempdir().unwrap();
    let (_room, mut window) = kit(dir.path());
    ask(
        &mut window,
        TimelineAction::SelectTracks {
            tracks: vec![DRUMS],
            how: Pick::Only,
        },
    );
    let before = song(&mut window);
    assert_eq!(run(&mut window, "Tighten the kit halfway"), None);
    assert_ne!(plays(&song(&mut window)), plays(&before));
    undo(&mut window);
    assert_eq!(song(&mut window), before);

    select(&mut window, 3);
    assert_eq!(run(&mut window, "Strip silence and level"), None);
    let after = song(&mut window);
    let pieces: Vec<_> = after.items.on(TrackId(3)).collect();
    assert!(pieces.len() > 1, "cut at its silences");
    assert!(
        pieces
            .iter()
            .all(|item| (gain(item) - gain(pieces[0])).abs() < 1e-9 && gain(item) != gain(before.items.get(ItemId(3)).unwrap())),
        "every piece levelled, the ones made on the way too, by one gain"
    );
    assert_eq!(after.items.on(TrackId(2)).count(), 1, "what isn't selected is left");
    undo(&mut window);
    assert_eq!(song(&mut window), before);
}

#[test]
fn a_refused_step_takes_back_the_steps_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let (_room, mut window) = kit(dir.path());
    select(&mut window, 2);
    let louder = step(Call::new("command.change_item_gain").with("db", Value::Uint(3)), Target::AsSaid);
    let refused = step(Call::new("item.set_rate").with("rate", Value::Float(-4.0)), Target::EachItem);
    save(&mut window, "Half done", vec![louder.clone(), refused.clone()]);
    let before = song(&mut window);
    let why = run(&mut window, "Half done").expect("refused");
    assert!(why.contains("step 2") && why.contains("Nothing was changed"), "{why}");
    assert_eq!(song(&mut window), before);

    // Told to go on, it leaves that step out.
    let saved = Macro {
        name: "Half done".into(),
        says: String::new(),
        params: Vec::new(),
        steps: vec![louder.clone(), refused, louder],
        on_refusal: OnRefusal::Skip,
    };
    ask(&mut window, MacroAction::SaveMacro { saved });
    assert_eq!(run(&mut window, "Half done"), None);
    let gain = gain(song(&mut window).items.get(ItemId(2)).unwrap());
    assert!((20.0 * gain.log10() - 6.0).abs() < 0.01, "3 dB twice: {gain}");
    undo(&mut window);
    assert_eq!(song(&mut window), before);

    assert!(run(&mut window, "No such").is_some());
    ask(&mut window, TimelineAction::ClearSelection);
    save(
        &mut window,
        "On items",
        vec![step(
            Call::new("item.set_pitch").with("semitones", Value::Float(1.0)),
            Target::EachItem,
        )],
    );
    assert!(run(&mut window, "On items").unwrap().contains("nothing is selected"));
}

#[test]
fn midi_keys_in_a_macro_write_a_note_and_shape_it_in_one_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let (_room, mut window) = kit(dir.path());
    let mut content = midi_item::MidiItem::new();
    content.notes.insert(midi_item::NoteId(1), midi_item::Note::new(0, 960, 60, 90));
    let item = content.item(ItemId(9), DRUMS, 0.0, 2.0);
    ask(&mut window, ItemAction::AddItem { item });
    assert_eq!(done(&mut window), None);
    select(&mut window, 9);
    let before = song(&mut window);
    let key = |command: Command| step(command.call(), Target::AsSaid);
    let steps = vec![
        key(Command::MidiInsertNote),
        key(Command::MidiMoveCursor {
            to: CursorStep::Note,
            by: -1,
            extend: false,
        }),
        key(Command::MidiLengthenNotes { cells: 1 }),
        key(Command::MidiChangeVelocity { by: -10 }),
    ];
    save(&mut window, "A long soft note", steps);
    assert_eq!(run(&mut window, "A long soft note"), None);
    let after = song(&mut window);
    let of = |song: &ProjectState| midi_item::MidiItem::of(song.items.get(ItemId(9)).unwrap()).unwrap().notes;
    let (was, is) = (of(&before), of(&after));
    let written: Vec<_> = is.iter().filter(|(id, _)| !was.contains_key(id)).map(|(_, note)| note).collect();
    let [note] = written[..] else {
        panic!("one note written: {written:?}")
    };
    let grid = window.does(|screen| screen.studio().borrow().midi_view().grid);
    assert_eq!((note.length, note.velocity), (2 * grid, 90));
    undo(&mut window);
    assert_eq!(song(&mut window), before, "all of it, in one");
}

#[test]
fn whats_done_to_one_selection_is_recorded_and_done_to_another() {
    let dir = tempfile::tempdir().unwrap();
    let (_room, mut window) = kit(dir.path());
    select(&mut window, 2);
    ask(&mut window, MacroAction::RecordMacro { on: true });
    window.does(|screen| screen.run_command(Command::ChangeItemGain { db: -2 }));
    assert_eq!(done(&mut window), None);
    for semitones in [1.0, 2.0, 3.0] {
        ask(&mut window, ItemAction::SetPitch { id: ItemId(2), semitones });
    }
    // Undone, it's no step; refused, it never was; shown, it's nobody's edit.
    ask(
        &mut window,
        ItemAction::SetReverse {
            id: ItemId(2),
            reversed: true,
        },
    );
    ask(&mut window, project::HistoryAction::Undo);
    assert_eq!(done(&mut window), None);
    ask(&mut window, ItemAction::SetRate { id: ItemId(2), rate: -1.0 });
    window.does(|screen| screen.run_command(Command::ZoomIn));
    window.does(|screen| screen.run_command(Command::SplitAtCursor));
    let on = item_editing::On::items(vec![ItemId(2)]);
    ask(
        &mut window,
        Action::Arrange(serde_json::from_value(serde_json::json!({"action": "normalize_items", "on": on, "db": -12.0})).unwrap()),
    );
    assert_eq!(done(&mut window), None);
    let answer = window.does(|screen| screen.run_request(MacroAction::RecordMacro { on: false }.into()));
    let steps: Vec<Step> = serde_json::from_value(answer.unwrap().unwrap()["steps"].clone()).unwrap();
    let said: Vec<_> = steps.iter().map(|step| (step.run.name.as_str(), step.target)).collect();
    assert_eq!(
        said,
        [
            ("command.change_item_gain", Target::AsSaid),
            ("item.set_pitch", Target::EachItem),
            ("command.split_at_cursor", Target::AsSaid),
            ("arrange.normalize_items", Target::Selection),
        ]
    );
    save(&mut window, "Mine", steps);

    select(&mut window, 3);
    let before = song(&mut window);
    assert_eq!(run(&mut window, "Mine"), None);
    let after = song(&mut window);
    let (was, is) = (before.items.get(ItemId(3)).unwrap(), after.items.get(ItemId(3)).unwrap());
    assert_eq!((was.pitch, is.pitch), (0.0, 3.0));
    assert_ne!(gain(was), gain(is));
    assert_eq!(
        before.items.get(ItemId(2)),
        after.items.get(ItemId(2)),
        "the one it was recorded on"
    );
    undo(&mut window);
    assert_eq!(song(&mut window), before);
}

#[test]
fn a_macro_is_kept_listed_with_keys_and_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let (_room, mut window) = kit(dir.path());
    let bad = Macro {
        name: "Bad".into(),
        says: String::new(),
        params: Vec::new(),
        steps: vec![step(Call::new("item.no_such"), Target::AsSaid)],
        on_refusal: OnRefusal::TakeBack,
    };
    let refused = window.does(|screen| screen.run_request(MacroAction::SaveMacro { saved: bad }.into()));
    assert!(refused.as_ref().is_err_and(|why| why.to_string().contains("step 1")), "{refused:?}");
    save(
        &mut window,
        "Louder",
        vec![step(
            Call::new("command.change_item_gain").with("db", Value::Uint(1)),
            Target::AsSaid,
        )],
    );
    window.does(|screen| {
        screen.change_keys(key_bindings::KeyAction::Bind {
            binding: key_bindings::Binding {
                keys: key_bindings::Keys::parse("<C-A-S-9>").unwrap(),
                context: key_bindings::Context::Global,
                run: Call::new("macros.run_macro").with("name", Value::Text("Louder".into())),
                description: None,
                release: None,
            },
        });
    });
    assert_eq!(done(&mut window), None);
    window.does(|screen| screen.run_named("command.toggle_action_list"));
    window.settle();
    assert!(window.html().contains("Macro: Louder"), "a row of the list");
    // Open, the list has the keys.
    window.does(|screen| screen.run_named("command.toggle_action_list"));
    window.settle();
    select(&mut window, 2);
    let before = song(&mut window);
    let chord = crate::keys::chord("9", true, true, true, false).unwrap();
    window.does(|screen| screen.key(chord, false, false));
    assert_eq!(done(&mut window), None);
    assert_ne!(song(&mut window), before, "its key runs it");
    ask(&mut window, MacroAction::DeleteMacro { name: "Louder".into() });
    assert_eq!(done(&mut window), None);
    assert!(run(&mut window, "Louder").is_some(), "gone");
}

/// A macro in a file by the song: listed, not run until its steps were read
/// here, run with what it's given, and read again once the file changes.
#[test]
fn a_macro_in_the_songs_folder_runs_once_a_person_allowed_it() {
    let dir = tempfile::tempdir().unwrap();
    let (room, mut window) = kit(dir.path());
    let folder = room
        .hub
        .borrow()
        .session_folder()
        .expect("a song's folder")
        .join(macro_files::FOLDER);
    let db = Value::Map([("param".to_owned(), Value::Text("db".into()))].into());
    let theirs = Macro {
        name: "Lift it".into(),
        says: "The selected item up".into(),
        params: vec![macros::Param {
            name: "db".into(),
            says: "How much".into(),
            default: Value::Uint(2),
        }],
        steps: vec![step(Call::new("command.change_item_gain").with("db", db), Target::AsSaid)],
        on_refusal: OnRefusal::TakeBack,
    };
    let file = macro_files::write(&folder, &theirs).unwrap();
    select(&mut window, 2);
    assert_eq!(done(&mut window), None);
    let found = room.hub.borrow().engine().macros();
    assert!(
        matches!(macros::to_run(&found.found, "Lift it"), Err(macros::MacroError::Unread { .. })),
        "{found:?}"
    );
    let before = song(&mut window);
    let level = |window: &mut Window| gain(song(window).items.get(ItemId(2)).unwrap());
    let was = level(&mut window);
    let why = run(&mut window, "Lift it").expect("not read yet");
    assert!(why.contains("came in a file"), "{why}");
    assert_eq!(song(&mut window), before);
    // Whoever asks from outside can't allow it.
    let allow = MacroAction::ReviewMacro { read: theirs.clone() };
    let asked = room.hub.borrow().engine().run(actions::Request {
        by: session::Author::LOCAL,
        action: allow.clone().into(),
    });
    assert!(asked.is_err(), "{asked:?}");
    ask(&mut window, allow);
    assert_eq!(done(&mut window), None);
    assert_eq!(run(&mut window, "Lift it"), None);
    let decibels = |gain: f64| 20.0 * (gain / was).log10();
    assert!((decibels(level(&mut window)) - 2.0).abs() < 0.01, "its own two decibels");
    undo(&mut window);
    // By its name as an action's, with more: as a key, a tool or the command line has it.
    let call = Call::new("macro.lift-it").with("db", Value::Uint(5));
    ask(&mut window, Action::from_call(call).unwrap());
    assert_eq!(done(&mut window), None);
    assert!((decibels(level(&mut window)) - 5.0).abs() < 0.01, "the five it was given");
    undo(&mut window);
    let call = Call::new("macro.lift-it").with("dB", Value::Uint(5));
    ask(&mut window, Action::from_call(call).unwrap());
    assert!(done(&mut window).is_some_and(|why| why.contains("dB")), "no such parameter");
    // The file says something else now.
    let changed = std::fs::read_to_string(&file).unwrap().replace("default 2", "default 40");
    std::fs::write(&file, changed).unwrap();
    assert!(run(&mut window, "Lift it").is_some_and(|why| why.contains("came in a file")));
}

/// Kept as a file, sent on, and taken in on another device: it has to be
/// read there, never written over another, and goes with a delete.
#[test]
fn a_macro_is_sent_as_a_file_and_taken_in() {
    let dir = tempfile::tempdir().unwrap();
    let (room, mut window) = kit(dir.path());
    let run_it = |action: MacroAction| {
        room.hub.borrow().engine().run(actions::Request {
            by: session::Author::LOCAL,
            action: action.into(),
        })
    };
    let export = |to: &Path| {
        run_it(MacroAction::ExportMacro {
            name: "louder".into(),
            to: to.to_string_lossy().into_owned(),
        })
    };
    let steps = |db| {
        vec![step(
            Call::new("command.change_item_gain").with("db", Value::Uint(db)),
            Target::AsSaid,
        )]
    };
    save(&mut window, "Louder", steps(1));
    let desk = dir.path().join("sent");
    std::fs::create_dir(&desk).unwrap();
    let file = export(&desk).unwrap().unwrap()["file"].as_str().unwrap().to_owned();
    assert!(file.ends_with("louder.macro.styx"));
    export(&desk).expect("the same again is there");
    save(&mut window, "Louder", steps(3));
    assert!(export(&desk).is_err(), "another by that name isn't written over");
    let import = || run_it(MacroAction::ImportMacro { file: file.clone() });
    assert!(import().is_err(), "there's a Louder that does something else here");
    run_it(MacroAction::DeleteMacro { name: "Louder".into() }).unwrap();
    assert!(import().unwrap_err().to_string().contains("no folder"));
    let at = |name: &str| dir.path().join("library").join(name);
    let config = studio_config::Config {
        songs: at("Songs"),
        setlists: at("Setlists"),
        presets: at("Presets"),
        rooms: at("Rooms"),
        lighting_effects: at("Effects"),
        themes: at("Themes"),
        keymaps: at("Keymaps"),
        factory_presets: None,
        device_settings: Some(at("device.styx")),
        person: None,
        plugin_folders: Vec::new(),
        file: None,
        reference: false,
    };
    room.hub.borrow().engine().open_library(&config);
    let listed = import().unwrap().unwrap();
    assert_eq!(listed["files"][0]["place"], "folder");
    assert_eq!(listed["files"][0]["unread"], true);
    assert!(run(&mut window, "Louder").is_some(), "nobody here has read it");
    let listed = run_it(MacroAction::DeleteMacro { name: "Louder".into() }).unwrap().unwrap();
    assert_eq!(listed["files"].as_array().unwrap().len(), 0);
    assert!(Path::new(&file).exists(), "the one that was sent stays");
}

/// Its page in the Action List, at a desk and on a phone: every macro with
/// its Run, reached by pressing the list's third choice.
#[test]
fn the_macros_page_is_drawn_wide_and_narrow() {
    let dir = tempfile::tempdir().unwrap();
    let (room, _window) = kit(dir.path());
    for (size, file) in [((402, 874), "885-phone.png"), ((1600, 900), "885.png")] {
        let (mut window, screen) = super::window_point::draw_at(room.studios[0].clone(), "Edit", Some(room.hub.clone()), None, size);
        window.in_runtime(|| screen.run_named("command.toggle_action_list"));
        window.settle(100.);
        let _ = window.pixels();
        let tab = window.middle("[data-choice=action-list-tab-Macros]").expect("the Macros choice");
        window.down(tab, 200.);
        window.up(tab, 216.);
        window.settle(232.);
        let pixels = window.pixels();
        if let Some(dir) = std::env::var_os("STUDIO_SHOTS") {
            headless_window::write_png(&Path::new(&dir).join(file), &pixels).unwrap();
        }
        let (x, _, w, _) = window.find("[data-macro-run]").expect("a macro to run");
        assert!(x >= 0. && x + w <= size.0 as f32, "its Run is in the window: {x} {w} of {size:?}");
    }
}
