//! The note input modes on the lead sheet fixture (`paper-boats`): what each
//! of the chart's clips for notes does to the melody, read back from the
//! text written. (The clips' snapshots show chord lines and words, not the
//! melody, so this is where the notes are held.)

use std::path::Path;

use crate::keys::Held;
use crate::modes::{Input, Model, key};
use chart::ChartAction;
use keyflow_lang::edit::{InputState, Pos};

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
    let after = bar_one(&typed(&["n", "g"]));
    assert_ne!(before, after);
    assert!(after.contains("m{ G:"), "{after}");
}

#[test]
fn notes_clips_change_the_melody_as_they_say() {
    let line = |keys: &[&str]| bar_one(&typed(keys));
    assert!(line(&["n", "c", "t"]).contains('~'), "a tie: {}", line(&["n", "c", "t"]));
    assert!(line(&["n", "+", "f"]).contains("F#"), "a sharp: {}", line(&["n", "+", "f"]));
    let up = line(&["n", "e", "ArrowUp"]);
    assert!(up.contains("m{ F:"), "E a semitone up is F: {up}");
    let octave = line(&["n", "g", "^ArrowUp"]);
    assert_ne!(octave, line(&["n", "g"]), "an octave up changes the G: {octave}");
    let triplet = line(&["n", "^3", "c", "d", "e"]);
    assert!(triplet.contains('t'), "a triplet: {triplet}");
    let chord = line(&["n", "c", "+E"]);
    assert_ne!(chord, line(&["n", "c"]), "E added to the C: {chord}");
    let respelt = line(&["n", "+", "c", "j"]);
    assert!(respelt.contains("Db"), "C# respelt: {respelt}");
    let longer = line(&["n", "c", "w"]);
    assert_ne!(longer, line(&["n", "c"]), "twice as long: {longer}");
    let voice = line(&["n", "%2", "c"]);
    assert!(
        voice.matches("m{").count() > bar_one(&lead_sheet()).matches("m{").count(),
        "a second voice: {voice}"
    );
}

#[test]
fn alt_up_on_a_selected_chord_steps_its_quality() {
    use crate::gesture::{Editing, Selected};
    use crate::tools::{ChartTool, Context};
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

#[test]
fn notes_entered_past_the_end_get_bars_of_their_own() {
    // The chart's last bar, then four quarters and a whole note after it.
    let bars = |text: &str| Model::read(text).expect("reads").score.bars.len();
    let before = bars(&lead_sheet());
    let text = typed(&["n", "^End", "7", "c", "5", "d", "e", "f", "g", "7", "c"]);
    let model = Model::read(&text).expect("reads");
    assert_eq!(model.score.bars.len(), before + 2, "{text}");
    let line = |bar: usize| model.score.bars[bar].to_melody();
    assert!(line(before).starts_with("m{ D:"), "{}", line(before));
    assert!(line(before + 1).starts_with("m{ C:"), "{}", line(before + 1));
}
