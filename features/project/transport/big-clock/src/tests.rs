//! What the clock says over plain songs, and the clock pressed with no
//! screen.

use std::{cell::RefCell, rc::Rc};

use headless_window::Headless;
use marker::{MarkId, Marks, Region};
use tempo_map::{TempoMap, TempoPoint, TimeSignature};
use timeline::{FrameRate, RulerMode};

use super::*;

const COUNTING: Counting = Counting {
    clock: Clock {
        main: RulerMode::Bars,
        second: RulerMode::Time,
    },
    sample_rate: 48_000,
    frames: FrameRate::Pal25,
};

/// At 120 in 4/4 a bar is 2 s: two bars with no section, a verse of four
/// and a chorus of four.
fn song() -> ProjectState {
    let region = |id, start, end, name| Region {
        color: Some(0x3b82f6),
        ..Region::new(MarkId(id), start, end, name)
    };
    let mut song = ProjectState::default();
    song.tempo = TempoMap::constant(120.0, TimeSignature::default());
    song.marks = Marks::from_parts([], [region(1, 4.0, 12.0, "Verse"), region(2, 12.0, 20.0, "Chorus")], []);
    song
}

fn at(song: &ProjectState, seconds: f64) -> Reading {
    read(&sections(song), &song.tempo, seconds, COUNTING)
}

#[test]
fn the_clock_reads_bars_and_time_at_once() {
    let now = at(&song(), 5.25);
    assert_eq!((now.main.as_str(), now.second.as_str()), ("3.3.50", "0:05.250"));
    assert_eq!((now.bpm.as_str(), now.meter.as_str()), ("120", "4/4"));
    assert_eq!(now.section.as_deref(), Some("Verse"));
}

#[test]
fn two_bars_before_the_chorus_says_two_bars_left() {
    let song = song();
    let left = |seconds| at(&song, seconds).next.map(|next| (next.name, next.bars_left));
    let chorus = |bars| Some(("Chorus".to_owned(), bars));
    assert_eq!(left(8.0), chorus(2));
    assert_eq!(left(9.9), chorus(2), "that bar isn't over");
    assert_eq!(left(10.0), chorus(1));
    assert_eq!(left(11.9), chorus(1));
    assert_eq!(left(0.0), Some(("Verse".to_owned(), 2)), "counting in to the first");
}

#[test]
fn the_last_section_has_no_next() {
    let song = song();
    assert_eq!(at(&song, 14.0).next, None);
    let after = at(&song, 30.0);
    assert_eq!((after.section, after.next), (None, None));
    let bare = at(&ProjectState::default(), 3.0);
    assert_eq!((bare.section, bare.next), (None, None), "a song with no sections");
}

#[test]
fn a_change_of_meter_and_tempo_inside_a_section_is_counted() {
    let mut song = song();
    // From 8 s in 3/4 at 90: a bar is 2 s still, and the chorus two away.
    let change = TempoPoint {
        signature: Some(TimeSignature {
            numerator: 3,
            denominator: 4,
        }),
        ..TempoPoint::new(8.0, 90.0)
    };
    song.tempo = TempoMap::from_points(120.0, TimeSignature::default(), [change]);
    let (before, now) = (at(&song, 7.9), at(&song, 8.0));
    assert_eq!((before.bpm.as_str(), before.meter.as_str()), ("120", "4/4"));
    assert_eq!((now.bpm.as_str(), now.meter.as_str()), ("90", "3/4"));
    assert_eq!(before.next.map(|next| next.bars_left), Some(3));
    assert_eq!(now.next.map(|next| next.bars_left), Some(2));
}

#[test]
fn it_is_as_large_as_its_panel_lets_it_be() {
    let across_a_room = size((1920.0, 1080.0), 7);
    assert!(across_a_room > 400.0, "{across_a_room}");
    let panel = size((320.0, 200.0), 7);
    assert!(panel * FIGURE * 7.0 <= 320.0 && panel > 60.0, "{panel}");
    let strip = size((900.0, 60.0), 7);
    assert!(strip <= 60.0 * 0.72 && strip > 40.0, "{strip}");
}

/// What the clock asked for.
#[derive(Clone, Default)]
struct Asked(Rc<RefCell<Vec<Clock>>>);

impl PartialEq for Asked {
    fn eq(&self, other: &Asked) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Host(asked: Asked) -> Element {
    let project = use_signal(song);
    let playhead = use_signal(|| 8.5_f32);
    let mut counting = use_signal(|| COUNTING);
    rsx! {
        div { style: "position:absolute; inset:0;",
            BigClock {
                project,
                playhead,
                counting: counting(),
                onclock: move |clock| {
                    asked.0.borrow_mut().push(clock);
                    counting.write().clock = clock;
                },
            }
        }
    }
}

#[test]
fn a_press_on_a_line_counts_the_next_way_at_every_size() {
    for (name, size) in [("panel", (480, 260)), ("strip", (900, 72)), ("phone", (402, 874))] {
        let asked = Asked::default();
        let mut window = Headless::new(VirtualDom::new_with_props(Host, HostProps { asked: asked.clone() }), size, 0.0);
        for now in 1..5 {
            window.settle(f64::from(now));
        }
        if let Some(folder) = std::env::var_os("PHONE_PICTURES") {
            let to = std::path::Path::new(&folder).join(format!("a69-1096-clock-{name}.png"));
            headless_window::write_png(&to, &window.pixels()).expect("written");
        }
        for line in ["main", "second"] {
            let (x, _, width, _) = window
                .find(&format!("[data-clock={line}]"))
                .unwrap_or_else(|| panic!("{name}: {line}"));
            assert!(x >= 0.0 && x + width <= size.0 as f32, "{name}: {line} is all there");
            let at = window.middle(&format!("[data-clock={line}]")).expect("there");
            window.down(at, 10.0);
            window.up(at, 20.0);
            window.settle(30.0);
        }
        let asked: Vec<_> = asked.0.borrow().iter().map(|clock| (clock.main, clock.second)).collect();
        assert_eq!(
            asked,
            [(RulerMode::Frames, RulerMode::Time), (RulerMode::Frames, RulerMode::Samples)],
            "{name}"
        );
    }
}
