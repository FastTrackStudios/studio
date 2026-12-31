//! What the page says over plain songs, what each press asks for, and the
//! page drawn and pressed with no screen, phone, tablet and computer.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use headless_window::Headless;
use marker::{MarkId, Marks, Region};
use mixer::{Mixer, Strip};
use project::ProjectState;
use set_playback::{Prepared, PreparedSong, SetPrepared, SongId};
use setlist::{EntryId, Hearing, MoveTo, Pad, Performance, QueuedMove, SetlistId, StemMix, When};
use tempo_map::{TempoMap, TimeSignature};
use track::{Track, TrackId, Tracks};

use super::*;
use crate::model::{Given, Now, Queued, Ready, Song, shown};

/// At 120 in 4/4 a bar is 2 s: a verse and a chorus of four bars each, then
/// an outro of two. A click, a guide and a count of its own, drums, and a
/// bass the song itself has muted.
fn song() -> ProjectState {
    let region = |id, start, end, name| Region::new(MarkId(id), start, end, name);
    let tracks = ["Click", "Count", "Guide", "Drums", "Bass"];
    let tracks = Tracks::from_tracks((1..).zip(tracks).map(|(id, name)| Track::new(TrackId(id), name)));
    let muted = Strip {
        muted: true,
        ..Strip::default()
    };
    let mut song = ProjectState::default();
    song.tempo = TempoMap::constant(120.0, TimeSignature::default());
    song.marks = Marks::from_parts(
        [],
        [
            region(1, 0.0, 8.0, "Verse"),
            region(2, 8.0, 16.0, "Chorus"),
            region(3, 16.0, 20.0, "Outro"),
        ],
        [],
    );
    song.mixer = Mixer::from_parts(Strip::default(), [(TrackId(5), muted)], &tracks);
    song.tracks = tracks;
    song
}

fn performance() -> Performance {
    Performance {
        setlist: SetlistId("set".into()),
        current: EntryId(1),
        live: true,
        hearing: Hearing::default(),
        playable: vec![EntryId(1), EntryId(2)],
        vamping: None,
        queued: None,
        stems: Vec::new(),
        pad: Pad::default(),
        nudge_percent: 0.0,
    }
}

fn to_the_chorus() -> QueuedMove {
    QueuedMove {
        to: MoveTo::Section {
            section: 2,
            name: "Chorus".into(),
            start: 8.0,
        },
        lands_at: 8.0,
        late: false,
        count_in: 0,
    }
}

/// The set's songs: the third isn't on this computer.
fn songs() -> Vec<Song> {
    let song = |entry, title: &str, here| Song {
        entry: EntryId(entry),
        title: title.into(),
        here,
    };
    vec![
        song(1, "First Light", true),
        song(2, "Second Wind", true),
        song(3, "Third Rail", false),
    ]
}

fn held(prepared: Prepared) -> SetPrepared {
    SetPrepared {
        songs: vec![PreparedSong {
            song: SongId(2),
            bytes: None,
            prepared,
        }],
        ..SetPrepared::default()
    }
}

/// The page at `at` seconds, playing.
fn page(performance: &Performance, at: f64) -> Shown {
    page_of(&song(), performance, at, &held(Prepared::Ready { missing: 0 }), &Health::default())
}

fn page_of(project: &ProjectState, performance: &Performance, at: f64, prepared: &SetPrepared, health: &Health) -> Shown {
    shown(&Given {
        performance,
        songs: &songs(),
        project,
        at,
        playing: true,
        metronome: true,
        prepared,
        health,
        calls: &call::Calls::default(),
    })
}

fn stopped(performance: &Performance) -> Shown {
    Shown {
        playing: false,
        ..page(performance, 1.0)
    }
}

#[test]
fn the_page_says_the_song_the_section_and_the_bar() {
    let page = page(&performance(), 3.0);
    assert_eq!(
        (page.title.as_str(), page.tempo.as_str(), page.meter.as_str()),
        ("First Light", "120", "4/4")
    );
    assert_eq!(page.clock, ("0:03".to_owned(), "0:20".to_owned()));
    let now = Now {
        name: "Verse".into(),
        bar: 2,
        bars: 4,
        progress: 0.37,
    };
    assert_eq!(page.now, now);
    let sections: Vec<_> = page
        .sections
        .iter()
        .map(|section| (section.name.as_str(), section.bars, section.at))
        .collect();
    assert_eq!(
        sections,
        [("Verse", 4, Where::Now), ("Chorus", 4, Where::Ahead), ("Outro", 2, Where::Ahead)]
    );
    assert_eq!(page.queued, None);
}

#[test]
fn a_bar_line_is_the_bar_it_starts() {
    let now = |at| page(&performance(), at).now;
    assert_eq!((now(0.0).bar, now(2.0).bar, now(7.9).bar), (1, 2, 4));
    assert_eq!((now(8.0).name.as_str(), now(8.0).bar), ("Chorus", 1));
    assert_eq!(now(20.0), Now::default(), "after the last there's none");
}

#[test]
fn the_queued_section_shows_bars_to_go() {
    let coming = Performance {
        queued: Some(to_the_chorus()),
        ..performance()
    };
    let at = |seconds| page(&coming, seconds).queued.map(|coming| (coming.what, coming.bars));
    assert_eq!(at(0.0), Some(("Chorus".to_owned(), 4)));
    assert_eq!(at(3.0), Some(("Chorus".to_owned(), 3)));
    assert_eq!(at(7.5), Some(("Chorus".to_owned(), 1)));
    let queued: Vec<_> = page(&coming, 0.0).sections.iter().map(|section| section.queued).collect();
    assert_eq!(queued, [false, true, false]);
}

#[test]
fn a_repeat_a_stop_and_a_late_move_say_so() {
    let said = |to, late| {
        let queued = QueuedMove {
            to,
            late,
            ..to_the_chorus()
        };
        page(
            &Performance {
                queued: Some(queued),
                ..performance()
            },
            6.0,
        )
        .queued
    };
    let again = MoveTo::Section {
        section: 1,
        name: "Verse".into(),
        start: 0.0,
    };
    let words = |what: &str, late| {
        Some(Queued {
            what: what.into(),
            bars: 1,
            late,
        })
    };
    assert_eq!(said(again, false), words("Verse again", false));
    assert_eq!(said(MoveTo::Stop { fade_ms: 500 }, true), words("Stop", true));
    assert_eq!(said(MoveTo::End { start: 20.0 }, false), words("End of the song", false));
}

#[test]
fn a_vamp_shows_on_the_current_section() {
    let vamping = Performance {
        vamping: Some(1),
        ..performance()
    };
    let page = page(&vamping, 3.0);
    assert!(page.vamping);
    assert_eq!(press::vamp(&page), PerformAction::ReleaseVamp);
    assert_eq!(press::vamp(&stopped(&performance())), PerformAction::VampSection);
}

#[test]
fn a_song_not_on_this_disk_is_marked() {
    let page = page(&performance(), 0.0);
    let ready: Vec<_> = page.songs.iter().map(|song| song.ready.words()).collect();
    assert_eq!(ready, ["Loads when it's reached", "Ready", "Not on this computer"]);
    assert!(!page.songs[2].ready.is_well());
}

#[test]
fn the_song_after_says_how_ready_it_is() {
    let next = |prepared| {
        let page = page_of(&song(), &performance(), 0.0, &held(prepared), &Health::default());
        page.next.map(|next| (next.title, next.ready))
    };
    let second = |ready| Some(("Second Wind".to_owned(), ready));
    assert_eq!(next(Prepared::Ready { missing: 0 }), second(Ready::Ready));
    assert_eq!(next(Prepared::Ready { missing: 2 }), second(Ready::Missing(2)));
    assert_eq!(next(Prepared::Loading), second(Ready::Loading));
    assert_eq!(next(Prepared::OverBudget), second(Ready::NotHeld));
    let failed = Prepared::Failed { why: "no file".into() };
    assert_eq!(next(failed), second(Ready::Failed("no file".into())));
    let last = Performance {
        current: EntryId(2),
        ..performance()
    };
    assert_eq!(page(&last, 0.0).next, None);
}

#[test]
fn the_click_the_count_and_the_guide_are_tonights() {
    let muted = Performance {
        stems: vec![StemMix {
            stem: "guide".into(),
            muted: true,
            trim_tenths_db: 0,
        }],
        ..performance()
    };
    let cues = page(&muted, 0.0).cues;
    let on: Vec<_> = cues.iter().map(|cue| (cue.name, cue.on)).collect();
    assert_eq!(on, [("Click", true), ("Count", true), ("Guide", false)]);
    let mute = |stem: &str, muted| Some(Ask::Perform(PerformAction::SetStemMute { stem: stem.into(), muted }));
    assert_eq!(press::cue(&cues[0]), mute("Click", true));
    assert_eq!(press::cue(&cues[2]), mute("Guide", false));
}

#[test]
fn a_song_without_a_click_of_its_own_has_the_metronomes() {
    let mut song = song();
    song.tracks = Tracks::from_tracks([Track::new(TrackId(4), "Drums")]);
    let page = page_of(&song, &performance(), 0.0, &SetPrepared::default(), &Health::default());
    assert_eq!(page.cues.len(), 1);
    assert_eq!(press::cue(&page.cues[0]), Some(Ask::Metronome(false)));
}

#[test]
fn a_stem_the_song_has_muted_cant_be_brought_back_tonight() {
    let page = page(&performance(), 0.0);
    let stems: Vec<_> = page.stems.iter().map(|stem| (stem.name.as_str(), stem.silent)).collect();
    assert_eq!(stems, [("Drums", false), ("Bass", true)]);
    assert_eq!(press::stem(&page.stems[1]), None);
    let mute = PerformAction::SetStemMute {
        stem: "Drums".into(),
        muted: true,
    };
    assert_eq!(press::stem(&page.stems[0]), Some(mute));
}

#[test]
fn a_stems_and_the_pads_level_step_by_a_decibel() {
    let trimmed = Performance {
        stems: vec![StemMix {
            stem: "Drums".into(),
            muted: false,
            trim_tenths_db: 120,
        }],
        pad: Pad { on: true, level_db: -3.0 },
        ..performance()
    };
    let page = page(&trimmed, 0.0);
    let to = |db| PerformAction::SetStemLevel { stem: "Drums".into(), db };
    assert_eq!(press::stem_level(&page.stems[0], false), to(11.0));
    assert_eq!(press::stem_level(&page.stems[0], true), to(12.0), "no further than it goes");
    assert_eq!(press::pad_level(&page, false), PerformAction::SetPadLevel { db: -4.0 });
    assert_eq!(press::pad(&page), PerformAction::StopPad { fade_ms: 2_000 });
}

#[test]
fn a_nudge_is_heard_in_the_tempo_and_steps_back_to_the_songs_own() {
    let nudged = |percent| {
        let nudged = Performance {
            nudge_percent: percent,
            ..performance()
        };
        page(&nudged, 0.0)
    };
    assert_eq!(nudged(5.0).tempo, "126");
    assert_eq!(nudged(0.5).tempo, "120.6");
    assert_eq!(press::nudge(&nudged(0.0), true), PerformAction::NudgeTempo { percent: 0.5 });
    assert_eq!(press::nudge(&nudged(0.5), false), PerformAction::ResetTempo);
    assert_eq!(press::nudge(&nudged(10.0), true), PerformAction::NudgeTempo { percent: 10.0 });
}

#[test]
fn a_section_pressed_comes_when_this_one_ends_and_pressed_again_is_called_off() {
    let page = page(&performance(), 0.0);
    let to = |when| PerformAction::JumpToSection { section: 2, when };
    assert_eq!(press::section(&page, &page.sections[1], false), to(When::EndOfSection));
    let still = stopped(&performance());
    assert_eq!(
        press::section(&still, &still.sections[1], false),
        to(When::Now),
        "nothing plays to wait for"
    );
    let coming = Performance {
        queued: Some(to_the_chorus()),
        ..performance()
    };
    let page = self::page(&coming, 0.0);
    assert_eq!(press::section(&page, &page.sections[1], false), PerformAction::CancelQueued);
}

#[test]
fn long_press_on_a_section_goes_now() {
    let page = page(&performance(), 0.0);
    let now = PerformAction::JumpToSection {
        section: 2,
        when: When::Now,
    };
    assert_eq!(press::section(&page, &page.sections[1], true), now);
}

#[test]
fn stop_now_needs_a_hold() {
    assert_eq!(press::stop(StopWhen::Now, false), None);
    let stop = |when, fade_ms| Some(PerformAction::StopSetAt { when, fade_ms });
    assert_eq!(press::stop(StopWhen::Now, true), stop(StopWhen::Now, press::FADE_MS));
    assert_eq!(press::stop(StopWhen::EndOfBar, false), stop(StopWhen::EndOfBar, press::FADE_MS));
    assert_eq!(press::stop(StopWhen::EndOfSong, false), stop(StopWhen::EndOfSong, 0));
}

#[test]
fn another_song_needs_a_hold_while_one_plays() {
    let to = Some(PerformAction::GoToSong { entry: EntryId(2) });
    let page = page(&performance(), 0.0);
    assert_eq!(press::song(&page, EntryId(2), false), None);
    assert_eq!(press::song(&page, EntryId(2), true), to);
    assert_eq!(press::song(&page, EntryId(1), true), None, "it's the one loaded");
    assert_eq!(press::song(&stopped(&performance()), EntryId(2), false), to);
}

thread_local! {
    static NOW: Cell<f64> = const { Cell::new(0.0) };
}

#[derive(Clone, Default)]
struct Asked(Rc<RefCell<Vec<Ask>>>);

impl PartialEq for Asked {
    fn eq(&self, other: &Asked) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Host(page: Option<Shown>, width: f64, asked: Asked) -> Element {
    let shown = use_signal(|| page);
    let now_ms = use_callback(|()| NOW.get());
    rsx! {
        div { style: "position:absolute; inset:0; background:#141518;",
            PerformerPage { shown, width, now_ms, on_ask: move |ask| asked.0.borrow_mut().push(ask) }
        }
    }
}

fn drawn(page: Option<Shown>, size: (u32, u32)) -> (Headless, Asked) {
    let asked = Asked::default();
    let props = HostProps {
        page,
        width: f64::from(size.0),
        asked: asked.clone(),
    };
    let mut window = Headless::new(VirtualDom::new_with_props(Host, props), size, 0.0);
    for now in 1..5 {
        window.settle(f64::from(now));
    }
    (window, asked)
}

/// Pressed for `ms`.
fn press_for(window: &mut Headless, name: &str, ms: f64) {
    let at = window
        .middle(&format!("[data-perform={name}]"))
        .unwrap_or_else(|| panic!("{name} is there"));
    NOW.set(1_000.0);
    window.down(at, 1_000.0);
    NOW.set(1_000.0 + ms);
    window.up(at, 1_000.0 + ms);
    window.settle(1_001.0 + ms);
}

const SIZES: [(&str, (u32, u32)); 3] = [("one", (390, 760)), ("two", (820, 1_024)), ("three", (1_440, 900))];

#[test]
fn every_size_has_what_a_set_is_run_from_in_reach() {
    let coming = Performance {
        queued: Some(to_the_chorus()),
        ..performance()
    };
    for (columns, size) in SIZES {
        let (mut window, asked) = drawn(Some(page(&coming, 3.0)), size);
        if let Some(folder) = std::env::var_os("PHONE_PICTURES") {
            let to = std::path::Path::new(&folder).join(format!("a59-1042-performer-{columns}.png"));
            headless_window::write_png(&to, &window.pixels()).expect("written");
        }
        assert!(
            window.find(&format!("[data-performer={columns}]")).is_some(),
            "{size:?} is {columns}"
        );
        for name in [
            "show",
            "section-2",
            "vamp",
            "repeat",
            "skip",
            "cancel",
            "call",
            "cue-Click",
            "cue-Guide",
            "stop",
        ] {
            let (x, y, width, height) = window
                .find(&format!("[data-perform={name}]"))
                .unwrap_or_else(|| panic!("{columns}: {name}"));
            assert!(height >= 48.0 && width >= 48.0, "{columns}: {name} is {width} by {height}");
            assert!(
                x >= 0.0 && x + width <= size.0 as f32 && y >= 0.0 && y + height <= size.1 as f32,
                "{columns}: {name} is all there"
            );
        }
        press_for(&mut window, "section-3", 40.0);
        press_for(&mut window, "section-3", 700.0);
        let to = |when| Ask::Perform(PerformAction::JumpToSection { section: 3, when });
        assert_eq!(*asked.0.borrow(), [to(When::EndOfSection), to(When::Now)], "{columns}");
    }
}

#[test]
fn a_stop_is_two_presses_and_now_a_hold() {
    let (mut window, asked) = drawn(Some(page(&performance(), 3.0)), SIZES[0].1);
    assert!(window.find("[data-perform=stop-now]").is_none());
    press_for(&mut window, "stop", 40.0);
    press_for(&mut window, "stop-now", 40.0);
    assert_eq!(*asked.0.borrow(), [], "a press doesn't stop it now");
    press_for(&mut window, "stop-now", 700.0);
    let now = PerformAction::StopSetAt {
        when: StopWhen::Now,
        fade_ms: press::FADE_MS,
    };
    assert_eq!(*asked.0.borrow(), [Ask::Perform(now)]);
    assert!(window.find("[data-perform=vamp]").is_some(), "the moves are back");
}

#[test]
fn a_call_is_two_presses_from_a_phone_and_goes_to_everyone() {
    let calling = Shown {
        called: true,
        ..page(&performance(), 3.0)
    };
    let (mut window, asked) = drawn(Some(calling), SIZES[0].1);
    for (press, ask) in [
        ("call-again", press::call(CallKind::Again)),
        ("call-last-time", press::call(CallKind::LastTime)),
        ("call-spoken", Ask::Call(CallAction::SetSpoken { on: true })),
        ("call-clear", Ask::Call(CallAction::Clear)),
    ] {
        if window.find("[data-perform=call]").is_some() {
            press_for(&mut window, "call", 40.0);
        }
        let (x, y, width, height) = window
            .find(&format!("[data-perform={press}]"))
            .unwrap_or_else(|| panic!("{press} is there"));
        assert!(width >= 48.0 && height >= 48.0, "{press} is {width} by {height}");
        assert!(x >= 0.0 && x + width <= 390.0 && y + height <= 760.0, "{press} is all there");
        press_for(&mut window, press, 40.0);
        assert_eq!(asked.0.borrow_mut().pop(), Some(ask), "{press}");
    }
    assert!(window.find("[data-perform=vamp]").is_some(), "the moves are back");
}

#[test]
fn a_lost_sound_card_is_said_over_everything() {
    let lost = Health {
        lost: true,
        dropouts: 2,
        load: Some(31),
        minutes_left: Some(190),
    };
    let page = page_of(&song(), &performance(), 0.0, &SetPrepared::default(), &lost);
    let (window, _) = drawn(Some(page), SIZES[2].1);
    let (_, top, _, height) = window.find("[data-performer-lost]").expect("it's said");
    let (_, now, ..) = window.find("[data-performer-now]").expect("the section");
    assert!(top + height <= now);
    let (window, _) = drawn(Some(self::page(&performance(), 0.0)), SIZES[2].1);
    assert!(window.find("[data-performer-lost]").is_none());
}

#[test]
fn with_no_set_open_it_says_so() {
    let (window, _) = drawn(None, SIZES[1].1);
    assert!(window.find("[data-perform=play]").is_none());
    assert!(window.find("[data-performer]").is_some());
}
