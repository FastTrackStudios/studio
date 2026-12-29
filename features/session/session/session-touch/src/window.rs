//! The pages drawn as the phone app draws them (Blitz), over a made-up
//! band's song, and touched. `SESSION_TOUCH_SHOTS=<folder>` keeps the pictures.

use std::cell::{Cell, RefCell};
use std::sync::{Arc, LazyLock};

use dioxus::prelude::*;
use headless_window::Headless;
use media::{Decoded, MediaId, MediaPeaks};
use mixer::{Levels, StripId};
use project::{ProjectAction, ProjectState};
use timeline_view_model::Edit;
use track::TrackId;
use transport::TransportAction;

use crate::{Closed, Far, Page, SetSong, Touch, TouchSession};

/// The effects in their own look.
mod face;

const PHONE: (u32, u32) = (402, 874);
const TABLET: (u32, u32) = (820, 1180);
const SIDEWAYS: (u32, u32) = (874, 402);

/// The launcher's tokens for Session, so the pictures are in its colours.
const TOKENS: &str = ":root { --desk:#05080f; --surface:#0e141d; --surface-2:#171f28; --rule:#272e38; --rule-soft:#1c232c; --pill:#131a23; --ink:#edf0f4; --ink-2:#b9bec4; --ink-3:#9a9fa6; --accent:#2e9bff; --accent-hover:#55b2ff; --accent-press:#0385e7; --accent-soft:rgba(46,155,255,.14); --accent-ink:#06101c; --focus:#55b2ff; --ok:#4ad496; --warn:#f4c352; --err-strong:#f75c61; --font:system-ui, sans-serif; }";

thread_local! {
    // layout:allow(static) what a test's window made of the presses, read after
    static NOW: RefCell<(ProjectState, Vec<Edit>)> = RefCell::default();
    // layout:allow(static) the page's clock, ms
    static CLOCK: Cell<f64> = const { Cell::new(0.0) };
    // layout:allow(static) how often the closed song was asked for
    static AGAIN: Cell<u32> = const { Cell::new(0) };
    // layout:allow(static) how often an effect was asked what it measures
    static ASKED: Cell<u32> = const { Cell::new(0) };
}

/// What every effect measures here: a bass's low end and its harmonics, and
/// four notes a compressor turns down by up to 9 dB.
fn playing_feeds() -> crate::Feeds {
    let across = |of: fn(f64) -> f64| (0..480).map(|n| of(f64::from(n) / 479.0)).collect::<Vec<_>>();
    vec![
        (
            "spectrum".to_owned(),
            across(|t| {
                let peaks = [(0.2, 60.0), (0.3, 48.0), (0.37, 38.0), (0.5, 22.0)];
                let hill = peaks.map(|(at, tall)| tall * (-((t - at) * 26.0_f64).powi(2)).exp());
                -86.0 + 22.0 * (1.0 - t) + hill.iter().sum::<f64>()
            }),
        ),
        ("input_trace".to_owned(), across(|t| -8.0 - 40.0 * (t * 4.0).fract())),
        (
            "gain_reduction_trace".to_owned(),
            across(|t| -9.0 * (1.0 - (t * 4.0).fract()).powi(2)),
        ),
    ]
}

/// What the bass has in it, unless a test says.
const EFFECTS: &[&str] = &["fts:comp", "fts:eq"];

/// The band's song, `effects` on the bass.
fn with_effects(effects: &[&str]) -> ProjectState {
    let project = view_fixtures::named("band").expect("the band").project;
    let bass = project.tracks.all().iter().find(|track| track.name == "Bass").expect("a bass").id;
    effects.iter().fold(project, |project, effect| {
        let owner = effect_chains::Owner::Track(bass);
        let added = mixer_view_model::inserts::add(&project, owner, effect);
        match added {
            Some((_, mixer_view_model::Edit::Project(add))) => project.apply(&add).expect("applies"),
            _ => panic!("{effect} is offered"),
        }
    })
}

#[component]
fn Held(
    page: Page,
    size: (u32, u32),
    #[props(default)] far: Option<Far>,
    #[props(default)] by_reference: bool,
    #[props(default)] alone: bool,
    #[props(default = EFFECTS)] effects: &'static [&'static str],
) -> Element {
    let mut project = use_signal(|| with_effects(effects));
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
    let mut beat = use_signal(|| 0_u64);
    let run = use_callback(move |edit: Edit| {
        NOW.with_borrow_mut(|now| now.1.push(edit.clone()));
        if let Edit::Project(action) = &edit {
            let next = project.peek().apply(action).expect("applies");
            project.set(next.clone());
            beat += 1;
            NOW.with_borrow_mut(|now| now.0 = next);
        }
    });
    let nothing = use_callback(|_: bool| {});
    let far = use_signal(|| far.clone());
    let open = use_callback(|_: usize| {});
    let record = use_callback(|()| {});
    let known = use_signal(|| 0_u64);
    let shaped = use_callback(|media: MediaId| Some(recorded(&media)));
    let again = use_callback(|()| AGAIN.set(AGAIN.get() + 1));
    let fed = use_callback(|_: effect_chains::BlockId| {
        ASKED.set(ASKED.get() + 1);
        Some(playing_feeds())
    });
    let mut by_reference = use_signal(|| by_reference);
    let hear = use_callback(move |by| by_reference.set(by));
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
        far: far.into(),
        heard: Some(crate::Heard {
            by_reference: by_reference.into(),
            hear,
        }),
        again,
        shapes: Some(crate::Shapes {
            of: shaped,
            version: known.into(),
        }),
        effects: crate::Effects {
            parameters: |processor| {
                // layout:allow(static) every effect's parameters, read once
                static KNOWN: LazyLock<Vec<effect_face::Schema>> = LazyLock::new(effect_schemas::all);
                let ours = processor.strip_prefix("fts:");
                let schema = KNOWN.iter().find(|schema| ours == Some(schema.effect.as_str()));
                schema.map_or_else(Vec::new, |schema| schema.parameters.clone())
            },
            response: |value, hz| {
                // A bell an octave wide, so the picture has a curve.
                let (at, gain) = (value("freq_3", 1_000.0), value("gain_3", 0.0));
                hz.iter().map(|hz| gain * (-(hz / at).log2().powi(2)).exp()).collect()
            },
        },
        live: Some(crate::Live {
            of: fed,
            beat: beat.into(),
        }),
        now_ms: || CLOCK.get(),
    });
    let (width, wide) = (f64::from(size.0), size.0 > PHONE.0);
    let shut = use_callback(|()| AGAIN.set(AGAIN.get() + 1));
    let of_bass = use_hook(|| {
        let project = project.peek();
        let bass = project.tracks.all().iter().find(|track| track.name == "Bass").expect("a bass").id;
        let chain = project.effects.chain(effect_chains::Owner::Track(bass)).expect("its effects");
        let block = chain.lanes[0].blocks.first().expect("the compressor");
        (StripId::Track(bass), effect_chains::BlockId(block.id.parse().expect("a number")))
    });
    rsx! {
        style { {TOKENS} }
        if alone {
            crate::EffectWindow { strip: of_bass.0, effect: of_bass.1, width, on_close: shut }
        } else {
            TouchSession { page, width, wide }
        }
    }
}

/// A made-up recording: beats that die away, slower the longer its name.
fn recorded(media: &MediaId) -> Arc<MediaPeaks> {
    const HZ: u32 = 4_000;
    let beats = 0.5 / (1.0 + (media.0.len() % 3) as f32);
    let heard = (0..HZ * 60)
        .map(|n| {
            let at = n as f32 / HZ as f32 * beats;
            (1.0 - at.fract()).powi(3) * if n % 2 == 0 { 0.8 } else { -0.8 }
        })
        .collect();
    Arc::new(MediaPeaks::of(&Decoded::new(HZ, HZ, vec![heard])))
}

fn opened(page: Page, wide: bool) -> Headless {
    opened_far(page, wide, None)
}

fn opened_far(page: Page, wide: bool, far: Option<Far>) -> Headless {
    let kind = far.as_ref().map_or("", |far| if far.cut { "-cut" } else { "-far" });
    let size = if wide { TABLET } else { PHONE };
    let mut window = Headless::new(
        VirtualDom::new_with_props(
            Held,
            HeldProps {
                page,
                size,
                far,
                by_reference: false,
                alone: false,
                effects: EFFECTS,
            },
        ),
        size,
        0.0,
    );
    window.settle(0.0);
    window.settle(50.0);
    if let Some(folder) = std::env::var_os("SESSION_TOUCH_SHOTS") {
        let name = format!("native-{page:?}{kind}-{}.png", if wide { 820 } else { 402 }).to_lowercase();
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

fn far(cut: bool) -> Far {
    Far {
        name: "Studio".into(),
        says: if cut { "Lost" } else { "38 ms" }.into(),
        cut,
        heard: !cut,
        asks: false,
        closed: None,
    }
}

/// By its reference no fader changes anything heard: every page says so, and
/// one press gives the tracks. Then both stay in reach, to compare.
#[test]
fn a_song_heard_by_its_reference_says_so_and_a_press_gives_its_tracks() {
    let by_reference = |page, size| {
        let props = HeldProps {
            page,
            size,
            far: None,
            by_reference: true,
            alone: false,
            effects: EFFECTS,
        };
        let mut window = Headless::new(VirtualDom::new_with_props(Held, props), size, 0.0);
        window.settle(10.0);
        window
    };
    for (page, size, name) in [
        (Page::Mixer, PHONE, "mixer-reference-402.png"),
        (Page::Play, PHONE, "play-reference-402.png"),
        (Page::Arrange, SIDEWAYS, "arrange-reference-sideways.png"),
        (Page::Mixer, TABLET, "mixer-reference-820.png"),
    ] {
        let mut window = by_reference(page, size);
        let heard = |window: &Headless, by: &str| window.find(&format!("[data-touch-heard-by={by}]")).is_some();
        assert!(heard(&window, "reference"), "{page:?}");
        let facts = window.find("[data-touch-tempo]").is_some_and(|(_, _, wide, _)| wide > 0.0);
        assert_eq!(facts, size == TABLET, "the song's facts where there's room: {page:?}");
        keep(&mut window, name);
        tap(&mut window, "[data-touch-hear=Tracks]", 0.0);
        window.settle(200.0);
        assert!(heard(&window, "tracks"), "{page:?}");
        tap(&mut window, "[data-touch-hear=Reference]", 400.0);
        window.settle(600.0);
        assert!(heard(&window, "reference"), "{page:?}");
    }
    let window = opened(Page::Mixer, false);
    assert!(
        window.find("[data-touch-heard-by]").is_none(),
        "its tracks from the start: nothing to say"
    );
}

#[test]
fn a_song_closed_on_the_other_computer_stays_and_can_be_opened_there_again() {
    let closed = |opens| Far {
        closed: Some(Closed {
            song: "Paper Boats".into(),
            opens,
            problem: None,
        }),
        says: "Closed".into(),
        ..far(true)
    };
    let button = "[data-touch=open-again]";
    for page in [Page::Play, Page::Mixer, Page::Arrange] {
        let window = opened_far(page, false, Some(closed(false)));
        let (_, _, wide, high) = window.find(button).expect("one press away");
        assert!(wide > 300.0 && high >= 48.0, "{page:?}: {wide} x {high}");
        assert!(window.find("[data-touch=play]").is_some(), "{page:?}: the song is still there");
    }
    AGAIN.set(0);
    NOW.with_borrow_mut(|now| now.1.clear());
    let mut window = opened_far(Page::Mixer, false, Some(closed(false)));
    keep(&mut window, "closed.png");
    tap(&mut window, "[data-touch=mute]", 100.0);
    assert_eq!(NOW.with_borrow(|now| now.1.len()), 0, "nothing gets into a closed song");
    tap(&mut window, button, 200.0);
    assert_eq!(AGAIN.get(), 1);
    let mut opening = opened_far(Page::Mixer, false, Some(closed(true)));
    tap(&mut opening, button, 100.0);
    assert_eq!(AGAIN.get(), 1, "asked for once");
}

#[test]
fn while_the_line_is_down_every_page_says_so_and_nothing_pressed_is_made() {
    for page in [Page::Play, Page::Mixer, Page::Arrange, Page::Record] {
        let up = opened_far(page, false, Some(far(false)));
        assert!(up.find("[data-touch-cut]").is_none(), "{page:?}");
        assert!(up.find("[data-touch-line]").is_some(), "{page:?}: the mark for the line");
        let cut = opened_far(page, false, Some(far(true)));
        let (_, _, wide, _) = cut.find("[data-touch-cut]").expect("said over the page");
        assert!(wide > 350.0, "{page:?}: across the phone");
    }
    let mute = "[data-touch=mute]";
    let pressed = |far: Far| {
        NOW.with_borrow_mut(|now| now.1.clear());
        let mut window = opened_far(Page::Mixer, false, Some(far));
        // The button's own colour, beside its letter.
        let looks = |window: &mut Headless| {
            let (x, y) = window.middle(mute).expect("a mute");
            let picture = window.pixels();
            let at = 4 * (y as usize * picture.width as usize + x as usize - 16);
            picture.rgba[at..at + 3].to_vec()
        };
        let before = looks(&mut window);
        let at = window.middle(mute).expect("a mute");
        window.down(at, 60.0);
        window.up(at, 70.0);
        window.settle(100.0);
        (NOW.with_borrow(|now| now.1.len()), looks(&mut window) != before)
    };
    assert_eq!(pressed(far(false)), (1, true));
    assert_eq!(pressed(far(true)), (0, false), "not made, and not shown as if it were");
    let late = Far {
        says: "No sound".into(),
        heard: false,
        ..far(false)
    };
    assert_eq!(pressed(late.clone()), (1, true), "the line is up");
    let window = opened_far(Page::Mixer, false, Some(late));
    assert!(window.find("[data-touch-cut]").is_none() && window.find("[data-touch-line]").is_some());
}

#[test]
fn the_arrangement_shows_its_recordings() {
    let window = opened(Page::Arrange, false);
    let (_, _, wide, high) = window.find("[data-touch-wave]").expect("a waveform");
    assert!(wide > 20.0 && high > 50.0, "{wide} x {high}");
}

/// Pressed and let go in the middle of `selector`, at `at` ms.
fn tap(window: &mut Headless, selector: &str, at: f64) {
    let middle = window.middle(selector).unwrap_or_else(|| panic!("{selector} is there"));
    window.down(middle, at);
    window.up(middle, at + 10.0);
    window.settle(at + 20.0);
    window.settle(at + 60.0);
}

fn keep(window: &mut Headless, name: &str) {
    if let Some(folder) = std::env::var_os("SESSION_TOUCH_SHOTS") {
        headless_window::write_png(&std::path::Path::new(&folder).join(name), &window.pixels()).expect("kept");
    }
}

#[test]
fn an_effect_by_itself_leads_to_its_strip_and_is_closed() {
    let opened = || {
        AGAIN.set(0);
        let props = HeldProps {
            page: Page::Mixer,
            size: PHONE,
            far: None,
            by_reference: false,
            alone: true,
            effects: EFFECTS,
        };
        let mut window = Headless::new(VirtualDom::new_with_props(Held, props), PHONE, 0.0);
        window.settle(0.0);
        window.settle(50.0);
        window
    };
    let mut window = opened();
    assert!(window.find("[data-touch-turned-by]").is_some(), "the compressor, at work");
    assert!(window.find("[data-touch=play]").is_none(), "the page under it has the transport");
    keep(&mut window, "alone-402.png");
    let (_, _, wide, high) = window.find("[data-touch=shut]").expect("a way out");
    assert!(wide >= 44.0 && high >= 44.0);
    tap(&mut window, "[data-touch=back-out]", 0.0);
    assert!(window.find("[data-touch-whole=Bass]").is_some(), "all of the bass");
    assert_eq!(AGAIN.get(), 0);
    tap(&mut window, "[data-touch=back-out]", 200.0);
    assert_eq!(AGAIN.get(), 1, "and back from there closes it");
    let mut window = opened();
    tap(&mut window, "[data-touch=shut]", 0.0);
    assert_eq!(AGAIN.get(), 1);
}

#[test]
fn a_thumbs_way_over_the_mixer_moves_no_fader() {
    NOW.with_borrow_mut(|now| now.1.clear());
    let mut window = opened(Page::Mixer, false);
    let (x, y) = window.middle("[data-touch-fader]").expect("a fader");
    window.down((x, y), 0.0);
    // Upwards, and a good deal sideways as a thumb goes.
    for n in 1..12_u8 {
        let by = f32::from(n) * 9.0;
        window.move_to((x + by * 0.7, y - by), true, 10.0);
    }
    window.up((x + 70.0, y - 99.0), 20.0);
    assert_eq!(NOW.with_borrow(|now| now.1.len()), 0);
}

/// What was asked of a block, as text.
fn asked_of_effects() -> Vec<String> {
    NOW.with_borrow(|now| {
        let of = |edit: &Edit| match edit {
            Edit::Project(ProjectAction::Effects(asked)) => Some(format!("{:?}", asked.action)),
            _ => None,
        };
        now.1.iter().filter_map(of).collect()
    })
}

#[test]
fn an_effect_opens_from_its_strip_and_fills_the_page() {
    NOW.with_borrow_mut(|now| now.1.clear());
    let mut window = opened(Page::Mixer, false);
    tap(&mut window, "[data-touch-strip=Bass] [data-touch=effects]", 100.0);
    assert!(window.find("[data-touch-slide=pan]").is_some(), "the strip's pan");
    keep(&mut window, "native-strip-402.png");
    tap(&mut window, "[data-touch-effect=Compressor]", 300.0);
    let (x, _, wide, high) = window.find("[data-touch-slide=threshold]").expect("its threshold");
    assert!(x < 20.0 && wide > 370.0 && high >= 56.0, "as wide as the phone: {wide} x {high}");
    assert!(window.find("[data-touch=play]").is_some(), "and it still plays");
    keep(&mut window, "native-comp-402.png");
    // Along it: only that control, and by as much as the finger goes.
    let (x, y) = window.middle("[data-touch-slide=threshold]").expect("its threshold");
    window.down((x, y), 500.0);
    for n in 1..9_u8 {
        window.move_to((x - 10.0 * f32::from(n), y), true, 500.0);
    }
    window.up((x - 80.0, y), 510.0);
    let asked = asked_of_effects();
    assert!(
        !asked.is_empty() && asked.iter().all(|asked| asked.contains("threshold")),
        "{asked:?}"
    );
    // What it does to the sound, as it does it.
    let (_, _, wide, high) = window.find("[data-touch-turned]").expect("how far it turns down");
    assert!(wide > 370.0 && high > 100.0, "{wide} x {high}");
    // Off, and on again.
    let asked_before = ASKED.get();
    tap(&mut window, "[data-touch-switch=On]", 700.0);
    assert!(ASKED.get() > asked_before, "asked again as time goes by");
    assert!(asked_of_effects().last().is_some_and(|asked| asked.contains("bypass: true")));
    tap(&mut window, "[data-touch=back-out]", 900.0);
    assert!(window.find("[data-touch-effect=EQ]").is_some(), "back at the strip");
    let asked_before = ASKED.get();
    tap(&mut window, "[data-touch-switch=Effects]", 1_000.0);
    assert_eq!(ASKED.get(), asked_before, "nobody looks: it measures nothing");
    tap(&mut window, "[data-touch=back-out]", 1_100.0);
    assert!(window.find("[data-touch-master]").is_some(), "back at the mixer");
}

#[test]
fn an_eqs_bands_are_dots_on_its_curve() {
    NOW.with_borrow_mut(|now| now.1.clear());
    let mut window = opened(Page::Mixer, false);
    tap(&mut window, "[data-touch-strip=Bass] [data-touch=effects]", 100.0);
    tap(&mut window, "[data-touch-effect=EQ]", 300.0);
    tap(&mut window, "[data-touch=new-band]", 500.0);
    assert!(window.find("[data-touch-heard]").is_some(), "the sound under its curve");
    let dot = window.middle("[data-touch-dot=3]").expect("a new band's dot");
    window.down(dot, 700.0);
    for n in 1..9_u8 {
        window.move_to((dot.0 - 6.0 * f32::from(n), dot.1 - 5.0 * f32::from(n)), true, 700.0);
    }
    window.up((dot.0 - 48.0, dot.1 - 40.0), 710.0);
    window.settle(720.0);
    window.settle(760.0);
    keep(&mut window, "native-eq-402.png");
    let gain = NOW.with_borrow(|now| {
        let bass = now.0.tracks.all().iter().find(|track| track.name == "Bass").expect("a bass").id;
        let chain = now.0.effects.chain(effect_chains::Owner::Track(bass)).expect("a chain").clone();
        chain.lanes[0].blocks[1].params.clone()
    });
    assert!(gain["gain_3"] > 3.0 && gain["freq_3"] < 600.0, "up and to the left: {gain:?}");
}

#[test]
fn only_a_press_on_the_arrangement_goes_to_a_place() {
    let sought = || {
        NOW.with_borrow(|now| {
            let seek = |edit: &Edit| match edit {
                Edit::Transport(TransportAction::Seek { seconds }) => Some(*seconds),
                _ => None,
            };
            now.1.iter().filter_map(seek).collect::<Vec<_>>()
        })
    };
    NOW.with_borrow_mut(|now| now.1.clear());
    let mut window = opened(Page::Arrange, false);
    window.by_finger(true);
    let (x, y) = window.middle("[data-touch-lane=Kick]").map(|(_, y)| (200.0, y)).expect("a lane");
    let later = |ms: f64| {
        CLOCK.set(CLOCK.get() + ms);
        CLOCK.get()
    };
    // The lanes moved along with a finger, and up.
    for (across, up) in [(-14.0, 0.0), (0.0, -14.0)] {
        window.down((x, y), later(1_000.0));
        for n in 1..10_u8 {
            window.move_to((x + across * f32::from(n), y + up * f32::from(n)), true, later(8.0));
        }
        window.up((x + across * 9.0, y + up * 9.0), later(8.0));
        window.settle(CLOCK.get());
        assert_eq!(sought(), [0.0; 0]);
        // A press straight after only stops them.
        window.down((x, y), later(8.0));
        window.up((x, y), later(8.0));
        window.settle(CLOCK.get());
        assert_eq!(sought(), [0.0; 0]);
        // Until they stand still.
        for _ in 0..100 {
            window.settle(later(16.0));
        }
    }
    window.down((x, y), later(1_000.0));
    window.up((x, y), later(8.0));
    window.settle(CLOCK.get());
    assert_eq!(sought().len(), 1, "a press goes there");
}

#[test]
fn every_page_plays_undoes_and_leaves_a_marker_under_the_thumb() {
    for page in [Page::Play, Page::Mixer, Page::Arrange] {
        NOW.with_borrow_mut(|now| now.1.clear());
        let mut window = opened(page, false);
        let (_, y, wide, high) = window.find("[data-touch=play]").expect("play");
        assert!(y > 600.0 && wide >= 52.0 && high >= 52.0, "{page:?}: play in the lower third");
        tap(&mut window, "[data-touch=marker]", 100.0);
        let left = NOW.with_borrow(|now| now.0.marks.markers().iter().any(|mark| mark.at == 5.0));
        assert!(left, "{page:?}: where it plays");
        let sheet = window.find("[data-touch=marker-name]").expect("its name is asked for");
        assert!(sheet.1 > 400.0, "{page:?}: from the foot");
        keep(&mut window, &format!("native-{page:?}-marker-402.png").to_lowercase());
        tap(&mut window, "[data-touch=marker-done]", 300.0);
        assert!(window.find("[data-touch-sheet]").is_none(), "{page:?}: away again");
    }
    let mut window = opened(Page::Mixer, false);
    tap(&mut window, "[data-touch=places]", 100.0);
    assert!(window.find("[data-touch-place=Chorus]").is_some(), "the song's places");
    keep(&mut window, "native-places-402.png");
}

#[test]
fn a_phone_on_its_side_keeps_its_transport_in_sight() {
    for page in [Page::Play, Page::Mixer, Page::Arrange] {
        let props = HeldProps {
            page,
            size: SIDEWAYS,
            far: None,
            by_reference: false,
            alone: false,
            effects: EFFECTS,
        };
        let mut window = Headless::new(VirtualDom::new_with_props(Held, props), SIDEWAYS, 0.0);
        window.settle(0.0);
        window.settle(50.0);
        keep(&mut window, &format!("native-{page:?}-sideways.png").to_lowercase());
        let (x, y, wide, high) = window.find("[data-touch=play]").expect("play");
        assert!(
            y + high <= 402.0 - 76.0 && x + wide <= 874.0 && high >= 48.0,
            "{page:?}: {x} {y} {wide} {high}"
        );
    }
}

#[test]
fn a_phone_on_its_side_has_an_effects_picture_beside_its_controls() {
    for (effect, picture, control) in [
        ("Compressor", "[data-touch-turned]", "[data-touch-slide=threshold]"),
        ("EQ", "[data-touch-curve]", "[data-touch-slide=freq_1]"),
    ] {
        let props = HeldProps {
            page: Page::Mixer,
            size: SIDEWAYS,
            far: None,
            by_reference: false,
            alone: false,
            effects: EFFECTS,
        };
        let mut window = Headless::new(VirtualDom::new_with_props(Held, props), SIDEWAYS, 0.0);
        window.settle(0.0);
        window.settle(50.0);
        tap(&mut window, "[data-touch-strip=Bass] [data-touch=effects]", 100.0);
        window.wheel((640.0, 250.0), 6.0, 200.0);
        window.settle(250.0);
        tap(&mut window, &format!("[data-touch-effect={effect}]"), 300.0);
        keep(&mut window, &format!("native-{effect}-sideways.png").to_lowercase());
        let (left, top, wide, _) = window.find(picture).expect("its picture");
        let (x, y, ..) = window.find(control).expect("its first control");
        assert!(left + wide <= x && (top - y).abs() < 60.0, "{effect}: {left} {top} {wide}, {x} {y}");
    }
}
