//! The whole show recorded (#1039), whatever song of the set is open, and
//! made a song of afterwards.

use project::Project as _;
use serde_json::json;
use show_log::Kind;
use show_recording::{Print, Show, ShowRecordingNow, Source};

use super::{
    within::{on, playing, playing_on},
    *,
};

fn now(engine: &Engine) -> ShowRecordingNow {
    let now = by_name(engine, json!({"action": "get_show_recording"})).unwrap().unwrap();
    serde_json::from_value(now).unwrap()
}

/// The show recorded last, and its folder.
fn recorded(engine: &Engine) -> (Show, PathBuf) {
    let folder = PathBuf::from(now(engine).last.unwrap());
    let text = std::fs::read_to_string(folder.join(show_recording::SHOW_FILE)).unwrap();
    (serde_json::from_str(&text).unwrap(), folder)
}

/// The left side of the file of `name`.
fn sound(show: &Show, folder: &Path, name: &str) -> Vec<f32> {
    let [piece] = show.pieces.as_slice() else {
        panic!("{:?}", show.pieces)
    };
    let file = piece.files.iter().find(|file| file.name == name).unwrap();
    let mut wave = audio_files::wave::Reader::open(folder.join(&file.file)).unwrap();
    let channels = usize::from(wave.spec().channels);
    wave.samples::<f32>().step_by(channels).map(Result::unwrap).collect()
}

#[test]
fn the_show_file_is_continuous_across_two_hand_overs() {
    let (engine, root) = playing(Some(0.25), true);
    let run = |json| by_name(&engine, json);
    run(json!({"action": "show_recording.set_inputs", "inputs": []})).unwrap();
    on(&engine, 0.5);
    run(json!({"action": "show_recording.start_show_recording"})).unwrap();
    assert!(
        run(json!({"action": "show_recording.start_show_recording"})).is_err(),
        "one at a time"
    );
    let mut heard = on(&engine, 1.0);
    run(json!({"action": "next_song"})).unwrap();
    heard.extend(on(&engine, 1.0));
    run(json!({"action": "go_to_song", "entry": 1})).unwrap();
    heard.extend(on(&engine, 1.0));
    let rolling = now(&engine).rolling.unwrap();
    assert_eq!((rolling.seconds, rolling.channels, rolling.dropped), (3, 2, 0));
    run(json!({"action": "show_recording.stop_show_recording"})).unwrap();
    assert!(run(json!({"action": "show_recording.stop_show_recording"})).is_err());

    let (show, folder) = recorded(&engine);
    assert!(folder.starts_with(root.path().join(show_recording::FOLDER)), "{}", folder.display());
    assert_eq!((show.set.as_str(), show.frames()), ("Gig", heard.len() as u64));
    assert!(heard.iter().any(|sample| *sample != 0.0));
    assert!(sound(&show, &folder, "House") == heard, "every frame of it, as it was heard");
}

#[test]
fn a_vamp_and_a_jump_do_not_touch_the_show_file() {
    let (engine, _root) = playing(Some(0.25), true);
    let run = |json| by_name(&engine, json).unwrap();
    run(json!({"action": "show_recording.set_inputs", "inputs": []}));
    run(json!({"action": "show_recording.start_show_recording"}));
    let mut heard = on(&engine, 2.6);
    run(json!({"action": "vamp_section"}));
    heard.extend(on(&engine, 4.5));
    run(json!({"action": "release_vamp"}));
    run(json!({"action": "jump_to_section", "section": 4, "when": "end_of_section"}));
    heard.extend(on(&engine, 1.4));
    run(json!({"action": "show_recording.stop_show_recording"}));
    let (show, folder) = recorded(&engine);
    assert!(sound(&show, &folder, "House") == heard);

    // The song made of it has the vamp laid out.
    let to = folder.with_file_name("Imported");
    run(json!({"action": "close_setlist"}));
    let report = run(json!({"action": "import_show", "from": folder, "to": to})).unwrap();
    assert_eq!(report["title"], "Gig");
    assert_eq!(report["not_carried"], json!([]));
    let state = engine.project.state();
    let named = |lane| {
        let regions = state.marks.regions().iter().filter(move |region| region.lane == Some(lane));
        regions.map(|region| (region.name.clone(), region.start)).collect::<Vec<_>>()
    };
    let (songs, sections) = (named(0), named(1));
    assert_eq!(songs.len(), 1);
    assert_eq!(songs[0].0, "One");
    let expected = [
        ("Intro", 0.0),
        ("Verse", 2.0),
        ("Verse (2)", 4.0),
        ("Verse (3)", 6.0),
        ("Outro", 8.0),
    ];
    let same = sections.len() == expected.len()
        && sections
            .iter()
            .zip(expected)
            .all(|((name, at), (expected, from))| name == expected && (at - from).abs() < 0.01);
    assert!(same, "{sections:?}");
    let [house] = state.tracks.all() else { panic!("one track") };
    assert_eq!(house.name, "House");
    let item = state.items.all().iter().next().unwrap();
    assert!((item.length - 8.5).abs() < 1e-6, "{}", item.length);
}

/// The set, on a card with an input that hears its output so much later.
fn on_a_card(output_frames: u32) -> (Engine, tempfile::TempDir) {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        inputs: 2,
        rate: SampleRate::constant(RATE),
        loopback: Some(audio_device::Latency {
            input_frames: 100,
            output_frames,
        }),
        ..Config::default()
    })
    .unwrap();
    playing_on(engine, Some(0.25), true)
}

#[test]
fn a_dropped_marker_lands_at_the_heard_frame() {
    const LATER: u32 = 1_200;
    let (engine, _root) = on_a_card(LATER);
    let run = |json| by_name(&engine, json).unwrap();
    run(json!({"action": "show_recording.start_show_recording"}));
    on(&engine, 1.0);
    run(json!({"action": "drop_marker", "name": "Good one", "color": 255}));
    let state = engine.project.state();
    let [marker] = state.marks.markers() else {
        panic!("{:?}", state.marks.markers())
    };
    assert_eq!((marker.name.as_str(), marker.color), ("Good one", Some(255)));
    let graph = engine.latency().unwrap_or(0);
    let heard = 1.0 - f64::from(LATER + graph) / f64::from(RATE);
    assert!((marker.at - heard).abs() < 1e-9, "{} isn't {heard}", marker.at);
    // Nothing is put in a song the show has locked.
    run(json!({"action": "show_recording.stop_show_recording"}));
    let (show, _) = recorded(&engine);
    let log = engine.show_log(0).unwrap();
    let said = log.lines.iter().find(|line| matches!(line.kind, Kind::Marker { .. })).unwrap();
    let frame = show.frame_of(said.frame).unwrap();
    assert_eq!(frame, u64::from(RATE) - u64::from(LATER + graph), "and on the show's own frame");
}

#[test]
fn every_input_is_a_file_of_its_own_beside_the_house() {
    let (engine, _root) = on_a_card(500);
    let run = |json| by_name(&engine, json).unwrap();
    run(json!({"action": "set_prints", "prints": [{"print": "house"}, {"print": "outputs", "first": 0, "count": 1}]}));
    run(json!({"action": "show_recording.start_show_recording"}));
    on(&engine, 0.5);
    run(json!({"action": "set_inputs", "inputs": [1]}));
    run(json!({"action": "show_recording.stop_show_recording"}));
    let (show, folder) = recorded(&engine);
    let of: Vec<&Source> = show.pieces[0].files.iter().map(|file| &file.of).collect();
    assert_eq!(
        of,
        [
            &Source::Input { channel: 0 },
            &Source::Input { channel: 1 },
            &Source::Print(Print::House),
            &Source::Print(Print::Outputs { first: 0, count: 1 }),
        ]
    );
    let first = show.pieces[0].files[0].name.clone();
    let (heard, house) = (sound(&show, &folder, &first), sound(&show, &folder, "House"));
    assert_eq!(
        heard[600..],
        house[..house.len() - 600],
        "the microphone hears the house 600 frames later"
    );
    assert_eq!(now(&engine).settings.inputs, Some(vec![1]), "for the next");
}

#[test]
fn a_show_that_is_recorded_with_show_mode_begins_and_ends_with_it() {
    let (engine, _root) = playing(Some(0.25), false);
    let run = |json| by_name(&engine, json).unwrap();
    while !engine.setlist_ready().unwrap().done {
        std::thread::yield_now();
    }
    run(json!({"action": "set_with_show", "on": true}));
    run(json!({"action": "show_mode.enter_show"}));
    assert!(now(&engine).rolling.is_some());
    on(&engine, 0.5);
    run(json!({"action": "drop_marker"}));
    assert!(
        engine.project.state().marks.markers().is_empty(),
        "the song is locked: it's in the log"
    );
    run(json!({"action": "show_mode.leave_show"}));
    let after = now(&engine);
    assert_eq!((after.rolling, after.trouble), (None, None));
    let (show, folder) = recorded(&engine);
    assert_eq!(show.frames(), u64::from(RATE) / 2);
    let log = show_log_file::read(&folder.join("show.showlog")).unwrap();
    assert!(
        log.lines.iter().any(|line| matches!(line.kind, Kind::Marker { .. })),
        "beside its files"
    );
}
