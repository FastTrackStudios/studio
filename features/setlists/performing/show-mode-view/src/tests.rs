//! What the page says of what the engine answers, and the page drawn and
//! pressed with no screen, phone, tablet and computer.

use std::cell::RefCell;
use std::rc::Rc;

use headless_window::Headless;
use show_log::Cause;
use show_log::report::{GapReport, ShowReport, SongReport};
use show_mode::{
    Mode as InMode, ShowModeNow,
    check::{Finding as Found, Report},
};
use show_recording::{Rolling, ShowRecordingNow};
use standby::{Files, Link, Role, Standby, StandbySettings, Why};

use super::*;
use crate::model::{Given, shown};

fn finding(severity: Severity, what: &str, place: &str) -> Found {
    Found {
        severity,
        what: what.into(),
        place: place.into(),
        fix: "Do something about it".into(),
    }
}

/// A set checked, with something of each kind, and a show played before.
fn rehearsing() -> Given {
    Given {
        set: true,
        mode: ShowModeNow {
            report: Some(Report {
                set: "Friday".into(),
                findings: vec![
                    finding(Severity::Blocks, "Two recordings are missing", "Closer"),
                    finding(Severity::Warns, "Its MIDI keyboard isn't plugged in", "Keys"),
                    finding(Severity::Notes, "Files are being found", ""),
                ],
                measured_at: 0,
                headroom: Some(62),
            }),
            ..ShowModeNow::default()
        },
        recording: ShowRecordingNow {
            minutes_left: Some(600),
            last: Some("/shows/friday".into()),
            ..ShowRecordingNow::default()
        },
        report: Some(ShowReport {
            set: "Friday".into(),
            started: 10_000,
            seconds: 3_725.0,
            songs: vec![
                SongReport {
                    title: "Opener".into(),
                    seconds: 245.0,
                    ..SongReport::default()
                },
                SongReport {
                    title: "Skipped".into(),
                    seconds: 0.2,
                    ..SongReport::default()
                },
            ],
            gaps: vec![GapReport {
                at: 75_000,
                song: "Opener".into(),
                count: 1,
                cause: Cause::DiskLate,
            }],
            ..ShowReport::default()
        }),
        refused: None,
        now: 100_000,
        ..Given::default()
    }
}

/// The show on for 65 s, and recorded.
fn on() -> Given {
    let mut given = rehearsing();
    given.mode.mode = InMode::Show { since: 35_000 };
    given.recording.rolling = Some(Rolling {
        seconds: 61,
        channels: 18,
        ..Rolling::default()
    });
    given
}

#[test]
fn the_check_says_what_stops_the_show_first() {
    let page = shown(rehearsing());
    assert_eq!(
        page.checked.as_deref(),
        Some("1 thing stops the show · its heaviest song leaves 62% of the computer free")
    );
    assert_eq!(page.found.len(), 3);
    assert_eq!(page.since, None);
    let mut clean = rehearsing();
    clean.mode.report = Some(Report::default());
    assert_eq!(shown(clean).checked.as_deref(), Some("Nothing found: it's ready"));
}

#[test]
fn the_last_show_is_its_songs_and_what_went_wrong() {
    let last = shown(rehearsing()).last.unwrap();
    assert_eq!(last.summary, "1:02:05 · 1 song · 1 dropout · it was cut off");
    assert_eq!(last.gaps, ["1:05 in Opener: the disk was slow"]);
    assert_eq!((last.songs.len(), last.songs[0].length.as_str()), (1, "4:05"));
    let now = shown(on()).last.unwrap();
    assert_eq!(
        (now.title.as_str(), now.summary.as_str()),
        ("So far", "1:02:05 · 1 song · 1 dropout")
    );
}

#[test]
fn the_recording_says_how_long_it_is_and_how_long_the_disk_lasts() {
    let page = shown(on());
    assert_eq!(page.since.as_deref(), Some("1:05"));
    assert_eq!(page.recording.length.as_deref(), Some("1:01"));
    assert_eq!(page.recording.takes, "18 channels · room for 10 hours");
    assert_eq!(page.recording.trouble, None);
    let mut slow = on();
    slow.recording.rolling.as_mut().unwrap().dropped = 9;
    assert!(shown(slow).recording.trouble.is_some());
    assert_eq!(
        shown(rehearsing()).recording.takes,
        "every input, and the house · room for 10 hours"
    );
}

#[derive(Clone, Default)]
struct Asked(Rc<RefCell<Vec<Ask>>>);

impl PartialEq for Asked {
    fn eq(&self, other: &Asked) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Host(page: Shown, width: f64, asked: Asked) -> Element {
    let shown = use_signal(|| page);
    rsx! {
        div { style: "position:absolute; inset:0; background:#141518; --accent:#262626;",
            ShowPage { shown, width, back: true, on_ask: move |ask| asked.0.borrow_mut().push(ask) }
        }
    }
}

fn drawn(given: Given, size: (u32, u32)) -> (Headless, Asked) {
    let asked = Asked::default();
    let props = HostProps {
        page: shown(given),
        width: f64::from(size.0),
        asked: asked.clone(),
    };
    let mut window = Headless::new(VirtualDom::new_with_props(Host, props), size, 0.0);
    for now in 1..5 {
        window.settle(f64::from(now));
    }
    (window, asked)
}

fn press(window: &mut Headless, name: &str) {
    let at = window
        .middle(&format!("[data-show={name}]"))
        .unwrap_or_else(|| panic!("{name} is there"));
    window.down(at, 1_000.0);
    window.up(at, 1_040.0);
    window.settle(1_041.0);
}

const SIZES: [(&str, (u32, u32)); 3] = [("one", (390, 1_400)), ("two", (820, 1_024)), ("two", (1_440, 900))];

#[test]
fn every_size_starts_ends_and_records_a_show_with_a_finger() {
    let states = [
        (
            "before",
            rehearsing(),
            vec!["back", "enter", "check", "record", "marker", "with-show", "import"],
        ),
        ("on", on(), vec!["back", "leave", "check", "stop", "marker", "with-show"]),
    ];
    for (columns, size) in SIZES {
        for (state, given, names) in states.clone() {
            let (mut window, asked) = drawn(given, size);
            if let Some(folder) = std::env::var_os("PHONE_PICTURES") {
                let to = std::path::Path::new(&folder).join(format!("a59-1038-show-{state}-{}.png", size.0));
                headless_window::write_png(&to, &window.pixels()).expect("written");
            }
            assert!(
                window.find(&format!("[data-show-page={columns}]")).is_some(),
                "{size:?} is {columns}"
            );
            for name in &names {
                let (x, _, width, height) = window
                    .find(&format!("[data-show={name}]"))
                    .unwrap_or_else(|| panic!("{size:?}, {state}: {name}"));
                assert!(height >= 48.0 && width >= 48.0, "{size:?}: {name} is {width} by {height}");
                assert!(x >= 0.0 && x + width <= size.0 as f32, "{size:?}: {name} is all there across");
            }
            press(&mut window, names[1]);
            press(&mut window, "marker");
            let mode = if state == "on" {
                ShowModeAction::LeaveShow
            } else {
                ShowModeAction::EnterShow
            };
            let marker = ShowRecordingAction::DropMarker { name: None, color: None };
            assert_eq!(*asked.0.borrow(), [Ask::Mode(mode), Ask::Recording(marker)], "{size:?}, {state}");
        }
    }
}

/// How far apart `name`'s ground and its words are in brightness (WCAG's).
fn contrast(window: &mut Headless, name: &str) -> f64 {
    let (left, top, width, height) = window.find(&format!("[data-show={name}]")).expect("it's there");
    let picture = window.pixels();
    let light = |x: usize, y: usize| {
        let at = (y * picture.width as usize + x) * 4;
        let part = |n: usize| (f64::from(picture.rgba[at + n]) / 255.0).powf(2.2);
        0.2126 * part(0) + 0.7152 * part(1) + 0.0722 * part(2)
    };
    let inside = |from: f32, long: f32| (from + 8.0) as usize..(from + long - 8.0) as usize;
    let all = inside(top, height).flat_map(|y| inside(left, width).map(move |x| (x, y)));
    let (dark, bright) = all
        .map(|(x, y)| light(x, y))
        .fold((1.0, 0.0), |(dark, bright), one| (one.min(dark), one.max(bright)));
    (bright + 0.05) / (dark + 0.05)
}

/// A computer's window has an `--accent` of its own, a dark ground: the
/// start was dark on it.
#[test]
fn the_start_can_be_read_whatever_the_window_calls_its_accent() {
    let checking = Given {
        mode: ShowModeNow {
            checking: true,
            ..ShowModeNow::default()
        },
        ..rehearsing()
    };
    for (state, given) in [("ready", rehearsing()), ("no set", Given::default()), ("checking", checking)] {
        let (mut window, _) = drawn(given, SIZES[1].1);
        let contrast = contrast(&mut window, "enter");
        assert!(contrast >= 4.5, "{state}: {contrast:.1}");
    }
}

#[test]
fn nothing_starts_with_no_set_open() {
    let (mut window, asked) = drawn(Given::default(), SIZES[0].1);
    press(&mut window, "enter");
    press(&mut window, "check");
    assert_eq!(*asked.0.borrow(), []);
    press(&mut window, "with-show");
    let on = ShowRecordingAction::SetWithShow { on: true };
    assert_eq!(*asked.0.borrow(), [Ask::Recording(on)]);
}

#[test]
fn why_it_didnt_start_is_said_on_the_page() {
    let mut given = rehearsing();
    given.refused = Some("the show can't start yet".into());
    let (window, _) = drawn(given, SIZES[1].1);
    assert!(window.find("[data-show-refused]").is_some());
}

fn standing(role: Role, link: Link) -> Given {
    let mut given = rehearsing();
    given.standby = Standby {
        role,
        link,
        settings: StandbySettings {
            main: "stage-left".into(),
            ..StandbySettings::default()
        },
        ..Standby::default()
    };
    given
}

/// Read across a stage: is the other computer there, are the songs its own,
/// and whose turn is it.
#[test]
fn the_backup_says_how_the_other_computer_is_and_whose_turn_it_is() {
    let heard = Link::Heard { behind_ms: Some(-0.4) };
    let mut given = standing(Role::Standby, heard.clone());
    given.standby.files = Files::Differ {
        songs: ["One", "Two", "Three", "Four"].map(String::from).to_vec(),
    };
    let backup = shown(given).backup;
    assert_eq!(
        (backup.says.as_str(), backup.well),
        ("Playing along with stage-left, 0 ms apart", true)
    );
    assert_eq!(
        backup.differs.as_deref(),
        Some("Not the same as on stage-left: One, Two and 2 more")
    );
    let quiet = shown(standing(Role::Standby, Link::Quiet { ms: 740 })).backup;
    assert_eq!((quiet.says.as_str(), quiet.well), ("stage-left hasn't been heard for 0.7 s", false));
    let over = |link| {
        standing(
            Role::TookOver {
                why: Why::Quiet { ms: 1_000 },
            },
            link,
        )
    };
    let lost = shown(over(Link::Quiet { ms: 9_000 })).backup;
    assert_eq!(
        (lost.turn, lost.stays.as_deref()),
        (model::Turn::Ours, Some("stage-left isn't heard"))
    );
    let mut playing = over(heard.clone());
    playing.playing = true;
    assert_eq!(shown(playing).backup.stays.as_deref(), Some("Stop first"));
    assert_eq!(shown(over(heard)).backup.stays, None);
}

#[test]
fn a_show_is_taken_over_by_two_presses_and_given_back_by_one() {
    let heard = Link::Heard { behind_ms: None };
    for (_, size) in SIZES {
        let (mut window, asked) = drawn(standing(Role::Standby, heard.clone()), size);
        for name in ["take-over", "stand-alone", "automatic"] {
            let (x, _, width, height) = window.find(&format!("[data-show={name}]")).expect(name);
            assert!(height >= 48.0 && x + width <= size.0 as f32, "{size:?}: {name}");
        }
        if let Some(folder) = std::env::var_os("PHONE_PICTURES") {
            let to = std::path::Path::new(&folder).join(format!("a59-1050-backup-{}.png", size.0));
            headless_window::write_png(&to, &window.pixels()).expect("written");
        }
        press(&mut window, "take-over");
        assert_eq!(*asked.0.borrow(), [], "a hand may have slipped");
        press(&mut window, "take-over");
        assert_eq!(*asked.0.borrow(), [Ask::Standby(StandbyAction::TakeOver)]);
    }
    let over = standing(Role::TookOver { why: Why::Asked }, heard);
    let (mut window, asked) = drawn(over, SIZES[0].1);
    press(&mut window, "give-back");
    assert_eq!(*asked.0.borrow(), [Ask::Standby(StandbyAction::GiveBack)]);
    // Alone, the one before is offered again.
    let (mut window, asked) = drawn(standing(Role::Alone, Link::Waiting), SIZES[0].1);
    press(&mut window, "stand-by");
    let by = Ask::StandBy {
        main: "stage-left".into(),
        pass: String::new(),
    };
    press(&mut window, "automatic");
    let by_itself = Ask::Standby(StandbyAction::SetPolicy {
        automatic: true,
        quiet_ms: 1_000,
        tone: None,
    });
    assert_eq!(*asked.0.borrow(), [by, by_itself]);
}
