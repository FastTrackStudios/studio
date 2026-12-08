//! The note input modes on the lead sheet fixture (`paper-boats`): what each
//! of the chart's clips for notes does to the melody, read back from the
//! text written. (The clips' snapshots show chord lines and words, not the
//! melody, so this is where the notes are held.)

use std::path::Path;

use chart::ChartAction;
use keyflow_lang::edit::{InputState, Pos};
use notation_view::keys::Held;
use notation_view::modes::{Input, Model, key};

fn lead_sheet() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../keyflow/keyflow-lang/fixtures/charts/paper-boats.kf"))
        .expect("the fixture")
}

/// `keys` from bar 1's start (each `+name` with Shift, `^name` with Ctrl,
/// `%name` with Ctrl+Alt), every edit written: the text after them.
fn typed(keys: &[&str]) -> String {
    let mut text = lead_sheet();
    let mut input = Input {
        state: InputState {
            cursor: Pos { bar: 0, tick: 0 },
            ..InputState::default()
        },
        typed: String::new(),
    };
    for k in keys {
        let (held, name) = match k.chars().next() {
            Some('+') if k.len() > 1 => (
                Held {
                    shift: true,
                    ..Held::default()
                },
                &k[1..],
            ),
            Some('^') if k.len() > 1 => (
                Held {
                    ctrl: true,
                    ..Held::default()
                },
                &k[1..],
            ),
            Some('%') if k.len() > 1 => (
                Held {
                    ctrl: true,
                    alt: true,
                    ..Held::default()
                },
                &k[1..],
            ),
            _ => (Held::default(), *k),
        };
        let model = Model::read(&text).expect("reads");
        let step = key(&model, &input, name, held).unwrap_or_else(|| panic!("{name} is an input key"));
        assert!(
            step.said.is_none() || step.action.is_some() || step.input != input,
            "{name}: {:?}",
            step.said
        );
        if let Some(ChartAction::SetChartText { text: written }) = step.action {
            text = written;
        }
        input = step.input;
    }
    text
}

/// Bar 1's line.
fn bar_one(text: &str) -> String {
    text.lines()
        .find(|line| line.contains("<<"))
        .expect("bar 1 has a melody")
        .to_owned()
}

#[test]
fn y_then_a_letter_enters_a_melody_note() {
    let before = bar_one(&lead_sheet());
    let after = bar_one(&typed(&["n", "y", "g"]));
    assert_ne!(before, after);
    assert!(after.contains("m{ G:"), "{after}");
}

#[test]
fn notes_clips_change_the_melody_as_they_say() {
    let line = |keys: &[&str]| bar_one(&typed(keys));
    assert!(line(&["n", "y", "c", "t"]).contains('~'), "a tie: {}", line(&["n", "y", "c", "t"]));
    assert!(
        line(&["n", "y", "+", "f"]).contains("F#"),
        "a sharp: {}",
        line(&["n", "y", "+", "f"])
    );
    let up = line(&["n", "y", "e", "ArrowUp"]);
    assert!(up.contains("m{ F:"), "E a semitone up is F: {up}");
    let octave = line(&["n", "y", "g", "^ArrowUp"]);
    assert_ne!(octave, line(&["n", "y", "g"]), "an octave up changes the G: {octave}");
    let triplet = line(&["n", "y", "^3", "c", "d", "e"]);
    assert!(triplet.contains('t'), "a triplet: {triplet}");
    let chord = line(&["n", "y", "c", "+E"]);
    assert_ne!(chord, line(&["n", "y", "c"]), "E added to the C: {chord}");
    let respelt = line(&["n", "y", "+", "c", "j"]);
    assert!(respelt.contains("Db"), "C# respelt: {respelt}");
    let longer = line(&["n", "y", "c", "w"]);
    assert_ne!(longer, line(&["n", "y", "c"]), "twice as long: {longer}");
    let voice = line(&["n", "y", "%2", "c"]);
    assert!(
        voice.matches("m{").count() > bar_one(&lead_sheet()).matches("m{").count(),
        "a second voice: {voice}"
    );
}

#[test]
fn alt_up_on_a_selected_chord_steps_its_quality() {
    use notation_view::gesture::{Editing, Selected};
    use notation_view::tools::{ChartTool, Context};
    use std::{cell::RefCell, rc::Rc};
    let text =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../keyflow/keyflow-lang/fixtures/charts/harbor-lights.kf"))
            .expect("the fixture");
    let page = chart_editing::page_of(
        &text,
        &tempo_map::TempoMap::constant(
            92.0,
            tempo_map::TimeSignature {
                numerator: 4,
                denominator: 4,
            },
        ),
        "x",
    )
    .expect("a page");
    let context = Rc::new(RefCell::new(Context {
        page,
        model: Some(Rc::new(Model::read(&text).unwrap())),
        editing: Editing {
            selected: Selected::Beat { bar: 9, beat: 1 },
            typing: None,
        },
        ..Context::default()
    }));
    let out = ChartTool::new(context).key(
        "ArrowUp",
        Held {
            alt: true,
            ..Held::default()
        },
    );
    let tool::Out::Commit(actions) = out else {
        panic!("a commit: {out:?}")
    };
    let [ChartAction::SetChartText { text: written }] = actions.as_slice() else {
        panic!("{actions:?}")
    };
    let bar_nine = |t: &str| {
        chart_editing::page_of(
            t,
            &tempo_map::TempoMap::constant(
                92.0,
                tempo_map::TimeSignature {
                    numerator: 4,
                    denominator: 4,
                },
            ),
            "x",
        )
        .unwrap()
        .bar(9)
        .map(|b| format!("{:?}", b.slots))
        .unwrap()
    };
    assert_ne!(bar_nine(written), bar_nine(&text), "bar 9's Bm7 stepped");
}
