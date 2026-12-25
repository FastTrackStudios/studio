use std::collections::HashSet;

use app_frame::slots::{Slot, SlotAction, Spaces};
use chart::{ChartAction, ChartViewAction, Push};

use crate::actions::{Action, Does, InputMode, SpaceId};
use crate::chart::OpenChart;
use crate::parts;
use crate::theory::{Key, shown};

const CHART: &str = "Steady - Keyflow\n#G 92bpm 4/4\n\nVS 4\nG C Em D\n";

/// The window once `selector` is drawn. The page is engraved on a thread of
/// its own, which a busy machine keeps waiting past any count of settles.
pub(crate) fn drawn(window: &mut headless_window::Headless, selector: &str, now_ms: f64) {
    let began = std::time::Instant::now();
    while window.find(selector).is_none() {
        assert!(began.elapsed().as_secs() < 10, "{selector} is drawn");
        std::thread::sleep(std::time::Duration::from_millis(5));
        window.settle(now_ms);
    }
}

fn names(key: &str) -> Vec<String> {
    Key::read(key).expect("a key").chords().into_iter().map(|(name, _)| name).collect()
}

#[test]
fn the_chords_in_a_major_key_are_spelt_by_letter() {
    assert_eq!(names("G"), ["G", "Am", "Bm", "C", "D", "Em", "F#dim"]);
    assert_eq!(names("F#"), ["F#", "G#m", "A#m", "B", "C#", "D#m", "E#dim"]);
    assert_eq!(names("Bb"), ["Bb", "Cm", "Dm", "Eb", "F", "Gm", "Adim"]);
}

#[test]
fn the_chords_in_a_minor_key_are_its_natural_minors() {
    assert_eq!(names("Em"), ["Em", "F#dim", "G", "Am", "Bm", "C", "D"]);
    assert_eq!(names("Ebm"), ["Ebm", "Fdim", "Gb", "Abm", "Bbm", "Cb", "Db"]);
}

#[test]
fn a_key_that_isnt_one_reads_as_none() {
    assert_eq!(Key::read("H"), None);
    assert_eq!(Key::read("Gsus"), None);
    assert_eq!(Key::read(""), None);
}

#[test]
fn a_chord_is_shown_with_its_signs() {
    assert_eq!(shown("F#m7"), "F♯m7");
    assert_eq!(shown("Bb/Ab"), "B♭/A♭");
    assert_eq!(shown("Gsus4"), "Gsus4");
}

#[test]
fn each_shorter_note_value_carries_one_more_flag() {
    use keyflow_lang::edit::Value;
    let flags: Vec<usize> = crate::actions::NOTE_VALUES.into_iter().map(parts::Glyph::flags).collect();
    assert_eq!(flags, [0, 0, 0, 1, 2, 3], "whole, half, quarter, eighth, 16th, 32nd");
    assert_eq!(parts::Glyph::flags(Value::SixtyFourth), 4);
}

#[test]
fn every_action_has_a_name_of_its_own_and_is_found_by_it() {
    let all = Action::all();
    let ids: HashSet<String> = all.iter().map(|action| action.id()).collect();
    assert_eq!(ids.len(), all.len(), "no two actions share a name");
    for action in all {
        assert_eq!(Action::named(&action.id()), Some(action), "{}", action.id());
        assert!(!action.label().is_empty() && !action.key().is_empty());
    }
    assert_eq!(Action::named("note.whole"), Some(Action::Note(keyflow_lang::edit::Value::Whole)));
    assert_eq!(Action::named("no.such"), None);
}

#[test]
fn the_toolbars_buttons_are_the_pages_own_actions() {
    assert_eq!(
        Action::Input(InputMode::Text).does(),
        Does::Page(ChartViewAction::NoteInputViaSyntax)
    );
    assert_eq!(Action::Input(InputMode::Note).does(), Does::Page(ChartViewAction::NoteInputByName));
    assert_eq!(
        Action::Note(keyflow_lang::edit::Value::Quarter).does(),
        Does::Page(ChartViewAction::ChooseLength { digit: 5 })
    );
    assert_eq!(
        Action::Note(keyflow_lang::edit::Value::ThirtySecond).does(),
        Does::Page(ChartViewAction::ChooseLength { digit: 2 })
    );
    assert_eq!(Action::Accidental(-1).does(), Does::Page(ChartViewAction::SetAccidental { by: -1 }));
    assert_eq!(
        Action::Push(Push::Sixteenth).does(),
        Does::Page(ChartViewAction::TogglePush { by: Push::Sixteenth })
    );
    assert_eq!(Action::Degree(4).does(), Does::Own, "the palette writes the key's chord itself");
}

#[test]
fn the_panels_actions_swap_the_right_panel_through_the_slots_rule() {
    let mut spaces = Spaces::of(parts::spaces());
    assert!(spaces.go(SpaceId::Chart.id()));
    let registry = parts::registry();
    let Does::Slots(inspector) = Action::Inspector.does() else {
        panic!("a slot action")
    };
    spaces.apply(inspector, &registry).expect("the inspector is a panel");
    assert_eq!(spaces.current().layout.right.showing(), Some(parts::INSPECTOR));
    let Does::Slots(text) = Action::TextPanel.does() else {
        panic!("a slot action")
    };
    spaces.apply(text, &registry).expect("the text is a panel");
    assert_eq!(spaces.current().layout.right.showing(), Some(parts::TEXT));
    spaces.apply(text, &registry).expect("hidden");
    assert_eq!(spaces.current().layout.right.showing(), None);
    spaces
        .apply(SlotAction::Toggle { slot: Slot::Left }, &registry)
        .expect("the palette hides");
    assert!(!spaces.current().layout.left.shown);
}

#[test]
fn keyflows_spaces_start_as_the_owner_laid_them_out() {
    let spaces = Spaces::of(parts::spaces());
    let home = spaces.all()[0].layout;
    assert_eq!(
        (home.toolbar.showing(), home.left.showing(), home.right.showing()),
        (None, None, None),
        "Home is the centre alone"
    );
    let chart = spaces
        .all()
        .iter()
        .find(|space| space.id == crate::actions::SpaceId::Chart.id())
        .expect("Chart")
        .layout;
    assert_eq!(chart.toolbar.showing(), Some(parts::TOOLBAR));
    assert_eq!(chart.left.showing(), Some(parts::PALETTE));
    assert_eq!(chart.right.showing(), Some(parts::TEXT));
    assert_eq!(chart.status.showing(), Some(parts::STATUS));
}

#[test]
fn the_window_keys_are_keyflows_and_the_rest_the_pages() {
    assert_eq!(Action::for_window_key("b", true, false, false), Some(Action::Palette));
    assert_eq!(Action::for_window_key("2", true, false, false), Some(Action::Space(SpaceId::Chart)));
    assert_eq!(Action::for_window_key("?", false, false, true), Some(Action::Help));
    assert_eq!(
        Action::for_window_key("n", false, false, false),
        None,
        "N is the page's: note input"
    );
}

#[test]
fn an_open_chart_reads_as_its_page_and_takes_the_pages_edits() {
    let mut chart = OpenChart::new("Steady", CHART);
    let page = chart.page().expect("it reads");
    assert_eq!(page.key.as_deref(), Some("G"));
    assert_eq!(page.meter, (4, 4));
    assert_eq!(page.sections[0].bars.len(), 4);
    chart
        .apply(&ChartAction::SetChord {
            bar: 2,
            beat: 1,
            chord: "Am7".into(),
        })
        .expect("bar 2 has beat 1");
    assert_eq!(chart.revision, 1);
    assert!(chart.text.contains("Am7"), "{}", chart.text);
    assert!(
        chart
            .apply(&ChartAction::SetChord {
                bar: 9,
                beat: 1,
                chord: "C".into()
            })
            .is_err(),
        "no bar 9"
    );
    assert_eq!(chart.revision, 1, "a refusal changes nothing");
}

#[test]
fn typed_text_is_kept_and_what_doesnt_read_is_said_by_line() {
    let mut chart = OpenChart::new("Steady", CHART);
    assert!(chart.problems().iter().all(|problem| !problem.error), "{:?}", chart.problems());
    chart.type_text(format!("{CHART}\nCH 2\nG (((\n"));
    assert_eq!(chart.revision, 1);
    let problems = chart.problems();
    assert!(!problems.is_empty(), "the bad chord is said");
    assert!(problems.iter().all(|problem| problem.line >= 1));
}

#[test]
fn a_chart_alone_is_timed_on_its_own_tempo_and_meter() {
    let chart = OpenChart::new("Steady", CHART);
    let page = chart.page().expect("it reads");
    assert_eq!(page.tempo, Some(92.0));
    // Bar 2 starts a 4/4 bar at 92 later: 60 / 92 * 4 seconds.
    let bar_two = page.sections[0].bars[1].plays[0].0 - page.sections[0].bars[0].plays[0].0;
    assert!((bar_two - 240.0 / 92.0).abs() < 1e-6, "{bar_two}");
}

#[test]
fn an_agents_line_reads_as_its_command() {
    use crate::remote::Command;
    assert_eq!(Command::read("do note.quarter"), Ok(Command::Do("note.quarter".into())));
    assert_eq!(
        Command::read("key ArrowRight shift"),
        Ok(Command::Key {
            name: "ArrowRight".into(),
            ctrl: false,
            alt: false,
            shift: true
        })
    );
    assert_eq!(Command::read("state"), Ok(Command::State));
    assert!(Command::read("do").is_err());
    assert_eq!(Command::read("select 9-12"), Ok(Command::SelectBars { from: 9, to: 12 }));
    assert_eq!(Command::read("select 3 2"), Ok(Command::Select { bar: 3, beat: Some(2) }));
    assert!(Command::read("select 9-x").is_err());
    assert!(Command::read("dance").is_err());
    assert!(
        crate::remote::listed()
            .lines()
            .any(|line| line.starts_with("panel.inspector\tCtrl+I"))
    );
}

#[test]
fn a_section_whose_bars_dont_match_its_header_is_an_error_at_its_header() {
    let chart = OpenChart::new("Steady", format!("{CHART}\nG\n"));
    assert!(chart.page().is_err(), "five bars under VS 4");
    let problems = chart.problems();
    let error = problems.iter().find(|problem| problem.error).expect("said");
    assert_eq!(error.line, 4, "the VS 4 header: {problems:?}");
}

/// What the right-click menu has on `page`, with nothing copied or notes.
fn menu_labels(page: &notation_view::PageState, notes: bool) -> Vec<&'static str> {
    let copied = crate::menu::Copied { bars: false, notes };
    crate::menu::rows(page, copied).into_iter().flatten().map(|row| row.label).collect()
}

#[test]
fn the_right_click_menu_has_only_what_fits_the_selection() {
    use keyflow_lang::edit::notes::Common;
    use notation_view::{PageState, gesture::Selected};
    let labels = |selected: Selected, notes: Option<Common>, copied: bool| {
        let page = PageState {
            selected,
            notes,
            ..PageState::default()
        };
        menu_labels(&page, copied)
    };
    const PASTES: [&str; 3] = ["Paste", "Paste at half length", "Paste at double length"];
    const TAKE_OUT: [&str; 2] = ["Delete", "Delete and close up"];
    const ON_A_NOTE: [&str; 7] = [
        "Add chord",
        "Words",
        "Go to a bar or section",
        "Transpose to a key",
        "Select whole chart",
        "Select similar",
        "Select similar in these bars",
    ];
    let beat = Selected::Beat { bar: 2, beat: 1 };
    let all = [
        &["Cut", "Copy"][..],
        &PASTES,
        &["Swap with copied"],
        &TAKE_OUT,
        &["Tie", "Slur", "Accent", "Staccato", "Respell", "Flip the stem"],
        &["Regroup rhythm", "Hold to the next note", "Move to voice 2"],
        &ON_A_NOTE,
    ]
    .concat();
    assert_eq!(labels(beat, Some(Common::default()), true), all, "a note has them all");
    let rest = Common {
        rests: true,
        ..Common::default()
    };
    assert_eq!(
        labels(beat, Some(rest), false),
        [&["Cut", "Copy"][..], &TAKE_OUT, &ON_A_NOTE].concat(),
        "a rest has no tie, and nothing copied no paste"
    );
    const CHORDS: &str = "Copy the chords only";
    let bar = [
        "Cut",
        "Copy",
        CHORDS,
        "Delete",
        "Add chord",
        "Words",
        "Add a bar after",
        "Remove the bar",
        "Start a line here",
        "Start a page here",
        "Go to a bar or section",
        "Transpose to a key",
        "Select whole chart",
    ];
    assert_eq!(labels(Selected::Bar(2), None, false), bar);
    let mut on_a_beat: Vec<&str> = bar.into_iter().filter(|label| !["Cut", CHORDS].contains(label)).collect();
    let words = on_a_beat.iter().position(|label| *label == "Words").expect("words");
    on_a_beat.insert(words + 1, "Fretboard shape…");
    assert_eq!(labels(beat, None, false), on_a_beat, "a beat with no note picked");
    assert_eq!(
        labels(Selected::Bars { from: 1, to: 2 }, None, true),
        [
            &["Cut", "Copy", CHORDS][..],
            &PASTES,
            &[
                "Add a bar after",
                "Go to a bar or section",
                "Transpose to a key",
                "Select whole chart"
            ]
        ]
        .concat(),
        "several bars have no one beat"
    );
    assert_eq!(
        labels(Selected::Nothing, None, true),
        ["Go to a bar or section", "Transpose to a key", "Select whole chart"]
    );
}

#[test]
fn the_menu_moves_notes_to_the_other_voice_and_exchanges_the_voices_of_bars_with_two() {
    use keyflow_lang::edit::notes::{Common, Pick};
    use notation_view::{PageState, gesture::Selected};
    let has = |selected: Selected, voices: &[u8], label: &str| {
        let mut page = PageState {
            selected,
            notes: Some(Common::default()),
            ..PageState::default()
        };
        page.input.picks = voices
            .iter()
            .map(|voice| Pick {
                bar: 0,
                tick: 0,
                voice: *voice,
                head: None,
            })
            .collect();
        menu_labels(&page, false).contains(&label)
    };
    let beat = Selected::Beat { bar: 1, beat: 1 };
    assert!(has(beat, &[0], "Move to voice 2") && !has(beat, &[0], "Move to voice 1"));
    assert!(has(beat, &[1], "Move to voice 1") && !has(beat, &[1], "Move to voice 2"));
    let exchange = "Exchange voices 1 and 2";
    assert!(has(Selected::Bar(1), &[0, 1], exchange) && !has(Selected::Bar(1), &[0], exchange));
    assert!(!has(beat, &[0, 1], exchange), "bars' only");
}

mod window {
    use dioxus::prelude::*;
    use headless_window::Headless;

    use chart::ChartViewAction;

    use crate::state::Entry;
    use crate::window::KeyflowWindow;

    const SIZE: (u32, u32) = (1440, 900);

    thread_local! {
        // The window's state, as the root was told it: what a test reads back.
        static OPENED: std::cell::Cell<Option<crate::state::Keyflow>> = const { std::cell::Cell::new(None) };
    }

    /// The chart's text as the window holds it.
    fn text_of(window: &mut Headless) -> String {
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        window.in_runtime(|| keyflow.chart.peek().text.clone())
    }

    #[component]
    fn Root() -> Element {
        let entry = Entry {
            title: "Steady".into(),
            from: "steady.kf".into(),
            text: super::CHART.into(),
            song: None,
            snippet: false,
            unread: false,
        };
        rsx! { KeyflowWindow { title: "Keyflow", library: vec![entry.clone()], open: Some(entry), ready: move |keyflow| OPENED.with(|opened| opened.set(Some(keyflow))) } }
    }

    fn window() -> Headless {
        let mut window = Headless::new(VirtualDom::new(Root), SIZE, 0.0);
        super::drawn(&mut window, "[data-kind=beat]", 0.0);
        window
    }

    fn click(window: &mut Headless, selector: &str, at: &mut f64) {
        super::drawn(window, selector, *at);
        let spot = window.middle(selector).expect("it is drawn");
        *at += 50.0;
        window.down(spot, *at);
        *at += 30.0;
        window.up(spot, *at);
        *at += 30.0;
        window.settle(*at);
    }

    fn says(window: &Headless, selector: &str, attr: &str) -> Option<String> {
        let tree = window.tree();
        headless_window::find_in(&tree, selector, SIZE).and_then(|found| found.attr(attr).map(str::to_owned))
    }

    #[test]
    fn a_tab_press_goes_to_its_space() {
        let mut window = window();
        let mut at = 0.0;
        assert_eq!(
            says(&window, "[data-keyflow-window]", "data-keyflow-window").as_deref(),
            Some("chart")
        );
        click(&mut window, "[data-tab=Home]", &mut at);
        assert_eq!(
            says(&window, "[data-keyflow-window]", "data-keyflow-window").as_deref(),
            Some("home")
        );
    }

    #[test]
    fn the_text_keeps_the_keyboard_while_its_bars_change() {
        let mut window = window();
        let mut at = 0.0;
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let settle = |window: &mut Headless, at: &mut f64| {
            for _ in 0..4 {
                *at += 50.0;
                window.settle(*at);
            }
        };
        click(&mut window, "[data-kind=beat][data-bar=3]", &mut at);
        settle(&mut window, &mut at);
        let picked = window.in_runtime(|| keyflow.page.peek().selected);
        assert_ne!(picked, notation_view::gesture::Selected::Nothing);
        // In the text now, and typed in: another bar comes to be selected on the page, unpressed.
        window.in_runtime(|| {
            let mut text = keyflow.text_focused;
            text.set(true);
            keyflow.change(|chart| chart.type_text(super::CHART.replace("G C", "G Am")));
        });
        settle(&mut window, &mut at);
        window.in_runtime(|| assert!(keyflow.press("ArrowLeft", false, false, false)));
        settle(&mut window, &mut at);
        window.in_runtime(|| {
            assert_ne!(keyflow.page.peek().selected, picked, "the page selected something else");
            assert!(*keyflow.text_focused.peek(), "the keyboard is the text's");
            assert!(!keyflow.key_down("End", true, false, false), "Ctrl+End is the text's");
        });
        // The page pressed: its own again.
        click(&mut window, "[data-kind=beat][data-bar=1]", &mut at);
        settle(&mut window, &mut at);
        window.in_runtime(|| assert!(!*keyflow.text_focused.peek(), "the page's again"));
    }

    #[test]
    fn a_toolbar_press_lights_its_mode() {
        let mut window = window();
        let mut at = 0.0;
        click(&mut window, "[data-tool=way]", &mut at);
        assert_eq!(says(&window, "[data-tool=way]", "data-lit").as_deref(), Some("true"));
    }

    #[test]
    fn duration_mode_is_played_from_the_keyboard_its_keys_on_screen_for_the_mouse() {
        const PAD: &str = "[data-touch-key=degree-1]";
        let quiet = |window: &mut Headless, at: &mut f64| {
            *at += 500.0;
            window.settle_until_quiet(*at, std::time::Duration::from_millis(150), std::time::Duration::from_secs(10));
        };
        let shift = notation_view::keys::Held {
            shift: true,
            ..Default::default()
        };
        let mut window = window();
        let mut at = 0.0;
        quiet(&mut window, &mut at);
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        assert!(window.find(PAD).is_none());
        window.in_runtime(|| assert!(!keyflow.length_key("Digit6", shift), "outside the mode it's another key"));
        click(&mut window, "[data-kind=beat][data-bar=2]", &mut at);
        window.in_runtime(|| assert!(keyflow.press("M", false, false, true)));
        quiet(&mut window, &mut at);
        assert!(window.find(PAD).is_some(), "its keys, for a mouse too");
        assert!(
            window.find("[data-touch-key=pane-Select]").is_none(),
            "the other ways are the toolbar's"
        );
        assert_eq!(says(&window, "[data-tool=way]", "data-lit").as_deref(), Some("true"));
        assert_eq!(says(&window, "[data-tool=way]", "data-now").as_deref(), Some("Write"));
        window.in_runtime(|| assert!(keyflow.length_key("Digit6", shift)));
        window.in_runtime(|| assert!(keyflow.press("1", false, false, false)));
        quiet(&mut window, &mut at);
        window.in_runtime(|| {
            let page = keyflow.page.peek();
            assert_eq!(page.input.duration.value, keyflow_lang::edit::Value::Half);
            assert!(page.hand.is_some(), "a note written, and in hand");
        });
        window.in_runtime(|| assert!(keyflow.press("M", false, false, true)));
        quiet(&mut window, &mut at);
        assert!(window.find(PAD).is_none(), "and out again");
    }

    #[test]
    fn the_status_line_gives_way_to_what_the_page_says_next() {
        use notation_view::{PageState, gesture::Selected};
        let still = PageState::default();
        let on_a_bar = PageState {
            selected: Selected::Bar(1),
            ..PageState::default()
        };
        let hovering = PageState {
            hovered: Selected::Bar(1),
            ..PageState::default()
        };
        let mut entering = PageState::default();
        entering.input.mode = keyflow_lang::edit::Mode::NoteName;
        assert!(crate::state::speaks(&still, &on_a_bar));
        assert!(crate::state::speaks(&still, &entering));
        assert!(!crate::state::speaks(&still, &hovering), "the pointer passing over says nothing");
        assert!(!crate::state::speaks(&on_a_bar, &still), "nor letting go of what was selected");
    }

    #[test]
    fn words_are_typed_along_the_beats_and_one_pressed_on_the_page_goes_alone() {
        let quiet = |window: &mut Headless, at: &mut f64| {
            *at += 500.0;
            window.settle_until_quiet(*at, std::time::Duration::from_millis(150), std::time::Duration::from_secs(10));
        };
        let mut window = window();
        let mut at = 0.0;
        quiet(&mut window, &mut at);
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let text = |window: &mut Headless| window.in_runtime(|| keyflow.chart.peek().text.clone());
        click(&mut window, "[data-kind=beat][data-bar=2]", &mut at);
        window.in_runtime(|| assert!(keyflow.press("l", true, false, false)));
        quiet(&mut window, &mut at);
        for key in ["H", "o", "-", "l", "y", "Enter"] {
            window.in_runtime(|| assert!(keyflow.press(key, false, false, false)));
            at += 20.0;
            window.settle(at);
        }
        assert!(
            text(&mut window).contains("[lyrics lrc]\n@2 Ho- @2:2 ly\n"),
            "{}",
            text(&mut window)
        );
        quiet(&mut window, &mut at);
        // The row's box is its words': the second ends it.
        let row = window.find("[data-kind=lyrics]").expect("the words are drawn");
        let second = (row.0 + row.2 - 4.0, row.1 + row.3 / 2.0);
        window.down(second, at + 10.0);
        window.up(second, at + 40.0);
        quiet(&mut window, &mut at);
        assert!(
            window.find("[data-mark=selected-word]").is_some(),
            "the word is selected: {row:?} {second:?}"
        );
        window.in_runtime(|| assert!(keyflow.press("Delete", false, false, false)));
        quiet(&mut window, &mut at);
        assert!(text(&mut window).contains("[lyrics lrc]\n@2 Ho-\n"), "{}", text(&mut window));
    }

    #[test]
    fn note_input_shows_the_note_under_the_pointer_and_a_click_enters_it() {
        const SHADOW: &str = "[data-overlay=notation-shadow]";
        let quiet = |window: &mut Headless, at: &mut f64| {
            *at += 500.0;
            window.settle_until_quiet(*at, std::time::Duration::from_millis(150), std::time::Duration::from_secs(10));
        };
        let mut window = window();
        let mut at = 0.0;
        quiet(&mut window, &mut at);
        let (x, y, _, h) = window.find("[data-kind=beat][data-bar=2][data-beat=1]").expect("bar 2 is drawn");
        let top_line = (x + 3.0, y);
        window.move_to(top_line, false, at + 10.0);
        window.settle(at + 20.0);
        assert!(!window.find(SHADOW).is_some(), "nothing to enter in Normal mode");
        click(&mut window, "[data-tool=way]", &mut at);
        window.key("y", at + 5.0);
        window.move_to(top_line, false, at + 10.0);
        window.settle(at + 20.0);
        assert!(window.find(SHADOW).is_none(), "chord symbols (Y) come from the keys");
        at += 20.0;
        window.key("y", at);
        window.settle(at + 10.0);
        window.move_to((x + 4.0, y), false, at + 15.0);
        at += 20.0;
        window.move_to(top_line, false, at + 10.0);
        at += 20.0;
        window.settle(at);
        let line = |window: &Headless| says(window, SHADOW, "data-line");
        assert_eq!(says(&window, SHADOW, "data-bar").as_deref(), Some("2"));
        assert_eq!(
            (says(&window, SHADOW, "data-tick").as_deref(), line(&window).as_deref()),
            (Some("0"), Some("0"))
        );
        // Down the staff by a line, the note with it.
        let second = (x + 3.0, y + h / 4.0);
        window.move_to(second, false, at + 10.0);
        at += 20.0;
        window.settle(at);
        assert_eq!(line(&window).as_deref(), Some("2"));
        let before = text_of(&mut window);
        assert_eq!(before, super::CHART, "looking writes nothing");
        window.down(second, at + 10.0);
        window.up(second, at + 40.0);
        quiet(&mut window, &mut at);
        let after = text_of(&mut window);
        assert_ne!(after, before, "the click entered it");
        assert!(window.find(SHADOW).is_some(), "and the next is offered");
        // Off the page, nothing is.
        window.move_to((5.0, 5.0), false, at + 10.0);
        window.settle(at + 20.0);
        assert!(!window.find(SHADOW).is_some());
    }

    #[test]
    fn a_palette_chord_goes_on_the_beat_selected() {
        let mut window = window();
        let mut at = 0.0;
        // → takes the first beat, → → on to beat 3.
        for _ in 0..3 {
            at += 50.0;
            window.press("ArrowRight", at);
        }
        click(&mut window, "[data-palette=chord.degree-7]", &mut at);
        let text = text_of(&mut window);
        assert!(
            text.contains("G // F#dim //"),
            "the vii chord on bar 1, beat 3, in slashes as the bar is written:\n{text}"
        );
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let buffer = window.in_runtime(|| keyflow.editor.peek().doc.to_string());
        assert_eq!(buffer, text, "the Text panel's buffer follows an edit made on the chart");
    }

    #[test]
    fn chords_copied_alone_are_pasted_as_chords_in_one_step() {
        use crate::actions::Action;
        use notation_view::gesture::Selected;
        let mut window = window();
        window.settle(50.0);
        let keyflow = state();
        let was = window.in_runtime(|| keyflow.chart.peek().revision);
        window.in_runtime(|| {
            keyflow.select(Selected::Bar(2));
            keyflow.run(Action::CopyChords);
            keyflow.select(Selected::Bar(1));
            keyflow.run(Action::PasteBars);
        });
        window.settle(100.0);
        let pasted = text_of(&mut window);
        assert!(
            !pasted.contains("G C") && pasted.contains("Em"),
            "bar 2's C over bar 1's G:\n{pasted}"
        );
        assert_eq!(window.in_runtime(|| keyflow.chart.peek().revision), was + 1, "one step");
    }

    /// The chords' tools, as their keys do them.
    #[test]
    fn a_chord_a_press_goes_on_a_bar_and_its_tools_change_it_where_it_is() {
        use notation_view::gesture::Selected;
        let mut window = window();
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let mut at = 100.0;
        let mut done = |window: &mut Headless, what: &dyn Fn()| {
            window.in_runtime(what);
            at += 50.0;
            window.settle(at);
        };
        let cursor = |window: &mut Headless| window.in_runtime(|| keyflow.page.peek().input.cursor.bar + 1);
        let chord = |window: &mut Headless, bar: u32| {
            window.in_runtime(|| {
                let page = keyflow.last_page.peek();
                page.bar(bar).and_then(|bar| notation_view::touch::chord_on(bar, 1))
            })
        };
        let early = |window: &mut Headless| window.in_runtime(|| crate::chord_pad::pushed_at(&keyflow.last_page.peek(), (3, 1)).is_some());
        done(&mut window, &|| {
            keyflow.select(Selected::Beat { bar: 2, beat: 1 });
            keyflow.edit_by_touch();
        });
        // The chart is in G; a chord is a bar.
        done(&mut window, &|| keyflow.press_degree(2, 0));
        assert_eq!((cursor(&mut window), chord(&mut window, 2).as_deref()), (3, Some("Am")));
        done(&mut window, &|| keyflow.press_degree(5, 0));
        assert_eq!((cursor(&mut window), chord(&mut window, 3).as_deref()), (4, Some("D")));
        done(&mut window, &|| keyflow.push_chord());
        assert!(early(&mut window));
        done(&mut window, &|| keyflow.press_bass());
        done(&mut window, &|| keyflow.press_degree(7, 0));
        assert_eq!(chord(&mut window, 3).as_deref(), Some("D/F#"));
        assert_eq!(cursor(&mut window), 4, "the next goes where it went");
        done(&mut window, &|| assert!(keyflow.sign_bass(true), "off again: F"));
        assert_eq!(chord(&mut window, 3).as_deref(), Some("D/F"));
        done(&mut window, &|| keyflow.press_bass());
        assert_eq!(chord(&mut window, 3).as_deref(), Some("D"));
        assert!(early(&mut window), "it kept its push");
        done(&mut window, &|| keyflow.push_chord());
        assert!(!early(&mut window));
        // A section after this one, and the next chord in it.
        let bars = window.in_runtime(|| keyflow.last_page.peek().bars().count());
        done(&mut window, &|| keyflow.put_section(crate::actions::SectionKind::Chorus));
        let more = window.in_runtime(|| keyflow.last_page.peek().bars().count());
        assert!(more > bars);
        assert!(
            window.in_runtime(|| keyflow.chord_at()).is_some_and(|(bar, _)| bar > 2),
            "in the new one"
        );
    }

    #[test]
    fn erasing_among_the_marks_takes_marks_and_never_the_music() {
        use crate::actions::{Action, Mark};
        use notation_view::gesture::Selected;
        let mut window = window();
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let text = |window: &mut Headless| window.in_runtime(|| keyflow.chart.peek().text.clone());
        let plain = text(&mut window);
        let were = window.in_runtime(|| keyflow.last_page.peek().bars().map(|bar| bar.slots.clone()).collect::<Vec<_>>());
        window.in_runtime(|| {
            keyflow.select(Selected::Beat { bar: 2, beat: 1 });
            keyflow.run(Action::Mark(Mark::Dynamic(4)));
            keyflow.run(Action::Mark(Mark::RepeatStart));
        });
        window.settle(100.0);
        assert_ne!(text(&mut window), plain);
        // Once a mark, then on and on, as the key held does.
        for press in 1..=5 {
            window.in_runtime(|| keyflow.take_mark());
            window.settle(100.0 + f64::from(press) * 50.0);
        }
        let left = text(&mut window);
        assert!(chart_editing::bar_marks(&left, 2).is_empty(), "both marks off: {left}");
        let bars = window.in_runtime(|| keyflow.last_page.peek().bars().map(|bar| bar.slots.clone()).collect::<Vec<_>>());
        assert_eq!(bars, were, "every chord and its bar there: {left}");
    }

    #[test]
    fn a_pickup_is_added_changed_and_taken_out_from_the_page() {
        use crate::actions::Action;
        let mut window = window();
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let text = |window: &mut Headless| window.in_runtime(|| keyflow.chart.peek().text.clone());
        let plain = text(&mut window);
        for (id, written) in [("pickup.1-4", "!T1/4 pickup"), ("pickup.2-4", "!T2/4 pickup")] {
            window.in_runtime(|| keyflow.run(Action::named(id).expect("an action")));
            let now = text(&mut window);
            assert!(now.contains(written), "{now}");
        }
        window.in_runtime(|| keyflow.run(Action::Pickup(0, 4)));
        assert_eq!(text(&mut window), plain);
    }

    #[test]
    fn a_bar_made_shorter_than_the_beat_selected_has_its_last_beat_selected() {
        use crate::actions::{Action, Mark};
        let mut window = window();
        let mut at = 0.0;
        // → takes the first beat, → → → on to beat 4.
        for _ in 0..4 {
            at += 50.0;
            window.press("ArrowRight", at);
        }
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let selected = |window: &mut Headless| window.in_runtime(|| keyflow.page.peek().selected);
        assert_eq!(selected(&mut window), notation_view::gesture::Selected::Beat { bar: 1, beat: 4 });
        window.in_runtime(|| keyflow.run(Action::Mark(Mark::OneBar(2, 4))));
        assert_eq!(
            selected(&mut window),
            notation_view::gesture::Selected::Beat { bar: 1, beat: 2 },
            "at once"
        );
        for _ in 0..3 {
            at += 50.0;
            window.settle(at);
        }
        assert_eq!(
            selected(&mut window),
            notation_view::gesture::Selected::Beat { bar: 1, beat: 2 },
            "and once the page has said what it has"
        );
    }

    #[test]
    fn a_chord_selected_on_the_chart_selects_its_text() {
        let mut window = window();
        let mut at = 0.0;
        // → takes bar 1's first beat: its chord, `G`.
        for _ in 0..1 {
            at += 50.0;
            window.press("ArrowRight", at);
        }
        at += 50.0;
        window.settle(at);
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let (text, range) = window.in_runtime(|| {
            let buffer = keyflow.editor.peek();
            (buffer.doc.to_string(), buffer.selection.primary())
        });
        assert_eq!(&text[range.from()..range.to()], "G", "the chord's source selected in the text");
    }

    #[test]
    fn the_caret_in_the_text_selects_its_chord_on_the_chart() {
        use chord_chart_view::view::editor_state::Selection;
        let mut window = window();
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let at = super::CHART.find("Em").expect("an Em in the chart");
        // The caret put inside the Em, as a click there would.
        window.in_runtime(|| {
            let mut editor = keyflow.editor;
            editor.write().selection = Selection::caret(at + 1);
        });
        window.settle(100.0);
        window.settle(200.0);
        let selected = window.in_runtime(|| keyflow.page.peek().selected);
        assert_eq!(
            selected,
            notation_view::gesture::Selected::Beat { bar: 3, beat: 1 },
            "the Em is bar 3's"
        );
    }

    #[test]
    fn text_typed_in_the_editor_is_the_chart_and_its_page() {
        let mut window = window();
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let typed = super::CHART.replace("Em", "Em7");
        // Typed in the Text panel: its buffer changed, as a keypress changes it.
        window.in_runtime(|| {
            let mut editor = keyflow.editor;
            let mut buffer = editor.write();
            *buffer = chord_chart_view::view::editor_state::EditorState::new(typed.clone());
        });
        paused(&mut window, 100.0);
        assert_eq!(text_of(&mut window), typed, "the chart is what was typed");
        let symbols = window.in_runtime(|| {
            keyflow
                .last_page
                .peek()
                .bars()
                .flat_map(|bar| {
                    bar.slots.iter().filter_map(|slot| match &slot.kind {
                        chart::SlotKind::Chord { symbol, .. } => Some(symbol.clone()),
                        _ => None,
                    })
                })
                .collect::<Vec<_>>()
        });
        assert!(symbols.contains(&"Em7".to_string()), "and the page engraved from it: {symbols:?}");
    }

    /// The text the Text panel's buffer holds.
    fn buffer_of(window: &mut Headless) -> String {
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        window.in_runtime(|| keyflow.editor.peek().doc.to_string())
    }

    fn other_chart() -> Entry {
        Entry {
            title: "Other".into(),
            from: "other.kf".into(),
            text: "Other - Keyflow\n#D 140bpm 3/4\n\nCH 4\nD A Bm G\n".into(),
            song: None,
            snippet: false,
            unread: false,
        }
    }

    #[test]
    fn a_chart_opened_over_another_brings_its_own_text() {
        let mut window = window();
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let other = other_chart();
        window.in_runtime(|| keyflow.open(&other));
        for n in 1..6 {
            window.settle(f64::from(n) * 100.0);
        }
        assert_eq!(text_of(&mut window), other.text, "the chart is the one opened");
        assert_eq!(buffer_of(&mut window), other.text, "and so is the text beside it");
        assert_eq!(drawn_text(&window).trim_end(), other.text.trim_end(), "as it's drawn");
    }

    fn settled(window: &mut Headless, at: &mut f64) {
        *at += 100.0;
        window.settle(*at);
    }

    fn state() -> crate::state::Keyflow {
        OPENED.with(std::cell::Cell::get).expect("the window told its state")
    }

    /// The tabs' titles, the one shown in brackets.
    fn tabs(window: &mut Headless) -> Vec<String> {
        window.in_runtime(|| {
            state()
                .open_tabs()
                .into_iter()
                .map(|tab| if tab.current { format!("[{}]", tab.title) } else { tab.title })
                .collect()
        })
    }

    #[test]
    fn each_chart_opened_has_its_own_tab_and_comes_back_as_it_was_left() {
        let mut window = window();
        let mut at = 0.0;
        settled(&mut window, &mut at);
        let first = window.in_runtime(|| state().open_tabs()[0].clone());
        // Typed and at once another opened: the typing is the first's.
        window.in_runtime(|| {
            let mut editor = state().editor;
            let end = editor.peek().doc.len();
            editor.write().selection = chord_chart_view::view::editor_state::Selection::caret(end);
            key_in_buffer(state(), "Am\n");
            state().type_in(state().editor.peek().doc.to_string());
            state().open(&other_chart());
        });
        settled(&mut window, &mut at);
        assert_eq!(tabs(&mut window), [first.title.clone(), "[Other]".to_owned()]);
        assert_eq!(text_of(&mut window), other_chart().text);
        window.in_runtime(|| state().show_tab(first.id));
        settled(&mut window, &mut at);
        assert!(text_of(&mut window).ends_with("Am\n"), "{}", text_of(&mut window));
        assert_eq!(buffer_of(&mut window), text_of(&mut window));
        assert_eq!(drawn_text(&window).trim_end(), text_of(&mut window).trim_end(), "as it's drawn");
    }

    #[test]
    fn a_chart_open_already_is_shown_not_opened_twice() {
        let mut window = window();
        let mut at = 0.0;
        window.in_runtime(|| {
            state().open(&other_chart());
            state().step_tab(1);
            state().open(&other_chart());
        });
        settled(&mut window, &mut at);
        let shown = tabs(&mut window);
        assert_eq!((shown.len(), shown[1].as_str()), (2, "[Other]"));
    }

    #[test]
    fn a_tabs_cross_closes_it_and_the_last_one_leaves_home() {
        let mut window = window();
        let mut at = 0.0;
        window.in_runtime(|| state().open(&other_chart()));
        settled(&mut window, &mut at);
        click(&mut window, "[data-tab-close=Other]", &mut at);
        assert_eq!(tabs(&mut window).len(), 1);
        assert_eq!(
            says(&window, "[data-keyflow-window]", "data-keyflow-window").as_deref(),
            Some("chart"),
            "the one beside it is shown"
        );
        assert_eq!(text_of(&mut window), super::CHART);
        click(&mut window, "[data-tab-close]", &mut at);
        assert!(tabs(&mut window).is_empty());
        assert_eq!(
            says(&window, "[data-keyflow-window]", "data-keyflow-window").as_deref(),
            Some("home")
        );
    }

    #[test]
    fn a_tab_not_shown_is_closed_without_showing_it() {
        let mut window = window();
        let mut at = 0.0;
        window.in_runtime(|| {
            let first = state().open_tabs()[0].id;
            state().open(&other_chart());
            state().close_tab(first);
        });
        settled(&mut window, &mut at);
        assert_eq!(tabs(&mut window), ["[Other]"]);
        assert_eq!(text_of(&mut window), other_chart().text);
    }

    #[test]
    fn a_chart_closed_and_opened_again_has_its_edits() {
        let mut window = window();
        let mut at = 0.0;
        window.in_runtime(|| {
            let library = state().library;
            let mut library = library;
            library.write().push(other_chart());
            state().open(&other_chart());
            state().set_key("E".to_owned());
        });
        settled(&mut window, &mut at);
        let edited = text_of(&mut window);
        assert_ne!(edited, other_chart().text);
        window.in_runtime(|| {
            state().run(crate::actions::Action::CloseTab);
            let again = state()
                .library
                .peek()
                .iter()
                .find(|entry| entry.from == "other.kf")
                .cloned()
                .expect("listed");
            state().open(&again);
        });
        settled(&mut window, &mut at);
        assert_eq!(text_of(&mut window), edited);
    }

    /// The text pressed, and a letter typed there.
    fn typing_in_the_text(window: &mut Headless, at: &mut f64) {
        let before = buffer_of(window);
        type_at_end(window, "x", at);
        assert_eq!(buffer_of(window), format!("{before}x"), "the text has the keyboard");
    }

    /// `N` pressed: note input on the page, nothing in the text.
    fn n_is_the_pages(window: &mut Headless, at: &mut f64) {
        let before = buffer_of(window);
        *at += 50.0;
        window.key("n", *at);
        settled(window, at);
        assert_eq!(buffer_of(window), before, "nothing typed in the text");
        let mode = window.in_runtime(|| state().page.peek().input.mode);
        assert_ne!(mode, notation_view::PageState::default().input.mode, "the page took it");
    }

    #[test]
    fn a_palette_searched_puts_what_it_found_and_gives_the_page_the_keyboard() {
        let mut window = window();
        let mut at = 0.0;
        settled(&mut window, &mut at);
        click(&mut window, "[data-kind=beat][data-bar=2][data-beat=1]", &mut at);
        click(&mut window, "[data-palette-search]", &mut at);
        for key in "marcato".chars() {
            at += 50.0;
            window.key(&key.to_string(), at);
        }
        at += 50.0;
        window.key("Enter", at);
        settled(&mut window, &mut at);
        assert!(text_of(&mut window).contains("\\marcato"), "{}", text_of(&mut window));
        n_is_the_pages(&mut window, &mut at);
    }

    /// What was struck on a piano that is only told.
    #[derive(Default)]
    struct Told {
        struck: std::cell::RefCell<Vec<Vec<u8>>>,
        playing: std::cell::Cell<bool>,
        moved: std::cell::Cell<u32>,
        from: std::cell::Cell<f64>,
    }

    impl crate::playback::Playback for Told {
        fn follow(&self, _: &crate::playback::Heard) {}
        fn play(&self, from: f64) {
            self.from.set(from);
            self.playing.set(true);
            self.moved.set(self.moved.get() + 1);
        }
        fn stop(&self) {
            self.playing.set(false);
        }
        fn position(&self) -> Option<f64> {
            self.playing.get().then_some(1.0)
        }
        fn silent(&self) -> Option<String> {
            None
        }
        fn level(&self, _: f32) {}
        fn strike(&self, pitches: &[u8]) {
            self.struck.borrow_mut().push(pitches.to_vec());
        }
    }

    #[test]
    fn what_is_pressed_and_written_is_heard_unless_it_plays_or_is_off() {
        let mut window = window();
        let told = std::rc::Rc::new(Told::default());
        let player = crate::playback::Player(told.clone());
        let entry = Entry {
            text: "Heard - Keyflow\n#C 92bpm 4/4\n\nVS 2\n<< C ; m{ C:44 D:44 E:44 F:44 } >>\nF // G/B //\n".into(),
            ..other_chart()
        };
        window.in_runtime(|| {
            let mut slot = state().player;
            slot.set(Some(player));
            state().open(&entry);
        });
        let mut at = 0.0;
        // The page is engraved on a thread of its own.
        let quiet = |window: &mut Headless, at: &mut f64| {
            *at += 500.0;
            window.settle_until_quiet(*at, std::time::Duration::from_millis(150), std::time::Duration::from_secs(10));
        };
        quiet(&mut window, &mut at);
        let struck = || std::mem::take(&mut *told.struck.borrow_mut());
        assert!(struck().is_empty(), "a chart opened is silent");

        click(&mut window, "[data-kind=note][data-bar=1]", &mut at);
        assert_eq!(struck(), [[60]], "the notehead pressed");
        at += 50.0;
        window.key("ArrowUp", at);
        quiet(&mut window, &mut at);
        assert_eq!(struck(), [[61]], "moved: {}", text_of(&mut window));

        // As playback voices it: what the chart's item has at that bar.
        let voiced = {
            let chart = crate::chart::OpenChart::new("Heard", text_of(&mut window));
            let song = crate::playback::heard(&chart).expect("heard").song;
            let written = chart_editing::chart_item(&song).and_then(midi_item::MidiItem::of).expect("MIDI");
            let notes = chart_playback::voiced(&written, chart_playback::Plays::All).notes;
            let bar = 4 * midi_item::TICKS_PER_QUARTER;
            let at_bar_two = notes
                .values()
                .filter(|note| note.start == bar && note.channel < chart_midi::MELODY_CHANNEL);
            at_bar_two.map(|note| note.pitch).collect::<Vec<u8>>()
        };
        click(&mut window, "[data-kind=chord][data-bar=2][data-beat=1]", &mut at);
        assert_eq!(struck(), [voiced], "the chord symbol pressed");

        window.in_runtime(|| {
            state()
                .keys()
                .run(ChartViewAction::StepQuality { up: true })
                .expect("a chart is shown")
        });
        quiet(&mut window, &mut at);
        let stepped = struck();
        assert!(matches!(&stepped[..], [chord] if chord[0] % 12 == 5), "F stepped: {stepped:?}");

        window.in_runtime(|| state().run(crate::actions::Action::Degree(5)));
        quiet(&mut window, &mut at);
        let written = struck();
        assert!(matches!(&written[..], [chord] if chord[0] % 12 == 7), "G written: {written:?}");
        assert_eq!(told.moved.get(), 0, "the playhead was never moved");

        window.in_runtime(|| state().run(crate::actions::Action::HearNotes));
        click(&mut window, "[data-kind=note][data-bar=1]", &mut at);
        assert!(struck().is_empty(), "off");
        window.in_runtime(|| state().run(crate::actions::Action::HearNotes));
        window.in_runtime(|| state().run(crate::actions::Action::Play));
        click(&mut window, "[data-kind=note][data-bar=1]", &mut at);
        assert!(struck().is_empty(), "nor while it plays");
        window.in_runtime(|| state().run(crate::actions::Action::Stop));
        click(&mut window, "[data-kind=note][data-bar=1]", &mut at);
        assert_eq!(struck(), [[61]], "stopped: heard again");

        for (resume, from) in [(2.0, 2.0), (1_000.0, 0.0)] {
            window.in_runtime(|| {
                let mut at = state().resume;
                at.set(resume);
                let mut page = state().page;
                page.write().selected = notation_view::gesture::Selected::Nothing;
                state().run(crate::actions::Action::Play);
                state().run(crate::actions::Action::Stop);
            });
            assert_eq!(told.from.get(), from, "on from where it stopped, from the top where it ended");
        }
    }

    /// The menu opened by its state: `Headless` has no right button to press.
    #[test]
    fn the_right_click_menu_stays_in_the_window_and_gives_the_page_the_keyboard() {
        const MENU: &str = "[data-chart-menu]";
        let mut window = window();
        let mut at = 0.0;
        settled(&mut window, &mut at);
        click(&mut window, "[data-kind=beat][data-bar=2][data-beat=1]", &mut at);
        let selected = window.in_runtime(|| state().page.peek().selected);
        let corner = (f64::from(SIZE.0) - 4.0, f64::from(SIZE.1) - 4.0);
        window.in_runtime(|| crate::menu::open(state(), corner));
        settled(&mut window, &mut at);
        // Opened from outside the window's own events: drawn once it's polled.
        for _ in 0..50 {
            if window.find(MENU).is_some() {
                break;
            }
            settled(&mut window, &mut at);
        }
        let (x, y, w, h) = window.find(MENU).expect("the menu is open");
        assert!(
            x + w <= SIZE.0 as f32 && y + h <= SIZE.1 as f32,
            "whole in the window: {x} {y} {w} {h}"
        );
        at += 50.0;
        window.key("Escape", at);
        settled(&mut window, &mut at);
        assert!(window.find(MENU).is_none(), "Escape closes it");
        assert_eq!(window.in_runtime(|| state().page.peek().selected), selected, "and only that");
        window.in_runtime(|| crate::menu::open(state(), (300.0, 200.0)));
        settled(&mut window, &mut at);
        let bars = |window: &mut Headless| window.in_runtime(|| state().last_page.peek().bars().count());
        let before = bars(&mut window);
        click(&mut window, "[data-menu-row=chart.add-bar]", &mut at);
        settled(&mut window, &mut at);
        assert!(window.find(MENU).is_none(), "a row pressed closes it");
        assert_eq!(bars(&mut window), before + 1, "{}", text_of(&mut window));
        n_is_the_pages(&mut window, &mut at);
    }

    #[test]
    fn the_page_picking_another_bar_never_moves_the_caret_of_who_types() {
        let mut window = window();
        let mut at = 0.0;
        settled(&mut window, &mut at);
        typing_in_the_text(&mut window, &mut at);
        let before = buffer_of(&mut window);
        window.in_runtime(|| {
            let mut page = state().page;
            page.write().selected = notation_view::gesture::Selected::Bar(2);
        });
        settled(&mut window, &mut at);
        at += 50.0;
        window.key("y", at);
        settled(&mut window, &mut at);
        assert_eq!(buffer_of(&mut window), format!("{before}y"), "typed on where it was, over nothing");
    }

    #[test]
    fn a_key_that_moves_the_texts_caret_is_never_the_pages() {
        let mut window = window();
        let mut at = 0.0;
        settled(&mut window, &mut at);
        click(&mut window, "[data-kind=beat][data-bar=2][data-beat=1]", &mut at);
        typing_in_the_text(&mut window, &mut at);
        let typed = buffer_of(&mut window);
        for name in ["Home", "End", "ArrowLeft", "ArrowUp", "Backspace", "Delete"] {
            for (ctrl, alt, shift) in [(true, false, false), (true, false, true), (false, true, false)] {
                let took = window.in_runtime(|| state().key_down(name, ctrl, alt, shift));
                assert!(!took, "{name} is the text's");
            }
        }
        assert_eq!(buffer_of(&mut window), typed);
        // The page's again once it has the keyboard.
        window.in_runtime(|| state().page_takes_keys());
        settled(&mut window, &mut at);
        assert!(window.in_runtime(|| state().key_down("End", true, false, false)));
    }

    #[test]
    fn escape_closes_the_list_of_keys_and_only_that() {
        let mut window = window();
        let mut at = 0.0;
        settled(&mut window, &mut at);
        click(&mut window, "[data-kind=beat][data-bar=2][data-beat=1]", &mut at);
        let selected = window.in_runtime(|| state().page.peek().selected);
        assert_ne!(selected, notation_view::gesture::Selected::Nothing);
        at += 50.0;
        window.key("?", at);
        settled(&mut window, &mut at);
        assert!(window.find("[data-help]").is_some(), "the list of keys is open");
        at += 50.0;
        window.key("Escape", at);
        settled(&mut window, &mut at);
        assert!(window.find("[data-help]").is_none(), "Escape closes it");
        assert_eq!(window.in_runtime(|| state().page.peek().selected), selected, "and only that");
    }

    #[test]
    fn escape_in_the_text_gives_the_page_the_keyboard() {
        let mut window = window();
        let mut at = 0.0;
        settled(&mut window, &mut at);
        typing_in_the_text(&mut window, &mut at);
        at += 50.0;
        window.key("Escape", at);
        settled(&mut window, &mut at);
        n_is_the_pages(&mut window, &mut at);
    }

    #[test]
    fn another_tab_shown_gives_its_page_the_keyboard() {
        let mut window = window();
        let mut at = 0.0;
        window.in_runtime(|| state().open(&other_chart()));
        settled(&mut window, &mut at);
        typing_in_the_text(&mut window, &mut at);
        window.in_runtime(|| state().step_tab(1));
        settled(&mut window, &mut at);
        n_is_the_pages(&mut window, &mut at);
    }

    #[test]
    fn the_shell_leaves_the_close_and_next_tab_keys_to_the_charts() {
        use app_shell::Keymap;
        for key in ["w", "Tab"] {
            for shift in [false, true] {
                let chord = app_shell::KeyChord {
                    key: key.into(),
                    meta: true,
                    shift,
                    ..Default::default()
                };
                assert_eq!(crate::window::ShellKeys.command(&chord), None, "{key}");
            }
        }
    }

    #[test]
    fn every_note_key_the_help_lists_is_one_the_page_reads() {
        use notation_view::keys::{Held, action_for};
        let keys = crate::window::NOTE_KEYS.into_iter().filter(|(keys, _)| !keys.starts_with("Drag"));
        for (keys, does) in keys {
            // `Alt+Shift+↑ / ↓`: the first key of the line, with what's held.
            let first = keys.split(" / ").next().unwrap_or(keys).split(" – ").next().unwrap_or(keys);
            let (held, key) = first.rsplit_once('+').filter(|(_, key)| !key.is_empty()).unwrap_or(("", first));
            let held = Held {
                shift: held.contains("Shift"),
                ctrl: held.contains("Ctrl"),
                alt: held.contains("Alt"),
            };
            let key = match key {
                "↑" => "ArrowUp".to_owned(),
                "←" => "ArrowLeft".to_owned(),
                letter if letter.len() == 1 && !held.shift => letter.to_lowercase(),
                key => key.to_owned(),
            };
            // Duration mode's own are the window's; its lengths are read by
            // the key's place (`length_key`, tested with the mode).
            let windows = super::Action::for_window_key(&key, held.ctrl, held.alt, held.shift).is_some() || keys == "Shift+1 – 7";
            assert!(windows || action_for(&key, held).is_some(), "{keys} ({does}): {key} {held:?}");
        }
    }

    #[test]
    fn a_chart_opened_from_home_brings_its_own_text() {
        let mut window = window();
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let other = other_chart();
        window.in_runtime(|| keyflow.run(super::Action::Space(super::SpaceId::Home)));
        window.settle(100.0);
        window.settle(200.0);
        window.in_runtime(|| keyflow.open(&other));
        for n in 3..8 {
            window.settle(f64::from(n) * 100.0);
        }
        assert_eq!(text_of(&mut window), other.text, "the chart left isn't typed over the one opened");
        assert_eq!(buffer_of(&mut window), other.text, "and the text beside it is its own");
    }

    /// The text drawn in the Text panel's lines.
    fn drawn_text(window: &Headless) -> String {
        let document = window.document();
        let document = document.borrow();
        let lines = document.query_selector_all("[data-panel=text] .cm-line").expect("a selector");
        if lines.is_empty() {
            let panels: Vec<_> = window
                .tree()
                .elements
                .iter()
                .filter_map(|e| e.attr("data-panel").map(str::to_owned))
                .collect();
            panic!(
                "no lines: panels {panels:?}, {} cm-lines anywhere",
                document.query_selector_all(".cm-line").expect("a selector").len()
            );
        }
        lines
            .iter()
            .filter_map(|line| document.get_node(*line))
            .map(|line| line.text_content())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The text clicked, the caret put at its end, and `keys` typed there.
    fn type_at_end(window: &mut Headless, keys: &str, at: &mut f64) {
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        click(window, "[data-panel=text] [data-editor-id]", at);
        window.in_runtime(|| {
            let mut editor = keyflow.editor;
            let end = editor.peek().doc.len();
            editor.write().selection = chord_chart_view::view::editor_state::Selection::caret(end);
        });
        *at += 50.0;
        window.settle(*at);
        for key in keys.chars() {
            *at += 50.0;
            window.key(&key.to_string(), *at);
            window.settle(*at);
        }
    }

    /// The Text panel's lines, each its box.
    fn line_boxes(window: &Headless) -> Vec<(f32, f32, f32, f32)> {
        let document = window.document();
        let document = document.borrow();
        let lines = document.query_selector_all("[data-panel=text] .cm-line").expect("a selector");
        let boxes = lines.iter().filter_map(|line| document.get_node(*line)).map(|line| {
            let (at, size) = (line.absolute_position(0.0, 0.0), line.final_layout().size);
            (at.x, at.y, size.width, size.height)
        });
        boxes.collect()
    }

    /// The text's selection: where it began and where the caret is.
    fn selected_text(window: &mut Headless) -> (usize, usize) {
        window.in_runtime(|| {
            let range = state().editor.peek().selection.primary();
            (range.anchor, range.head)
        })
    }

    #[test]
    fn the_mouse_in_the_text_is_at_the_character_under_it() {
        let mut window = window();
        let mut at = 100.0;
        settled(&mut window, &mut at);
        // A title of one letter over and over: each as wide as the next, in
        // whatever type the window has.
        let title = "nnnnnnnnnn";
        let chart = Entry {
            text: format!("{title}\n#G 92bpm 4/4\n\nVS 4\nG C Em D\n"),
            ..other_chart()
        };
        window.in_runtime(|| state().open(&chart));
        settled(&mut window, &mut at);
        let (x, y, _, height) = line_boxes(&window)[0];
        let right = {
            let document = window.document();
            let document = document.borrow();
            let runs = document
                .query_selector_all("[data-panel=text] .cm-line span[data-tile-pos]")
                .expect("a selector");
            let boxes = runs.iter().filter_map(|run| document.get_client_bounding_rect(*run));
            boxes
                .filter(|run| run.y < f64::from(y + height))
                .map(|run| run.x + run.width)
                .fold(0.0, f64::max)
        };
        let em = (right as f32 - x) / title.len() as f32;
        let spot = |character: usize| (x + em * character as f32, y + height / 2.0);

        window.down(spot(4), at);
        window.up(spot(4), at + 30.0);
        settled(&mut window, &mut at);
        assert_eq!(selected_text(&mut window), (4, 4), "a press");

        at += 700.0;
        window.down(spot(2), at);
        window.move_to(spot(4), true, at + 30.0);
        window.move_to(spot(6), true, at + 60.0);
        window.up(spot(6), at + 90.0);
        window.move_to(spot(8), false, at + 120.0);
        settled(&mut window, &mut at);
        assert_eq!(selected_text(&mut window), (2, 6), "a drag");
        assert!(
            !window.document().borrow().has_text_selection(),
            "the window selects nothing of its own over the editor's"
        );

        window.hold(Modifiers::SHIFT);
        window.down(spot(9), at);
        window.up(spot(9), at + 30.0);
        window.hold(Modifiers::empty());
        settled(&mut window, &mut at);
        assert_eq!(selected_text(&mut window), (2, 9), "Shift and a press");

        at += 700.0;
        // At one time: a press repeated later is moved aside by the runner.
        for _ in 0..2 {
            window.down(spot(3), at);
            window.up(spot(3), at);
        }
        settled(&mut window, &mut at);
        assert_eq!(selected_text(&mut window), (0, title.len()), "a double press");
    }

    #[test]
    fn a_press_past_a_lines_end_puts_the_caret_at_its_end() {
        let mut window = window();
        let mut at = 100.0;
        settled(&mut window, &mut at);
        let line = super::CHART.lines().position(|line| line.starts_with('#')).expect("a header");
        let end: usize = super::CHART.lines().take(line + 1).map(|line| line.len() + 1).sum::<usize>() - 1;
        let lines = line_boxes(&window);
        let (x, y, width, height) = lines[line];
        for right in [4.0, 40.0] {
            at += 700.0;
            let spot = (x + width - right, y + height / 2.0);
            window.down(spot, at);
            window.up(spot, at + 30.0);
            settled(&mut window, &mut at);
            let caret = window.in_runtime(|| state().editor.peek().selection.primary().head);
            assert_eq!(caret, end, "{right} px from the right of {lines:?}");
        }
    }

    #[test]
    fn typing_in_the_first_chart_is_kept() {
        let mut window = window();
        let mut at = 100.0;
        type_at_end(&mut window, "Em D", &mut at);
        let typed = format!("{}Em D", super::CHART);
        assert_eq!(drawn_text(&window).trim_end(), typed, "every key is drawn");
        assert_eq!(buffer_of(&mut window), typed, "every key is in the text");
    }

    #[test]
    fn typing_in_a_chart_opened_over_another_is_kept() {
        let mut window = window();
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let other = other_chart();
        let mut at = 100.0;
        window.in_runtime(|| keyflow.open(&other));
        window.settle(at);
        type_at_end(&mut window, "Em D", &mut at);
        let typed = format!("{}Em D", other.text);
        assert_eq!(buffer_of(&mut window), typed, "every key is in the text");
        paused(&mut window, at + 50.0);
        assert_eq!(text_of(&mut window), typed, "and in the chart");
        assert_eq!(drawn_text(&window).trim_end(), typed, "and is what's drawn");
    }

    /// What one key in the text costs, a frame of it included. Run by hand:
    /// `--run-ignored only --no-capture`.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn what_a_key_in_the_text_costs() {
        for sections in [1_usize, 5, 20] {
            let mut window = window();
            let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
            let verses: String = (0..sections).map(|_| "VS 4\nG C Em D\n\n").collect();
            let entry = Entry {
                text: format!("Steady - Keyflow\n#G 92bpm 4/4\n\n{verses}"),
                ..other_chart()
            };
            window.in_runtime(|| keyflow.open(&entry));
            let mut at = 0.0;
            for _ in 0..20 {
                at += 100.0;
                window.settle(at);
            }
            type_at_end(&mut window, "", &mut at);
            let mut costs = Vec::new();
            for key in "G C Em D G C".chars() {
                at += 16.0;
                let begun = std::time::Instant::now();
                window.key(&key.to_string(), at);
                let handled = begun.elapsed();
                let frame = window.frame_cost(at + 1.0);
                costs.push((
                    handled.as_micros(),
                    frame.work.as_micros(),
                    frame.resolve.as_micros(),
                    frame.scene.as_micros(),
                ));
            }
            let text = buffer_of(&mut window);
            let once = |name: &str, what: &dyn Fn()| {
                let begun = std::time::Instant::now();
                what();
                std::io::Write::write_all(
                    &mut std::io::stderr(),
                    format!("  {name}: {} us\n", begun.elapsed().as_micros()).as_bytes(),
                )
                .expect("said");
            };
            once("places", &|| drop(chart_document_text::places(&text)));
            once("decorations", &|| {
                drop(chord_chart_view::lang::keyflow_decorations(
                    &chord_chart_view::view::editor_state::EditorState::new(text.clone()),
                ))
            });
            once("page", &|| {
                drop(
                    Entry {
                        text: text.clone(),
                        ..other_chart()
                    }
                    .opened()
                    .page(),
                )
            });
            std::io::Write::write_all(
                &mut std::io::stderr(),
                format!("{} bars, (key, work, layout, scene) us: {costs:?}\n", sections * 4).as_bytes(),
            )
            .expect("said");
        }
    }

    /// What a note moved by a key costs, until it's drawn, in charts of a
    /// few lines and of many. Run by hand, as the one above.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn what_a_note_moved_costs() {
        for sections in [1_usize, 5, 20] {
            let mut window = window();
            let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
            let verses: String = (0..sections)
                .map(|_| "VS 4\n<< G ; m{ G:44 A:44 B:44 C:44 } >>\nC Em D\n\n")
                .collect();
            let entry = Entry {
                text: format!("Steady - Keyflow\n#G 92bpm 4/4\n\n{verses}"),
                ..other_chart()
            };
            window.in_runtime(|| keyflow.open(&entry));
            let mut at = 0.0;
            settled(&mut window, &mut at);
            click(&mut window, "[data-kind=note][data-bar=1]", &mut at);
            let mut costs = Vec::new();
            for key in ["ArrowUp", "ArrowUp", "ArrowDown", "ArrowRight", "ArrowLeft", "ArrowUp"] {
                at += 16.0;
                let begun = std::time::Instant::now();
                window.key(key, at);
                let handled = begun.elapsed();
                let frame = window.frame_cost(at + 1.0);
                costs.push((
                    key,
                    handled.as_micros(),
                    frame.work.as_micros(),
                    frame.resolve.as_micros(),
                    frame.scene.as_micros(),
                ));
                settled(&mut window, &mut at);
            }
            let written = text_of(&mut window);
            assert_ne!(written, entry.text, "a note was selected and moved");
            std::io::Write::write_all(
                &mut std::io::stderr(),
                format!("{} bars, (key, handled, work, layout, scene) us: {costs:?}\n", sections * 4).as_bytes(),
            )
            .expect("said");
        }
    }

    #[test]
    fn a_change_settles_once_left_alone_or_once_its_old() {
        use crate::state::{TYPING_LONGEST, TYPING_SETTLE, settled};
        let first = web_time::Instant::now();
        let last = first + TYPING_SETTLE * 3;
        let just_before = std::time::Duration::from_millis(1);
        assert!(
            !settled(first, last, TYPING_SETTLE, last + TYPING_SETTLE - just_before),
            "a pause not yet long enough"
        );
        assert!(settled(first, last, TYPING_SETTLE, last + TYPING_SETTLE));
        let long_run = first + TYPING_LONGEST;
        assert!(
            settled(first, long_run, TYPING_SETTLE, long_run),
            "a run of keys isn't kept from the page for longer"
        );
        let millis = std::time::Duration::from_millis;
        let pauses = [0, 40, 400].map(|drawing| crate::state::typing_pause(millis(drawing)));
        assert_eq!(
            pauses,
            [millis(30), millis(60), TYPING_SETTLE],
            "a quick chart follows every key, a slow one waits for the pause"
        );
    }

    #[test]
    fn the_chart_follows_typing_once_it_pauses() {
        let mut window = window();
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let typed = super::CHART.replacen("Em", "Em7", 1);
        window.in_runtime(|| {
            let mut editor = keyflow.editor;
            *editor.write() = chord_chart_view::view::editor_state::EditorState::new(typed.clone());
            keyflow.type_in(typed.clone());
            assert!(keyflow.unsaved(), "leaving now would lose it");
            // The key costs the editor's work and no more: the chart follows once the typing pauses.
            assert_eq!(keyflow.chart.peek().text, super::CHART, "not yet the chart's");
        });
        paused(&mut window, 100.0);
        assert_eq!(text_of(&mut window), typed, "the chart is what was typed");
    }

    /// The typing paused: long enough for the chart to be what was typed.
    fn paused(window: &mut Headless, at: f64) {
        window.settle_until_quiet(at, crate::state::TYPING_SETTLE * 3, std::time::Duration::from_secs(10));
    }

    /// `with` typed at the buffer's caret as a key is: the buffer changed,
    /// and nothing told yet (what tells the chart runs after the key).
    fn key_in_buffer(keyflow: crate::state::Keyflow, with: &str) {
        use chord_chart_view::view::editor_state::{Changes, Selection, TransactionSpec};
        let at = keyflow.editor.peek().selection.primary().head;
        let spec = TransactionSpec::new()
            .changes(Changes::replace(at..at, with))
            .selection(Selection::caret(at + with.len()));
        let mut editor = keyflow.editor;
        let next = editor.peek().update(spec);
        editor.set(next);
    }

    #[test]
    fn a_key_typed_as_the_chart_catches_up_is_kept_with_the_caret_after_it() {
        use chord_chart_view::view::editor_state::Selection;
        let mut window = window();
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let end = super::CHART.find("Em").expect("an Em");
        window.in_runtime(|| {
            let mut editor = keyflow.editor;
            editor.write().selection = Selection::caret(end);
            key_in_buffer(keyflow, "D ");
        });
        window.settle(100.0);
        // The next key is in the buffer as what came before it is made the chart's.
        window.in_runtime(|| {
            key_in_buffer(keyflow, "C");
            keyflow.type_in(keyflow.editor.peek().doc.to_string());
            keyflow.flush_typed();
            key_in_buffer(keyflow, " ");
        });
        for n in 2..6 {
            window.settle(f64::from(n) * 100.0);
        }
        let typed = super::CHART.replacen("Em", "D C Em", 1);
        assert_eq!(buffer_of(&mut window), typed, "no key lost to the chart's older text");
        let caret = window.in_runtime(|| keyflow.editor.peek().selection.primary().head);
        assert_eq!(caret, end + "D C ".len(), "and the caret is where it was typed to");
        window.in_runtime(|| keyflow.flush_typed());
        assert_eq!(text_of(&mut window), typed);
    }

    #[test]
    fn an_edit_on_the_chart_while_typing_keeps_both() {
        use chord_chart_view::view::editor_state::Selection;
        let mut window = window();
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let at = super::CHART.find("Em").expect("an Em");
        window.in_runtime(|| {
            let mut editor = keyflow.editor;
            editor.write().selection = Selection::caret(at);
            key_in_buffer(keyflow, "D ");
            // Straight after the key, before anything has told the chart of it.
            keyflow.set_header(Some(140.0), None);
            key_in_buffer(keyflow, "C ");
        });
        for n in 1..6 {
            window.settle(f64::from(n) * 100.0);
        }
        window.in_runtime(|| keyflow.flush_typed());
        window.settle(700.0);
        let text = text_of(&mut window);
        assert!(text.contains("140bpm"), "the edit is there:\n{text}");
        assert!(text.contains("D C Em"), "and what was typed:\n{text}");
        assert_eq!(buffer_of(&mut window), text);
    }

    #[test]
    fn a_chart_opened_brings_its_text_at_once_and_a_key_before_it_stays_with_the_first() {
        let mut window = window();
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let other = other_chart();
        window.in_runtime(|| {
            key_in_buffer(keyflow, "x");
            keyflow.open(&other);
            assert_eq!(
                keyflow.editor.peek().doc.to_string(),
                other.text,
                "nothing of the first left to type into"
            );
        });
        window.settle(100.0);
        assert_eq!(text_of(&mut window), other.text);
    }

    #[test]
    fn hovering_one_side_shows_it_on_the_other() {
        let mut window = window();
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        // The page engraved (on a thread of its own) and its anchors published.
        window.settle_until_quiet(100.0, std::time::Duration::from_millis(300), std::time::Duration::from_secs(20));
        // The pointer over a chord on the chart: it's what's hovered.
        let chord = window
            .middle("[data-kind=chord][data-bar=3]")
            .expect("bar 3's chord is on the page");
        window.move_to(chord, false, 150.0);
        window.settle(200.0);
        let hovered = window.in_runtime(|| keyflow.page.peek().hovered);
        assert!(
            matches!(hovered, notation_view::gesture::Selected::Beat { bar: 3, .. }),
            "{hovered:?}"
        );
        // The pointer resting on the text's Em: outlined on the chart.
        let at = super::CHART.find("Em").expect("an Em");
        window.in_runtime(|| {
            let state = chord_chart_view::view::editor_state::EditorState::new(super::CHART.to_string());
            crate::parts::text_hover(&state, at + 1);
        });
        window.settle(300.0);
        window.settle(400.0);
        assert!(
            window.middle("[data-overlay=notation-hint]").is_some(),
            "the hovered chord outlined on the chart"
        );
    }
}

/// Home's Import: files read as charts, kept as songs, said on Home.
mod import {
    use dioxus::prelude::*;
    use headless_window::Headless;

    use crate::import::{Came, Failed, Imports};
    use crate::state::{Entry, Keyflow};
    use crate::supply::Supply;
    use crate::window::KeyflowWindow;

    const SIZE: (u32, u32) = (1440, 900);
    const CHORDPRO: &str = "{title: Lantern Road}\n{key: G}\n\n{start_of_verse}\n[G]Walk the [C]lantern road\n{end_of_verse}\n";

    thread_local! {
        static OPENED: std::cell::Cell<Option<Keyflow>> = const { std::cell::Cell::new(None) };
        static BLOCKED: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    }

    #[component]
    fn Root() -> Element {
        let blocked = BLOCKED.with(|blocked| blocked.borrow().clone());
        let offer = crate::supply::Offer {
            label: "Sign in".into(),
            press: std::rc::Rc::new(|| {}),
        };
        let banner = blocked.is_some().then(|| crate::supply::Banner {
            text: "These are examples".into(),
            offer: Some(offer),
        });
        let supply = Supply {
            home_first: true,
            import_blocked: blocked,
            banner,
            ..Supply::default()
        };
        // A chart in a folder: a chart brought in is kept beside it, as a new one is.
        let beside = Entry {
            title: "Steady".into(),
            from: "/no-such-folder-keyflow/steady.kf".into(),
            text: super::CHART.into(),
            song: None,
            snippet: false,
            unread: false,
        };
        rsx! { KeyflowWindow { title: "Keyflow", library: vec![beside], open: None, supply: Some(supply), ready: move |keyflow| OPENED.with(|opened| opened.set(Some(keyflow))) } }
    }

    fn window(blocked: Option<&str>) -> (Headless, Keyflow) {
        BLOCKED.with(|cell| *cell.borrow_mut() = blocked.map(str::to_owned));
        let mut window = Headless::new(VirtualDom::new(Root), SIZE, 0.0);
        window.settle(10.0);
        (window, OPENED.with(std::cell::Cell::get).expect("the window told its state"))
    }

    fn drawn(window: &Headless, selector: &str) -> bool {
        headless_window::find_in(&window.tree(), selector, SIZE).is_some()
    }

    #[test]
    fn with_no_folder_to_keep_it_beside_a_file_is_refused_and_said() {
        #[component]
        fn Bare() -> Element {
            rsx! { KeyflowWindow { title: "Keyflow", library: Vec::<Entry>::new(), open: None, ready: move |keyflow| OPENED.with(|opened| opened.set(Some(keyflow))) } }
        }
        let mut window = Headless::new(VirtualDom::new(Bare), SIZE, 0.0);
        window.settle(10.0);
        let keyflow = OPENED.with(std::cell::Cell::get).expect("its state");
        let why = window
            .in_runtime(|| keyflow.import_bytes("a.cho", CHORDPRO.as_bytes()))
            .expect_err("nowhere to keep it");
        assert!(why.contains("folder"), "{why}");
    }

    /// What a browser tab keeps: the page is loaded again over it.
    #[derive(Default)]
    struct OneTab(std::cell::RefCell<Option<String>>);

    impl crate::supply::Remembers for OneTab {
        fn get(&self, _: &str) -> Option<String> {
            None
        }
        fn set(&self, _: &str, _: &str) {}
        fn get_here(&self, _: &str) -> Option<String> {
            self.0.borrow().clone()
        }
        fn set_here(&self, _: &str, value: &str) {
            *self.0.borrow_mut() = Some(value.to_owned());
        }
    }

    #[test]
    fn a_page_loaded_again_shows_the_chart_it_showed() {
        thread_local! {
            static TAB: std::rc::Rc<OneTab> = std::rc::Rc::default();
            static HOME_FIRST: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
        }
        #[component]
        fn Loaded() -> Element {
            let library: Vec<Entry> = ["Steady", "Lantern"]
                .map(|title| Entry {
                    title: title.into(),
                    from: format!("{title}.kf"),
                    text: super::CHART.into(),
                    song: None,
                    snippet: false,
                    unread: false,
                })
                .into();
            let supply = Supply {
                home_first: HOME_FIRST.with(std::cell::Cell::get),
                memory: Some(crate::supply::Memory(TAB.with(Clone::clone))),
                ..Supply::default()
            };
            rsx! { KeyflowWindow { title: "Keyflow", library, open: None, supply: Some(supply), size: Some((402.0, 874.0)), ready: move |keyflow| OPENED.with(|opened| opened.set(Some(keyflow))) } }
        }
        let load = || {
            let mut window = Headless::new(VirtualDom::new(Loaded), (402, 874), 0.0);
            window.settle(10.0);
            window.settle(20.0);
            (window, OPENED.with(std::cell::Cell::get).expect("its state"))
        };
        let shown = |window: &mut Headless, keyflow: Keyflow| window.in_runtime(|| (keyflow.space(), keyflow.chart.peek().from.clone()));
        // A window of its own starts on Home.
        let (mut window, keyflow) = load();
        assert_eq!(shown(&mut window, keyflow).0, crate::actions::SpaceId::Home);
        window.in_runtime(|| {
            let lantern = keyflow.library.peek()[1].clone();
            keyflow.open(&lantern);
        });
        window.settle(30.0);
        // Loaded again: the chart, on a phone too.
        let (mut window, mut keyflow) = load();
        assert_eq!(
            shown(&mut window, keyflow),
            (crate::actions::SpaceId::Chart, "Lantern.kf".to_owned())
        );
        // Left for Home, it's Home that comes back.
        window.in_runtime(|| keyflow.go(crate::actions::SpaceId::Home));
        window.settle(30.0);
        let (mut window, keyflow) = load();
        assert_eq!(shown(&mut window, keyflow).0, crate::actions::SpaceId::Home);
        // Where the library's first chart is up from the start: the other, still.
        window.in_runtime(|| {
            let lantern = keyflow.library.peek()[1].clone();
            keyflow.open(&lantern);
        });
        window.settle(30.0);
        HOME_FIRST.with(|first| first.set(false));
        let (mut window, keyflow) = load();
        assert_eq!(
            shown(&mut window, keyflow),
            (crate::actions::SpaceId::Chart, "Lantern.kf".to_owned())
        );
    }

    #[test]
    fn a_long_library_is_searched_and_a_short_one_is_not() {
        #[component]
        fn Many() -> Element {
            let library: Vec<Entry> = (1..=9)
                .map(|n| Entry {
                    title: format!("Song {n}"),
                    from: String::new(),
                    text: super::CHART.into(),
                    song: None,
                    snippet: false,
                    unread: true,
                })
                .collect();
            rsx! { KeyflowWindow { title: "Keyflow", library, open: None, supply: Some(Supply { home_first: true, ..Supply::default() }) } }
        }
        let mut many = Headless::new(VirtualDom::new(Many), SIZE, 0.0);
        many.settle(10.0);
        assert!(drawn(&many, "[data-library-search]"), "nine charts have a search");
        let (one, _) = window(None);
        assert!(!drawn(&one, "[data-library-search]"), "one chart needs none");
    }

    #[test]
    fn the_tabs_plus_opens_an_empty_chart_at_once() {
        use notation_view::gesture::Selected;
        let (mut window, keyflow) = window(None);
        let plus = window.middle("[data-tab-new]").expect("a + after the tabs");
        window.down(plus, 100.0);
        window.up(plus, 130.0);
        window.settle(200.0);
        assert!(!drawn(&window, "[data-name-chart]"), "nothing is asked");
        let (chart, selected, listed) = window.in_runtime(|| {
            (
                keyflow.chart.peek().clone(),
                keyflow.page.peek().selected,
                keyflow.library.peek().len(),
            )
        });
        let page = chart.page().expect("it reads");
        assert_eq!((page.bars().count(), page.meter), (4, (4, 4)));
        assert_eq!(crate::naming::title_in(&chart.text), None);
        assert_eq!(selected, Selected::Beat { bar: 1, beat: 1 }, "ready for its first chord");
        assert_eq!(listed, 1, "and not in the library until something is in it");
        assert_eq!(chart.title, "Untitled");
    }

    #[test]
    fn a_new_chart_is_listed_with_its_first_chord_and_one_left_empty_never_is() {
        let (mut window, keyflow) = window(None);
        let new = || keyflow.run(crate::actions::Action::NewChart);
        let from = || keyflow.chart.peek().from.clone();
        let listed = || keyflow.library.peek().iter().map(|entry| entry.from.clone()).collect::<Vec<_>>();
        let chord = |symbol: &str| {
            let action = chart::ChartAction::SetChord {
                bar: 1,
                beat: 1,
                chord: symbol.into(),
            };
            keyflow.change(|chart| chart.apply(&action).expect("written"));
        };
        window.in_runtime(|| {
            new();
            let first = from();
            assert!(first.ends_with("untitled.kf"), "{first}");
            new();
            assert_eq!(
                (from(), keyflow.open_tabs().len()),
                (first.clone(), 1),
                "an empty one is shown again"
            );
            chord("G");
            assert_eq!(listed().first(), Some(&first), "listed once a chord is in it");
            new();
            let second = from();
            assert!(second.ends_with("untitled-2.kf"), "a name taken gets a number: {second}");
            assert_eq!(keyflow.open_tabs().len(), 2);
            keyflow.close_shown();
            assert_eq!(
                (from(), listed().contains(&second)),
                (first.clone(), false),
                "closed empty, it's gone"
            );
            // Named later: the same chart, in the same tab, and undo goes back to before.
            keyflow.set_header_line(chart::HeaderField::Title, "Lantern Road".into());
            let now = keyflow.chart.peek().clone();
            assert_eq!((now.title.as_str(), now.from.as_str()), ("Lantern Road", first.as_str()));
            assert!(
                now.text.starts_with("Lantern Road\n#C 120bpm 4/4\n") && now.text.contains('G'),
                "{}",
                now.text
            );
            assert_eq!(
                keyflow.library.peek().first().map(|entry| entry.title.clone()),
                Some("Lantern Road".into())
            );
            assert_eq!(keyflow.open_tabs().len(), 1);
        });
        window.settle(50.0);
    }

    #[test]
    fn a_new_charts_title_is_a_placeholder_on_the_screen_and_not_in_what_is_printed() {
        let (mut window, keyflow) = window(None);
        window.in_runtime(|| keyflow.run(crate::actions::Action::NewChart));
        let mut at = 20.0;
        let began = std::time::Instant::now();
        while window.in_runtime(|| keyflow.page.peek().status.is_empty()) || !drawn(&window, "[data-opening=title]") {
            std::thread::sleep(std::time::Duration::from_millis(5));
            at += 10.0;
            window.settle(at);
            assert!(began.elapsed().as_secs() < 10, "the page is drawn");
        }
        assert!(drawn(&window, "[data-untitled]"), "a quiet Untitled where the title goes");
        assert!(drawn(&window, "[data-opening=tempo]") && drawn(&window, "[data-opening=meter]") && drawn(&window, "[data-opening=key]"));
        let text = window.in_runtime(|| keyflow.chart.peek().text.clone());
        assert!(!text.contains("Untitled"), "{text}");
        let title = window.middle("[data-opening=title]").expect("its place");
        window.down(title, at + 100.0);
        window.up(title, at + 130.0);
        window.settle(at + 200.0);
        assert!(drawn(&window, "[data-name-input]"), "pressed, it's Chart setup");
    }

    #[test]
    fn chart_setups_buttons_are_in_view_on_a_phone_held_sideways() {
        // As it is, and with a keyboard up.
        for size in [(844, 390), (844, 220)] {
            BLOCKED.with(|cell| *cell.borrow_mut() = None);
            let mut window = Headless::new(VirtualDom::new(Root), size, 0.0);
            window.settle(10.0);
            let keyflow = OPENED.with(std::cell::Cell::get).expect("its state");
            window.in_runtime(|| {
                keyflow.run(crate::actions::Action::NewChart);
                keyflow.run(crate::actions::Action::ChartSetup);
            });
            window.settle(20.0);
            window.settle(40.0);
            let height = size.1 as f32;
            let make = window.find("[data-name-make]").expect("a button to end it");
            let fields = window.find("[data-name-fields]").expect("its fields");
            assert!(make.1 >= 0.0 && make.1 + make.3 <= height, "{size:?}: {make:?}");
            assert!(
                fields.3 >= 44.0 && fields.1 + fields.3 <= make.1 + 0.5,
                "{size:?}: a field at least, over the buttons: {fields:?} {make:?}"
            );
            let make = window.middle("[data-name-make]").expect("its middle");
            window.down(make, 100.0);
            window.up(make, 130.0);
            window.settle(200.0);
            assert!(window.find("[data-name-input]").is_none(), "{size:?}: pressed, it's gone");
        }
    }

    #[test]
    fn a_phones_new_chart_leaves_nothing_said_at_its_foot() {
        let mut window = Headless::new(VirtualDom::new(Root), (393, 740), 0.0);
        window.settle(10.0);
        let keyflow = OPENED.with(std::cell::Cell::get).expect("its state");
        window.in_runtime(|| keyflow.run(crate::actions::Action::NewChart));
        window.settle(20.0);
        assert_eq!(window.in_runtime(|| keyflow.note.peek().clone()), None);
    }

    #[test]
    fn chart_setup_writes_what_was_changed_in_it_on_the_open_chart() {
        let (mut window, keyflow) = window(None);
        window.in_runtime(|| {
            keyflow.run(crate::actions::Action::NewChart);
            keyflow.set_up_at(notation_view::engraving::Opening::Key);
        });
        window.settle(20.0);
        let mut at = 100.0;
        for choice in ["key-G", "minor", "meter-3-4"] {
            let spot = window
                .middle(&format!("[data-new-choice={choice}]"))
                .unwrap_or_else(|| panic!("{choice} is drawn"));
            window.down(spot, at);
            window.up(spot, at + 30.0);
            window.settle(at + 60.0);
            at += 700.0;
        }
        let make = window.middle("[data-name-make]").expect("Done");
        window.down(make, at);
        window.up(make, at + 30.0);
        window.settle(at + 100.0);
        assert!(!drawn(&window, "[data-name-input]"), "it's done, and the window gone");
        let text = window.in_runtime(|| keyflow.chart.peek().text.clone());
        assert!(!text.contains("Untitled") && text.contains("Gm ") && text.contains("3/4"), "{text}");
    }

    #[test]
    fn a_copy_is_named_kept_beside_and_opened_and_the_first_is_as_it_was() {
        let (mut window, keyflow) = window(None);
        let first = window.in_runtime(|| keyflow.library.peek()[0].clone());
        window.in_runtime(|| keyflow.open(&first));
        window.in_runtime(|| keyflow.run(crate::actions::Action::CopyChart));
        window.settle(20.0);
        assert!(drawn(&window, "[data-name-input]"), "it is asked");
        window.in_runtime(|| keyflow.copy_chart("Steady copy")).expect("copied");
        let (open, library) = window.in_runtime(|| (keyflow.chart.peek().clone(), keyflow.library.peek().clone()));
        assert_eq!((open.title.as_str(), library.len()), ("Steady copy", 2));
        assert!(open.from.ends_with("/steady-copy.kf"), "{}", open.from);
        assert!(open.text.starts_with("Steady copy"), "its own title is the new one: {}", open.text);
        assert_eq!(
            open.text.lines().skip(1).collect::<Vec<_>>(),
            first.text.lines().skip(1).collect::<Vec<_>>(),
            "and the chart is the same"
        );
        assert_eq!(library[1], first, "below the copy, which was made last");
    }

    #[test]
    fn a_copy_signed_out_is_refused_before_a_name_is_asked() {
        let (mut window, keyflow) = window(Some("Sign in to import"));
        window.in_runtime(|| keyflow.run(crate::actions::Action::CopyChart));
        window.settle(20.0);
        assert!(!drawn(&window, "[data-name-input]"));
        assert!(
            window
                .in_runtime(|| keyflow.said.peek().clone())
                .is_some_and(|why| why.contains("sign in"))
        );
    }

    #[test]
    fn home_offers_import_beside_new_chart() {
        let (window, _) = window(None);
        assert!(drawn(&window, "[data-action=\"chart.import\"]"), "Import is on Home");
        assert!(drawn(&window, "[data-import-input]"), "a picker of files");
        assert!(!drawn(&window, "[data-import-report]"), "nothing said before anything is picked");
    }

    #[test]
    fn a_file_that_reads_is_kept_in_the_library_and_one_that_doesnt_changes_nothing() {
        let (mut window, keyflow) = window(None);
        let came = window
            .in_runtime(|| keyflow.import_bytes("lantern-road.cho", CHORDPRO.as_bytes()))
            .expect("it comes in");
        assert_eq!(came.title, "Lantern Road");
        let again = window
            .in_runtime(|| keyflow.import_bytes("lantern-road.cho", CHORDPRO.as_bytes()))
            .expect("and again");
        assert_eq!(again.title, "Lantern Road 2", "a taken name gets a number");
        assert_ne!(came.from, again.from, "never an overwrite");
        let before = window.in_runtime(|| keyflow.library.peek().len());
        let why = window
            .in_runtime(|| keyflow.import_bytes("notes.cho", &[0xFF, 0xFE, 0x00]))
            .expect_err("not a chart");
        assert!(!why.is_empty(), "it says why");
        assert_eq!(
            window.in_runtime(|| keyflow.library.peek().len()),
            before,
            "the library is as it was"
        );
        assert_eq!(before, 3, "Steady, and the two that came in");
    }

    #[test]
    fn a_pasted_sheet_is_kept_and_opened_as_a_file_is() {
        let (mut window, keyflow) = window(None);
        window.in_runtime(|| assert!(keyflow.key_down("v", true, false, false), "Ctrl+V on Home is Paste"));
        window.settle(20.0);
        assert!(drawn(&window, "[data-paste-input]"), "a field to paste in");
        let cancel = window.middle("[data-paste-cancel]").expect("Cancel");
        window.down(cancel, 50.0);
        window.up(cancel, 80.0);
        window.settle(100.0);
        assert!(!drawn(&window, "[data-paste]"), "and it closes");
        window.in_runtime(|| keyflow.paste("Paper Harbor\n\n[Verse]\nG     C\nPaper boats\n"));
        window.settle(120.0);
        assert_eq!(window.in_runtime(|| keyflow.chart.peek().title.clone()), "Paper Harbor");
        window.in_runtime(|| assert_eq!(keyflow.imports.peek().came.len(), 1));
        // Typed there, then the sheet closed by a stray key: still in it when it opens again.
        window.in_runtime(|| {
            keyflow.open_paste();
            let mut draft = keyflow.paste_draft;
            draft.set("G  C".to_owned());
            keyflow.run(crate::actions::Action::Play);
            assert!(!*keyflow.pasting.peek() && *keyflow.paste_draft.peek() == "G  C");
        });
        // What isn't a chart is said, and changes nothing.
        window.in_runtime(|| keyflow.paste("only words"));
        window.in_runtime(|| {
            assert_eq!(keyflow.imports.peek().failed.len(), 1);
            assert_eq!(keyflow.library.peek().len(), 2);
        });
    }

    #[test]
    fn where_nothing_can_be_kept_a_paste_says_why() {
        let (mut window, keyflow) = window(Some("Sign in to import charts"));
        window.in_runtime(|| {
            keyflow.pasted("G  C\nla la");
            assert_eq!(keyflow.imports.peek().said.as_deref(), Some("Sign in to import charts"));
            assert_eq!(keyflow.library.peek().len(), 1);
        });
    }

    #[test]
    fn home_says_how_many_came_in_which_failed_and_what_each_left_out() {
        let (mut window, keyflow) = window(None);
        window.in_runtime(|| {
            let mut imports = keyflow.imports;
            imports.set(Imports {
                came: vec![Came {
                    file: "a.cho".into(),
                    title: "A".into(),
                    from: "a".into(),
                    losses: vec!["Capo: not brought over".into()],
                    notes: vec![],
                }],
                failed: vec![Failed {
                    file: "b.xml".into(),
                    why: "it isn't a MusicXML score".into(),
                }],
                ..Imports::default()
            });
        });
        window.settle(100.0);
        assert!(drawn(&window, "[data-import-report=done]"));
        assert!(drawn(&window, "[data-import-came=A]"));
        assert!(drawn(&window, "[data-import-lost=\"1\"]"), "what was left out is listed");
        assert!(drawn(&window, "[data-import-failed=\"b.xml\"]"), "the file that didn't come in");
    }

    #[test]
    fn where_nothing_can_be_kept_import_says_why_instead_of_picking() {
        let (mut window, _) = window(Some("Sign in to import charts"));
        assert!(!drawn(&window, "[data-import-input]"), "no picker");
        assert!(drawn(&window, "[data-library-banner]"), "the app's own line, offering to sign in");
        let spot = window.middle("[data-action=\"chart.import\"]").expect("Import is drawn");
        window.down(spot, 50.0);
        window.up(spot, 80.0);
        window.settle(120.0);
        assert!(drawn(&window, "[data-import-report=blocked]"), "the explanation is on Home");
        assert!(
            drawn(&window, "[data-action=\"import.offer\"]") && !drawn(&window, "[data-library-banner]"),
            "one Sign in button, not two"
        );
    }

    #[test]
    fn a_new_chart_with_none_to_keep_it_beside_goes_in_the_apps_folder() {
        thread_local!(static KEYFLOW: std::cell::Cell<Option<Keyflow>> = const { std::cell::Cell::new(None) });
        #[component]
        fn Empty() -> Element {
            let supply = Supply {
                folder: Some("/charts".into()),
                ..Supply::default()
            };
            rsx! { KeyflowWindow { title: "Keyflow", library: Vec::new(), open: None, supply: Some(supply), ready: |keyflow| KEYFLOW.with(|cell| cell.set(Some(keyflow))) } }
        }
        let mut window = Headless::new(VirtualDom::new(Empty), SIZE, 0.0);
        window.settle(10.0);
        let keyflow = KEYFLOW.with(std::cell::Cell::get).expect("the window said its state");
        window.in_runtime(|| keyflow.new_chart()).expect("made");
        let from = window.in_runtime(|| keyflow.chart.peek().from.clone());
        assert_eq!(from, "/charts/untitled.kf");
    }

    #[test]
    fn a_chart_with_no_document_says_so_as_it_opens_and_while_its_shown() {
        thread_local!(static WIDTH: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((0, 0)) });
        #[component]
        fn Refused() -> Element {
            let entry = Entry {
                title: "Steady".into(),
                from: "/charts/steady.kf".into(),
                text: super::CHART.into(),
                song: None,
                snippet: false,
                unread: false,
            };
            let opener = use_hook(|| crate::state::Opener(std::rc::Rc::new(|_: &Entry, _| Err("out of memory".to_owned()))));
            let (width, height) = WIDTH.with(std::cell::Cell::get);
            rsx! { KeyflowWindow { title: "Keyflow", library: vec![entry.clone()], open: Some(entry), opener, size: Some((f64::from(width), f64::from(height))), ready: move |keyflow| OPENED.with(|opened| opened.set(Some(keyflow))) } }
        }
        for size in [(402, 874), (1440, 900)] {
            WIDTH.with(|width| width.set(size));
            let mut window = Headless::new(VirtualDom::new(Refused), size, 0.0);
            window.settle(10.0);
            window.settle(20.0);
            let drawn = |window: &Headless| headless_window::find_in(&window.tree(), "[data-document-note]", size).is_some();
            assert!(drawn(&window), "{size:?}: from the start");
            let keyflow = OPENED.with(std::cell::Cell::get).expect("its state");
            for action in [crate::actions::Action::NewChart, crate::actions::Action::Undo] {
                window.in_runtime(|| keyflow.run(action));
                window.settle(30.0);
                window.settle(40.0);
                assert!(drawn(&window), "{size:?}: after {action:?}");
            }
            let said = window.in_runtime(|| keyflow.said.peek().clone()).expect("why it can't be undone");
            assert!(said.contains("out of memory"), "{said}");
        }
    }

    #[test]
    fn a_window_asked_for_a_new_chart_opens_on_it_on_a_phone_too() {
        thread_local!(static WIDTH: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((0, 0)) });
        #[component]
        fn Asked() -> Element {
            let entry = Entry {
                title: "Steady".into(),
                from: "/charts/steady.kf".into(),
                text: super::CHART.into(),
                song: None,
                snippet: false,
                unread: false,
            };
            let supply = Supply {
                home_first: true,
                new_first: true,
                ..Supply::default()
            };
            let (width, height) = WIDTH.with(std::cell::Cell::get);
            rsx! { KeyflowWindow { title: "Keyflow", library: vec![entry], open: None, supply: Some(supply), size: Some((f64::from(width), f64::from(height))), ready: move |keyflow| OPENED.with(|opened| opened.set(Some(keyflow))) } }
        }
        for size in [(402, 874), (1440, 900)] {
            WIDTH.with(|width| width.set(size));
            let mut window = Headless::new(VirtualDom::new(Asked), size, 0.0);
            window.settle(10.0);
            window.settle(20.0);
            let keyflow = OPENED.with(std::cell::Cell::get).expect("its state");
            let shown = window.in_runtime(|| (keyflow.space(), keyflow.chart.peek().from.clone()));
            assert_eq!(
                shown,
                (crate::actions::SpaceId::Chart, "/charts/untitled.kf".to_owned()),
                "{size:?}"
            );
            // Once: Home stays Home, and nothing entered, nothing is listed.
            window.in_runtime(|| {
                let mut keyflow = keyflow;
                keyflow.go(crate::actions::SpaceId::Home);
            });
            window.settle(30.0);
            window.settle(40.0);
            let (space, listed) = window.in_runtime(|| (keyflow.space(), keyflow.library.peek().len()));
            assert_eq!((space, listed), (crate::actions::SpaceId::Home, 1), "{size:?}");
        }
    }

    #[test]
    fn a_chart_opens_with_its_whole_first_line_and_comes_near_when_a_note_is_placed() {
        BLOCKED.with(|cell| *cell.borrow_mut() = None);
        for size in [(375, 667), (393, 852), (430, 932), (852, 393), (820, 1180), (1024, 768)] {
            let mut window = Headless::new(VirtualDom::new(Root), size, 0.0);
            // Started, it goes to Home by itself: only then is a chart asked for.
            for frame in 1..=20 {
                std::thread::sleep(std::time::Duration::from_millis(5));
                window.settle(f64::from(frame));
            }
            let keyflow = OPENED.with(std::cell::Cell::get).expect("its state");
            let phone = window.in_runtime(|| keyflow.phone());
            let mut at = 20.0;
            let mut until = |window: &mut Headless, what: &str, done: &dyn Fn(&mut Headless) -> bool| {
                while !done(window) {
                    // In real time: the page is engraved on a thread of its own.
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    at += 10.0;
                    window.settle(at);
                    assert!(at < 60_000.0, "{size:?}: {what}");
                }
            };
            window.in_runtime(|| keyflow.run(crate::actions::Action::NewChart));
            until(&mut window, "the new chart", &|window| {
                drawn(window, "[data-kind=bar]") && window.in_runtime(|| !keyflow.page.peek().status.is_empty())
            });
            assert!(!near_now(&mut window), "{size:?}: a new chart is as it's read");
            // Note entry too, until a note is put in.
            if phone {
                let notes = |window: &mut Headless| {
                    window.in_runtime(|| {
                        keyflow.touch_pane() == Some(crate::touch_edit::Pane::Write)
                            && keyflow.page.peek().input.by_degree == Some(keyflow_lang::edit::Kind::Notes)
                    })
                };
                window.in_runtime(|| keyflow.choose_kind(keyflow_lang::edit::Kind::Notes));
                until(&mut window, "the notes' keys", &notes);
                assert!(!near_now(&mut window), "{size:?}: nor for the notes' keys alone");
                // Chords stand over the staff: the whole line for them.
                window.in_runtime(|| keyflow.choose_kind(keyflow_lang::edit::Kind::Chords));
                window.in_runtime(|| keyflow.press_degree(1, 0));
                for frame in 1..=20 {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    window.settle(70_000.0 + f64::from(frame));
                    assert!(!near_now(&mut window), "{size:?}: nor for a chord");
                }
                let note = |window: &mut Headless, until: &mut dyn FnMut(&mut Headless, &str, &dyn Fn(&mut Headless) -> bool)| {
                    window.in_runtime(|| {
                        keyflow.edit_by_touch();
                        keyflow.choose_kind(keyflow_lang::edit::Kind::Notes);
                    });
                    until(window, "the notes' keys", &notes);
                    window.in_runtime(|| keyflow.keys().play_key(52, false).expect("a note put"));
                    until(window, "near for a note", &near_now);
                };
                note(&mut window, &mut until);
                window.in_runtime(|| keyflow.touch_done());
                until(&mut window, "the whole line again", &|window| !near_now(window));
                // A note put in one chart, another opens whole.
                note(&mut window, &mut until);
                window.in_runtime(|| keyflow.run(crate::actions::Action::NewChart));
                until(&mut window, "another chart, whole", &|window| !near_now(window));
            }
        }
    }

    /// The chart view: where the song is and the pencil, the progress, the
    /// chart, the transport. The pencil swaps the transport for the palette
    /// and back, and the bars over the chart stay.
    #[test]
    fn a_phone_s_pencil_brings_the_palette_in_the_transport_s_place_and_takes_it_away() {
        BLOCKED.with(|cell| *cell.borrow_mut() = None);
        let mut window = Headless::new(VirtualDom::new(Root), (402, 874), 0.0);
        for frame in 1..=20 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            window.settle(f64::from(frame));
        }
        let keyflow = OPENED.with(std::cell::Cell::get).expect("its state");
        let mut at = 20.0;
        let mut until = |window: &mut Headless, what: &str, done: &dyn Fn(&mut Headless) -> bool| {
            while !done(window) {
                std::thread::sleep(std::time::Duration::from_millis(2));
                at += 10.0;
                window.settle(at);
                assert!(at < 60_000.0, "{what}");
            }
            at
        };
        until(&mut window, "a phone", &|window| window.in_runtime(|| keyflow.phone()));
        window.in_runtime(|| keyflow.run(crate::actions::Action::NewChart));
        until(&mut window, "the new chart", &|window| drawn(window, "[data-kind=bar]"));
        window.in_runtime(|| keyflow.touch_done());
        let (transport, palette) = ("[data-phone=transport-row]", "[data-touch-bar]");
        let reading = |window: &mut Headless| drawn(window, transport) && !drawn(window, palette);
        let pencil = |window: &mut Headless, at: f64| {
            let spot = window
                .middle("[data-phone=chart-top] [data-phone=edit]")
                .expect("the pencil over the chart");
            window.down(spot, at);
            window.up(spot, at + 10.0);
        };
        let now = until(&mut window, "the chart view", &reading);
        assert!(
            drawn(&window, "[data-phone=chart-top] [data-phone=practising]"),
            "where the song is"
        );
        let progress = window.middle("[data-phone=progress]").expect("its progress");
        pencil(&mut window, now);
        until(&mut window, "the palette", &|window| {
            drawn(window, palette) && !drawn(window, transport)
        });
        assert!(drawn(&window, "[data-phone=edit][data-lit=true]"), "the pencil is lit");
        assert_eq!(
            window.middle("[data-phone=progress]"),
            Some(progress),
            "the bars over the chart stay"
        );
        // Played while it's edited: the keys stay under the finger.
        let keys = window.middle(palette).expect("its keys");
        let mut playhead = keyflow.playhead;
        window.in_runtime(|| playhead.set(1.0));
        let frames = std::cell::Cell::new(0);
        let now = until(&mut window, "it plays", &|_| frames.replace(frames.get() + 1) == 10);
        assert_eq!(window.middle(palette), Some(keys), "the keys stay as it plays");
        window.in_runtime(|| playhead.set(-1.0));
        pencil(&mut window, now);
        until(&mut window, "the chart view again", &reading);
        assert!(drawn(&window, "[data-phone=edit][data-lit=false]"));
    }

    /// Whether the page is drawn nearer than it's read.
    fn near_now(window: &mut Headless) -> bool {
        let tree = window.tree();
        let near = tree.elements.iter().find_map(|e| e.attr("data-engraved-near")).expect("a page");
        near.parse::<f64>().expect("a number") > 1.0
    }

    #[test]
    fn a_chord_typed_on_a_phone_that_isnt_one_says_why_until_it_is_typed_on() {
        BLOCKED.with(|cell| *cell.borrow_mut() = None);
        let mut window = Headless::new(VirtualDom::new(Root), (402, 874), 0.0);
        // Started, it goes to Home by itself: only then is a chart asked for.
        for frame in 1..=20 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            window.settle(f64::from(frame));
        }
        let keyflow = OPENED.with(std::cell::Cell::get).expect("its state");
        let mut at = 20.0;
        let mut until = |window: &mut Headless, done: &dyn Fn(&mut Headless) -> bool| {
            while !done(window) {
                // In real time: the page is engraved on a thread of its own.
                std::thread::sleep(std::time::Duration::from_millis(2));
                at += 10.0;
                window.settle(at);
                assert!(at < 60_000.0, "it comes");
            }
        };
        // A phone opens on Home once it is measured.
        until(&mut window, &|window| window.in_runtime(|| keyflow.phone()));
        window.settle_until_quiet(25.0, std::time::Duration::from_millis(20), std::time::Duration::from_secs(10));
        window.in_runtime(|| keyflow.run(crate::actions::Action::NewChart));
        until(&mut window, &|window| {
            window.in_runtime(|| keyflow.touch_pane().is_some() && !keyflow.page.peek().status.is_empty())
        });
        window.in_runtime(|| keyflow.run(crate::actions::Action::TypeChord));
        until(&mut window, &|window| drawn(window, "[data-touch-typing] input"));
        let press = |window: &mut Headless, key: &str| {
            window.in_runtime(|| {
                keyflow.keys().type_key(key, notation_view::keys::Held::default());
            });
        };
        for key in ["C", "D", "m"] {
            press(&mut window, key);
        }
        assert!(!drawn(&window, "[data-phone-said]"), "nothing to say yet");
        press(&mut window, "Enter");
        until(&mut window, &|window| drawn(window, "[data-phone-said]"));
        let said = window.in_runtime(|| keyflow.page.peek().said.clone());
        assert!(said.as_deref().is_some_and(|said| said.contains("isn't a chord")), "{said:?}");
        assert!(drawn(&window, "[data-touch-typing] input"), "and it is still there to mend");
        press(&mut window, "Backspace");
        until(&mut window, &|window| !drawn(window, "[data-phone-said]"));
    }

    #[test]
    fn duration_mode_s_keys_write_by_degree_and_a_chord_takes_its_quality() {
        BLOCKED.with(|cell| *cell.borrow_mut() = None);
        let mut window = Headless::new(VirtualDom::new(Root), (402, 874), 0.0);
        window.settle(10.0);
        let keyflow = OPENED.with(std::cell::Cell::get).expect("its state");
        let mut at = 20.0;
        let mut until = |window: &mut Headless, what: &str, done: &dyn Fn(&mut Headless) -> bool| {
            while !done(window) {
                at += 10.0;
                window.settle_until_quiet(at, std::time::Duration::from_millis(20), std::time::Duration::from_secs(10));
                assert!(at < 1_000.0, "{what}");
            }
        };
        // A phone opens on Home once it is measured.
        until(&mut window, "measured", &|window| window.in_runtime(|| keyflow.phone()));
        window.settle_until_quiet(25.0, std::time::Duration::from_millis(20), std::time::Duration::from_secs(10));
        window.in_runtime(|| keyflow.run(crate::actions::Action::NewChart));
        until(&mut window, "a chart", &|window| {
            window.in_runtime(|| keyflow.touch_pane().is_some() && !keyflow.page.peek().status.is_empty())
        });
        until(&mut window, "a new chart's first keys", &|window| {
            window.in_runtime(|| keyflow.page.peek().input.by_degree == Some(keyflow_lang::edit::Kind::Chords))
        });
        window.in_runtime(|| {
            keyflow.choose_kind(keyflow_lang::edit::Kind::Notes);
        });
        until(&mut window, "the mode", &|window| {
            window.in_runtime(|| keyflow.page.peek().input.by_degree.is_some()) && drawn(window, "[data-touch-key=degree-1]")
        });
        // `up`: how far the finger goes before it's lifted.
        let mut flick = |window: &mut Headless, key: &str, up: f32, hand: &str| {
            let spot = window
                .middle(&format!("[data-touch-key=\"{key}\"]"))
                .unwrap_or_else(|| panic!("{key} is drawn"));
            window.down(spot, 0.0);
            let end = (spot.0, spot.1 - up);
            window.move_to(end, true, 0.0);
            window.up(end, 0.0);
            until(window, &format!("{key}: {hand}"), &|window| {
                window.in_runtime(|| keyflow.page.peek().hand.clone().unwrap_or_default()) == hand
            });
        };
        flick(&mut window, "degree-1", 0.0, "C3");
        flick(&mut window, "degree-3", 0.0, "E3");
        // Let go over the key above: the next octave, and the key's next
        // press is a press again.
        flick(&mut window, "degree-5", 45.0, "G4");
        flick(&mut window, "degree-6", 0.0, "A4");
        flick(&mut window, "degree-5", 0.0, "G4");
        flick(&mut window, "kind-Chords", 0.0, "");
        flick(&mut window, "degree-7", 0.0, "Bdim");
        flick(&mut window, "flat", 0.0, "Bbdim");
        flick(&mut window, "rest", 0.0, "Bbdim");
        flick(&mut window, "qualities", 0.0, "Bbdim");
        flick(&mut window, "quality-maj7", 0.0, "Bbmaj7");
        flick(&mut window, "qualities", 0.0, "Bbmaj7");
        assert!(
            drawn(&window, "[data-touch-key=kind-Rhythms]"),
            "the same key gives the switches back"
        );
    }

    /// The phone's page with a new chart open, `size` big.
    fn a_new_chart(size: (u32, u32)) -> (Headless, crate::state::Keyflow, f64) {
        BLOCKED.with(|cell| *cell.borrow_mut() = None);
        let mut window = Headless::new(VirtualDom::new(Root), size, 0.0);
        window.settle(10.0);
        let keyflow = OPENED.with(std::cell::Cell::get).expect("its state");
        let mut at = 20.0;
        let mut ready = |window: &mut Headless, done: &dyn Fn() -> bool| {
            while !window.in_runtime(done) {
                at += 10.0;
                window.settle_until_quiet(at, std::time::Duration::from_millis(20), std::time::Duration::from_secs(10));
                assert!(at < 1_000.0, "{size:?} opens");
            }
        };
        ready(&mut window, &|| keyflow.phone() || keyflow.sideways());
        window.settle_until_quiet(25.0, std::time::Duration::from_millis(20), std::time::Duration::from_secs(10));
        window.in_runtime(|| keyflow.run(crate::actions::Action::NewChart));
        ready(&mut window, &|| {
            keyflow.touch_pane().is_some() && !keyflow.page.peek().status.is_empty()
        });
        (window, keyflow, at)
    }

    #[test]
    fn a_chord_s_key_held_enters_a_shape_in_one_step_shapes_the_lit_one_and_let_go_outside_does_nothing() {
        use crate::shapes::{ACROSS, Pick, Slide, column, picks, placed};
        use chart::ChordShape;
        let (mut window, keyflow, mut at) = a_new_chart((393, 852));
        let mut done = |window: &mut Headless, what: &dyn Fn()| {
            window.in_runtime(what);
            at += 50.0;
            window.settle_until_quiet(at, std::time::Duration::from_millis(60), std::time::Duration::from_secs(10));
        };
        let hand = |window: &mut Headless| window.in_runtime(|| keyflow.page.peek().hand.clone());
        let text = |window: &mut Headless| window.in_runtime(|| keyflow.chart.peek().text.clone());
        done(&mut window, &|| {
            keyflow.choose_kind(keyflow_lang::edit::Kind::Chords);
        });
        let key = [230, 600, 54, 60];
        let middle = |own: &str, degree: u8, pick: Pick| {
            let (left, top, one) = placed(key, 393.0);
            let n = picks(own, degree, column(key, 393.0))
                .iter()
                .position(|other| *other == pick)
                .expect("it is there");
            (
                left + (n % ACROSS) as f64 * one + one / 2.0,
                top + (n / ACROSS) as f64 * 52.0 + 26.0,
            )
        };
        let empty = text(&mut window);
        // Slid off everything and lifted.
        done(&mut window, &|| {
            for slide in [Slide::Open(key), Slide::To(20.0, 100.0), Slide::Lift(20.0, 100.0)] {
                keyflow.slides(5, slide, false);
            }
        });
        assert_eq!((hand(&mut window), text(&mut window)), (None, empty.clone()));
        assert!(!drawn(&window, "[data-shapes]"));
        // Slid to the seventh and lifted: one step.
        let revision = |window: &mut Headless| window.in_runtime(|| keyflow.chart.peek().revision);
        let was = revision(&mut window);
        let (x, y) = middle("", 5, Pick::Shape(ChordShape::Seventh));
        done(&mut window, &|| {
            for slide in [Slide::Open(key), Slide::To(x, y), Slide::Lift(x, y)] {
                keyflow.slides(5, slide, false);
            }
        });
        assert_eq!(hand(&mut window).as_deref(), Some("G7"));
        let seventh = text(&mut window);
        assert_ne!(seventh, empty);
        assert_eq!(revision(&mut window), was + 1, "one step");
        // Its key lit, held and lifted on: the shapes stay, and one pressed shapes it.
        done(&mut window, &|| keyflow.slides(5, Slide::Open(key), false));
        done(&mut window, &|| keyflow.slides(5, Slide::Lift(250.0, 630.0), false));
        assert!(drawn(&window, "[data-shapes]"), "they stay");
        let spot = window.middle("[data-shape=\"5sus4\"]").expect("the sus4");
        window.down(spot, 0.0);
        window.up(spot, 0.0);
        done(&mut window, &|| ());
        assert_eq!(hand(&mut window).as_deref(), Some("Gsus4"));
        assert_eq!(text(&mut window), seventh.replace("G7", "Gsus4"), "the chord there, not another");
        assert!(!drawn(&window, "[data-shapes]"));
    }

    /// The text's buffer holds `text`, the caret at `caret`: typed.
    fn write_text(keyflow: crate::state::Keyflow, text: &str, caret: usize) {
        use chord_chart_view::view::editor_state::{Changes, Selection, TransactionSpec};
        let mut editor = keyflow.editor;
        let spec = TransactionSpec::new()
            .changes(Changes::replace(0..editor.peek().doc.len(), text))
            .selection(Selection::caret(caret));
        let next = editor.peek().update(spec);
        editor.set(next);
    }

    #[test]
    fn the_way_of_writing_turns_keeps_the_place_and_loses_nothing_typed() {
        use crate::turning::Way;
        let (mut window, keyflow, mut at) = a_new_chart((393, 852));
        let mut done = |window: &mut Headless, what: &dyn Fn()| {
            window.in_runtime(what);
            at += 50.0;
            window.settle_until_quiet(at, std::time::Duration::from_millis(60), std::time::Duration::from_secs(10));
        };
        let now = |window: &mut Headless| window.in_runtime(|| (keyflow.way(), keyflow.page.peek().input.cursor));
        done(&mut window, &|| keyflow.touch_does(chart::ChartViewAction::StepChartBar { by: 1 }));
        let ((way, on), place) = now(&mut window);
        assert_eq!((way, on, place.bar), (Way::Write, true, 1));
        for next in [Way::Text, Way::Write] {
            done(&mut window, &|| keyflow.turn_way());
            assert_eq!(now(&mut window), ((next, true), place), "the cursor stays");
        }
        // From another mode: the way last used.
        done(&mut window, &|| keyflow.choose_pane(crate::touch_edit::Pane::Select));
        assert_eq!(now(&mut window).0, (Way::Write, false));
        done(&mut window, &|| keyflow.turn_way());
        assert_eq!(now(&mut window).0, (Way::Write, true));
        // Text typed is written as the key turns, or stays with why.
        done(&mut window, &|| keyflow.turn_way());
        window.in_runtime(|| {
            let text = keyflow.chart.peek().text.clone() + "\n\nCH 4\nAm7 F G C\n";
            write_text(keyflow, &text, 0);
        });
        done(&mut window, &|| keyflow.turn_way());
        assert_eq!(now(&mut window).0, (Way::Write, true));
        assert!(window.in_runtime(|| keyflow.chart.peek().text.contains("Am7")), "written");
    }

    /// Text mode: four lines of the chart's text over the keyboard, and the
    /// chart in all the rest, without its transport and progress. The pencil
    /// goes back to the chart.
    #[test]
    fn a_phone_s_text_is_four_lines_the_rest_the_chart_at_the_caret_s_section() {
        use crate::turning::Way;
        let (mut window, keyflow, mut at) = a_new_chart((402, 874));
        let mut done = |window: &mut Headless, what: &dyn Fn()| {
            window.in_runtime(what);
            at += 50.0;
            window.settle_until_quiet(at, std::time::Duration::from_millis(60), std::time::Duration::from_secs(10));
        };
        done(&mut window, &|| keyflow.write_in(Way::Text));
        for gone in [
            "[data-touch-bar]",
            "[data-phone=progress]",
            "[data-phone=transport-row]",
            "[data-phone=practising]",
        ] {
            assert!(!drawn(&window, gone), "{gone}");
        }
        assert!(
            drawn(&window, "[data-phone=chart-top] [data-tool=way][data-now=Text]"),
            "the way turns there"
        );
        assert!(drawn(&window, "[data-phone=edit][data-lit=true]"), "the way back is seen");
        let lines = window.find("[data-text-lines]").expect("its lines");
        assert!((f64::from(lines.3) - 96.0).abs() < 0.5, "four of 24: {lines:?}");
        assert!(f64::from(lines.1 + lines.3) > 873.0, "at the window's foot: {lines:?}");
        // The caret in the chorus: it's what the chart has selected.
        let text = "Song - Test\n#C 120bpm 4/4\n\nVS 4\nC F G C\n\nCH 4\nF G C F\n";
        done(&mut window, &|| write_text(keyflow, text, 0));
        done(&mut window, &|| keyflow.flush_typed());
        let chorus = text.find("G C F\n").expect("in the chorus");
        done(&mut window, &|| write_text(keyflow, text, chorus));
        let bar = window.in_runtime(|| keyflow.page.peek().selected.bar());
        assert_eq!(bar, Some(6), "the chorus's second bar");
        // A word half typed doesn't read: the chart stays in the chorus.
        window.in_runtime(|| {
            let at = keyflow.written_at(None);
            assert_eq!(at, Some(notation_view::gesture::Selected::Bar(6)));
            write_text(keyflow, &text.replace("F G C F\n", "F Gzz{ C F\n"), chorus);
            assert_eq!(keyflow.written_at(at), at, "it stays");
            write_text(keyflow, text, chorus);
        });
        // A bar pressed on the chart: the caret after it, nothing selected for the next letter to replace.
        done(&mut window, &|| {
            let mut focused = keyflow.text_focused;
            focused.set(false);
            keyflow.select(notation_view::gesture::Selected::Bar(2));
        });
        let range = window.in_runtime(|| keyflow.editor.peek().selection.primary());
        assert_eq!(
            (range.from(), range.to()),
            (text.find(" G C").expect("bar 2's end"), text.find(" G C").expect("bar 2's end"))
        );
        done(&mut window, &|| keyflow.touch_done());
        assert!(!drawn(&window, "[data-text-entry]") && drawn(&window, "[data-phone=transport-row]"));
        assert!(
            window.in_runtime(|| keyflow.chart.peek().text.contains("CH 4")),
            "what's typed is the chart's"
        );
    }

    /// Letters typed slower than the chart reads them stand together, also
    /// after a press on the chart: the caret doesn't go to what it selects.
    #[test]
    fn a_phone_s_text_is_typed_where_its_caret_is() {
        let (mut window, keyflow, mut at) = a_new_chart((402, 874));
        let mut settle = |window: &mut Headless| {
            at += 1_000.0;
            window.in_runtime(|| keyflow.flush_typed());
            window.settle_until_quiet(at, std::time::Duration::from_millis(60), std::time::Duration::from_secs(10));
            at
        };
        window.in_runtime(|| keyflow.write_in(crate::turning::Way::Text));
        settle(&mut window);
        let text = "Song - Test\n#C 120bpm 4/4\n\nVS 4\nC F G C\n\nCH 4\nF G C F\n";
        window.in_runtime(|| write_text(keyflow, text, 0));
        settle(&mut window);
        window.in_runtime(|| write_text(keyflow, text, text.find("\n#").expect("the title's end")));
        for letter in ["a", "b"] {
            let at = settle(&mut window);
            window.key(letter, at);
        }
        settle(&mut window);
        let typed = window.in_runtime(|| keyflow.editor.peek().doc.to_string());
        assert_eq!(typed, text.replace("Test", "Testab"));
        let bar = window.middle("[data-kind=beat][data-bar=6]").expect("on the page");
        let at = settle(&mut window);
        window.down(bar, at + 10.0);
        window.up(bar, at + 40.0);
        settle(&mut window);
        let at = settle(&mut window);
        assert!(
            window.in_runtime(|| *keyflow.text_focused.peek()),
            "the text has the keyboard again"
        );
        window.key("ArrowRight", at);
        for letter in ["m", "7"] {
            let at = settle(&mut window);
            window.key(letter, at);
        }
        settle(&mut window);
        let typed = window.in_runtime(|| keyflow.editor.peek().doc.to_string());
        assert!(typed.contains("CH 4\nF G m7C F"), "after the bar pressed: {typed}");
        // Its line is one of the four in view.
        let caret = window.in_runtime(|| {
            let buffer = keyflow.editor.peek();
            buffer.doc.to_string()[..buffer.selection.primary().head].matches('\n').count()
        });
        let doc = window.document();
        let scrolled = {
            let doc = doc.borrow();
            let root = doc
                .query_selector("[data-text-lines] .editor-root")
                .ok()
                .flatten()
                .expect("the editor");
            doc.get_node(root).expect("drawn").scroll_offset().y
        };
        let line = caret as f64 * 24.0 - scrolled;
        assert!((0.0..=72.5).contains(&line), "line {caret} is at {line} of 96, {scrolled} scrolled");
        window.by_finger(true);
        // The bar it's in pressed again: the keyboard stays, and what's typed goes on there.
        let had = window.in_runtime(|| keyflow.page.peek().selected.bar()).expect("a bar");
        let bar = window
            .middle(&format!("[data-kind=beat][data-bar=\"{had}\"]"))
            .expect("on the page");
        let at = settle(&mut window);
        window.down(bar, at + 10.0);
        window.up(bar, at + 40.0);
        settle(&mut window);
        assert!(
            window.in_runtime(|| *keyflow.text_focused.peek()),
            "the same bar pressed: still typed in"
        );
        // Undo pressed by a finger: the text keeps the keyboard.
        let undo = window.middle("[data-phone=undo]").expect("over the chart");
        let at = settle(&mut window);
        window.down(undo, at + 10.0);
        window.up(undo, at + 40.0);
        settle(&mut window);
        assert!(window.in_runtime(|| *keyflow.text_focused.peek()), "and still typed in");
        let starts = window.in_runtime(|| keyflow.selected_from()).expect("in a bar");
        assert!(starts > 0.0, "not the first");
        window.in_runtime(|| keyflow.touch_done());
        settle(&mut window);
        assert!(!window.in_runtime(|| *keyflow.text_focused.peek()), "the chart's again");
        let from = window.in_runtime(|| *keyflow.resume.peek());
        assert!(
            (from - starts).abs() < 1e-9,
            "the chart stays at the bar written, and plays from there"
        );
    }

    /// The keys drawn, each with its place: left, top, width, height.
    fn keys_drawn(window: &mut Headless, size: (u32, u32)) -> Vec<(String, (f32, f32, f32, f32))> {
        ["Notes", "Chords", "Rhythms"]
            .map(|kind| format!("kind-{kind}"))
            .into_iter()
            .chain(["names", "way", "pane-Select", "pane-Words", "pane-Marks", "double", "halve"].map(str::to_owned))
            .chain(["Whole", "Half", "Quarter", "Eighth", "16th", "32nd"].map(|name| format!("length-{name}")))
            .chain((1..=7).map(|n| format!("degree-{n}")))
            .chain(["up", "down", "sharp", "flat", "octave"].map(str::to_owned))
            .map(|mark| {
                let at = window.find(&format!("[data-touch-key=\"{mark}\"]"));
                (mark.clone(), at.unwrap_or_else(|| panic!("{mark} is drawn at {size:?}")))
            })
            .collect()
    }

    #[test]
    fn duration_mode_s_keys_stand_edge_to_edge_a_finger_wide_the_degrees_tallest() {
        for size in [(375, 667), (393, 852), (844, 390)] {
            let (mut window, keyflow, at) = a_new_chart(size);
            window.in_runtime(|| keyflow.choose_kind(keyflow_lang::edit::Kind::Notes));
            window.settle_until_quiet(at + 50.0, std::time::Duration::from_millis(100), std::time::Duration::from_secs(10));
            let keys = keys_drawn(&mut window, size);
            for (mark, (_, _, wide, high)) in &keys {
                let least = if mark.starts_with("degree-") { 56.0 } else { 44.0 };
                assert!(*wide >= 43.9 && *high >= least - 0.1, "{size:?} {mark}: {wide} by {high}");
            }
            let degrees: Vec<_> = keys
                .iter()
                .filter(|(mark, _)| mark.starts_with("degree-"))
                .map(|(_, at)| *at)
                .collect();
            assert!(degrees[0].0.abs() < 0.6, "from the very edge: {degrees:?}");
            for pair in degrees.windows(2) {
                assert!((pair[0].0 + pair[0].2 - pair[1].0).abs() < 0.6, "nothing between two: {degrees:?}");
            }
        }
    }

    #[test]
    fn a_window_that_is_told_to_opens_on_home_though_it_has_charts() {
        BLOCKED.with(|cell| *cell.borrow_mut() = None);
        #[component]
        fn WithCharts() -> Element {
            let entry = Entry {
                title: "Steady".into(),
                from: "steady.kf".into(),
                text: super::CHART.into(),
                song: None,
                snippet: false,
                unread: false,
            };
            let supply = Supply {
                home_first: true,
                ..Supply::default()
            };
            rsx! { KeyflowWindow { title: "Keyflow", library: vec![entry], open: None, supply: Some(supply) } }
        }
        let mut window = Headless::new(VirtualDom::new(WithCharts), SIZE, 0.0);
        window.settle(10.0);
        assert!(drawn(&window, "[data-keyflow-window=home]"));
    }
}

/// A song charted as Session charts one: its sections the song's regions.
pub(crate) fn song() -> project::ProjectState {
    let text = "Steady - Keyflow\n#G 92bpm 4/4\n\nVS 4\nG\nC // D //\nEm\nD\n\nCH 2\nC\nD\n";
    let mut next = 100;
    let applied = chart_apply::apply(text, "Steady", &project::ProjectState::default(), &mut || {
        next += 1;
        next
    })
    .expect("the chart lays out");
    project::ProjectState::default().apply_all(&applied.actions).expect("the song")
}

#[test]
fn a_songs_chart_opens_typed_and_an_edit_lands_in_the_song_its_regions_kept() {
    let song = song();
    let regions = |song: &project::ProjectState| song.marks.regions().iter().map(|r| r.id).collect::<Vec<_>>();
    let mut chart = OpenChart::of_song("Steady", song.clone());
    assert!(chart.text.contains("\nVS 4\n"), "{}", chart.text);
    assert_eq!(chart.page().expect("reads").sections.len(), 2);
    chart
        .apply(&ChartAction::SetChord {
            bar: 1,
            beat: 1,
            chord: "Gmaj7".into(),
        })
        .expect("bar 1");
    let edited = chart.song.clone().expect("still the song's");
    assert!(
        chart.text.contains("Gmaj7"),
        "the text written from the typed chart: {}",
        chart.text
    );
    let document = edited.chart.document.clone().expect("typed now");
    assert_eq!(document.chords().next().map(|(_, c)| c.symbol.clone()), Some("Gmaj7".into()));
    assert_eq!(regions(&edited), regions(&song), "the regions are the same regions");
    assert_eq!(chart.tempo(), song.tempo, "its bars on the song's tempo map");
}

#[test]
fn text_typed_for_a_songs_chart_lands_when_it_reads_and_stays_as_typed() {
    let mut chart = OpenChart::of_song("Steady", song());
    let typed = chart.text.replacen("\nEm\n", "\nEm7\n", 1);
    chart.type_text(typed.clone());
    assert_eq!(chart.text, typed, "kept as typed");
    let symbols: Vec<String> = chart
        .song
        .as_ref()
        .and_then(|s| s.chart.document.clone())
        .expect("typed")
        .chords()
        .map(|(_, c)| c.symbol.clone())
        .collect();
    assert!(symbols.contains(&"Em7".to_string()), "{symbols:?}");
    let before = chart.song.clone();
    chart.type_text(format!("{typed}\nCH 2\n(((\n"));
    assert_eq!(chart.song, before, "text that doesn't read leaves the song as it was");
}

#[test]
fn a_session_entry_opens_as_its_songs_chart_saved_where_it_came_from() {
    use crate::state::Entry;
    let entry = Entry {
        title: "Steady".into(),
        from: "/songs/Steady/Steady.session".into(),
        text: String::new(),
        song: Some(Box::new(song())),
        snippet: false,
        unread: false,
    };
    let opened = entry.opened();
    assert_eq!(opened.from, "/songs/Steady/Steady.session");
    assert!(opened.song.is_some(), "the song's chart, not text alone");
}

#[test]
fn the_chart_and_its_text_select_each_other() {
    use crate::link::{range_of, selected_at};
    use notation_view::gesture::Selected;
    let text = "Steady - Keyflow\n#G 92bpm 4/4\n\nVS 2\nG\nC // D //\n\nCH 1\nEm\n";
    let chart = OpenChart::new("Steady", text);
    let page = chart.page().expect("reads");
    let places = chart_document_text::places(text).expect("placed");
    let written = |selected| range_of(&places, &page, selected).map(|(start, end)| &text[start..end]);
    assert_eq!(written(Selected::Beat { bar: 2, beat: 1 }), Some("C"));
    assert_eq!(written(Selected::Beat { bar: 2, beat: 2 }), Some("C"), "beat 2 still sounds the C");
    assert_eq!(written(Selected::Beat { bar: 2, beat: 3 }), Some("D"));
    assert_eq!(written(Selected::Bar(2)), Some("C // D //"));
    assert_eq!(written(Selected::Bars { from: 1, to: 2 }), Some("G\nC // D //"));
    assert_eq!(written(Selected::Section(2)), Some("CH 1"));
    assert_eq!(written(Selected::Nothing), None);
    let at = |needle: &str| text.find(needle).expect("in the text");
    assert_eq!(
        selected_at(&places, &page, at("D //")),
        Selected::Beat { bar: 2, beat: 3 },
        "the caret on the D: its beat"
    );
    assert_eq!(
        selected_at(&places, &page, at("// D") + 1),
        Selected::Bar(2),
        "on the slashes: the bar"
    );
    assert_eq!(selected_at(&places, &page, at("CH 1")), Selected::Section(2));
    assert_eq!(selected_at(&places, &page, 0), Selected::Nothing, "the title is no bar");
    assert_eq!(
        selected_at(&places, &page, at("Em")),
        Selected::Beat { bar: 3, beat: 1 },
        "a chord filling its bar: the chord"
    );
    // Round trip: each chord's beat selects its own text again.
    for place in places
        .iter()
        .filter(|p| matches!(p.what, chart_document_text::Placed::Chord { .. }))
    {
        let selected = selected_at(&places, &page, place.start);
        assert_eq!(range_of(&places, &page, selected), Some((place.start, place.end)), "{selected:?}");
    }
}

#[test]
fn a_bar_typed_into_a_songs_section_moves_the_song_after_it() {
    let song = song();
    let regions = |song: &project::ProjectState| {
        let mut r: Vec<_> = song
            .marks
            .regions()
            .iter()
            .filter(|r| r.lane == Some(1))
            .map(|r| (r.id, r.start, r.end))
            .collect();
        r.sort_by(|a, b| a.1.total_cmp(&b.1));
        r
    };
    let before = regions(&song);
    let mut chart = OpenChart::of_song("Steady", song);
    let typed = chart.text.replacen("\nEm\n", "\nEm\nEm\n", 1).replacen("VS 4", "VS 5", 1);
    chart.type_text(typed);
    let after = regions(chart.song.as_ref().expect("the song"));
    assert_eq!(
        after.iter().map(|r| r.0).collect::<Vec<_>>(),
        before.iter().map(|r| r.0).collect::<Vec<_>>(),
        "the same regions"
    );
    assert!(after[0].2 > before[0].2, "the verse a bar longer");
    assert!(
        (after[1].1 - before[1].1 - (after[0].2 - before[0].2)).abs() < 1e-6,
        "the chorus moved on by that bar"
    );
}

#[test]
fn what_needs_a_look_is_said_short() {
    let note = crate::chart::short_note([
        "crosses the start of CH".to_string(),
        "crosses the start of CH".to_string(),
        "is locked".to_string(),
    ]);
    assert_eq!(note, ["crosses the start of CH (2 items)", "is locked"]);
}

#[test]
fn the_header_line_takes_a_tempo_and_a_meter_as_typed() {
    use crate::chart::with_header;
    let chart = "Song - Band\nbDm 160bpm 4/4\n\nVS 2\nDm\nC\n";
    assert_eq!(
        with_header(chart, Some(96.0), None).as_deref(),
        Some("Song - Band\nbDm 96bpm 4/4\n\nVS 2\nDm\nC\n")
    );
    assert_eq!(
        with_header(chart, None, Some((6, 8))).as_deref(),
        Some("Song - Band\nbDm 160bpm 6/8\n\nVS 2\nDm\nC\n")
    );
    assert_eq!(
        with_header("Song\n\nVS 1\nG\n", Some(120.0), Some((3, 4))).as_deref(),
        Some("Song\n120bpm 3/4\n\nVS 1\nG\n"),
        "a chart with no header line gets one"
    );
    assert_eq!(
        with_header("Song\nTranscribed By Me\n#D 92bpm 4/4\n\nVS 1\nG\n", Some(104.0), None).as_deref(),
        Some("Song\nTranscribed By Me\n#D 104bpm 4/4\n\nVS 1\nG\n"),
        "under a line between it and the title"
    );
    assert_eq!(
        with_header("Song\n#D 92bpm 4/4 treble\n\nVS 1\nG\n", Some(104.0), None).as_deref(),
        Some("Song\n#D 104bpm 4/4 treble\n\nVS 1\nG\n"),
        "a clef on the line stays on it"
    );
    // 6/8 is written in the dotted quarters it is counted in.
    assert_eq!(
        with_header("Song\n#D 92bpm 6/8\n\nVS 1\nG\n", Some(108.0), None).as_deref(),
        Some("Song\n#D 4.=72bpm 6/8\n\nVS 1\nG\n"),
    );
    assert_eq!(
        with_header("Song\n#D 4.=72bpm 6/8\n\nVS 1\nG\n", Some(90.0), Some((4, 4))).as_deref(),
        Some("Song\n#D 90bpm 4/4\n\nVS 1\nG\n"),
    );
    assert_eq!(with_header("", Some(120.0), None), None);
}

mod palette {
    use crate::actions::Action;
    use crate::actions::Mark;
    use crate::palette::{lit, matching, needs_first, needs_selection, place, sections, tooltip};
    use crate::theory::Key;
    use chart::{BarMark, Navigation, Push};
    use keyflow_lang::edit::Value;
    use keyflow_lang::edit::notes::Common;
    use notation_view::PageState;

    #[test]
    fn every_word_in_the_gallery_fits_its_square() {
        for section in sections(Key::read("D"), false, 120, &[]) {
            for cell in &section.cells {
                let crate::palette::Face::Text(words) = &cell.face else { continue };
                let (size, wraps) = crate::palette::lettering(words);
                // Half an em a letter and a little, as the face is set; a thin
                // letter is a good deal less.
                let ems = |word: &str| -> f64 { word.chars().map(|c| if "fijlrt".contains(c) { 0.4 } else { 0.62 }).sum() };
                let longest = if wraps {
                    words.split_whitespace().map(ems).fold(0.0, f64::max)
                } else {
                    ems(words)
                };
                assert!(longest * f64::from(size) <= 38.0, "{words} in {}", section.id);
            }
        }
    }

    #[test]
    fn every_cell_is_an_action_of_the_list() {
        let all = Action::all();
        for section in sections(Key::read("D"), false, 120, &[]) {
            for cell in &section.cells {
                assert!(all.contains(&cell.action), "{} in {}", cell.action.id(), section.id);
            }
        }
    }

    #[test]
    fn the_chords_are_the_keys_and_another_typed() {
        let chords = &sections(Key::read("D"), false, 120, &[])[0];
        let names: Vec<&str> = chords.cells.iter().map(|cell| cell.name.as_str()).collect();
        assert_eq!(names.len(), 8, "seven degrees and one typed: {names:?}");
        assert!(names[0].starts_with('D') && names[2].starts_with("F♯m"), "{names:?}");
        assert_eq!(sections(None, false, 120, &[])[0].cells.len(), 1, "no key: only a chord typed");
    }

    #[test]
    fn a_search_keeps_the_cells_it_finds_and_the_palettes_they_are_in() {
        let found = matching(sections(Key::read("D"), false, 120, &[]), "PUSH");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "rhythm");
        assert_eq!(
            found[0].cells.iter().map(|cell| cell.action).collect::<Vec<_>>(),
            [Push::Eighth, Push::Sixteenth].map(Action::Push)
        );
        assert!(matching(sections(None, false, 120, &[]), "zzz").is_empty());
        assert_eq!(
            matching(sections(None, false, 120, &[]), "  ").len(),
            sections(None, false, 120, &[]).len(),
            "an empty search finds everything"
        );
        assert!(!matching(sections(None, false, 120, &[]), "ctrl+d").is_empty(), "found by its key");
    }

    #[test]
    fn what_writes_at_the_selection_needs_one_and_the_tooltip_says_the_key() {
        assert!(needs_selection(Action::Degree(1)) && needs_selection(Action::SectionAgain));
        assert!(!needs_selection(Action::Dot) && !needs_selection(Action::Accidental(1)));
        let rhythm = &sections(None, false, 120, &[])[1];
        let dot = rhythm.cells.iter().find(|cell| cell.action == Action::Dot).expect("the dot");
        assert_eq!(tooltip(dot), format!("{} (.)", Action::Dot.label()));
        let chord = &sections(Key::read("C"), false, 120, &[])[0].cells[0];
        assert!(
            !tooltip(chord).contains("palette"),
            "a cell with no key names none: {}",
            tooltip(chord)
        );
    }

    #[test]
    fn what_cant_act_on_the_selection_says_what_to_select() {
        use notation_view::gesture::Selected;
        let beat = Selected::Beat { bar: 1, beat: 1 };
        let chord = PageState {
            selected: beat,
            ..PageState::default()
        };
        let note = PageState {
            selected: beat,
            notes: Some(Common::default()),
            ..PageState::default()
        };
        for action in [
            Action::Tie,
            Action::Slur,
            Action::Rest,
            Action::Tenuto,
            Action::NoteMark(chart::NoteMark::Cross),
            Action::Tuplet(3),
            Action::Accidental(1),
        ] {
            assert_eq!(needs_first(action, &chord), Some("select a note first"), "{action:?}");
            assert_eq!(needs_first(action, &note), None, "{action:?}");
        }
        assert!(needs_first(Action::SilentSpace, &note).is_some(), "entered in note input only");
        assert_eq!(needs_first(Action::Articulate(chart::Articulation::Stop), &chord), None);
        assert!(needs_first(Action::Degree(1), &PageState::default()).is_some());
    }

    #[test]
    fn remove_the_bar_says_it_closes_up_when_notes_are_picked() {
        let name = |notes: Option<Common>| {
            let page = PageState {
                selected: notation_view::gesture::Selected::Beat { bar: 1, beat: 1 },
                notes,
                ..PageState::default()
            };
            let mut cells = sections(None, false, 120, &[]).into_iter().flat_map(|section| section.cells);
            let cell = cells.find(|cell| cell.action == Action::RemoveBar).expect("the cell");
            crate::palette::named_for(cell, &page).name
        };
        assert_eq!(name(None), "Remove the bar");
        assert_eq!(name(Some(Common::default())), "Delete and close up");
    }

    #[test]
    fn the_palettes_place_in_note_input_is_the_cursors() {
        let page = chart::ChartPage::default();
        let mut state = PageState {
            selected: notation_view::gesture::Selected::Bar(1),
            ..PageState::default()
        };
        assert_eq!(place(&state, &page), "Bar 1");
        state.input.mode = keyflow_lang::edit::Mode::NoteName;
        state.input.cursor = keyflow_lang::edit::Pos {
            bar: 2,
            tick: chart::TICKS_PER_WHOLE / 2,
        };
        assert_eq!(place(&state, &page), "3.3.00");
    }

    #[test]
    fn every_mark_has_a_cell_and_a_name_of_its_own() {
        let cells: Vec<Action> = sections(None, false, 120, &[])
            .into_iter()
            .flat_map(|section| section.cells)
            .map(|cell| cell.action)
            .collect();
        for mark in Mark::all() {
            assert!(cells.contains(&Action::Mark(mark)), "{} has no cell", mark.id());
            assert!(needs_selection(Action::Mark(mark)), "a mark goes on a bar");
        }
        assert_eq!(Action::Mark(Mark::Sign(Navigation::DalSegnoAlCoda)).id(), "mark.sign.ds-al-coda");
        assert_eq!(Action::named("mark.meter.6-8"), Some(Action::Mark(Mark::Meter(6, 8))));
        let one = Mark::OneBar(2, 4);
        assert_eq!(Action::named("mark.one-bar.2-4"), Some(Action::Mark(one)));
        assert!(
            one.on(&[BarMark::Meter {
                numerator: 2,
                denominator: 4,
                once: true
            }]) && !Mark::Meter(2, 4).on(&[one.bar_mark(0)]),
            "one bar's meter isn't the meter from it on"
        );
        let tempo = sections(None, false, 132, &[])
            .into_iter()
            .find(|section| section.id == "tempo")
            .expect("a tempo palette");
        assert!(
            tempo
                .cells
                .iter()
                .any(|cell| cell.face == crate::palette::Face::Text("♩ = 132".into())),
            "the tempo it writes, shown"
        );
        assert_eq!(
            matching(sections(None, false, 120, &[]), "al coda")
                .iter()
                .map(|s| s.id)
                .collect::<Vec<_>>(),
            ["signs"]
        );
    }

    #[test]
    fn what_the_notes_selected_have_in_common_is_lit() {
        let page = PageState {
            notes: Some(Common {
                value: Some(Value::Quarter),
                accidental: Some(1),
                tied: true,
                ..Common::default()
            }),
            ..PageState::default()
        };
        for on in [Action::Note(Value::Quarter), Action::Accidental(1), Action::Tie] {
            assert!(lit(on, &page, &[]), "{on:?}");
            assert!(!lit(on, &PageState::default(), &[]), "{on:?} with nothing selected");
        }
        for off in [
            Action::Note(Value::Eighth),
            Action::Accidental(-1),
            Action::Dot,
            Action::Rest,
            Action::Tuplet(3),
        ] {
            assert!(!lit(off, &page, &[]), "{off:?}");
        }
    }

    #[test]
    fn a_mark_the_selected_bar_has_is_lit() {
        let input = PageState::default();
        let marks = [
            BarMark::Dynamic {
                level: "mf".into(),
                beat: 1,
            },
            BarMark::Tempo { bpm: 90 },
            BarMark::RepeatEnd { times: 3 },
        ];
        let mf = chart::DYNAMICS.iter().position(|d| *d == "mf").expect("mf") as u8;
        assert!(lit(Action::Mark(Mark::Dynamic(mf)), &input, &marks));
        assert!(!lit(Action::Mark(Mark::Dynamic(mf + 1)), &input, &marks));
        assert!(
            lit(Action::Mark(Mark::Tempo), &input, &marks),
            "any tempo: the cell's own may differ"
        );
        assert!(lit(Action::Mark(Mark::RepeatEnd(3)), &input, &marks) && !lit(Action::Mark(Mark::RepeatEnd(2)), &input, &marks));
        assert!(!lit(Action::Mark(Mark::RepeatStart), &input, &[]));
    }

    #[test]
    fn the_librarys_snippets_are_cells_that_drop_them_in_and_bars_are_kept_from_one() {
        let names = vec!["Turn".to_owned(), "Tag lick".to_owned()];
        let snippets = sections(None, false, 120, &names)
            .into_iter()
            .find(|section| section.id == "snippets")
            .expect("a snippets palette");
        let actions: Vec<Action> = snippets.cells.iter().map(|cell| cell.action).collect();
        assert_eq!(actions, [Action::InsertSnippet(1), Action::InsertSnippet(2), Action::SaveSnippet]);
        assert_eq!(snippets.cells[1].face, crate::palette::Face::Text("Tag lick".into()));
        assert!(needs_selection(Action::InsertSnippet(1)) && needs_selection(Action::SaveSnippet));
        assert_eq!(Action::named("snippet.2"), Some(Action::InsertSnippet(2)));
        assert_eq!(Action::for_window_key("S", true, false, true), Some(Action::SaveSnippet));
    }
}

#[test]
fn a_snippets_file_is_its_name_in_words_numbered_when_taken() {
    assert_eq!(
        crate::state::snippet_file("Harbor Lights bars 3–6", 1),
        "harbor-lights-bars-3-6.snippet.kf"
    );
    assert_eq!(
        crate::state::snippet_file("Harbor Lights bars 3–6", 2),
        "harbor-lights-bars-3-6-2.snippet.kf"
    );
    assert_eq!(crate::state::snippet_file("…", 1), "snippet.snippet.kf");
}

mod live {
    use crate::live::{carried, rebase};

    #[test]
    fn my_typing_is_made_again_after_their_edit_earlier_in_the_text() {
        let base = "VS 2\nG\nC\n";
        let theirs = "VS 2\nG D\nC\n";
        let mine = "VS 2\nG\nC Em\n";
        assert_eq!(rebase(base, mine, theirs), "VS 2\nG D\nC Em\n");
    }

    #[test]
    fn my_typing_before_their_edit_keeps_both() {
        let base = "VS 2\nG\nC\n";
        let theirs = "VS 2\nG\nC Em\n";
        let mine = "VS 2\nG D\nC\n";
        assert_eq!(rebase(base, mine, theirs), "VS 2\nG D\nC Em\n");
    }

    #[test]
    fn nothing_arrived_is_mine_and_nothing_typed_is_theirs() {
        assert_eq!(rebase("a", "ab", "a"), "ab");
        assert_eq!(rebase("a", "a", "ac"), "ac");
    }

    #[test]
    fn two_people_typing_at_one_place_keep_both_mine_after() {
        assert_eq!(rebase("VS G C", "VS Gm C", "VS G7 C"), "VS G7m C");
    }

    #[test]
    fn two_changes_to_one_stretch_keep_mine_as_typed() {
        assert_eq!(rebase("VS G C", "VS Am C", "VS Bb C"), "VS Am C");
    }

    #[test]
    fn a_deletion_of_theirs_moves_my_typing_back() {
        assert_eq!(rebase("A B C D", "A B C D E", "A D"), "A D E");
    }

    #[test]
    fn characters_beyond_ascii_split_on_their_boundaries() {
        assert_eq!(rebase("F♯ G", "F♯ G A", "F♯m G"), "F♯m G A");
    }

    #[test]
    fn a_chart_transposed_by_someone_else_keeps_my_line_and_every_other_of_theirs() {
        let base = "#G\nVS 4\nG\nC\nD\nEm\n";
        let theirs = "#A\nVS 4\nA\nD\nE\nF#m\n";
        let mine = "#G\nVS 4\nG\nC G\nD\nEm\nC\n";
        assert_eq!(rebase(base, mine, theirs), "#A\nVS 4\nA\nD G\nE\nF#m\nC\n");
    }

    #[test]
    fn a_line_each_at_one_place_are_both_there_and_one_taken_out_stays_out() {
        assert_eq!(rebase("A\nB\n", "A\nmine\nB\n", "A\ntheirs\nB\n"), "A\ntheirs\nmine\nB\n");
        assert_eq!(rebase("A\nB\nC\nD\n", "A\nC\nD\n", "A\nB\nC\n"), "A\nC\n");
        assert_eq!(rebase("A\nB\n", "", "A\nB\nC\n"), "C\n");
    }

    #[test]
    fn the_caret_stays_by_its_letter_whatever_changed_around_it() {
        let (had, now) = ("G\nC\nD\n", "Gsus\nC\nDm7\n");
        assert_eq!(carried(3, had, now), 6, "after the C, one line longer before it");
        assert_eq!(carried(0, had, now), 0);
        assert_eq!(carried(had.len(), had, now), now.len());
        assert_eq!(carried(3, had, ""), 0);
        assert_eq!(carried(2, "♭♭\n", "♯\n"), 0, "never inside a letter");
        // Writing at the end of the text, its line's ending put there by the song.
        assert_eq!(carried(6, "BR 2\nD", "BR 2\nD\n"), 6, "still after the D");
        assert_eq!(carried(8, "Bridge 2", "BR 2\n"), 4, "after the heading, as the song writes it");
        assert_eq!(carried(1, "D", "D\nEm\n"), 1, "someone else's line comes after");
        assert_eq!(carried(2, "D\n", "D\nEm\n"), 5, "on a new line: after theirs");
    }

    #[test]
    fn a_bar_is_followed_to_its_number_after_someone_elses_edit() {
        let moved = |now: &str| crate::link::Moved::between("#G 92bpm 4/4\n\nVS 3\nG\nC\nD\n\nCH 2\nEm\nAm\n", now);
        assert_eq!(
            moved("#A 92bpm 4/4\n\nVS 3\nA\nD\nE\n\nCH 2\nF#m\nBm\n"),
            None,
            "every chord another, no bar moved"
        );
        let added = moved("#G 92bpm 4/4\n\nIN 1\nD\n\nVS 3\nG\nC\nD\n\nCH 2\nEm\nAm\n").expect("moved");
        assert_eq!([1, 3, 5].map(|bar| added.bar(bar)), [Some(2), Some(4), Some(6)]);
        assert_eq!([1, 2].map(|section| added.section(section)), [Some(2), Some(3)]);
        let taken = moved("#G 92bpm 4/4\n\nVS 2\nG\nD\n\nCH 2\nEm\nAm\n").expect("moved");
        assert_eq!([1, 2, 3, 4].map(|bar| taken.bar(bar)), [Some(1), None, Some(2), Some(3)]);
    }
}

#[test]
fn a_persons_colour_is_kept_clear_of_our_selections_blue() {
    use crate::live::clear_of_selection;
    // Session's second person (222°) would look like our selection (206°).
    assert_eq!(clear_of_selection(222), 246);
    assert_eq!(clear_of_selection(190), 166);
    assert_eq!(clear_of_selection(206), 246);
    // The others are left as they are.
    for hue in [0, 84, 166, 246, 307, 359] {
        assert_eq!(clear_of_selection(hue), hue);
    }
}

#[test]
fn ctrl_k_and_ctrl_digits_are_the_charts_not_the_shells() {
    use app_shell::{Command, KeyChord, Keymap, Side};
    let keys = crate::window::ShellKeys;
    let ctrl = |key: &str| KeyChord {
        key: key.to_owned(),
        ctrl: true,
        shift: false,
        alt: false,
        meta: false,
    };
    assert_eq!(keys.command(&ctrl("k")), None);
    assert_eq!(keys.command(&ctrl("3")), None);
    // The shell keeps the rest.
    assert_eq!(keys.command(&ctrl("\\")), Some(Command::Split(Side::Right)));
}

#[test]
fn a_chart_in_numbers_has_its_chords_in_the_key_by_degree() {
    use crate::theory::Key;
    let names = |key: &str| Key::read(key).expect("a key").numbered().map(|(name, _)| name);
    assert_eq!(names("E"), ["1", "2m", "3m", "4", "5", "6m", "7dim"]);
    assert_eq!(names("Am"), ["1m", "2dim", "b3", "4m", "5m", "b6", "b7"]);
    let page = |text: &str| {
        chart_editing::page_of(
            text,
            &tempo_map::TempoMap::constant(
                87.0,
                tempo_map::TimeSignature {
                    numerator: 4,
                    denominator: 4,
                },
            ),
            "x",
        )
        .expect("a page")
    };
    assert!(page("Hey!\n#E 87bpm 4/4\n\nVS 2\n1maj7\n6m // 4 //\n").in_numbers());
    assert!(!page("Hey!\n#E 87bpm 4/4\n\nVS 2\nEmaj7\nC#m // A //\n").in_numbers());
}

mod tempo_and_meter {
    use super::song;
    use crate::chart::OpenChart;

    /// Bars each section holds on the song's own map: whole numbers only when its regions sit on its bars.
    fn bars_of_regions(song: &project::ProjectState) -> Vec<f64> {
        let bar = song.tempo.signature.numerator as f64 * 4.0 / song.tempo.signature.denominator as f64 * 60.0 / song.tempo.bpm;
        let mut regions: Vec<_> = song
            .marks
            .regions()
            .iter()
            .filter(|r| r.lane == Some(1))
            .map(|r| (r.start, r.end))
            .collect();
        regions.sort_by(|a, b| a.0.total_cmp(&b.0));
        regions.iter().map(|(start, end)| (end - start) / bar).collect()
    }

    #[test]
    fn a_songs_tempo_is_set_at_its_start_its_sections_staying_on_their_bars() {
        let mut chart = OpenChart::of_song("Steady", song());
        for (got, want) in bars_of_regions(chart.song.as_ref().expect("song")).iter().zip([4.0, 2.0]) {
            assert!((got - want).abs() < 1e-9, "{got}");
        }
        chart.set_tempo(Some(140.0), None).expect("sets");
        let after = chart.song.as_ref().expect("still a song");
        assert_eq!(after.tempo.bpm, 140.0, "the song's own tempo");
        assert!(after.tempo.points().is_empty());
        for (got, want) in bars_of_regions(after).iter().zip([4.0, 2.0]) {
            assert!((got - want).abs() < 1e-9, "sections keep their bars: {got}");
        }
        assert_eq!(chart.page().expect("reads").tempo, Some(140.0));
        assert!(chart.text.contains("140bpm"), "{}", chart.text);
        assert!(!chart.take_actions().is_empty());
    }

    #[test]
    fn a_typed_line_that_doesnt_read_yet_is_never_put_aside_for_the_songs_text() {
        let mut chart = OpenChart::of_song("Steady", song());
        let had = chart.text.clone();
        let half = format!("{had}\nCH 2 {{\n");
        chart.type_text(half.clone());
        assert!(chart.page().is_err(), "a line half typed: {half}");
        assert_eq!(chart.untaken.as_deref(), Some(had.as_str()));

        assert!(chart.set_tempo(Some(140.0), None).is_err(), "the page's edits wait");
        assert!(chart.apply(&chart::ChartAction::AddBar { after: 1 }).is_err());
        assert_eq!(chart.text, half);

        // Someone else sets the tempo: both are there.
        let mut theirs = OpenChart::of_song("Steady", song());
        theirs.set_tempo(Some(140.0), None).expect("sets");
        chart.follow(theirs.song.as_deref().expect("a song"));
        assert!(chart.text.contains("140bpm") && chart.text.ends_with("CH 2 {\n"), "{}", chart.text);

        // Mended, it's the song's, and the page's edits go on.
        chart.type_text(theirs.text.clone());
        assert_eq!(chart.untaken, None);
        chart.set_tempo(Some(120.0), None).expect("sets");
    }

    #[test]
    fn a_heading_typed_keeps_its_name_until_its_first_bar_is() {
        let mut chart = OpenChart::of_song("Steady", song());
        let had = chart.text.clone();
        let headed = format!("{had}\nBridge\n");
        // A pause after the heading: the document says what it made of it, and it's shown.
        chart.type_text(headed.clone());
        let state = chart.song.as_deref().expect("a song").clone();
        chart.follow(&state);
        assert_eq!(chart.text, headed);
        let line = u32::try_from(headed.lines().count()).expect("few");
        let told: Vec<_> = chart.problems().into_iter().filter(|problem| problem.error).collect();
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(
            (told[0].line, told[0].message.contains("has no bars yet")),
            (line, true),
            "{told:?}"
        );

        // Its first bars: the song has them under its name.
        chart.type_text(format!("{headed}Dm\nEm\n"));
        assert_eq!(chart.untaken, None);
        let state = chart.song.as_deref().expect("a song").clone();
        chart.follow(&state);
        assert!(!chart.text.contains("[Section]") && chart.text.contains("Dm\nEm"), "{}", chart.text);
        assert!(
            state
                .marks
                .regions()
                .iter()
                .any(|region| region.name.contains("Bridge") || region.name == "BR")
        );

        // Every bar of a section taken out, to write it again.
        let emptied = chart.text.replace("BR 2\nDm\nEm\n", "BR\n");
        assert_ne!(emptied, chart.text);
        chart.type_text(emptied.clone());
        let state = chart.song.as_deref().expect("a song").clone();
        chart.follow(&state);
        assert_eq!(chart.text, emptied);
    }

    #[test]
    fn it_is_one_set_of_the_songs_own_tempo_actions() {
        use project::ProjectAction;
        use tempo_map::TempoAction;
        let mut chart = OpenChart::of_song("Steady", song());
        chart.set_tempo(Some(140.0), None).expect("sets");
        let actions = chart.take_actions();
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, ProjectAction::Tempo(TempoAction::SetSongTempo { bpm }) if *bpm == 140.0)),
            "{actions:?}"
        );
        // Done again to the song as it was, they make the song the chart holds.
        let again = song().apply_all(&actions).expect("they run");
        assert_eq!(Some(&again), chart.song.as_deref());
    }

    #[test]
    fn a_meter_that_the_bars_fit_is_set_and_one_they_dont_is_refused_with_the_song_untouched() {
        // Whole-bar chords read in any meter.
        let text = "Steady - Keyflow\n#G 92bpm 4/4\n\nVS 2\nG\nC\n\nCH 2\nD\nEm\n";
        let mut next = 100;
        let applied = chart_apply::apply(text, "Steady", &project::ProjectState::default(), &mut || {
            next += 1;
            next
        })
        .expect("lays out");
        let whole = project::ProjectState::default().apply_all(&applied.actions).expect("song");
        let mut chart = OpenChart::of_song("Steady", whole);
        chart.set_tempo(None, Some((3, 4))).expect("sets");
        assert_eq!(chart.song.as_ref().expect("song").tempo.signature.numerator, 3);
        assert_eq!(chart.page().expect("reads").meter, (3, 4));
        for got in bars_of_regions(chart.song.as_ref().expect("song")) {
            assert!((got - got.round()).abs() < 1e-9, "on bars: {got}");
        }
        // Bars with two chords of two beats don't fit 3/4.
        let mut split = OpenChart::of_song("Steady", song());
        let (text, song_before) = (split.text.clone(), split.song.clone());
        let said = split.set_tempo(None, Some((3, 4))).expect_err("refused");
        assert!(
            said.starts_with("3/4 doesn't fit the bars as they are written: Verse is ") && said.contains("its heading says"),
            "{said}"
        );
        assert_eq!((split.text.clone(), split.song.clone()), (text, song_before), "nothing changed");
        assert!(split.take_actions().is_empty());
    }

    #[test]
    fn an_out_of_range_tempo_and_a_tempo_it_already_has_change_nothing() {
        let mut chart = OpenChart::of_song("Steady", song());
        let before = chart.clone();
        assert!(chart.set_tempo(Some(2000.0), None).is_err());
        assert!(chart.set_tempo(Some(92.0), Some((4, 4))).is_ok());
        assert_eq!(chart, before);
    }

    #[test]
    fn a_song_with_recorded_clips_is_refused_and_never_moved() {
        use item::{Item, ItemAction};
        let song = song();
        let track = song.tracks.all()[0].id;
        let clip = Item::new(item::ItemId(900), track, "audio", 1.0, 3.0);
        let song = song.apply_all(&[ItemAction::AddItem { item: clip }.into()]).expect("a clip");
        let mut chart = OpenChart::of_song("Steady", song);
        let before = chart.clone();
        let said = chart.set_tempo(Some(140.0), None).expect_err("refused");
        assert!(said.contains("1 recorded clip") && said.contains("Session"), "{said}");
        assert_eq!(chart, before);
    }

    #[test]
    fn a_song_whose_tempo_changes_later_or_with_markers_of_its_own_is_refused() {
        use marker::MarkerAction;
        use tempo_map::{TempoAction, TempoPoint};
        let song = song();
        let changing = song
            .apply_all(&[TempoAction::AddTempoPoint {
                point: TempoPoint::new(4.0, 140.0),
            }
            .into()])
            .expect("a point");
        let said = OpenChart::of_song("Steady", changing)
            .set_tempo(Some(100.0), None)
            .expect_err("refused");
        assert!(said.contains("changes again at 4.0 s"), "{said}");
        let marked = song
            .apply_all(&[MarkerAction::AddMarker {
                marker: marker::Marker::new(marker::MarkId(901), 3.0, "Solo here"),
            }
            .into()])
            .expect("a marker");
        let said = OpenChart::of_song("Steady", marked)
            .set_tempo(Some(100.0), None)
            .expect_err("refused");
        assert!(said.contains("markers or regions of its own"), "{said}");
    }

    #[test]
    fn a_song_with_anything_else_placed_in_time_is_refused_and_named() {
        let with = |change: fn(&mut project::ProjectState)| {
            let mut other = song();
            change(&mut other);
            let mut chart = OpenChart::of_song("Steady", other);
            let before = chart.clone();
            let said = chart.set_tempo(Some(100.0), None).expect_err("refused");
            assert_eq!(chart, before);
            said
        };
        let said = with(|song| song.show.name = "The show".to_owned());
        assert!(said.contains("a lighting show"), "{said}");
        let said = with(|song| {
            song.points_of_interest = marker::PointsOfInterest::from_parts([marker::PointOfInterest {
                id: marker::MarkId(902),
                at: 5.0,
                note: "check this".to_owned(),
                done: false,
            }]);
        });
        assert!(said.contains("places to come back to"), "{said}");
    }

    #[test]
    fn a_key_change_stays_on_its_bar() {
        let bars = |chart: &OpenChart| -> Vec<f64> {
            let song = chart.song.as_ref().expect("song");
            song.key.changes().iter().map(|change| change.at * song.tempo.bpm).collect()
        };
        let mut chart = OpenChart::of_song("Steady", song());
        chart
            .apply(&chart::ChartAction::SetKey {
                bar: 5,
                key: "A".to_owned(),
            })
            .expect("a key change");
        let before = bars(&chart);
        assert!(before.len() > 1, "{before:?}");
        chart.set_tempo(Some(140.0), None).expect("sets");
        let after = bars(&chart);
        assert_eq!(before.len(), after.len());
        for (was, now) in before.iter().zip(&after) {
            assert!((was - now).abs() < 1e-6, "{before:?} {after:?}");
        }
    }

    #[test]
    fn a_chart_alone_takes_them_in_its_header() {
        let mut chart = OpenChart::new("Steady", super::CHART);
        chart.set_tempo(Some(100.0), Some((3, 4))).expect("sets");
        assert!(chart.text.contains("#G 100bpm 3/4"), "{}", chart.text);
    }
}

mod keys_in_a_browser {
    use crate::actions::{Action, InputMode, SpaceId};

    /// Keys a browser keeps for itself (a page can't take them: tabs and windows), as Chrome and Firefox reserve them.
    const KEPT: [&str; 6] = ["Ctrl+T", "Ctrl+N", "Ctrl+W", "Ctrl+Shift+T", "Ctrl+Shift+N", "Ctrl+Shift+W"];

    #[test]
    fn no_action_is_left_on_a_key_the_browser_keeps_without_a_second_key() {
        for action in Action::all() {
            let key = action.key();
            if KEPT.contains(&key) {
                assert!(action.web_key().is_some(), "{} is {key}, which the browser keeps", action.label());
                assert_ne!(action.key_on(true), key);
            }
            assert_eq!(action.key_on(false), key, "desktop keys stay as they are");
        }
    }

    #[test]
    fn a_second_key_is_a_key_of_no_browser_and_is_found_by_where_it_is() {
        for action in Action::all() {
            if let Some(key) = action.web_key() {
                assert!(key.starts_with("Alt+Shift+"), "{key}");
                assert!(!KEPT.contains(&key));
            }
        }
        assert_eq!(Action::for_web_key("KeyT", false, true, true), Some(Action::Input(InputMode::Text)));
        assert_eq!(Action::for_web_key("KeyN", false, true, true), Some(Action::NewChart));
        assert_eq!(Action::for_web_key("Digit1", false, true, true), Some(Action::Space(SpaceId::Home)));
        assert_eq!(Action::for_web_key("Digit3", false, true, true), Some(Action::Tuplet(3)));
        assert_eq!(Action::for_web_key("KeyT", true, true, true), None, "Ctrl too is something else");
        assert_eq!(Action::for_web_key("KeyT", false, false, true), None);
        assert_eq!(Action::for_web_key("KeyQ", false, true, true), None);
        // Each is one action's only.
        let found: Vec<_> = ["KeyT", "KeyN", "Digit1", "Digit2", "Digit3"]
            .map(|code| Action::for_web_key(code, false, true, true))
            .into();
        assert!(found.iter().all(Option::is_some));
    }
}

/// Transpose up and down: the key and its chords together, one step, and
/// a chart it can't move left as it was.
#[test]
fn transposing_moves_the_key_and_its_chords() {
    assert_eq!(Action::for_window_key("ArrowUp", true, false, true), Some(Action::Transpose(1)));
    assert_eq!(Action::for_window_key("ArrowDown", true, false, true), Some(Action::Transpose(-1)));
    assert_eq!(
        Action::for_window_key("ArrowUp", true, true, false),
        Some(Action::SectionEarlier),
        "the sections' keys stay theirs"
    );
    assert_eq!(Action::named("chart.transpose-up"), Some(Action::Transpose(1)));
    let mut chart = OpenChart::new("Steady", CHART);
    let text = chart_editing::transpose(&chart.text, 1).expect("it moves");
    chart.apply(&ChartAction::SetChartText { text }).expect("it reads");
    assert_eq!(chart.revision, 1, "one step");
    assert_eq!(chart.page().expect("it reads").key.as_deref(), Some("Ab"));
}

mod annotating {
    use std::cell::RefCell;
    use std::rc::Rc;

    use annotations::Annotations;
    use dioxus::prelude::*;
    use headless_window::Headless;
    use notation_view::ink::{Nib, Pen};

    use crate::actions::Action;
    use crate::state::{Entry, Keyflow};
    use crate::supply::{MarksKept, Supply};
    use crate::window::KeyflowWindow;

    const SIZE: (u32, u32) = (1440, 900);

    thread_local! {
        static OPENED: std::cell::Cell<Option<Keyflow>> = const { std::cell::Cell::new(None) };
        static KEPT: Rc<RefCell<Annotations>> = Rc::default();
    }

    #[component]
    fn Root() -> Element {
        let chart = Entry {
            title: "Steady".into(),
            from: "/no-such-folder-keyflow/steady.kf".into(),
            text: super::CHART.into(),
            song: None,
            snippet: false,
            unread: false,
        };
        let supply = use_hook(|| {
            let kept = KEPT.with(Rc::clone);
            let marks = MarksKept(Rc::new(move |_: &str, mine: Annotations| {
                let both = kept.borrow().merge(&mine);
                *kept.borrow_mut() = both.clone();
                Box::pin(async move { Ok(both) })
            }));
            Supply {
                marks: Some(marks),
                ..Supply::default()
            }
        });
        rsx! { KeyflowWindow { title: "Keyflow", library: vec![chart.clone()], open: Some(chart), supply: Some(supply), ready: move |keyflow| OPENED.with(|opened| opened.set(Some(keyflow))) } }
    }

    fn window() -> (Headless, Keyflow) {
        let mut window = Headless::new(VirtualDom::new(Root), SIZE, 0.0);
        window.settle(10.0);
        super::drawn(&mut window, "[data-kind=beat]", 10.0);
        (window, OPENED.with(std::cell::Cell::get).expect("the window told its state"))
    }

    fn drag(window: &mut Headless, from: (f32, f32), to: (f32, f32)) {
        window.down((from.0, from.1), 100.0);
        for step in 1..=8 {
            let along = step as f32 / 8.0;
            window.move_to(
                (from.0 + (to.0 - from.0) * along, from.1 + (to.1 - from.1) * along),
                true,
                100.0 + f64::from(step) * 10.0,
            );
        }
        window.up((to.0, to.1), 200.0);
        window.settle(210.0);
    }

    #[test]
    fn a_line_drawn_over_a_bar_is_kept_rubbed_out_and_back_and_there_the_next_time() {
        let (mut window, keyflow) = window();
        let text = window.in_runtime(|| keyflow.chart.peek().text.clone());
        let bar = window.find("[data-kind=bar][data-bar=1]").expect("the first bar");
        let line = ((bar.0 + 20.0, bar.1 + 10.0), (bar.0 + bar.2 - 20.0, bar.1 + 10.0));
        window.in_runtime(|| keyflow.run(Action::Annotate));
        window.settle(20.0);
        let kept = || KEPT.with(|kept| kept.borrow().marks().len());
        drag(&mut window, line.0, line.1);
        assert_eq!(kept(), 1, "drawn and kept");
        assert!(window.find("[data-marks=1]").is_some(), "and on the page");
        assert_eq!(
            window.in_runtime(|| keyflow.chart.peek().text.clone()),
            text,
            "the chart is as it was"
        );
        // Rubbed out half way along it; Undo brings it back.
        window.in_runtime(|| {
            let mut pen = keyflow.pen;
            pen.set(Some(Pen {
                nib: Nib::Eraser,
                ..Pen::default()
            }));
        });
        window.settle(220.0);
        let half = (line.0.0 + line.1.0) / 2.0;
        drag(&mut window, (half, line.0.1 - 4.0), (half, line.0.1 + 2.0));
        assert_eq!(kept(), 0);
        window.in_runtime(|| keyflow.run(Action::Undo));
        assert_eq!(kept(), 1);
        // The pen away, a press is the chart's again.
        window.in_runtime(|| keyflow.run(Action::Annotate));
        window.settle(230.0);
        assert!(window.find("[data-ink-press]").is_none() && window.find("[data-pen-tools]").is_none());
        drop(window);
        let (window, _) = super::annotating::window();
        assert!(window.find("[data-marks=1]").is_some(), "there when it's opened again");
    }
}

#[test]
fn a_chart_is_over_once_its_last_chord_has_rung() {
    let page = OpenChart::new("Short", "Short\n#C 120bpm 4/4\n\nVS 2\nC\nG\n")
        .page()
        .expect("a page");
    let over = |at| crate::playback::is_over(&page, at);
    assert!(!over(0.0) && !over(3.9) && !over(4.5), "to the end of bar 2, and while it rings");
    assert!(over(6.0));
    assert!(!crate::playback::is_over(&chart::ChartPage::default(), 9.0), "nothing to end");
}

#[test]
fn a_rit_is_played_slower_and_slower_until_a_tempo() {
    use time::Seconds;
    let chart = OpenChart::new("Slow", "Slow - Test\n#C 120bpm 4/4\n\nVS\nC\nrit 1..+1 ->60bpm\nF\nG\na tempo\nC\n");
    let heard = crate::playback::heard(&chart).expect("it plays");
    let ends = 2.0 + 8.0 * 60.0 / 90.0;
    let at = |seconds: f64| heard.song.tempo.tempo_at(Seconds(seconds));
    assert_eq!((at(1.0), at(ends + 1.0)), (120.0, 120.0), "before it, and a tempo after");
    assert!(at(3.0) > at(4.0) && at(4.0) > at(6.0) && at(6.0) > 60.0);
    // Each bar's chord is struck where the chart draws its barline.
    let page = chart.page().expect("a page");
    for (n, bar) in page.bars().enumerate() {
        let beats = heard.song.tempo.beats_at(Seconds(bar.plays[0].0)).0;
        assert!((beats - 4.0 * n as f64).abs() < 1e-3, "bar {}: {beats}", n + 1);
    }
}

/// Bars and sections taken out, put in and moved from the window, in a
/// chart that is no song's.
mod bars_and_sections {
    use dioxus::prelude::*;
    use headless_window::Headless;
    use notation_view::gesture::Selected;

    use crate::actions::Action;
    use crate::state::{Entry, Keyflow};
    use crate::window::KeyflowWindow;

    const TEXT: &str = "Steady\n#G 100bpm 4/4\n\nVS 4\nG\nC\nEm\nD\n\nCH 2\nAm\nD\n";

    thread_local! {
        static OPENED: std::cell::Cell<Option<Keyflow>> = const { std::cell::Cell::new(None) };
    }

    #[component]
    fn Root() -> Element {
        let entry = Entry {
            title: "Steady".into(),
            from: "steady.kf".into(),
            text: TEXT.into(),
            song: None,
            snippet: false,
            unread: false,
        };
        rsx! { KeyflowWindow { title: "Keyflow", library: vec![entry.clone()], open: Some(entry), ready: move |keyflow| OPENED.with(|opened| opened.set(Some(keyflow))) } }
    }

    fn body(text: &str) -> &str {
        text.split_once("\n\n").expect("a body").1
    }

    /// `selected`, then each of `actions` run in turn: the chart's body
    /// after each.
    fn after(selected: Selected, actions: &[Action]) -> Vec<String> {
        let mut window = Headless::new(VirtualDom::new(Root), (1440, 900), 0.0);
        window.settle(10.0);
        let keyflow = OPENED.with(std::cell::Cell::get).expect("its state");
        window.in_runtime(|| keyflow.select(selected));
        window.settle(20.0);
        let mut at = 30.0;
        actions
            .iter()
            .map(|action| {
                window.in_runtime(|| keyflow.run(*action));
                window.settle(at);
                at += 20.0;
                window.in_runtime(|| body(&keyflow.chart.peek().text).to_owned())
            })
            .collect()
    }

    #[test]
    fn bars_cut_go_in_again_as_new_bars() {
        let had = body(TEXT).to_owned();
        let bars = Selected::Bars { from: 2, to: 3 };
        let made = after(bars, &[Action::CutNotes, Action::PasteAsNewBars]);
        assert_eq!(made[0], "VS 2\nG\nD\n\nCH 2\nAm\nD\n");
        assert_eq!(made[1], had, "before the bar after them, so where they were");
        let bare = Selected::Beat { bar: 2, beat: 3 };
        assert_eq!(
            after(bare, &[Action::CutNotes])[0],
            "VS 3\nG\nEm\nD\n\nCH 2\nAm\nD\n",
            "a beat with nothing on it is its bar"
        );
    }

    /// `selected`, then `keys` pressed, Ctrl held for those written `^d`:
    /// the chart's body after them.
    fn typed(selected: Selected, keys: &[&str]) -> String {
        let mut window = Headless::new(VirtualDom::new(Root), (1440, 900), 0.0);
        window.settle(10.0);
        let keyflow = OPENED.with(std::cell::Cell::get).expect("its state");
        window.in_runtime(|| keyflow.select(selected));
        window.settle(20.0);
        for (n, key) in keys.iter().enumerate() {
            let (ctrl, key) = key.strip_prefix('^').map_or((false, *key), |key| (true, key));
            window.in_runtime(|| assert!(keyflow.press(key, ctrl, false, false), "{key} does something"));
            window.settle(30.0 + 20.0 * n as f64);
        }
        window.in_runtime(|| body(&keyflow.chart.peek().text).to_owned())
    }

    #[test]
    fn dynamics_and_hairpins_have_keys() {
        let beat = Selected::Beat { bar: 1, beat: 3 };
        let made = typed(beat, &["^d", "m", "f", "Enter"]);
        assert!(made.starts_with("VS 4\ndyn mf@3\nG\n"), "{made}");
        // On a section's name it is the section again, as it was.
        let made = typed(Selected::Section(2), &["^d"]);
        assert_eq!(made.matches("CH 2\nAm\nD").count(), 2, "{made}");
        let bars = Selected::Bars { from: 2, to: 3 };
        let made = typed(bars, &["<"]);
        assert!(made.contains("hairpin < 1..+1\nC\n"), "{made}");
        assert!(typed(bars, &[">"]).contains("hairpin > 1..+1\nC\n"));
    }

    #[test]
    fn a_mark_goes_on_the_beat_selected_and_comes_off_there() {
        use crate::actions::Mark;
        let beat = Selected::Beat { bar: 1, beat: 3 };
        let louder = Action::Mark(Mark::Hairpin(chart::Swell::Crescendo));
        let made = after(beat, &[louder, louder]);
        assert!(made[0].starts_with("VS 4\nhairpin < 3..+0\nG\n"), "{}", made[0]);
        assert_eq!(made[1], body(TEXT), "the same again takes it off");
    }

    #[test]
    fn another_dynamic_on_a_mark_selected_takes_its_place() {
        use notation_view::marked::{Marked, What};
        let mut window = Headless::new(VirtualDom::new(Root), (1440, 900), 0.0);
        window.settle(10.0);
        let mut keyflow = OPENED.with(std::cell::Cell::get).expect("its state");
        let dynamic = |level| {
            Action::Mark(
                (0..8)
                    .map(crate::actions::Mark::Dynamic)
                    .find(|mark| mark.id() == level)
                    .expect("a dynamic"),
            )
        };
        window.in_runtime(|| keyflow.select(Selected::Beat { bar: 1, beat: 3 }));
        window.settle(20.0);
        window.in_runtime(|| keyflow.run(dynamic("dynamic.mp")));
        window.settle(30.0);
        window.in_runtime(|| {
            // As a press on it leaves the page.
            let mut page = keyflow.page.write();
            page.selected = Selected::Bar(1);
            page.marked = Some(Marked {
                bar: 1,
                what: What::Mark(chart::BarMark::Dynamic {
                    level: "mp".into(),
                    beat: 3,
                }),
            });
            drop(page);
            keyflow.run(dynamic("dynamic.mf"));
        });
        window.settle(40.0);
        let made = window.in_runtime(|| body(&keyflow.chart.peek().text).to_owned());
        assert!(made.starts_with("VS 4\ndyn mf@3\nG\n"), "{made}");
    }

    #[test]
    fn a_repeat_is_played_as_many_times_as_the_palette_offers() {
        use crate::actions::Mark;
        let bars = Selected::Bars { from: 1, to: 4 };
        for times in [2, 4, 9] {
            let made = after(bars, &[Action::Mark(Mark::RepeatEnd(times))]);
            let end = if times == 2 { ":|".to_owned() } else { format!(":|x{times}") };
            assert!(made[0].contains("|: G") && made[0].contains(&end), "{}", made[0]);
        }
        for mark in Mark::all() {
            assert_eq!(chart::check_mark(&mark.bar_mark(100)), Ok(()), "{}", mark.label());
        }
    }

    #[test]
    fn a_section_is_copied_again_moved_and_taken_out() {
        let section = Selected::Section(2);
        let made = after(section, &[Action::CopyBars, Action::PasteAsNewBars]);
        assert_eq!(made[1], "VS 4\nG\nC\nEm\nD\n\nCH 4\nAm\nD\nAm\nD\n");
        let made = after(section, &[Action::SectionAgain, Action::SectionEarlier]);
        assert_eq!(made[0].matches("CH 2\nAm\nD").count(), 2, "{}", made[0]);
        assert_eq!(made[1].matches("CH 2\nAm\nD").count(), 2, "{}", made[1]);
        let made = after(section, &[Action::SectionEarlier]);
        assert!(made[0].starts_with("CH 2\nAm\nD\n\nVS 4\n"), "{}", made[0]);
        let made = after(section, &[Action::RemoveSection]);
        assert_eq!(made[0].trim_end(), "VS 4\nG\nC\nEm\nD");
    }
    #[test]
    fn bars_selected_are_transposed_alone_and_none_selected_is_all_of_it() {
        let bars = Selected::Bars { from: 2, to: 3 };
        let made = after(bars, &[Action::Transpose(1), Action::Transpose(-1)]);
        assert_eq!(made[0], "VS 4\nG\nDb\nFm\nD\n\nCH 2\nAm\nD\n");
        assert_eq!(made[1], body(TEXT));
        let all = after(Selected::Nothing, &[Action::Transpose(2)]);
        assert_eq!(all[0], "VS 4\nA\nD\nF#m\nE\n\nCH 2\nBm\nE\n");
    }

    #[test]
    fn a_section_goes_to_the_key_pressed_and_the_sheet_closes() {
        let mut window = Headless::new(VirtualDom::new(Root), (1440, 900), 0.0);
        window.settle(10.0);
        let keyflow = OPENED.with(std::cell::Cell::get).expect("its state");
        window.in_runtime(|| keyflow.select(Selected::Section(2)));
        window.settle(20.0);
        window.in_runtime(|| keyflow.run(Action::TransposeTo));
        window.settle(40.0);
        let mut at = 100.0;
        let mut press = |window: &mut Headless, what: &str| {
            let spot = window.middle(what).unwrap_or_else(|| panic!("{what} is drawn"));
            window.down(spot, at);
            window.up(spot, at + 30.0);
            window.settle(at + 60.0);
            at += 700.0;
        };
        press(&mut window, "[data-transpose-go]");
        assert!(window.find("[data-transpose-refused]").is_some(), "the key it's in already is said");
        press(&mut window, "[data-new-choice=flats]");
        press(&mut window, "[data-transpose-go]");
        assert!(window.find("[data-transpose-to]").is_none(), "done, it closes");
        let text = window.in_runtime(|| body(&keyflow.chart.peek().text).to_owned());
        assert_eq!(text, "VS 4\nG\nC\nEm\nD\n\nCH 2 bGb\nAbm\nDb\n");
    }
}
