use dioxus::prelude::*;

use crate::frame::Frame;
use crate::slots::{Filled, Layout, Part, PartKind, Registry, SIDEBAR_RANGE, Slot, SlotAction, SlotRefusal, Space, Spaces};
use crate::song::{Asks, NoteValue, Song, SongDisplay, home_bpm, shown_bpm, typed_bpm, typed_meter};
use crate::transport::record_title;

mod title;

fn notes() -> Element {
    rsx! { span { "note values" } }
}
fn palette() -> Element {
    rsx! { span { "the palette" } }
}
fn text() -> Element {
    rsx! { span { "the text" } }
}
fn inspector() -> Element {
    rsx! { span { "the inspector" } }
}
fn status() -> Element {
    rsx! { span { "bar 1 beat 1" } }
}

fn registry() -> Registry {
    Registry::of([
        Part {
            id: "notes",
            name: "Note values",
            kind: PartKind::Toolbar,
            draw: notes,
        },
        Part {
            id: "palette",
            name: "Palette",
            kind: PartKind::Panel,
            draw: palette,
        },
        Part {
            id: "text",
            name: "Text",
            kind: PartKind::Panel,
            draw: text,
        },
        Part {
            id: "inspector",
            name: "Inspector",
            kind: PartKind::Panel,
            draw: inspector,
        },
        Part {
            id: "status",
            name: "Status",
            kind: PartKind::Status,
            draw: status,
        },
    ])
}

fn chart() -> Layout {
    Layout {
        toolbar: Filled::with("notes"),
        left: Filled::with("palette"),
        right: Filled::hidden("text"),
        status: Filled::with("status"),
    }
}

#[test]
fn a_registry_keeps_the_first_part_of_each_id() {
    let twice = Registry::of([
        Part {
            id: "text",
            name: "Text",
            kind: PartKind::Panel,
            draw: text,
        },
        Part {
            id: "text",
            name: "Other",
            kind: PartKind::Panel,
            draw: inspector,
        },
    ]);
    assert_eq!(twice.get("text").map(|part| part.name), Some("Text"));
    assert_eq!(
        registry().of_kind(PartKind::Panel).map(|part| part.id).collect::<Vec<_>>(),
        ["palette", "text", "inspector"]
    );
}

#[test]
fn toggling_a_slot_shows_and_hides_what_is_in_it() {
    let mut layout = chart();
    layout
        .apply(SlotAction::Toggle { slot: Slot::Right }, &registry())
        .expect("the text is there");
    assert_eq!(layout.right.showing(), Some("text"));
    layout
        .apply(SlotAction::Toggle { slot: Slot::Right }, &registry())
        .expect("and hides");
    assert_eq!(layout.right.showing(), None);
    assert_eq!(layout.right.part, Some("text"), "hidden, still there");
    layout
        .apply(
            SlotAction::Show {
                slot: Slot::Left,
                shown: false,
            },
            &registry(),
        )
        .expect("hides");
    assert_eq!(layout.left.showing(), None);
}

#[test]
fn a_panel_is_swapped_for_another_and_shown() {
    let mut layout = chart();
    layout
        .apply(
            SlotAction::Put {
                slot: Slot::Right,
                part: "inspector",
            },
            &registry(),
        )
        .expect("a panel in a sidebar");
    assert_eq!(layout.right.showing(), Some("inspector"));
}

#[test]
fn a_panels_own_toggle_hides_it_or_brings_it() {
    let mut layout = chart();
    let reg = registry();
    layout
        .apply(
            SlotAction::ShowPart {
                slot: Slot::Right,
                part: "inspector",
            },
            &reg,
        )
        .expect("brought");
    assert_eq!(layout.right.showing(), Some("inspector"));
    layout
        .apply(
            SlotAction::ShowPart {
                slot: Slot::Right,
                part: "text",
            },
            &reg,
        )
        .expect("swapped");
    assert_eq!(layout.right.showing(), Some("text"));
    layout
        .apply(
            SlotAction::ShowPart {
                slot: Slot::Right,
                part: "text",
            },
            &reg,
        )
        .expect("hidden");
    assert_eq!(layout.right.showing(), None);
}

#[test]
fn a_part_goes_only_where_its_kind_goes() {
    let mut layout = chart();
    assert_eq!(
        layout.apply(
            SlotAction::Put {
                slot: Slot::Left,
                part: "notes"
            },
            &registry()
        ),
        Err(SlotRefusal::WrongKind {
            slot: Slot::Left,
            part: "notes".into()
        })
    );
    assert_eq!(
        layout.apply(
            SlotAction::Put {
                slot: Slot::Toolbar,
                part: "palette"
            },
            &registry()
        ),
        Err(SlotRefusal::WrongKind {
            slot: Slot::Toolbar,
            part: "palette".into()
        })
    );
    assert_eq!(layout, chart(), "a refusal changes nothing");
}

#[test]
fn an_unknown_part_is_refused() {
    let mut layout = chart();
    assert_eq!(
        layout.apply(
            SlotAction::Put {
                slot: Slot::Right,
                part: "mixer"
            },
            &registry()
        ),
        Err(SlotRefusal::Unknown { part: "mixer".into() })
    );
}

#[test]
fn an_empty_slot_has_nothing_to_show() {
    let mut layout = Layout::CENTRE_ONLY;
    assert_eq!(
        layout.apply(SlotAction::Toggle { slot: Slot::Left }, &registry()),
        Err(SlotRefusal::Empty { slot: Slot::Left })
    );
    layout
        .apply(
            SlotAction::Show {
                slot: Slot::Left,
                shown: false,
            },
            &registry(),
        )
        .expect("hiding nothing is fine");
    let mut chart = chart();
    chart
        .apply(SlotAction::Empty { slot: Slot::Toolbar }, &registry())
        .expect("emptied");
    assert_eq!(
        chart.toolbar,
        Filled {
            part: None,
            shown: false,
            ..chart.toolbar
        }
    );
}

#[test]
fn a_sidebar_is_resized_within_its_range_and_only_a_sidebar() {
    let mut layout = chart();
    layout
        .apply(
            SlotAction::Resize {
                slot: Slot::Left,
                width: 10.0,
            },
            &registry(),
        )
        .expect("a sidebar");
    assert_eq!(layout.left.width, SIDEBAR_RANGE.0);
    layout
        .apply(
            SlotAction::Resize {
                slot: Slot::Right,
                width: 9_000.0,
            },
            &registry(),
        )
        .expect("a sidebar");
    assert_eq!(layout.right.width, SIDEBAR_RANGE.1);
    assert_eq!(
        layout.apply(
            SlotAction::Resize {
                slot: Slot::Status,
                width: 300.0
            },
            &registry()
        ),
        Err(SlotRefusal::NotASidebar { slot: Slot::Status })
    );
}

#[test]
fn each_space_keeps_its_own_slots() {
    let mut spaces = Spaces::of(vec![
        Space {
            id: "home",
            title: "Home",
            layout: Layout::CENTRE_ONLY,
        },
        Space {
            id: "chart",
            title: "Chart",
            layout: chart(),
        },
    ]);
    assert_eq!(spaces.current().id, "home");
    assert!(spaces.go("chart"));
    spaces
        .apply(SlotAction::Toggle { slot: Slot::Right }, &registry())
        .expect("the text");
    assert!(spaces.go("home"));
    assert!(!spaces.go("mixer"), "no such space");
    assert_eq!(spaces.current().id, "home");
    assert!(spaces.go("chart"));
    assert_eq!(spaces.current().layout.right.showing(), Some("text"), "kept while away");
}

#[test]
fn a_narrow_window_lets_the_right_panel_go_then_the_left() {
    let mut both = chart();
    both.right.shown = true;
    assert_eq!(both.fitted(1440.0), both, "room for all three");
    let narrow = both.fitted(900.0);
    assert_eq!(
        (narrow.left.showing(), narrow.right.showing()),
        (Some("palette"), None),
        "the right goes first"
    );
    let phone = both.fitted(500.0);
    assert_eq!((phone.left.showing(), phone.right.showing()), (None, None), "then the left");
    assert_eq!(phone.toolbar, both.toolbar, "the rows stay");
}

#[test]
fn the_record_button_says_what_it_will_do() {
    assert_eq!(record_title(true, 3), "Stop recording");
    assert_eq!(record_title(false, 0), "Record (arm a track first)");
    assert_eq!(record_title(false, 2), "Record (2 armed)");
}

fn drawn(layout: Layout) -> String {
    #[component]
    fn Window(layout: Layout) -> Element {
        rsx! {
            Frame { title: "Keyflow", layout, registry: registry(),
                control_bar: rsx! { span { "the transport" } },
                span { "the engraved chart" }
            }
        }
    }
    let mut dom = VirtualDom::new_with_props(Window, WindowProps { layout });
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn the_frame_draws_each_slot_as_its_layout_says() {
    let html = drawn(chart());
    for shown in ["the transport", "note values", "the palette", "the engraved chart", "bar 1 beat 1"] {
        assert!(html.contains(shown), "{shown} drawn: {html}");
    }
    assert!(!html.contains("the text"), "the hidden right panel isn't drawn");
    let order = |what: &str| html.find(what).unwrap_or_else(|| panic!("{what} drawn"));
    assert!(
        order("the transport") < order("note values"),
        "the toolbar row under the control bar"
    );
    assert!(order("the palette") < order("the engraved chart"), "the palette left of the centre");
    assert!(order("the engraved chart") < order("bar 1 beat 1"), "the status at the foot");
}

#[test]
fn the_last_sidebar_hidden_leaves_the_centre_as_it_was_built() {
    use std::cell::Cell;
    thread_local! {
        static BUILT: Cell<u32> = const { Cell::new(0) };
        static HIDDEN: Cell<bool> = const { Cell::new(false) };
    }
    #[component]
    fn Centre() -> Element {
        use_hook(|| BUILT.set(BUILT.get() + 1));
        rsx! { span { "the engraved chart" } }
    }
    fn window() -> Element {
        let layout = if HIDDEN.get() { Layout::CENTRE_ONLY } else { chart() };
        rsx! {
            Frame { title: "Keyflow", layout, registry: registry(), control_bar: rsx! {}, Centre {} }
        }
    }
    let mut dom = VirtualDom::new(window);
    dom.rebuild_in_place();
    HIDDEN.set(true);
    dom.mark_dirty(ScopeId::APP);
    dom.render_immediate(&mut dioxus::core::NoOpMutations);
    assert!(!dioxus_ssr::render(&dom).contains("data-slot"), "the sidebars are gone");
    assert_eq!(BUILT.get(), 1, "built once");
}

#[test]
fn the_centre_alone_is_drawn_with_no_slots() {
    let html = drawn(Layout::CENTRE_ONLY);
    assert!(html.contains("the engraved chart"));
    assert!(!html.contains("data-slot"), "no slot drawn: {html}");
}

#[test]
fn a_tempo_is_shown_and_typed_in_its_note() {
    assert_eq!(shown_bpm(120.0, NoteValue::Eighth), 240.0);
    assert_eq!(typed_bpm("240", NoteValue::Eighth), Some(120.0));
    assert_eq!(typed_bpm("90", NoteValue::DottedQuarter), Some(135.0));
    assert_eq!(typed_bpm("fast", NoteValue::Quarter), None);
    assert_eq!(NoteValue::counted_in(6, 8), NoteValue::DottedQuarter);
    for (top, bottom) in [(4, 4), (3, 8), (7, 8), (6, 4)] {
        assert_eq!(NoteValue::counted_in(top, bottom), NoteValue::Quarter, "{top}/{bottom}");
    }
    assert_eq!(typed_bpm("900", NoteValue::Quarter), None);
}

/// The song's display alone, nothing it asks for done.
#[component]
fn Displayed(bpm: f64, key_name: &'static str) -> Element {
    rsx! {
        SongDisplay {
            song: Song {
                bpm,
                home_bpm: bpm,
                numerator: 4,
                denominator: 4,
                key: key_name.to_owned(),
                note: NoteValue::Quarter,
            },
            asks: Asks {
                note: None,
                tempo: EventHandler::new(|_: f64| {}),
                held: None,
                meter: EventHandler::new(|_: (u16, u16)| {}),
                key: EventHandler::new(|_: String| {}),
                typed: None,
            },
        }
    }
}

fn displayed(bpm: f64, key_name: &'static str) -> String {
    let mut dom = VirtualDom::new_with_props(Displayed, DisplayedProps { bpm, key_name });
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn the_tempo_is_drawn_with_the_decimals_it_has() {
    for (bpm, says) in [(160.0, ">160<"), (127.5, ">127.5<"), (127.25, ">127.25<")] {
        let html = displayed(bpm, "C");
        assert!(html.contains(says), "{bpm}: {html}");
    }
}

#[test]
fn a_song_with_no_key_says_key_and_draws_no_chip() {
    let (without, with) = (displayed(120.0, ""), displayed(120.0, "F#m"));
    assert!(without.contains(">Key<") && !without.contains(crate::look::RAISED), "{without}");
    assert!(with.contains(">F#<") && with.contains(crate::look::RAISED), "{with}");
}

#[test]
fn a_double_click_takes_the_tempo_back_to_the_songs_or_120() {
    assert_eq!(home_bpm(96.0), 96.0);
    assert_eq!(home_bpm(0.0), 120.0, "no tempo that plays");
    assert_eq!(home_bpm(f64::NAN), 120.0);
}

#[test]
fn a_time_signature_is_typed_as_top_over_bottom() {
    assert_eq!(typed_meter("7/8"), Some((7, 8)));
    assert_eq!(typed_meter(" 4 / 4 "), Some((4, 4)));
    assert_eq!(typed_meter("4/3"), None);
    assert_eq!(typed_meter("four"), None);
}

#[test]
fn a_second_press_soon_and_near_an_undragged_one_is_a_double_press() {
    use crate::song::{Press, double_press};
    use std::time::Duration;
    let first = Press {
        at: (100.0, 40.0),
        when: web_time::Instant::now(),
        dragged: false,
    };
    let after = |ms, dx: f64| Press {
        at: (100.0 + dx, 40.0),
        when: first.when + Duration::from_millis(ms),
        dragged: false,
    };
    assert!(double_press(Some(first), after(150, 1.0)), "soon and near");
    assert!(!double_press(None, after(150, 0.0)), "a first press is never a double");
    assert!(!double_press(Some(first), after(900, 0.0)), "too late: two single presses");
    assert!(!double_press(Some(first), after(150, 30.0)), "too far");
    assert!(
        !double_press(Some(Press { dragged: true, ..first }), after(150, 0.0)),
        "the first press dragged the value"
    );
}
