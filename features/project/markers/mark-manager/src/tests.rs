//! What each gesture sends, with plain marks; and the table pressed with no
//! screen.

use std::{cell::RefCell, rc::Rc};

use headless_window::Headless;
use marker::roles::{LANE_NAMES, SECTIONS_LANE, SONG_LANE};
use marker::{Marker, Marks, Region, Role};
use timeline::{Pick, Timeline};

use super::*;

const SONG: MarkId = MarkId(1);
const VERSE: MarkId = MarkId(2);
const CHORUS: MarkId = MarkId(3);
const IDEA: MarkId = MarkId(4);
const START: MarkId = MarkId(5);
const NOTE: MarkId = MarkId(6);

/// Two sections in a song, one stretch of someone's own, the song's start
/// and a note. At 120, a bar is 2 s.
fn song() -> ProjectState {
    let region = |id, start, end, name: &str, lane| Region {
        lane,
        ..Region::new(id, start, end, name)
    };
    let mut song = ProjectState::default();
    song.marks = Marks::from_parts(
        [
            Marker::new(START, 0.0, Role::SongStart.name()),
            Marker::new(NOTE, 5.0, "Watch the drummer"),
        ],
        [
            region(SONG, 0.0, 32.0, "Lantern", Some(SONG_LANE)),
            region(VERSE, 0.0, 16.0, "Verse", Some(SECTIONS_LANE)),
            region(CHORUS, 16.0, 32.0, "Chorus", Some(SECTIONS_LANE)),
            region(IDEA, 8.0, 20.0, "Try half time", Some(3)),
        ],
        LANE_NAMES.map(String::from).into_iter().chain(["Ideas".to_owned()]),
    );
    song
}

fn row(id: MarkId) -> Row {
    rows(&song().marks, &[]).into_iter().find(|row| row.id == id).expect("listed")
}

fn ids(rows: &[Row]) -> Vec<MarkId> {
    rows.iter().map(|row| row.id).collect()
}

/// `actions` on `song`.
fn after(song: &ProjectState, actions: &[Action]) -> ProjectState {
    let marks = actions.iter().filter_map(Action::project).collect::<Vec<_>>();
    song.apply_all(&marks).expect("the song takes it")
}

#[test]
fn every_mark_is_a_row_by_time_saying_what_it_is() {
    let song = song();
    let listed = rows(&song.marks, &[CHORUS]);
    assert_eq!(ids(&listed), [SONG, VERSE, START, NOTE, IDEA, CHORUS]);
    let kinds: Vec<_> = listed.iter().map(|row| row.kind.label()).collect();
    assert_eq!(kinds, ["Song", "Section", "Song start", "Marker", "Region", "Section"]);
    assert_eq!(listed[2].name, "", "its role isn't a label");
    assert_eq!(listed[4].lane_name, "Ideas");
    assert!(listed[5].selected && !listed[0].selected);
}

#[test]
fn a_filter_finds_by_name_kind_and_lane() {
    let listed = rows(&song().marks, &[]);
    assert_eq!(ids(&filtered(&listed, "ideas half", Which::All)), [IDEA]);
    assert_eq!(ids(&filtered(&listed, "start", Which::All)), [START]);
    assert_eq!(ids(&filtered(&listed, "", Which::Sections)), [VERSE, CHORUS]);
    assert_eq!(ids(&filtered(&listed, "", Which::Markers)), [START, NOTE]);
}

#[test]
fn a_place_is_typed_as_a_bar_or_a_time() {
    let tempo = song().tempo;
    assert_eq!((place(&tempo, 16.0), place(&tempo, 5.25)), ("9.1".to_owned(), "3.3.50".to_owned()));
    for (typed, at) in [
        ("9", 16.0),
        ("9.1", 16.0),
        ("3.3.50", 5.25),
        ("0:05.25", 5.25),
        ("1:00", 60.0),
        (" 5.25s ", 5.25),
    ] {
        let placed = placed(&tempo, typed).unwrap_or_else(|| panic!("{typed}"));
        assert!((placed - at).abs() < 1e-6, "{typed}: {placed}");
    }
    for typed in ["", "soon", "1:75", "1.2.3.4", "-3", "s"] {
        assert_eq!(placed(&tempo, typed), None, "{typed}");
    }
    assert_eq!(clock(65.25), "1:05.250");
}

#[test]
fn a_mark_moves_to_what_was_typed_or_says_why_not() {
    let song = song();
    let moved = |id, end, typed: &str| moved(&song.tempo, &row(id), end, typed);
    let there = after(&song, &moved(IDEA, End::End, "13").expect("placed"));
    assert_eq!(there.marks.region(IDEA).map(|region| (region.start, region.end)), Some((8.0, 24.0)));
    let there = after(&song, &moved(NOTE, End::Start, "2.1").expect("placed"));
    assert_eq!(there.marks.marker(NOTE).map(|marker| marker.at), Some(2.0));
    assert_eq!(moved(NOTE, End::Start, "3.3"), Ok(Vec::new()), "typed back as shown");
    assert!(moved(IDEA, End::End, "2").is_err());
    assert!(moved(IDEA, End::End, "later").is_err());
}

#[test]
fn a_kind_is_given_once_and_taken_back() {
    let song = song();
    assert!(
        made(&song.marks, &row(NOTE), Kind::Role(Role::SongStart)).is_err(),
        "the song has a start"
    );
    assert!(made(&song.marks, &row(IDEA), Kind::Section).is_err(), "over the verse");
    let end = after(&song, &made(&song.marks, &row(NOTE), Kind::Role(Role::SongEnd)).expect("free"));
    let ended = rows(&end.marks, &[]).into_iter().find(|row| row.id == NOTE).expect("there");
    assert_eq!(ended.kind, Kind::Role(Role::SongEnd));
    let plain = after(&end, &made(&end.marks, &ended, Kind::Marker).expect("always"));
    assert_eq!(plain.marks.marker(NOTE).map(|marker| marker.name.as_str()), Some(""));
    let plain = after(&song, &made(&song.marks, &row(VERSE), Kind::Region).expect("always"));
    assert_eq!(ids(&filtered(&rows(&plain.marks, &[]), "", Which::Sections)), [CHORUS]);
}

#[test]
fn a_press_picks_one_adds_one_or_a_stretch_of_the_rows_listed() {
    let listed = [VERSE, NOTE, IDEA, CHORUS];
    let picked = |how, anchor, id| match press(id, how, anchor, &listed) {
        (Action::Timeline(TimelineAction::SelectMarks { marks, how }), anchor) => (marks, how, anchor),
        other => panic!("{other:?}"),
    };
    assert_eq!(picked(Press::Only, Some(IDEA), NOTE), (vec![NOTE], Pick::Only, NOTE));
    assert_eq!(picked(Press::Toggle, Some(IDEA), NOTE), (vec![NOTE], Pick::Toggle, NOTE));
    assert_eq!(picked(Press::Range, Some(IDEA), VERSE), (vec![VERSE, NOTE, IDEA], Pick::Only, IDEA));
    assert_eq!(
        picked(Press::Range, Some(SONG), VERSE),
        (vec![VERSE], Pick::Only, VERSE),
        "the anchor isn't listed"
    );
}

#[test]
fn several_are_coloured_moved_and_deleted_together() {
    let song = song();
    let both = [row(NOTE), row(IDEA)];
    let there = after(&song, &coloured(&both, Some(0xff_00_00)));
    assert_eq!(there.marks.marker(NOTE).and_then(|marker| marker.color), Some(0xff_00_00));
    assert_eq!(there.marks.region(IDEA).and_then(|region| region.color), Some(0xff_00_00));
    let there = after(&song, &on_lane(&both, 4));
    assert_eq!(
        lanes(&there.marks, &[4]).last(),
        Some(&Lane {
            lane: 4,
            name: String::new(),
            marks: 2,
            shown: false
        })
    );
    let there = after(&song, &removed(&both));
    assert_eq!((there.marks.marker(NOTE), there.marks.region(IDEA)), (None, None));
}

#[test]
fn a_lane_added_is_after_the_last_and_the_songs_three() {
    for (song, lane) in [(song(), 4), (ProjectState::default(), 3)] {
        let there = after(&song, &[another_lane(&song.marks)]);
        assert_eq!(lane_name(&there.marks, lane), format!("Lane {}", lane + 1));
    }
}

/// The song and this window's timeline, edited by what the table asks for.
#[derive(Clone, Default)]
struct Held(Rc<RefCell<(ProjectState, Timeline, usize)>>);

impl PartialEq for Held {
    fn eq(&self, other: &Held) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Bench(held: Held, width: u32, height: u32) -> Element {
    let mut again = use_signal(|| 0);
    let _ = again();
    let (project, timeline) = {
        let held = held.0.borrow();
        (held.0.clone(), held.1.clone())
    };
    rsx! {
        div { style: "width:{width}px;height:{height}px;display:flex;",
            MarkManager {
                project,
                selected: timeline.presence.marks,
                hidden: timeline.view.mark_lanes_hidden,
                execute: move |actions: Vec<Action>| {
                    let mut held = held.0.borrow_mut();
                    held.0 = after(&held.0, &actions);
                    for action in &actions {
                        if let Action::Timeline(action) = action {
                            held.1 = held.1.apply(action).expect("the window takes it");
                        }
                    }
                    held.2 += 1;
                    again += 1;
                },
            }
        }
    }
}

fn opened(size: (u32, u32)) -> (Headless, Held) {
    let held = Held::default();
    held.0.borrow_mut().0 = song();
    let props = BenchProps {
        held: held.clone(),
        width: size.0,
        height: size.1,
    };
    let mut window = Headless::new(VirtualDom::new_with_props(Bench, props), size, 0.0);
    window.settle(0.0);
    (window, held)
}

fn press_on(window: &mut Headless, what: &str) {
    let at = window.middle(what).unwrap_or_else(|| panic!("{what}"));
    window.down(at, 10.0);
    window.up(at, 20.0);
    window.settle(30.0);
}

#[test]
fn a_mark_is_picked_in_the_table_and_edited_at_its_foot() {
    for (name, size) in [("desktop", (760, 520)), ("phone", (402, 874))] {
        let (mut window, held) = opened(size);
        press_on(&mut window, "[data-mark-lanes]");
        press_on(&mut window, "[data-mark-row=\"4\"]");
        if let Some(folder) = std::env::var_os("PHONE_PICTURES") {
            let to = std::path::Path::new(&folder).join(format!("a69-1095-manager-{name}.png"));
            headless_window::write_png(&to, &window.pixels()).expect("written");
        }
        assert_eq!(held.0.borrow().1.presence.marks, [IDEA]);
        let steps = held.0.borrow().2;
        press_on(&mut window, "[data-choice=\"kind-Section\"]");
        assert_eq!(held.0.borrow().2, steps, "over the verse: refused");
        assert!(window.middle("[data-mark-refused]").is_some(), "and it says so");
        press_on(&mut window, "[data-mark-colour=\"559bea\"]");
        press_on(&mut window, "[data-choice=\"lane-MARKS\"]");
        let idea = held.0.borrow().0.marks.region(IDEA).cloned().expect("there");
        assert_eq!((idea.color, idea.lane), (Some(0x55_9b_ea), Some(2)));
        press_on(&mut window, "[data-mark-lane=\"1\"] .fts-w-tick");
        assert_eq!(held.0.borrow().1.view.mark_lanes_hidden, [1], "the sections, hidden in this window");
        press_on(&mut window, "[data-mark-remove]");
        assert_eq!(held.0.borrow().0.marks.region(IDEA), None);
    }
}
