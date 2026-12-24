//! The pages drawn as the phone app draws them (Blitz), over a made-up
//! band's song, and touched. `SESSION_TOUCH_SHOTS=<folder>` keeps the pictures.

use std::cell::RefCell;

use dioxus::prelude::*;
use headless_window::Headless;
use mixer::{Levels, StripId};
use project::ProjectState;
use timeline_view_model::Edit;
use track::TrackId;

use crate::{Page, SetSong, Touch, TouchSession};

const PHONE: (u32, u32) = (402, 874);
const TABLET: (u32, u32) = (820, 1180);

/// The launcher's tokens for Session, so the pictures are in its colours.
const TOKENS: &str = ":root { --desk:#05080f; --surface:#0e141d; --surface-2:#171f28; --rule:#272e38; --rule-soft:#1c232c; --pill:#131a23; --ink:#edf0f4; --ink-2:#b9bec4; --ink-3:#9a9fa6; --accent:#2e9bff; --accent-hover:#55b2ff; --accent-press:#0385e7; --accent-soft:rgba(46,155,255,.14); --accent-ink:#06101c; --focus:#55b2ff; --ok:#4ad496; --warn:#f4c352; --err-strong:#f75c61; --font:system-ui, sans-serif; }";

thread_local! {
    // layout:allow(static) what a test's window made of the presses, read after
    static NOW: RefCell<(ProjectState, Vec<Edit>)> = RefCell::default();
}

#[component]
fn Held(page: Page, wide: bool) -> Element {
    let mut project = use_signal(|| view_fixtures::named("band").expect("the band").project);
    let playhead = use_signal(|| 5.0_f64);
    let playing = use_signal(|| true);
    let off = use_signal(|| false);
    let levels = use_signal(|| {
        let heard = Levels {
            hold_left: 0.4,
            hold_right: 0.3,
            ..Levels::default()
        };
        project
            .peek()
            .tracks
            .all()
            .iter()
            .map(|track| (StripId::Track(track.id), heard))
            .chain([(StripId::MASTER, heard)])
            .collect::<Vec<_>>()
    });
    let songs = use_signal(|| {
        ["Steady Ground", "Paper Boats", "Harbor Lights"]
            .map(|title| SetSong {
                title: title.into(),
                key: "C".into(),
            })
            .to_vec()
    });
    let song = use_signal(|| 1_usize);
    let run = use_callback(move |edit: Edit| {
        NOW.with_borrow_mut(|now| now.1.push(edit.clone()));
        if let Edit::Project(action) = &edit {
            let next = project.peek().apply(action).expect("applies");
            project.set(next.clone());
            NOW.with_borrow_mut(|now| now.0 = next);
        }
    });
    let nothing = use_callback(|_: bool| {});
    let open = use_callback(|_: usize| {});
    let record = use_callback(|()| {});
    use_context_provider(|| Touch {
        project: project.into(),
        playhead: playhead.into(),
        playing: playing.into(),
        looping: off.into(),
        levels: levels.into(),
        songs: songs.into(),
        song: song.into(),
        run,
        held: nothing,
        open,
        undo: nothing,
        record: Some(record),
        recording: off.into(),
        now_ms: || 0.0,
    });
    let width = f64::from(if wide { TABLET.0 } else { PHONE.0 });
    rsx! {
        style { {TOKENS} }
        TouchSession { page, width, wide }
    }
}

fn opened(page: Page, wide: bool) -> Headless {
    let mut window = Headless::new(
        VirtualDom::new_with_props(Held, HeldProps { page, wide }),
        if wide { TABLET } else { PHONE },
        0.0,
    );
    window.settle(0.0);
    window.settle(50.0);
    if let Some(folder) = std::env::var_os("SESSION_TOUCH_SHOTS") {
        let name = format!("native-{page:?}-{}.png", if wide { 820 } else { 402 }).to_lowercase();
        headless_window::write_png(&std::path::Path::new(&folder).join(name), &window.pixels()).expect("kept");
    }
    window
}

#[test]
fn every_page_fits_a_phone_and_a_tablet() {
    for page in [Page::Play, Page::Mixer, Page::Arrange, Page::Record] {
        for wide in [false, true] {
            let window = opened(page, wide);
            let (_, _, width, height) = window.find("[data-session-touch]").expect("the page");
            let size = if wide { TABLET } else { PHONE };
            assert_eq!((width, height), (size.0 as f32, size.1 as f32), "{page:?}");
        }
    }
}

#[test]
fn a_tablets_second_pane_opens_on_a_group() {
    let kick = "[data-touch-strip=Kick]";
    assert!(opened(Page::Mixer, false).find(kick).is_none(), "a phone's groups are shut");
    assert!(opened(Page::Mixer, true).find(kick).is_some(), "the drums' tracks beside them");
}

#[test]
fn a_finger_along_a_fader_moves_that_strip_only() {
    let mut window = opened(Page::Mixer, false);
    let before = view_fixtures::named("band").expect("the band").project;
    let first = crate::mix::rows(&before, None, None).remove(0);
    let StripId::Track(id) = first.id else { panic!("a track's") };
    let (x, y) = window.middle("[data-touch-fader]").expect("a fader");
    window.down((x, y), 0.0);
    for by in [12.0, 40.0, 80.0] {
        window.move_to((x - by, y), true, 10.0);
    }
    window.up((x - 80.0, y), 20.0);
    let after = NOW.with_borrow(|now| now.0.clone());
    assert!(after.mixer.strip(id).gain < before.mixer.strip(id).gain, "turned down");
    let others = |project: &ProjectState| {
        project
            .tracks
            .all()
            .iter()
            .map(|track| track.id)
            .filter(|track: &TrackId| *track != id)
            .map(|track| project.mixer.strip(track).gain)
            .collect::<Vec<_>>()
    };
    assert_eq!(others(&after), others(&before));
}
