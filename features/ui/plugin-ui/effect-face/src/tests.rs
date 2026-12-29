use std::collections::BTreeMap;

use parameters::{Parameter, Unit};

use super::*;

/// A compressor much like `comp`'s: a core, an LA-2A model's own two
/// controls, and the profile that picks between them.
fn schema() -> Schema {
    Schema {
        effect: "comp".into(),
        version: 1,
        parameters: vec![
            Parameter::new("threshold", "Threshold", Unit::Decibels, -60.0, 0.0, -20.0),
            Parameter::new("ratio", "Ratio", Unit::Ratio, 1.0, 100.0, 4.0),
            Parameter::new("lookahead", "Lookahead", Unit::Milliseconds, 0.0, 20.0, 0.0),
            Parameter::new("la2a_peak_reduction", "Peak Reduction", Unit::Percent, 0.0, 1.0, 0.232),
            Parameter::new("la2a_gain", "LA-2A Gain", Unit::Percent, 0.0, 1.0, 0.286),
            Parameter::new("macro1", "Macro 1", Unit::Percent, 0.0, 1.0, 0.5),
            Parameter::choice("profile", "Profile", &["Control", "1176", "LA-2A"]),
        ],
        algorithm: Some(Algorithms {
            param: "profile".into(),
            values: vec![("control".into(), 0.0), ("urei_1176".into(), 1.0), ("la2a".into(), 2.0)],
            added: None,
        }),
        feeds: vec!["gain_reduction".into(), "input".into(), "output".into()],
    }
}

const LA2A: &str = r#"
format 1
id fts.comp.la2a-gray
name "LA-2A"
version 1.0.0
author FastTrackStudios
kind face
effect comp
algorithm la2a
schema 1
document face.frame
size (900 300)
controls {
    "opto/peak_reduction" {
        label "Peak Reduction"
        range (0 100)
        default 45
        writes ({param la2a_peak_reduction, law @linear{slope 0.01, at 0}})
    }
    "opto/gain" {
        label Gain
        range (0 100)
        default 40
        writes ({param la2a_gain, law @linear{slope 0.01, at 0}})
    }
    "opto/limit" {
        label "Compress / Limit"
        range (0 1)
        default 0
        labels (Compress Limit)
        unbound "the measured LA-2A Gray model has no limit mode"
    }
    "opto/power" {
        label Power
        range (0 1)
        default 1
        bypass true
    }
    "opto/meter" {
        label Meter
        range (0 2)
        default 1
        labels ("Output +10" "Gain Reduction" "Output +4")
        local true
    }
}
meters {
    "opto/gr" gain_reduction
}
ignores (macro1)
"#;

fn la2a() -> Face {
    load(LA2A, &schema(), "la2a").expect("the LA-2A face loads")
}

fn held(pairs: &[(&str, f64)]) -> Held {
    pairs.iter().map(|(k, v)| ((*k).to_string(), *v)).collect()
}

fn close(edits: Vec<Edit>, param: &str, value: f64) {
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert_eq!(edits[0].0, param);
    assert!((edits[0].1 - value).abs() < 1e-9, "{edits:?}");
}

fn apply(state: &mut Held, edits: Vec<Edit>) {
    state.extend(edits);
}

#[test]
fn the_la2a_face_reads_and_checks() {
    let face = la2a();
    assert_eq!(face.kind(), PackageKind::Face);
    assert_eq!(face.selects(), Some(("profile", 2.0)));
    assert_eq!(face.size(), (900.0, 300.0));
    assert_eq!(face.meters().collect::<Vec<_>>(), vec![("opto/gr", "gain_reduction")]);
}

#[test]
fn a_face_shows_the_engine_through_its_laws() {
    let face = la2a();
    let values: BTreeMap<String, f64> = face.values(&held(&[("la2a_peak_reduction", 0.6)])).into_iter().collect();
    assert!((values["opto/peak_reduction"] - 60.0).abs() < 1e-9);
    // Gain isn't held: its default, 0.286, shows as 28.6.
    assert!((values["opto/gain"] - 28.6).abs() < 1e-9);
    // Unbound: at its default.
    assert_eq!(values["opto/limit"], 0.0);
}

#[test]
fn a_hand_on_the_face_writes_the_engine() {
    let face = la2a();
    close(face.edit("opto/peak_reduction", 70.0).unwrap(), "la2a_peak_reduction", 0.7);
    // Past its range: held at its end.
    close(face.edit("opto/gain", 140.0).unwrap(), "la2a_gain", 1.0);
    close(face.reset("opto/peak_reduction").unwrap(), "la2a_peak_reduction", 0.45);
    assert!(matches!(face.edit("opto/limit", 1.0), Err(Refused::Unbound { .. })));
    assert!(matches!(face.edit("opto/nothing", 1.0), Err(Refused::NoControl { .. })));
}

#[test]
fn typing_a_value_reads_it_in_the_controls_units() {
    let face = la2a();
    close(
        face.typed("opto/peak_reduction", "55", DEFAULT_TEMPO).unwrap(),
        "la2a_peak_reduction",
        0.55,
    );
    assert!(matches!(
        face.typed("opto/peak_reduction", "loud", DEFAULT_TEMPO),
        Err(Refused::Unreadable { .. })
    ));
    assert_eq!(
        face.text("opto/peak_reduction", &held(&[("la2a_peak_reduction", 0.55)])).as_deref(),
        Some("55")
    );
    assert_eq!(face.text("opto/limit", &held(&[])).as_deref(), Some("Compress"));
}

/// The pilot's round trip: dial on the face, switch to Pro, tweak what
/// the face can't show, switch back.
#[test]
fn face_to_pro_and_back_keeps_everything() {
    let face = la2a();
    let mut state = held(&[("profile", 0.0), ("threshold", -30.0)]);

    // Opening the face selects its algorithm and changes nothing else.
    let entry = face.enter(&state);
    assert_eq!(entry, vec![("profile".to_string(), 2.0)]);
    apply(&mut state, entry);
    assert!(face.shows(&state));
    assert_eq!(state["threshold"], -30.0);
    // The threshold was set before: it's a Pro setting the face can't show.
    assert_eq!(face.pro_settings(&state), vec!["threshold".to_string()]);

    // Dialled on the face.
    apply(&mut state, face.edit("opto/peak_reduction", 62.0).unwrap());
    apply(&mut state, face.edit("opto/gain", 51.0).unwrap());
    assert!((state["la2a_peak_reduction"] - 0.62).abs() < 1e-9);
    assert!((state["la2a_gain"] - 0.51).abs() < 1e-9);

    // In Pro (every parameter, the same state): the LA-2A is still the
    // algorithm and what was dialled is where Pro starts. A tweak there.
    assert_eq!(face.schema().selected_algorithm(&state), Some("la2a"));
    state.insert("lookahead".into(), 5.0);
    state.insert("la2a_gain".into(), 0.55);

    // Back on the face: it shows the Pro tweak of its own control, and
    // marks what it can't show without losing it.
    assert!(face.enter(&state).is_empty());
    let values: BTreeMap<String, f64> = face.values(&state).into_iter().collect();
    assert!((values["opto/gain"] - 55.0).abs() < 1e-9);
    assert!((values["opto/peak_reduction"] - 62.0).abs() < 1e-9);
    assert_eq!(face.pro_settings(&state), vec!["threshold".to_string(), "lookahead".to_string()]);
    assert_eq!(state["lookahead"], 5.0);

    // Clearing them puts each back to its default, and leaves the face's own.
    let cleared = face.clear_pro_settings(&state);
    apply(&mut state, cleared);
    assert!(face.pro_settings(&state).is_empty());
    assert_eq!(state["lookahead"], 0.0);
    assert_eq!(state["threshold"], -20.0);
    assert!((state["la2a_gain"] - 0.55).abs() < 1e-9);
}

#[test]
fn a_face_on_another_algorithm_doesnt_show_it() {
    let face = la2a();
    assert!(!face.shows(&held(&[("profile", 1.0)])));
}

/// An algorithm the effect got later plays whatever the list says: opening a
/// face puts it back to none, or the face would show one and another plays.
#[test]
fn a_face_opened_over_an_added_algorithm_plays_its_own() {
    let mut schema = schema();
    schema
        .parameters
        .push(Parameter::new("later", "Later", Unit::Number { decimals: 0 }, 0.0, 15.0, 0.0));
    let algorithms = schema.algorithm.as_mut().expect("it has a list");
    algorithms.added = Some(Added {
        param: "later".into(),
        algorithms: vec![("tube".into(), "Tube".into())],
    });
    let face = load(LA2A, &schema, "la2a").expect("it checks");
    let mut state = held(&[("profile", 2.0), ("later", 1.0)]);
    assert!(!face.shows(&state));
    assert_eq!(schema.selected_algorithm(&state), Some("tube"));
    assert_eq!(schema.algorithm_value("tube"), Some(("later", 1.0)));
    assert!(
        face.pro_settings(&state).is_empty(),
        "another algorithm is no setting of the face's"
    );
    assert_eq!(face.enter(&state), [("later".to_string(), 0.0)]);
    let edits = face.enter(&state);
    apply(&mut state, edits);
    assert!(face.shows(&state) && face.enter(&state).is_empty());
    assert_eq!(schema.selected_algorithm(&state), Some("la2a"));

    let tube = load(&LA2A.replace("algorithm la2a", "algorithm tube"), &schema, "tube").expect("it checks");
    assert_eq!(tube.enter(&state), [("later".to_string(), 1.0)], "what the list says is left");
    let edits = tube.enter(&state);
    apply(&mut state, edits);
    assert!(tube.shows(&state) && !face.shows(&state));
}

#[test]
fn a_bad_mapping_is_refused_with_every_reason() {
    let text = LA2A
        .replace("schema 1", "schema 2")
        .replace("algorithm la2a", "algorithm opto-x")
        .replace("param la2a_gain", "param la2a_volume")
        .replace("range (0 100)\n        default 40", "range (0 100)\n        default 400")
        .replace("gain_reduction", "sparkle");
    let refusal = load(&text, &schema(), "bad").unwrap_err();
    let all = refusal.to_string();
    for reason in [
        "schema 2, newer than this Studio's 1",
        "no algorithm \"opto-x\"",
        "no parameter \"la2a_volume\"",
        "default 400",
        "no feed \"sparkle\"",
    ] {
        assert!(all.contains(reason), "{reason}: {all}");
    }
}

#[test]
fn a_law_wholly_past_its_parameters_range_is_refused_and_one_partly_past_is_held() {
    let peak = "slope 0.01, at 0}})\n    }\n    \"opto/gain\"";
    // Wholly outside: refused.
    let text = LA2A.replace(peak, "slope 0.01, at 5}})\n    }\n    \"opto/gain\"");
    let all = load(&text, &schema(), "far").unwrap_err().to_string();
    assert!(all.contains("wholly outside the parameter's 0…1"), "{all}");
    // Partly past (a dial printed beyond the engine): accepted, held at the end.
    let text = LA2A.replace(peak, "slope 0.1, at 0}})\n    }\n    \"opto/gain\"");
    let face = load(&text, &schema(), "past").unwrap();
    close(face.edit("opto/peak_reduction", 80.0).unwrap(), "la2a_peak_reduction", 1.0);
}

#[test]
fn a_parameter_written_twice_is_refused() {
    let text = LA2A.replace("param la2a_gain", "param la2a_peak_reduction");
    let all = load(&text, &schema(), "twice").unwrap_err().to_string();
    assert!(all.contains("written by another control too"), "{all}");
}

#[test]
fn text_that_isnt_a_manifest_is_refused_not_a_panic() {
    for text in ["", "{{{", "format \"one\"", "format 1\nid x"] {
        let refusal = load(text, &schema(), "junk").unwrap_err();
        assert_eq!(refusal.package, "junk");
        assert!(!refusal.reasons.is_empty());
    }
}

#[test]
fn a_newer_format_is_refused() {
    let all = load(&LA2A.replace("format 1", "format 9"), &schema(), "new")
        .unwrap_err()
        .to_string();
    assert!(all.contains("package format 9"), "{all}");
}

#[test]
fn a_pro_made_before_a_parameter_still_opens_and_says_what_it_lacks() {
    let text = LA2A
        .replace("kind face", "kind pro")
        .replace("algorithm la2a\n", "")
        .replace("ignores (macro1)", "");
    let pro = load(&text, &schema(), "pro").unwrap();
    assert_eq!(pro.uncovered(), ["threshold", "ratio", "lookahead", "macro1", "profile"]);
}

#[test]
fn laws_run_both_ways() {
    let cases = [
        Law::Linear { slope: -4.0, at: 0.0 },
        Law::Log {
            face: vec![1.0, 7.0],
            engine: vec![0.8, 0.02],
        },
        Law::Curve {
            points: vec![vec![0.0, -60.0], vec![5.0, -20.0], vec![10.0, 0.0]],
        },
        Law::Table {
            values: vec![1.0, 2.0, 4.0, 8.0],
        },
    ];
    for law in cases {
        let law = law::Checked::new(&law).unwrap();
        for face in [0.0, 1.0, 2.0, 3.0] {
            let back = law.to_face(law.to_engine(face));
            let again = law.to_engine(back);
            assert!((again - law.to_engine(face)).abs() < 1e-9, "{law:?} at {face}");
        }
    }
    let curve = law::Checked::new(&Law::Curve {
        points: vec![vec![0.0, -60.0], vec![5.0, -20.0], vec![10.0, 0.0]],
    })
    .unwrap();
    assert!((curve.to_engine(2.5) + 40.0).abs() < 1e-9);
    assert!((curve.to_face(-10.0) - 7.5).abs() < 1e-9);
}

#[test]
fn a_law_that_cant_run_is_refused() {
    for law in [
        Law::Linear { slope: 0.0, at: 1.0 },
        Law::Log {
            face: vec![0.0, 1.0],
            engine: vec![0.0, 10.0],
        },
        Law::Curve {
            points: vec![vec![0.0, 0.0], vec![1.0, 1.0], vec![2.0, 0.5]],
        },
        Law::Table { values: vec![] },
    ] {
        assert!(law::Checked::new(&law).is_err(), "{law:?}");
    }
}

#[test]
fn the_power_switch_is_the_blocks_bypass_and_the_meter_switch_is_the_faces() {
    let face = la2a();
    assert_eq!(face.edit("opto/power", 0.0).unwrap(), vec![(BYPASS.to_string(), 0.0)]);
    let values: BTreeMap<String, f64> = face.values(&held(&[(BYPASS, 0.0)])).into_iter().collect();
    assert_eq!(values["opto/power"], 0.0);
    let values: BTreeMap<String, f64> = face.values(&held(&[])).into_iter().collect();
    assert_eq!(values["opto/power"], 1.0);
    assert!(face.edit("opto/meter", 2.0).unwrap().is_empty());
}

#[test]
fn a_reversed_dial_runs_high_to_low() {
    let text = LA2A
        .replace("range (0 100)\n        default 23.2", "range (100 0)\n        default 23.2")
        .replace(
            "label \"Peak Reduction\"\n        range (0 100)",
            "label \"Peak Reduction\"\n        range (100 0)",
        );
    let face = load(&text, &schema(), "reversed").unwrap();
    close(face.edit("opto/peak_reduction", 150.0).unwrap(), "la2a_peak_reduction", 1.0);
    let values: BTreeMap<String, f64> = face.values(&held(&[("la2a_peak_reduction", 0.3)])).into_iter().collect();
    assert!((values["opto/peak_reduction"] - 30.0).abs() < 1e-9);
}

const AMP: &str = r#"
format 1
id fts.amp.pro
name Amp
version 1.0.0
author FastTrackStudios
kind pro
effect comp
schema 1
document face.frame
size (900 300)
files {
    "amp/choose_capture" { label Capture, accepts (nam), state amp }
    "amp/choose_cab" { label Cabinet, accepts (wav), state cab }
    "nam/choose" { label Capture, accepts (nam), asset true }
}
"#;

fn files_face() -> Face {
    let mut manifest = read(AMP).unwrap();
    manifest.kind = PackageKind::Face;
    manifest.algorithm = Some("control".into());
    check(&manifest, &schema()).unwrap()
}

#[test]
fn a_file_picker_writes_the_blocks_asset_or_its_state() {
    let face = files_face();
    let held = Files {
        asset: None,
        state: Some(r#"{"amp":"a.nam","cab":"old.wav"}"#.into()),
    };
    assert_eq!(face.file("amp/choose_capture", &held).as_deref(), Some("a.nam"));
    assert_eq!(face.file("nam/choose", &held), None);
    let Some(FileEdit::State(Some(state))) = face.choose("amp/choose_capture", Some("b.nam"), &held) else {
        panic!()
    };
    let state: serde_json::Value = serde_json::from_str(&state).unwrap();
    assert_eq!(state["amp"], "b.nam");
    assert_eq!(state["cab"], "old.wav", "the rest of the state kept");
    assert_eq!(
        face.choose("nam/choose", Some("c.nam"), &held),
        Some(FileEdit::Asset(Some("c.nam".into())))
    );
    // None of them: the field is gone, the rest stays.
    assert_eq!(
        face.choose("amp/choose_capture", None, &held),
        Some(FileEdit::State(Some(r#"{"cab":"old.wav"}"#.into())))
    );
    assert_eq!(face.choose("nam/choose", None, &held), Some(FileEdit::Asset(None)));
}

/// A capture player's capture may be its asset or, as the presets have it,
/// its whole state: shown and chosen where it is.
#[test]
fn a_picker_of_the_blocks_file_finds_it_in_its_state_too() {
    let face = files_face();
    let files = |asset: Option<&str>, state: Option<&str>| Files {
        asset: asset.map(str::to_string),
        state: state.map(str::to_string),
    };
    let state = |path: &str| Some(FileEdit::State(Some(path.into())));
    let asset = |path: &str| Some(FileEdit::Asset(Some(path.into())));
    for (held, shown, chosen) in [
        (files(None, Some("/amps/a.nam")), Some("/amps/a.nam"), state("b.nam")),
        (files(Some("c.nam"), Some("/amps/a.nam")), Some("c.nam"), asset("b.nam")),
        (files(Some("c.nam"), None), Some("c.nam"), asset("b.nam")),
        (files(None, None), None, asset("b.nam")),
        (files(None, Some("")), None, asset("b.nam")),
        (files(None, Some("{}")), None, asset("b.nam")),
    ] {
        assert_eq!(face.file("nam/choose", &held).as_deref(), shown, "{held:?}");
        assert_eq!(face.choose("nam/choose", Some("b.nam"), &held), chosen, "{held:?}");
    }
}

#[test]
fn a_file_picker_says_where_its_file_goes() {
    let text = AMP.replace("state amp }", "}").replace("kind pro", "kind face\nalgorithm control");
    let all = load(&text, &schema(), "amp").unwrap_err().to_string();
    assert!(
        all.contains("file amp/choose_capture: it goes into the block's asset or one field of its state"),
        "{all}"
    );
}

#[test]
fn a_view_shows_a_parameter_in_its_own_units_and_writes_nothing() {
    let text = LA2A.replace("ignores (macro1)", "ignores (macro1)\nviews {\n    \"opto/pr_view\" { param la2a_peak_reduction, range (0 1) }\n    \"opto/family\" { param profile, law @lookup{values (5 5 3)}, range (0 9) }\n}");
    let face = load(&text, &schema(), "views").unwrap();
    let values: BTreeMap<String, f64> = face
        .values(&held(&[("la2a_peak_reduction", 0.4), ("profile", 2.0)]))
        .into_iter()
        .collect();
    assert!((values["opto/pr_view"] - 0.4).abs() < 1e-9);
    assert_eq!(values["opto/family"], 3.0);
    assert!(matches!(face.edit("opto/pr_view", 0.9), Err(Refused::NoControl { .. })));
}

/// A package may serve other effects too, each under its own id; naming
/// an effect or an id twice is refused.
#[test]
fn a_package_serves_its_also_effects_and_refuses_twice() {
    let text = LA2A.replace("schema 1\n", "schema 1\nalso ({effect comp2, id fts.comp2.la2a-gray, schema 1})\n");
    let manifest = read(&text).expect("it reads");
    let serving = manifest.serving();
    assert_eq!(serving.len(), 2);
    assert_eq!(
        (serving[1].effect.as_str(), serving[1].id.as_str()),
        ("comp2", "fts.comp2.la2a-gray")
    );
    assert!(serving[1].also.is_empty());
    let mut other = schema();
    other.effect = "comp2".into();
    assert!(check(&serving[1], &other).is_ok());
    assert!(check(&serving[0], &schema()).is_ok());

    let twice = LA2A.replace("schema 1\n", "schema 1\nalso ({effect comp, id fts.comp.again, schema 1})\n");
    let refused = check(&read(&twice).expect("it reads"), &schema()).expect_err("its own effect again");
    assert!(refused.reasons.iter().any(|r| r.contains("twice")), "{refused:?}");
}

/// A delay much like `delay`'s: a free time, the switch that syncs it, and
/// the note value it plays then.
fn delay_schema() -> Schema {
    Schema {
        effect: "delay".into(),
        version: 1,
        parameters: vec![
            Parameter::new("time", "Time", Unit::Milliseconds, 1.0, 4000.0, 375.0),
            Parameter::toggle("time_sync", "Sync", false),
            Parameter::new("div_l", "Note", Unit::Number { decimals: 0 }, 0.0, 20.0, 10.0).with_steps(21),
            Parameter::new("mix", "Mix", Unit::Percent, 0.0, 1.0, 0.3),
        ],
        algorithm: None,
        feeds: Vec::new(),
    }
}

const DELAY: &str = r#"
format 1
id fts.delay.pro
name Delay
version 1.0.0
author FastTrackStudios
kind pro
effect delay
schema 1
document face.frame
size (600 300)
controls {
    "delay/time" { label Time, range (1 4000), default 375, unit ms, writes ({param time}) }
    "delay/time_sync" { label Sync, range (0 1), default 0, labels (Off On), writes ({param time_sync}) }
    "delay/div_l" { label Note, range (0 20), default 10, writes ({param div_l}) }
    "delay/mix" { label Mix, range (0 1), default 0.3, writes ({param mix}) }
}
views {
    "delay/time_picture" { param time, range (0 5000), synced {when time_sync, note div_l} }
    "delay/bpm_picture" { param "@bpm", range (20 400) }
}
"#;

#[test]
fn note_values_have_their_lengths_in_quarter_notes() {
    assert_eq!(note_beats(0.0), 4.0);
    assert_eq!(note_beats(6.0), 1.0);
    assert_eq!(note_beats(10.0), 0.75);
    assert!((note_beats(11.0) - 1.0 / 3.0).abs() < 1e-12);
    assert_eq!(note_beats(20.4), 4.0 / 64.0 * 2.0 / 3.0);
    for (index, text) in NOTES.iter().enumerate() {
        assert_eq!(typed_beats(text), Some(note_beats(index as f64)), "{text}");
    }
    assert_eq!(typed_beats("1/8d"), Some(0.75));
    assert_eq!(typed_beats("1/4 dotted"), Some(1.5));
    assert_eq!(typed_beats(" 3/8 "), Some(1.5));
    assert_eq!(typed_beats("375"), None);
    assert_eq!(typed_beats("1/0"), None);
}

#[test]
fn the_hosts_tempo_reaches_the_views_and_a_synced_time_follows_it() {
    let face = load(DELAY, &delay_schema(), "delay").unwrap();
    let at = |held: &Held, address: &str| face.values(held).into_iter().find(|(a, _)| a == address).unwrap().1;
    // No tempo from the host: 120.
    let free = held(&[("time", 500.0)]);
    assert_eq!(at(&free, "delay/bpm_picture"), DEFAULT_TEMPO);
    assert_eq!(at(&free, "delay/time_picture"), 500.0);
    // Synced: the dotted eighth's length at the song's tempo, not the free time.
    let synced = held(&[("time", 500.0), ("time_sync", 1.0), (TEMPO, 100.0)]);
    assert_eq!(at(&synced, "delay/bpm_picture"), 100.0);
    assert!((at(&synced, "delay/time_picture") - 450.0).abs() < 1e-9);
    let faster = held(&[("time_sync", 1.0), ("div_l", 6.0), (TEMPO, 150.0)]);
    assert!((at(&faster, "delay/time_picture") - 400.0).abs() < 1e-9);
}

#[test]
fn a_note_typed_on_a_time_is_its_length_at_the_tempo() {
    let face = load(DELAY, &delay_schema(), "delay").unwrap();
    close(face.typed("delay/time", "1/8.", 120.0).unwrap(), "time", 375.0);
    close(face.typed("delay/time", "1/4", 90.0).unwrap(), "time", 60_000.0 / 90.0);
    close(face.typed("delay/time", "250", 90.0).unwrap(), "time", 250.0);
    // Not a time: a note value isn't one of its values.
    assert!(matches!(face.typed("delay/mix", "1/8", 120.0), Err(Refused::Unreadable { .. })));
}

#[test]
fn a_time_in_beats_is_dragged_free_or_from_note_to_note() {
    let text = DELAY.replace(
        "    \"delay/bpm_picture\"",
        "    \"delay/beats\" { param time, range (0 16), beats true, synced {when time_sync, note div_l} }\n    \"delay/bpm_picture\"",
    );
    let face = load(&text, &delay_schema(), "delay").unwrap();
    let beats = |held: &Held| face.values(held).into_iter().find(|(a, _)| a == "delay/beats").unwrap().1;
    let moved = |to: f64, held: &Held| face.move_view("delay/beats", to, held).expect("it moves");

    let free = held(&[("time", 500.0), (TEMPO, 90.0)]);
    assert!((beats(&free) - 0.75).abs() < 1e-9, "half a second at 90");
    close(moved(1.5, &free), "time", 1000.0);
    close(moved(40.0, &free), "time", 4000.0);

    let synced = held(&[("time", 500.0), ("time_sync", 1.0), (TEMPO, 90.0)]);
    assert_eq!(beats(&synced), 0.75, "the note, whatever the tempo");
    // By ear: 1.14 is nearer to a quarter (1) than to a half triplet (4/3).
    close(moved(1.14, &synced), "div_l", 6.0);
    close(moved(0.0, &synced), "div_l", 20.0);
    // Where it starts is a reset, of what is playing.
    close(moved(0.75, &synced), "div_l", 10.0);
    close(moved(0.75, &held(&[("time", 900.0), (TEMPO, 100.0)])), "time", 375.0);
    // Only a view in beats moves.
    assert_eq!(face.move_view("delay/time_picture", 1.0, &synced), None);

    let unsynced = DELAY.replace("range (20 400)", "range (20 400), beats true");
    let refusal = load(&unsynced, &delay_schema(), "bad").unwrap_err();
    assert!(refusal.reasons.iter().any(|r| r.contains("only a synced time")), "{refusal}");
}

#[test]
fn a_pro_leaves_out_only_what_nothing_hears() {
    let without = |line: &str| {
        DELAY
            .replace(
                "    \"delay/mix\" { label Mix, range (0 1), default 0.3, writes ({param mix}) }\n",
                "",
            )
            .replace("schema 1\n", line)
    };
    let quiet = load(&without("schema 1\nunheard (mix)\n"), &delay_schema(), "delay").unwrap();
    assert!(quiet.uncovered().is_empty());
    assert!(quiet.pro_settings(&held(&[("mix", 0.9)])).is_empty());
    let said = |text: &str, why: &str| {
        let refusal = load(text, &delay_schema(), "bad").unwrap_err();
        assert!(refusal.reasons.iter().any(|r| r.contains(why)), "{refusal}");
    };
    said(&without("schema 1\nunheard (mixer)\n"), "hasn't got");
    said(&DELAY.replace("schema 1\n", "schema 1\nunheard (mix)\n"), "a control writes it");
    said(&without("schema 1\nignores (mix)\n"), "ignores none");
}

#[test]
fn a_synced_view_needs_a_time_and_the_parameters_it_names() {
    let text = DELAY
        .replace("synced {when time_sync, note div_l}", "synced {when sync, note div_l}")
        .replace(
            "param \"@bpm\", range (20 400)",
            "param mix, range (0 1), synced {when time_sync, note div_l}",
        );
    let refusal = load(&text, &delay_schema(), "bad").unwrap_err();
    assert_eq!(refusal.reasons.len(), 2, "{refusal}");
    assert!(refusal.reasons.iter().any(|r| r.contains("no parameter \"sync\"")), "{refusal}");
    assert!(refusal.reasons.iter().any(|r| r.contains("only a time")), "{refusal}");
}

#[test]
fn a_control_is_two_sided_when_its_range_is_even_about_its_default_or_it_says_so() {
    let peak = |edit: &dyn Fn(String) -> String| {
        let face = load(&edit(LA2A.to_string()), &schema(), "la2a").expect("a face");
        face.control("opto/peak_reduction").expect("the control").bipolar
    };
    assert!(!peak(&|t| t), "0 to 100 at 45");
    assert!(peak(&|t| t.replace("default 45", "default 50")), "0 to 100 at 50");
    assert!(
        !peak(&|t| t.replace("default 45", "default 50\n        bipolar false")),
        "an amount, it says"
    );
    assert!(
        peak(&|t| t.replace("default 45", "default 45\n        bipolar true")),
        "two-sided, it says"
    );
    // A switch has no middle.
    let face = la2a();
    assert!(!face.control("opto/limit").expect("the switch").bipolar);
}

/// [`LA2A`] with a picture for a phone, and `phone` under it.
fn on_a_phone(phone: &str) -> Result<Face, Refusal> {
    let sized = "sizes ({place phone, document phone.frame, size (402 240)})\n";
    load(&format!("{LA2A}\n{sized}{phone}"), &schema(), "a phone")
}

#[test]
fn a_phones_pages_name_the_packages_own_controls() {
    let page = |cells: &str| format!("phone {{light \"#ffc928\", pages ({{name Main, cells ({cells})}})}}");
    let face = on_a_phone(&page("{at opto/gain, mark {at 0, says Off}}")).unwrap_or_else(|why| panic!("{why}"));
    let phone = face.manifest().phone.as_ref().expect("its pages");
    assert_eq!(phone.pages[0].cells[0].at, "opto/gain");
    assert_eq!(phone.marked("opto/gain", 0.0), Some("Off"));
    assert_eq!(phone.marked("opto/gain", 1.0), None);
    let why = |phone: &str| on_a_phone(phone).err().map(|why| why.to_string()).unwrap_or_default();
    assert!(
        why(&page("{at opto/loudness}")).contains("no control \"opto/loudness\""),
        "{}",
        why(&page("{at opto/loudness}"))
    );
    assert!(
        why(&page("{at \"opto/gain_{n}\"}")).contains("no control \"opto/gain_1\""),
        "a band's, without bands"
    );
    let of_none = "phone {light \"#ffc928\", pages ({name Band, of Band, cells ({at opto/gain})})}";
    assert!(why(of_none).contains("bands it hasn't got"), "{}", why(of_none));
    assert!(why(&page("")).contains("no controls"));
    assert!(why("").contains("a phone has both"), "a picture without controls");
    let says = page("{at opto/gain, says (Low High)}");
    assert!(why(&says).contains("2 names for the choices"), "a knob has no choices");
    assert!(why("phone {light yellow, pages ({name Main, cells ({at opto/gain})})}").contains("#rrggbb"));
}

#[test]
fn a_bands_colour_follows_its_control() {
    let tint = |log| phone::Tint {
        of: "eq/b{n}_freq".into(),
        range: vec![100.0, 10_000.0],
        log,
        shades: vec!["#000000".into(), "#808080".into(), "#ffffff".into()],
    };
    assert_eq!(tint(true).at(1_000.0), "#808080", "the middle of a frequency's travel");
    assert_eq!(tint(false).at(10_000.0), "#ffffff");
    assert_eq!(tint(true).at(1.0), "#000000", "below it, the first");
}

/// A knob travels as its parameter does.
#[test]
fn a_controls_travel_goes_there_and_back() {
    let face = load(LA2A, &schema(), "LA-2A").unwrap_or_else(|why| panic!("{why}"));
    for at in [0.0, 0.25, 0.5, 1.0] {
        let value = face.at_travel("opto/gain", at).expect("a value");
        assert!((value - at * 100.0).abs() < 1e-6, "{value}");
        assert!((face.along("opto/gain", value).expect("a place") - at).abs() < 1e-9);
    }
}
