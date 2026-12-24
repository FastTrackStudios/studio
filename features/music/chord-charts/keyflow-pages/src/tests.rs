use std::collections::HashSet;

use app_frame::slots::{Slot, SlotAction, Spaces};
use chart::{ChartAction, ChartViewAction, Push};

use crate::actions::{Action, Does, InputMode, SpaceId};
use crate::chart::OpenChart;
use crate::parts;
use crate::theory::{Key, shown};

const CHART: &str = "Steady - Keyflow\n#G 92bpm 4/4\n\nVS 4\nG C Em D\n";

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
        Does::Page(ChartViewAction::ChartDigit { digit: 5 })
    );
    assert_eq!(
        Action::Note(keyflow_lang::edit::Value::ThirtySecond).does(),
        Does::Page(ChartViewAction::ChartDigit { digit: 2 })
    );
    assert_eq!(Action::Accidental(-1).does(), Does::Page(ChartViewAction::SetAccidental { by: -1 }));
    assert_eq!(Action::Push(Push::Sixteenth).does(), Does::Page(ChartViewAction::TogglePush { by: Push::Sixteenth }));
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
    let chart = spaces.all()[1].layout;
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

mod window {
    use dioxus::prelude::*;
    use headless_window::Headless;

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
        Headless::new(VirtualDom::new(Root), SIZE, 0.0)
    }

    fn click(window: &mut Headless, selector: &str, at: &mut f64) {
        let spot = window.middle(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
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
    fn a_toolbar_press_lights_its_mode() {
        let mut window = window();
        let mut at = 0.0;
        click(&mut window, "[data-tool=input.note]", &mut at);
        assert_eq!(says(&window, "[data-tool=input.note]", "data-lit").as_deref(), Some("true"));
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
        assert!(text.contains("G // F#dim //"), "the vii chord on bar 1, beat 3, in slashes as the bar is written:\n{text}");
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let buffer = window.in_runtime(|| keyflow.editor.peek().doc.to_string());
        assert_eq!(buffer, text, "the Text panel's buffer follows an edit made on the chart");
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
        assert_eq!(selected(&mut window), notation_view::gesture::Selected::Beat { bar: 1, beat: 2 }, "at once");
        for _ in 0..3 {
            at += 50.0;
            window.settle(at);
        }
        assert_eq!(selected(&mut window), notation_view::gesture::Selected::Beat { bar: 1, beat: 2 }, "and once the page has said what it has");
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
        window.settle(100.0);
        window.settle(200.0);
        // A short chart follows each key at once: waiting would be slower for nothing.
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

    #[test]
    fn a_change_settles_once_left_alone_or_once_its_old() {
        use crate::state::{TYPING_LONGEST, TYPING_SETTLE, settled};
        let first = web_time::Instant::now();
        let last = first + TYPING_SETTLE * 3;
        let just_before = std::time::Duration::from_millis(1);
        assert!(!settled(first, last, TYPING_SETTLE, last + TYPING_SETTLE - just_before), "a pause not yet long enough");
        assert!(settled(first, last, TYPING_SETTLE, last + TYPING_SETTLE));
        let long_run = first + TYPING_LONGEST;
        assert!(settled(first, long_run, TYPING_SETTLE, long_run), "a run of keys isn't kept from the page for longer");
    }

    #[test]
    fn a_long_chart_follows_typing_once_it_pauses() {
        let mut window = window();
        let keyflow = OPENED.with(std::cell::Cell::get).expect("the window told its state");
        let type_text = |window: &mut Headless, text: &str| {
            window.in_runtime(|| {
                let mut editor = keyflow.editor;
                *editor.write() = chord_chart_view::view::editor_state::EditorState::new(text.to_owned());
            });
            window.settle(100.0);
            window.settle(200.0);
        };
        // Bars enough that engraving them takes a while.
        let verses: String = (0..crate::state::DEFER_TYPING_FROM_BARS).map(|_| "VS 4\nG C Em D\n\n").collect();
        let long = format!("Steady - Keyflow\n#G 92bpm 4/4\n\n{verses}");
        type_text(&mut window, &long);
        assert_eq!(text_of(&mut window), long, "the short chart it began as followed at once");
        let typed = long.replacen("Em", "Em7", 1);
        window.in_runtime(|| {
            keyflow.type_in(typed.clone());
            assert!(keyflow.unsaved(), "leaving now would lose it");
            // The key costs the editor's work and no more: the chart follows once the typing pauses.
            assert_eq!(keyflow.chart.peek().text, long, "not yet the chart's");
            keyflow.flush_typed();
        });
        window.settle(100.0);
        window.settle(200.0);
        assert_eq!(text_of(&mut window), typed, "the chart is what was typed");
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
        let offer = crate::supply::Offer { label: "Sign in".into(), press: std::rc::Rc::new(|| {}) };
        let banner = blocked.is_some().then(|| crate::supply::Banner { text: "These are examples".into(), offer: Some(offer) });
        let supply = Supply { home_first: true, import_blocked: blocked, banner, ..Supply::default() };
        // A chart in a folder: a chart brought in is kept beside it, as a new one is.
        let beside = Entry { title: "Steady".into(), from: "/no-such-folder-keyflow/steady.kf".into(), text: super::CHART.into(), song: None, snippet: false, unread: false };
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
        let why = window.in_runtime(|| keyflow.import_bytes("a.cho", CHORDPRO.as_bytes())).expect_err("nowhere to keep it");
        assert!(why.contains("folder"), "{why}");
    }

    #[test]
    fn a_long_library_is_searched_and_a_short_one_is_not() {
        #[component]
        fn Many() -> Element {
            let library: Vec<Entry> = (1..=9).map(|n| Entry { title: format!("Song {n}"), from: String::new(), text: super::CHART.into(), song: None, snippet: false, unread: true }).collect();
            rsx! { KeyflowWindow { title: "Keyflow", library, open: None, supply: Some(Supply { home_first: true, ..Supply::default() }) } }
        }
        let mut many = Headless::new(VirtualDom::new(Many), SIZE, 0.0);
        many.settle(10.0);
        assert!(drawn(&many, "[data-library-search]"), "nine charts have a search");
        let (one, _) = window(None);
        assert!(!drawn(&one, "[data-library-search]"), "one chart needs none");
    }

    #[test]
    fn new_chart_asks_its_name_and_makes_it_only_then() {
        let (mut window, keyflow) = window(None);
        window.in_runtime(|| keyflow.run(crate::actions::Action::NewChart));
        window.settle(20.0);
        assert!(drawn(&window, "[data-name-input]"), "it is asked");
        assert_eq!(window.in_runtime(|| keyflow.library.peek().len()), 1, "nothing made yet");
        window.in_runtime(|| keyflow.new_chart("Lantern/Road")).expect("made");
        let (title, from, listed) = window.in_runtime(|| (keyflow.chart.peek().title.clone(), keyflow.chart.peek().from.clone(), keyflow.library.peek().len()));
        assert_eq!((title.as_str(), listed), ("Lantern/Road", 2));
        assert!(from.ends_with("/lantern-road.kf"), "{from}");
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
        assert_eq!(open.text.lines().skip(1).collect::<Vec<_>>(), first.text.lines().skip(1).collect::<Vec<_>>(), "and the chart is the same");
        assert_eq!(library[0], first);
    }

    #[test]
    fn a_copy_signed_out_is_refused_before_a_name_is_asked() {
        let (mut window, keyflow) = window(Some("Sign in to import"));
        window.in_runtime(|| keyflow.run(crate::actions::Action::CopyChart));
        window.settle(20.0);
        assert!(!drawn(&window, "[data-name-input]"));
        assert!(window.in_runtime(|| keyflow.said.peek().clone()).is_some_and(|why| why.contains("sign in")));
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
        let came = window.in_runtime(|| keyflow.import_bytes("lantern-road.cho", CHORDPRO.as_bytes())).expect("it comes in");
        assert_eq!(came.title, "Lantern Road");
        let again = window.in_runtime(|| keyflow.import_bytes("lantern-road.cho", CHORDPRO.as_bytes())).expect("and again");
        assert_eq!(again.title, "Lantern Road 2", "a taken name gets a number");
        assert_ne!(came.from, again.from, "never an overwrite");
        let before = window.in_runtime(|| keyflow.library.peek().len());
        let why = window.in_runtime(|| keyflow.import_bytes("notes.cho", &[0xFF, 0xFE, 0x00, 0x01])).expect_err("not a chart");
        assert!(!why.is_empty(), "it says why");
        assert_eq!(window.in_runtime(|| keyflow.library.peek().len()), before, "the library is as it was");
        assert_eq!(before, 3, "Steady, and the two that came in");
    }

    #[test]
    fn home_says_how_many_came_in_which_failed_and_what_each_left_out() {
        let (mut window, keyflow) = window(None);
        window.in_runtime(|| {
            let mut imports = keyflow.imports;
            imports.set(Imports {
                came: vec![Came { file: "a.cho".into(), title: "A".into(), from: "a".into(), losses: vec!["Capo: not brought over".into()], notes: vec![] }],
                failed: vec![Failed { file: "b.xml".into(), why: "it isn't a MusicXML score".into() }],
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
        assert!(drawn(&window, "[data-action=\"import.offer\"]") && !drawn(&window, "[data-library-banner]"), "one Sign in button, not two");
    }

    #[test]
    fn a_window_that_is_told_to_opens_on_home_though_it_has_charts() {
        BLOCKED.with(|cell| *cell.borrow_mut() = None);
        #[component]
        fn WithCharts() -> Element {
            let entry = Entry { title: "Steady".into(), from: "steady.kf".into(), text: super::CHART.into(), song: None, snippet: false, unread: false };
            let supply = Supply { home_first: true, ..Supply::default() };
            rsx! { KeyflowWindow { title: "Keyflow", library: vec![entry], open: None, supply: Some(supply) } }
        }
        let mut window = Headless::new(VirtualDom::new(WithCharts), SIZE, 0.0);
        window.settle(10.0);
        assert!(drawn(&window, "[data-keyflow-window=home]"));
    }
}

/// A song charted as Session charts one: its sections the song's regions.
fn song() -> project::ProjectState {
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
fn an_edit_on_the_chart_rewrites_only_the_lines_it_touches() {
    use crate::link::changed_lines;
    let old = "T - A\n#G 92bpm 4/4\n\nVS 3\nG\nC\nD\n";
    let new = old.replace("\nC\n", "\nCmaj7\n");
    let (range, lines) = changed_lines(old, &new).expect("one line changed");
    assert_eq!((&old[range.clone()], lines.as_str()), ("C\n", "Cmaj7\n"), "that line alone");
    let mut patched = old.to_string();
    patched.replace_range(range, &lines);
    assert_eq!(patched, new);
    let added = format!("{old}E\n");
    assert_eq!(
        changed_lines(old, &added).map(|(r, l)| (r.start, l)),
        Some((old.len(), "E\n".to_string())),
        "a bar added: a line inserted"
    );
    assert_eq!(changed_lines(old, old), None);
}

#[test]
fn a_bar_typed_into_a_songs_section_moves_the_song_after_it() {
    let song = song();
    let regions = |song: &project::ProjectState| {
        let mut r: Vec<_> = song.marks.regions().iter().filter(|r| r.lane == Some(1)).map(|r| (r.id, r.start, r.end)).collect();
        r.sort_by(|a, b| a.1.total_cmp(&b.1));
        r
    };
    let before = regions(&song);
    let mut chart = OpenChart::of_song("Steady", song);
    let typed = chart.text.replacen("\nEm\n", "\nEm\nEm\n", 1).replacen("VS 4", "VS 5", 1);
    chart.type_text(typed);
    let after = regions(chart.song.as_ref().expect("the song"));
    assert_eq!(after.iter().map(|r| r.0).collect::<Vec<_>>(), before.iter().map(|r| r.0).collect::<Vec<_>>(), "the same regions");
    assert!(after[0].2 > before[0].2, "the verse a bar longer");
    assert!((after[1].1 - before[1].1 - (after[0].2 - before[0].2)).abs() < 1e-6, "the chorus moved on by that bar");
}

#[test]
fn what_needs_a_look_is_said_short() {
    let note = crate::chart::short_note(["crosses the start of CH".to_string(), "crosses the start of CH".to_string(), "is locked".to_string()]);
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
    assert_eq!(with_header("", Some(120.0), None), None);
}

mod palette {
    use crate::actions::Action;
    use crate::actions::Mark;
    use crate::palette::{lit, matching, needs_selection, sections, tooltip};
    use chart::{BarMark, Navigation, Push};
    use keyflow_lang::edit::InputState;
    use crate::theory::Key;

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
        assert_eq!(found[0].cells.iter().map(|cell| cell.action).collect::<Vec<_>>(), [Push::Eighth, Push::Sixteenth].map(Action::Push));
        assert!(matching(sections(None, false, 120, &[]), "zzz").is_empty());
        assert_eq!(matching(sections(None, false, 120, &[]), "  ").len(), sections(None, false, 120, &[]).len(), "an empty search finds everything");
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
        assert!(!tooltip(chord).contains("palette"), "a cell with no key names none: {}", tooltip(chord));
    }

    #[test]
    fn every_mark_has_a_cell_and_a_name_of_its_own() {
        let cells: Vec<Action> = sections(None, false, 120, &[]).into_iter().flat_map(|section| section.cells).map(|cell| cell.action).collect();
        for mark in Mark::all() {
            assert!(cells.contains(&Action::Mark(mark)), "{} has no cell", mark.id());
            assert!(needs_selection(Action::Mark(mark)), "a mark goes on a bar");
        }
        assert_eq!(Action::Mark(Mark::Sign(Navigation::DalSegnoAlCoda)).id(), "mark.sign.ds-al-coda");
        assert_eq!(Action::named("mark.meter.6-8"), Some(Action::Mark(Mark::Meter(6, 8))));
        let one = Mark::OneBar(2, 4);
        assert_eq!(Action::named("mark.one-bar.2-4"), Some(Action::Mark(one)));
        assert!(one.on(&[BarMark::Meter { numerator: 2, denominator: 4, once: true }]) && !Mark::Meter(2, 4).on(&[one.bar_mark(0)]), "one bar's meter isn't the meter from it on");
        let tempo = sections(None, false, 132, &[]).into_iter().find(|section| section.id == "tempo").expect("a tempo palette");
        assert!(tempo.cells.iter().any(|cell| cell.face == crate::palette::Face::Text("♩ = 132".into())), "the tempo it writes, shown");
        assert_eq!(matching(sections(None, false, 120, &[]), "al coda").iter().map(|s| s.id).collect::<Vec<_>>(), ["signs"]);
    }

    #[test]
    fn a_mark_the_selected_bar_has_is_lit() {
        let input = InputState::default();
        let marks = [BarMark::Dynamic { level: "mf".into(), beat: 1 }, BarMark::Tempo { bpm: 90 }, BarMark::RepeatEnd { times: 3 }];
        let mf = chart::DYNAMICS.iter().position(|d| *d == "mf").expect("mf") as u8;
        assert!(lit(Action::Mark(Mark::Dynamic(mf)), &input, &marks));
        assert!(!lit(Action::Mark(Mark::Dynamic(mf + 1)), &input, &marks));
        assert!(lit(Action::Mark(Mark::Tempo), &input, &marks), "any tempo: the cell's own may differ");
        assert!(lit(Action::Mark(Mark::RepeatEnd(3)), &input, &marks) && !lit(Action::Mark(Mark::RepeatEnd(2)), &input, &marks));
        assert!(!lit(Action::Mark(Mark::RepeatStart), &input, &[]));
    }

    #[test]
    fn the_librarys_snippets_are_cells_that_drop_them_in_and_bars_are_kept_from_one() {
        let names = vec!["Turn".to_owned(), "Tag lick".to_owned()];
        let snippets = sections(None, false, 120, &names).into_iter().find(|section| section.id == "snippets").expect("a snippets palette");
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
    assert_eq!(crate::state::snippet_file("Harbor Lights bars 3–6", 1), "harbor-lights-bars-3-6.snippet.kf");
    assert_eq!(crate::state::snippet_file("Harbor Lights bars 3–6", 2), "harbor-lights-bars-3-6-2.snippet.kf");
    assert_eq!(crate::state::snippet_file("…", 1), "snippet.snippet.kf");
}

mod live {
    use crate::live::rebase;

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
    use app_shell::{Command, KeyChord, Keymap};
    let keys = crate::window::ShellKeys;
    let ctrl = |key: &str| KeyChord { key: key.to_owned(), ctrl: true, shift: false, alt: false, meta: false };
    assert_eq!(keys.command(&ctrl("k")), None);
    assert_eq!(keys.command(&ctrl("3")), None);
    // The shell keeps the rest.
    assert_eq!(keys.command(&ctrl("w")), Some(Command::CloseTab));
}

#[test]
fn a_chart_in_numbers_has_its_chords_in_the_key_by_degree() {
    use crate::theory::Key;
    let names = |key: &str| Key::read(key).expect("a key").numbered().map(|(name, _)| name);
    assert_eq!(names("E"), ["1", "2m", "3m", "4", "5", "6m", "7dim"]);
    assert_eq!(names("Am"), ["1m", "2dim", "b3", "4m", "5m", "b6", "b7"]);
    let page = |text: &str| chart_editing::page_of(text, &tempo_map::TempoMap::constant(87.0, tempo_map::TimeSignature { numerator: 4, denominator: 4 }), "x").expect("a page");
    assert!(page("Hey!\n#E 87bpm 4/4\n\nVS 2\n1maj7\n6m // 4 //\n").in_numbers());
    assert!(!page("Hey!\n#E 87bpm 4/4\n\nVS 2\nEmaj7\nC#m // A //\n").in_numbers());
}

mod tempo_and_meter {
    use super::song;
    use crate::chart::OpenChart;

    /// Bars each section holds on the song's own map: whole numbers only when its regions sit on its bars.
    fn bars_of_regions(song: &project::ProjectState) -> Vec<f64> {
        let bar = song.tempo.signature.numerator as f64 * 4.0 / song.tempo.signature.denominator as f64 * 60.0 / song.tempo.bpm;
        let mut regions: Vec<_> = song.marks.regions().iter().filter(|r| r.lane == Some(1)).map(|r| (r.start, r.end)).collect();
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
    fn it_is_one_set_of_the_songs_own_tempo_actions() {
        use project::ProjectAction;
        use tempo_map::TempoAction;
        let mut chart = OpenChart::of_song("Steady", song());
        chart.set_tempo(Some(140.0), None).expect("sets");
        let actions = chart.take_actions();
        assert!(
            actions.iter().any(|a| matches!(a, ProjectAction::Tempo(TempoAction::SetSongTempo { bpm }) if *bpm == 140.0)),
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
        assert!(said.starts_with("3/4 doesn't fit the bars as they are written: Verse is ") && said.contains("its heading says"), "{said}");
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
        let changing = song.apply_all(&[TempoAction::AddTempoPoint { point: TempoPoint::new(4.0, 140.0) }.into()]).expect("a point");
        let said = OpenChart::of_song("Steady", changing).set_tempo(Some(100.0), None).expect_err("refused");
        assert!(said.contains("changes again at 4.0 s"), "{said}");
        let marked = song
            .apply_all(&[MarkerAction::AddMarker { marker: marker::Marker::new(marker::MarkId(901), 3.0, "Solo here") }.into()])
            .expect("a marker");
        let said = OpenChart::of_song("Steady", marked).set_tempo(Some(100.0), None).expect_err("refused");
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
            .apply(&chart::ChartAction::SetKey { bar: 5, key: "A".to_owned() })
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
        assert_eq!(Action::for_web_key("Digit3", false, true, true), Some(Action::Triplet));
        assert_eq!(Action::for_web_key("KeyT", true, true, true), None, "Ctrl too is something else");
        assert_eq!(Action::for_web_key("KeyT", false, false, true), None);
        assert_eq!(Action::for_web_key("KeyQ", false, true, true), None);
        // Each is one action's only.
        let found: Vec<_> = ["KeyT", "KeyN", "Digit1", "Digit2", "Digit3"].map(|code| Action::for_web_key(code, false, true, true)).into();
        assert!(found.iter().all(Option::is_some));
    }
}

/// Transpose up and down: the key and its chords together, one step, and
/// a chart it can't move left as it was.
#[test]
fn transposing_moves_the_key_and_its_chords() {
    assert_eq!(Action::for_window_key("ArrowUp", true, false, true), Some(Action::Transpose(1)));
    assert_eq!(Action::for_window_key("ArrowDown", true, false, true), Some(Action::Transpose(-1)));
    assert_eq!(Action::for_window_key("ArrowUp", true, true, false), Some(Action::SectionEarlier), "the sections' keys stay theirs");
    assert_eq!(Action::named("chart.transpose-up"), Some(Action::Transpose(1)));
    let mut chart = OpenChart::new("Steady", CHART);
    let text = chart_editing::transpose(&chart.text, 1).expect("it moves");
    chart.apply(&ChartAction::SetChartText { text }).expect("it reads");
    assert_eq!(chart.revision, 1, "one step");
    assert_eq!(chart.page().expect("it reads").key.as_deref(), Some("Ab"));
}
