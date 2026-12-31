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
use transport::TransportAction;

use crate::{Closed, Far, Page, SetSong, Touch, TouchSession};

/// The effects in their own look.
mod face;

const PHONE: (u32, u32) = (402, 874);
const TABLET: (u32, u32) = (820, 1180);
const SIDEWAYS: (u32, u32) = (874, 402);
/// The narrowest phone there is.
const SMALL: (u32, u32) = (360, 740);

/// The launcher's tokens for Session, so the pictures are in its colours.
const TOKENS: &str = ":root { --desk:#05080f; --surface:#0e141d; --surface-2:#171f28; --rule:#272e38; --rule-soft:#1c232c; --pill:#131a23; --ink:#edf0f4; --ink-2:#b9bec4; --ink-3:#9a9fa6; --accent:#2e9bff; --accent-hover:#55b2ff; --accent-press:#0385e7; --accent-soft:rgba(46,155,255,.14); --accent-ink:#06101c; --focus:#55b2ff; --ok:#4ad496; --warn:#f4c352; --err-strong:#f75c61; --font:system-ui, sans-serif; }";

thread_local! {
    // layout:allow(static) what a test's window made of the presses, read after
    static NOW: RefCell<(ProjectState, Vec<Edit>)> = RefCell::default();
    // layout:allow(static) the page's clock, ms
    static CLOCK: Cell<f64> = const { Cell::new(0.0) };
    // layout:allow(static) how often the closed song was asked for
    static AGAIN: Cell<u32> = const { Cell::new(0) };
    // layout:allow(static) how often the song was left
    static LEFT: Cell<u32> = const { Cell::new(0) };
    // layout:allow(static) what the device was told to remember
    static KEPT: RefCell<String> = const { RefCell::new(String::new()) };
    // layout:allow(static) the drags the host was told of
    static HELD: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    // layout:allow(static) how often an effect was asked what it measures
    static ASKED: Cell<u32> = const { Cell::new(0) };
}

/// What every effect measures here: a bass's low end and its harmonics, and
/// four notes a compressor turns down by up to 9 dB.
fn playing_feeds() -> crate::Feeds {
    let across = |of: fn(f64) -> f64| (0..480).map(|n| of(f64::from(n) / 479.0)).collect::<Vec<_>>();
    // Optional two-column meter capture for screenshots. No audio in the fixture.
    let (input, reduction): (Vec<f64>, Vec<f64>) = if let Ok(path) = std::env::var("SESSION_TOUCH_METERS") {
        let rows = std::fs::read_to_string(path).expect("input and reduction in dB");
        rows.lines()
            .map(|row| {
                let (x, y) = row.split_once(' ').expect("two columns");
                (x.parse::<f64>().expect("input dB"), y.parse::<f64>().expect("reduction dB"))
            })
            .unzip()
    } else {
        (
            across(|t| -8.0 - 40.0 * (t * 4.0).fract()),
            across(|t| -9.0 * (1.0 - (t * 4.0).fract()).powi(2)),
        )
    };
    let output = input.iter().zip(&reduction).map(|(level, gain)| level + gain).collect();
    vec![
        (
            "spectrum".to_owned(),
            across(|t| {
                let peaks = [(0.2, 60.0), (0.3, 48.0), (0.37, 38.0), (0.5, 22.0)];
                let hill = peaks.map(|(at, tall)| tall * (-((t - at) * 26.0_f64).powi(2)).exp());
                -86.0 + 22.0 * (1.0 - t) + hill.iter().sum::<f64>()
            }),
        ),
        ("input_trace".into(), input),
        ("output_trace".into(), output),
        ("gain_reduction_trace".into(), reduction),
    ]
}

/// Optional real processor capture for a screenshot. Each line holds
/// input, gain reduction and output from one point of the history in dB.
fn dynamics_capture(effect: &str) -> Option<crate::Feeds> {
    let folder = std::env::var_os("SESSION_TOUCH_DYNAMICS")?;
    let name = match effect {
        "fts:gate" => "gate.txt",
        "fts:limiter" => "limiter.txt",
        _ => return None,
    };
    let data = std::fs::read_to_string(std::path::Path::new(&folder).join(name)).expect("processor capture");
    let mut traces = ["input_trace", "gain_reduction_trace", "output_trace"].map(|name| (name.to_string(), Vec::new()));
    for row in data.lines() {
        let mut values = row.split_whitespace();
        for (_, trace) in &mut traces {
            trace.push(values.next().expect("three readings").parse().expect("dB"));
        }
    }
    Some(traces.into())
}

/// Its sections in the colours a person gives them.
fn coloured(project: ProjectState) -> ProjectState {
    let regions = project.marks.regions().to_vec();
    regions.iter().fold(project, |project, region| {
        let color = match region.name.split(' ').next() {
            Some("Verse") => 0x2f_9e_6e,
            Some("Chorus") => 0x2f_6f_ee,
            Some("Bridge") => 0x9b_59_e0,
            _ => 0x4f_7f_a8,
        };
        let id = region.id;
        let paint = marker::MarkerAction::SetRegionColor { id, color: Some(color) };
        project.apply(&paint.into()).expect("a colour")
    })
}

/// What the bass has in it, unless a test says.
const EFFECTS: &[&str] = &["fts:comp", "fts:eq"];

/// The band's song, a compressor and an EQ on the bass.
fn with_effects() -> ProjectState {
    with(EFFECTS)
}

/// The band's song, `effects` on the bass.
fn with(effects: &[&str]) -> ProjectState {
    let project = coloured(view_fixtures::named("band").expect("the band").project);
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
    /// As a page in a browser has it: drawn anew for each song, over what
    /// it keeps.
    #[props(default)]
    browser: bool,
    /// What the window has beside the page: a notch, and as much across.
    #[props(default)]
    notch: f64,
    #[props(default = EFFECTS)] effects: &'static [&'static str],
    #[props(default)] recording: bool,
    #[props(default)] locked: bool,
) -> Element {
    let known = use_signal(|| 0_u64);
    let of = use_callback(|id: MediaId| Some(recorded(&id)));
    let shapes = Some(review_view::Shapes { of, version: known.into() });
    let me = use_signal(|| comment::Writer::person(1, "Ada"));
    let mut project = use_signal(|| {
        let mut project = with(effects);
        if effects == face::CHAIN {
            let tracks = project
                .tracks
                .all()
                .iter()
                .filter(|track| track.name != "Bass")
                .take(9)
                .map(|track| track.id)
                .collect::<Vec<_>>();
            for (index, track) in tracks.into_iter().enumerate() {
                for (i, effect) in effects.iter().enumerate() {
                    if index % 4 == i {
                        continue;
                    }
                    let Some((_, mixer_view_model::Edit::Project(add))) =
                        mixer_view_model::inserts::add(&project, effect_chains::Owner::Track(track), effect)
                    else {
                        panic!()
                    };
                    project = project.apply(&add).unwrap();
                }
            }
        }
        if locked {
            let id = project.tracks.all()[0].id.into();
            project = project
                .apply(
                    &mixer::MixerAction::SetVolumeLocked {
                        id,
                        locked: true,
                        level: None,
                    }
                    .into(),
                )
                .unwrap();
        }
        if page == Page::Review {
            use comment::{Comment, Comments, Moment, Writer};
            let one = Comment::new(me(), 1, Moment::at(4.0), "Snare gets lost when the guitars come in");
            let reply = one.reply(Writer::agent("Studio"), 2, "Snare up 1.5 dB. Listen again?");
            let two = Comment::new(Writer::person(2, "Cleo"), 3, Moment::at(9.0), "Kick is too clicky here").through(Moment::at(13.0));
            let mut three = Comment::new(me(), 4, Moment::at(17.0), "Keep this fill");
            three.done = true;
            project.comments = Comments::from_parts([one, reply, two, three]);
        }
        project
    });
    let mut playhead = use_signal(|| 5.0_f64);
    let playing = use_signal(|| true);
    let off = use_signal(|| false);
    let recording = use_signal(|| recording);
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
                entry: (title.into(), 1),
                title: title.into(),
                key: "C".into(),
                hue: 219,
            })
            .to_vec()
    });
    let mut song = use_signal(|| 1_usize);
    let elsewhere = far.is_some();
    let mut beat = use_signal(|| 0_u64);
    let mut timeline = use_signal(timeline::Timeline::default);
    let run = use_callback(move |edit: Edit| {
        NOW.with_borrow_mut(|now| now.1.push(edit.clone()));
        // One on another computer is heard to be there later.
        if let Edit::Transport(TransportAction::Seek { seconds }) = &edit
            && !elsewhere
        {
            playhead.set(*seconds);
        }
        if let Edit::Timeline(action) = &edit {
            let next = timeline.peek().apply(action).expect("view change");
            timeline.set(next);
        }
        if let Edit::Project(action) = &edit {
            let next = project.peek().apply(action).expect("applies");
            project.set(next.clone());
            beat += 1;
            NOW.with_borrow_mut(|now| now.0 = next);
        }
    });
    let nothing = use_callback(|_: bool| {});
    let held = use_callback(|on: bool| HELD.with_borrow_mut(|held| held.push(on)));
    let far = use_signal(|| far.clone());
    let open = use_callback(move |n: usize| song.set(n));
    if browser {
        use_context_provider(crate::Stay::new);
    }
    let record = use_callback(|()| {});
    let again = use_callback(|()| AGAIN.set(AGAIN.get() + 1));
    let fed = use_callback(move |id: effect_chains::BlockId| {
        ASKED.set(ASKED.get() + 1);
        let mut feeds = playing_feeds();
        if let Some((_, _, block)) = project.peek().effects.block(id.0) {
            let effect = block.kind.processor().to_string();
            if let Some(traces) = dynamics_capture(&effect) {
                return Some(traces);
            }
            match effect.as_str() {
                "fts:saturation" => {
                    let transfer = (0..=128).map(|i| ((f64::from(i) / 64. - 1.) * 2.4).tanh()).collect();
                    feeds.push(("transfer".into(), transfer));
                    feeds.push(("reach".into(), vec![0.65, -0.915, 0.915]));
                }
                "fts:reverb" => {
                    let tail = (0..14 * 120)
                        .map(|i| {
                            let x = f64::from(i % 120) / 120.;
                            (1. - x) * (-f64::from(i / 120) / 8.).exp() * (0.65 + 0.25 * (x * 50.).cos())
                        })
                        .collect();
                    feeds.push(("tail_past".into(), tail));
                }
                "fts:delay" => {
                    let repeats = (0..12)
                        .flat_map(|i| {
                            let n = f64::from(i);
                            [n * 250., n * 250., -5. * n, -5. * n, -7. * n, -7. * n, n, 0.]
                        })
                        .collect();
                    feeds.push(("repeats".into(), repeats));
                }
                _ => {}
            }
        }
        Some(feeds)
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
        held,
        open,
        undo: nothing,
        record: Some(record),
        recording: recording.into(),
        far: far.into(),
        heard: Some(crate::Heard {
            by_reference: by_reference.into(),
            hear,
        }),
        again,
        shapes,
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
            div { style: "position:absolute; inset:0 {notch}px;",
                for n in [if browser { song() } else { 0 }] {
                    TouchSession {
                        key: "{n}",
                        timeline: (page == Page::Arrange).then(|| timeline.into()),
                        page, width, wide,
                        slots: crate::Slots {
                            review: (page == Page::Review).then(|| rsx! { crate::review::ReviewHere { width, me } }),
                            // Exercise the frame with a host slot that can open FX.
                            // The timeline's own rows and fingers run in view-test.
                            tracks: Some(rsx! { crate::mix::MixPage {} }),
                            arrange: Some(rsx! { div { "data-test-lanes": "", style: "position:absolute; inset:0;" } }),
                            ..Default::default()
                        },
                        on_back: move |()| LEFT.set(LEFT.get() + 1),
                        on_kept: move |kept: crate::Kept| KEPT.set(kept.written()),
                    }
                }
            }
        }
    }
}

/// `page` in a window of `size`.
fn at(page: Page, size: (u32, u32)) -> Headless {
    drawn(held(page, size))
}

fn held(page: Page, size: (u32, u32)) -> HeldProps {
    HeldProps {
        page,
        size,
        far: None,
        by_reference: false,
        alone: false,
        browser: false,
        notch: 0.0,
        effects: EFFECTS,
        recording: false,
        locked: false,
    }
}

fn drawn(props: HeldProps) -> Headless {
    let size = props.size;
    let mut window = Headless::new(VirtualDom::new_with_props(Held, props), size, 0.0);
    window.settle(0.0);
    window.settle(40.0);
    // Its letters have come.
    window.settle(50.0);
    window
}

fn opened(page: Page, wide: bool) -> Headless {
    opened_far(page, wide, None)
}

fn opened_far(page: Page, wide: bool, far: Option<Far>) -> Headless {
    let kind = far.as_ref().map_or("", |far| if far.cut { "-cut" } else { "-far" });
    let size = if wide { TABLET } else { PHONE };
    let mut window = drawn(HeldProps { far, ..held(page, size) });
    if let Some(folder) = std::env::var_os("SESSION_TOUCH_SHOTS") {
        let name = format!("native-{page:?}{kind}-{}.png", if wide { 820 } else { 402 }).to_lowercase();
        headless_window::write_png(&std::path::Path::new(&folder).join(name), &window.pixels()).expect("kept");
    }
    window
}

#[test]
fn every_page_fits_a_phone_and_a_tablet() {
    for page in PAGES {
        for wide in [false, true] {
            let window = opened(page, wide);
            let (_, _, width, height) = window.find("[data-session-touch]").expect("the page");
            let size = if wide { TABLET } else { PHONE };
            assert_eq!((width, height), (size.0 as f32, size.1 as f32), "{page:?}");
        }
    }
}

fn far(cut: bool) -> Far {
    Far {
        name: "Studio".into(),
        says: if cut { "Lost" } else { "38 ms" }.into(),
        cut,
        heard: !cut,
        asks: false,
        closed: None,
        ..Far::default()
    }
}

/// By its reference no fader changes anything heard: every page says so, and
/// one press gives the tracks. Then both stay in reach, to compare.
#[test]
fn a_song_heard_by_its_reference_says_so_and_a_press_gives_its_tracks() {
    let by_reference = |page, size| {
        let props = HeldProps {
            by_reference: true,
            ..held(page, size)
        };
        let mut window = Headless::new(VirtualDom::new_with_props(Held, props), size, 0.0);
        window.settle(10.0);
        window
    };
    for (page, size, name) in [
        (Page::Tracks, PHONE, "tracks-reference-402.png"),
        (Page::Mix, PHONE, "mix-reference-402.png"),
        (Page::Fx, SIDEWAYS, "fx-reference-sideways.png"),
        (Page::Tracks, TABLET, "tracks-reference-820.png"),
    ] {
        let mut window = by_reference(page, size);
        let heard = |window: &Headless, by: &str| window.find(&format!("[data-touch-heard-by={by}]")).is_some();
        assert!(heard(&window, "reference"), "{page:?}");
        keep(&mut window, name);
        tap(&mut window, "[data-touch-hear=Tracks]", 0.0);
        assert!(!heard(&window, "reference"), "{page:?}: the tracks are heard, nothing more to say");
        tap(&mut window, "[data-touch=mode]", 200.0);
        assert!(heard(&window, "tracks"), "{page:?}: the choice stays, under the mode button");
        tap(&mut window, "[data-touch-hear=Reference]", 400.0);
        tap(&mut window, "[data-touch=sheet-away]", 600.0);
        assert!(heard(&window, "reference"), "{page:?}");
    }
    let window = opened(Page::Tracks, false);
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
    for page in [Page::Play, Page::Tracks, Page::Arrange] {
        let window = opened_far(page, false, Some(closed(false)));
        let (_, _, wide, high) = window.find(button).expect("one press away");
        assert!(wide > 300.0 && high >= 48.0, "{page:?}: {wide} x {high}");
        assert!(window.find("[data-touch=play]").is_some(), "{page:?}: the song is still there");
    }
    AGAIN.set(0);
    NOW.with_borrow_mut(|now| now.1.clear());
    let mut window = opened_far(Page::Tracks, false, Some(closed(false)));
    keep(&mut window, "closed.png");
    tap(&mut window, "[data-touch=mute]", 100.0);
    assert_eq!(NOW.with_borrow(|now| now.1.len()), 0, "nothing gets into a closed song");
    tap(&mut window, button, 200.0);
    assert_eq!(AGAIN.get(), 1);
    let mut opening = opened_far(Page::Tracks, false, Some(closed(true)));
    tap(&mut opening, button, 100.0);
    assert_eq!(AGAIN.get(), 1, "asked for once");
}

#[test]
fn while_the_line_is_down_every_page_says_so_and_nothing_pressed_is_made() {
    for page in [Page::Play, Page::Tracks, Page::Arrange, Page::Mix] {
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
        let mut window = opened_far(Page::Tracks, false, Some(far));
        // The banner and the glow behind a translucent button can move.
        // Only a lit mute turns the background red.
        let muted = |window: &mut Headless| {
            let (x, y) = window.middle(mute).expect("a mute");
            let picture = window.pixels();
            let at = 4 * (y as usize * picture.width as usize + x as usize - 10);
            picture.rgba[at].saturating_sub(picture.rgba[at + 1]) > 50
        };
        let before = muted(&mut window);
        let at = window.middle(mute).expect("a mute");
        window.down(at, 60.0);
        window.up(at, 70.0);
        window.settle(100.0);
        (NOW.with_borrow(|now| now.1.len()), muted(&mut window) != before)
    };
    assert_eq!(pressed(far(false)), (1, true));
    assert_eq!(pressed(far(true)), (0, false), "not made, and not shown as if it were");
    let late = Far {
        says: "No sound".into(),
        heard: false,
        ..far(false)
    };
    assert_eq!(pressed(late.clone()), (1, true), "the line is up");
    let window = opened_far(Page::Tracks, false, Some(late));
    assert!(window.find("[data-touch-cut]").is_none() && window.find("[data-touch-line]").is_some());
}

#[test]
fn a_slow_link_is_shown_while_the_song_can_still_be_heard() {
    let slow = Far {
        delay_ms: Some(1500),
        ..far(false)
    };
    let window = opened_far(Page::Play, false, Some(slow));
    assert!(window.find("[data-touch-line=weak]").is_some());
    assert!(window.find("[data-touch-cut]").is_none());
}

/// Pressed and let go in the middle of `selector`, at `at` ms.
fn tap(window: &mut Headless, selector: &str, at: f64) {
    if window.find(selector).is_none() && matches!(selector, "[data-touch=mode]" | "[data-touch=songs]" | "[data-touch=leave]") {
        tap(window, "[data-touch=more]", at);
    }
    let middle = window.middle(selector).unwrap_or_else(|| panic!("{selector} is there"));
    window.down(middle, at);
    window.up(middle, at + 10.0);
    window.settle(at + 20.0);
    window.settle(at + 60.0);
}

/// The bass's own effects, from the mixer: its macros come first.
fn to_the_basss_effects(window: &mut Headless, at: f64) {
    tap(window, "[data-touch-strip=Bass] [data-touch=effects]", at);
    tap(window, "[data-touch-side=Effects]", at + 80.0);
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
        drawn(HeldProps {
            alone: true,
            ..held(Page::Tracks, PHONE)
        })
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
    let mut window = opened(Page::Tracks, false);
    to_the_basss_effects(&mut window, 100.0);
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
    tap(&mut window, "[data-touch=leave]", 1_100.0);
    assert!(window.find("[data-touch-master]").is_some(), "back at the mixer");
}

#[test]
fn an_eqs_bands_are_dots_on_its_curve() {
    NOW.with_borrow_mut(|now| now.1.clear());
    let mut window = opened(Page::Tracks, false);
    to_the_basss_effects(&mut window, 100.0);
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

/// Every page the foot can have here.
const PAGES: [Page; 7] = [
    Page::Play,
    Page::Tracks,
    Page::Arrange,
    Page::Mix,
    Page::Fx,
    Page::Takes,
    Page::Songs,
];

fn shown(window: &Headless, page: Page) -> bool {
    window.find(&format!("[data-session-touch={page:?}]")).is_some()
}

#[test]
fn the_bars_stay_round_every_page_and_everything_on_them_is_a_thumbs() {
    for size in [PHONE, SMALL, SIDEWAYS, TABLET] {
        let mut tops = Vec::new();
        for page in PAGES {
            let mut window = at(page, size);
            keep(&mut window, &format!("frame-{page:?}-{}.png", size.0).to_lowercase());
            for press in ["position", "line", "more", "loop", "back", "play", "forward"] {
                let (x, y, wide, high) = window.find(&format!("[data-touch={press}]")).expect(press);
                let inside = x >= 0.0 && y >= 0.0 && x + wide <= size.0 as f32 + 0.5 && y + high <= size.1 as f32 + 0.5;
                assert!(inside, "{page:?} at {size:?}: {press} {x} {y} {wide} {high}");
                assert!(wide >= 39.5 && high >= 43.5, "{page:?} at {size:?}: {press} {wide} x {high}");
            }
            let (_, y, ..) = window.find("[data-touch=play]").expect("play");
            tops.push(y);
            if page == Page::Mix {
                for press in [
                    "[data-touch-into]",
                    "[data-touch=effects]",
                    "[data-touch=mute]",
                    "[data-touch=solo]",
                ] {
                    let (_, _, wide, high) = window.find(press).expect(press);
                    assert!(wide >= 43.5 && high >= 43.5, "Mix at {size:?}: {press} {wide} x {high}");
                }
                let (_, _, wide, high) = window.find("[data-touch-fader]").expect("a fader");
                assert!(wide >= 43.5 && high >= 150.0, "Mix at {size:?}: a fader of {wide} x {high}");
            }
        }
        assert!(tops.iter().all(|y| *y == tops[0]), "play stays where it is: {tops:?}");
    }
}

#[test]
fn the_foot_goes_to_its_pages_and_the_mode_decides_which() {
    let mut window = opened(Page::Play, false);
    for (name, page) in [
        ("TCP", Page::Tracks),
        ("Arrange", Page::Arrange),
        ("Inspector", Page::Inspector),
        ("Mix", Page::Mix),
        ("FX", Page::Fx),
    ] {
        tap(&mut window, &format!("[data-touch-tab={name}]"), 0.0);
        assert!(shown(&window, page), "{name}");
    }
    assert!(window.find("[data-touch-tab=Review]").is_none(), "nobody has that page");
    tap(&mut window, "[data-touch=mode]", 200.0);
    keep(&mut window, "menu-402.png");
    tap(&mut window, "[data-touch-mode=Record]", 300.0);
    assert!(window.find("[data-touch-tab=Takes]").is_some() && window.find("[data-touch-tab=FX]").is_none());
    assert!(shown(&window, Page::Play), "FX isn't there to record");
    assert!(window.find("[data-touch=record]").is_some() && window.find("[data-touch=loop]").is_some());
    tap(&mut window, "[data-touch=mode]", 400.0);
    tap(&mut window, "[data-touch-mode=Live]", 500.0);
    tap(&mut window, "[data-touch-tab=Songs]", 600.0);
    assert!(shown(&window, Page::Songs) && shown_kept() == "Live transport progress");
}

#[test]
fn back_goes_one_level_out_and_then_leaves_the_song() {
    AGAIN.set(0);
    let leave = "[data-touch=leave]";
    let mut window = opened(Page::Tracks, false);
    // An effect, its strip, the page it was opened from.
    to_the_basss_effects(&mut window, 0.0);
    tap(&mut window, "[data-touch-effect=Compressor]", 200.0);
    assert!(window.find("[data-touch-effect-page=Compressor]").is_some());
    tap(&mut window, leave, 400.0);
    assert!(window.find("[data-touch-whole=Bass]").is_some());
    tap(&mut window, leave, 600.0);
    assert!(shown(&window, Page::Tracks));
    // The songs, over a page of the foot, and over one opened from another.
    tap(&mut window, "[data-touch=songs]", 800.0);
    assert!(shown(&window, Page::Songs));
    tap(&mut window, leave, 1_000.0);
    assert!(shown(&window, Page::Tracks));
    tap(&mut window, "[data-touch-strip=Bass] [data-touch=effects]", 1_010.0);
    tap(&mut window, "[data-touch=songs]", 1_020.0);
    tap(&mut window, "[data-touch=songs]", 1_030.0);
    assert!(window.find("[data-touch-whole=Bass]").is_some());
    tap(&mut window, leave, 1_040.0);
    assert!(shown(&window, Page::Tracks));
    // A sheet first.
    tap(&mut window, "[data-touch=line]", 1_200.0);
    keep(&mut window, "line-402.png");
    window.find("[data-touch-sheet=Connection]").expect("what the line is");
    tap(&mut window, "[data-touch=sheet-away]", 1_400.0);
    assert_eq!(LEFT.get(), 0);
    tap(&mut window, "[data-touch=more]", 1_500.0);
    tap(&mut window, "[data-touch=sessions]", 1_600.0);
    assert_eq!(LEFT.take(), 1, "out of the song");
}

#[test]
fn the_songs_over_a_page_go_away_where_they_are_a_page_too() {
    let mut window = opened(Page::Mix, false);
    tap(&mut window, "[data-touch=mode]", 0.0);
    tap(&mut window, "[data-touch-mode=Live]", 200.0);
    tap(&mut window, "[data-touch=songs]", 400.0);
    assert!(shown(&window, Page::Songs));
    tap(&mut window, "[data-touch=leave]", 600.0);
    assert!(shown(&window, Page::Mix), "the page it was pressed on");
}

#[test]
fn fx_pressed_again_shows_all_of_the_strip_and_its_arrows_go_to_the_next() {
    let mut window = opened(Page::Tracks, false);
    to_the_basss_effects(&mut window, 0.0);
    tap(&mut window, "[data-touch-effect=EQ]", 200.0);
    tap(&mut window, "[data-touch-tab=FX]", 400.0);
    assert!(window.find("[data-touch-whole=Bass]").is_some());
    tap(&mut window, "[data-touch=strip-after]", 600.0);
    assert!(window.find("[data-touch-whole=Bass]").is_none());
    tap(&mut window, "[data-touch=strip-before]", 800.0);
    assert!(window.find("[data-touch-whole=Bass]").is_some());
}

#[test]
fn progress_in_more_and_transport_at_position_are_independent() {
    let mut window = opened(Page::Arrange, false);
    let room = |window: &Headless| window.find("[data-test-lanes]").expect("the lanes").3;
    let first = room(&window);
    let play = window.find("[data-touch=play]").unwrap();
    assert!(window.find("[data-touch=undo]").is_none());
    tap(&mut window, "[data-touch=more]", 0.0);
    assert!(window.find("[data-touch=undo]").is_some() && window.find("[data-touch=redo]").is_some());
    tap(&mut window, "[data-touch=progress]", 80.0);
    assert_eq!(window.find("[data-touch=play]"), Some(play));
    window.down((8., 550.), 155.);
    window.up((8., 550.), 165.);
    window.settle(180.);
    assert!(window.find("[data-progress-song]").is_none());
    let second = room(&window);
    tap(&mut window, "[data-touch=position]", 200.0);
    assert!(window.find("[data-touch=play]").is_none());
    keep(&mut window, "bare-402.png");
    assert!(first < second && second < room(&window), "their room is the page's");
    assert_eq!(shown_kept(), "Mix");
    tap(&mut window, "[data-touch=position]", 400.0);
    assert!(window.find("[data-touch=play]").is_some());
    assert_eq!(shown_kept(), "Mix transport");
}

#[test]
fn a_press_on_the_song_goes_to_a_section_and_a_finger_along_it_to_a_bar() {
    let mut window = opened(Page::Mix, false);
    NOW.with_borrow_mut(|now| now.1.clear());
    let song = progress_view_model::song(&with_effects());
    let last = song.sections.last().expect("sections");
    let (left, y, wide, high) = window.find("[data-progress-song]").expect("the song");
    let x = |through: f64| left + through as f32 * wide;
    let middle = (x((last.from + last.to) / 2.0), y + high / 2.0);
    window.down(middle, 0.0);
    window.up(middle, 10.0);
    window.settle(20.0);
    assert_eq!(sought(), [last.start], "the section's start");
    NOW.with_borrow_mut(|now| now.1.clear());
    let from = (x(0.05), y + high / 2.0);
    window.down(from, 100.0);
    for n in 1..=10_u8 {
        // Off the bar, upwards, and still along the song.
        window.move_to((from.0 + 0.04 * wide * f32::from(n), from.1 - 12.0 * f32::from(n)), true, 100.0);
    }
    window.settle(150.0);
    assert_eq!(sought(), [0.0; 0], "not before it's let go");
    window.up((from.0 + 0.4 * wide, from.1 - 120.0), 200.0);
    window.settle(210.0);
    let to = sought();
    let tempo = with_effects().tempo;
    let bar = tempo.bar_at(time::Seconds(to[0] + 1e-3));
    assert!(to.len() == 1 && (bar.beat, bar.hundredths()) == (1, 0), "a bar line: {to:?}");
    assert!((to[0] - (song.start + 0.45 * song.length())).abs() < 2.0, "{to:?}");
}

#[test]
fn an_upright_fader_goes_with_the_finger_and_twice_pressed_to_nought() {
    let mut window = opened(Page::Mix, false);
    let project = with_effects();
    let first = mixer_view_model::strips(&project, None).remove(0);
    let track = crate::mix::track_of(first.id).expect("a track's");
    let gain = || NOW.with_borrow(|now| now.0.mixer.strip(track).gain);
    let slot = format!("[data-touch-strip={}] [data-touch-fader]", first.name);
    let (_, _, _, high) = window.find(&slot).expect("its fader");
    assert!(high > 220.0, "most of the page's height: {high}");
    let (x, y) = window.middle(&slot).expect("its fader");
    NOW.with_borrow_mut(|now| *now = (project.clone(), Vec::new()));
    window.down((x, y), 0.0);
    window.settle(5.0);
    for by in [12.0, 40.0, 90.0] {
        window.move_to((x, y + by), true, 10.0);
    }
    window.up((x, y + 90.0), 20.0);
    let way = f64::from(high) - 24.0;
    let went = mixer_view_model::fader::position(first.volume) - mixer_view_model::fader::position(gain());
    assert!((went * way - 78.0).abs() < 3.0, "as far as the finger: {} px", went * way);
    for at in [1_000.0, 1_150.0] {
        CLOCK.set(at);
        window.down((x, y), at);
        window.up((x, y), at + 20.0);
    }
    assert_eq!(gain(), 1.0, "0 dB");
}

#[test]
fn the_next_song_opens_on_the_page_the_last_was_on() {
    for browser in [false, true] {
        let mut window = drawn(HeldProps {
            browser,
            ..held(Page::Mix, PHONE)
        });
        tap(&mut window, "[data-touch-into]", 0.0);
        assert!(window.find("[data-touch-strip=Kick]").is_some(), "a group opened");
        tap(&mut window, "[data-touch=mode]", 10.0);
        tap(&mut window, "[data-touch-mode=Live]", 20.0);
        tap(&mut window, "[data-touch-strip=Bass] [data-touch=effects]", 30.0);
        tap(&mut window, "[data-touch-side=Effects]", 35.0);
        tap(&mut window, "[data-touch-effect=Compressor]", 40.0);
        tap(&mut window, "[data-touch=songs]", 50.0);
        tap(&mut window, "[data-touch-song-open=false]", 60.0);
        window.settle(70.0);
        assert!(shown(&window, Page::Songs), "browser {browser}: still the songs");
        assert!(window.find("[data-touch-tab=Songs]").is_some(), "browser {browser}: still Live");
        tap(&mut window, "[data-touch=leave]", 80.0);
        assert!(shown(&window, Page::Fx), "browser {browser}: the page before them");
        assert!(
            window.find("[data-touch-effect-page]").is_none(),
            "browser {browser}: another song's effects, from the start"
        );
        tap(&mut window, "[data-touch=leave]", 90.0);
        assert!(shown(&window, Page::Mix), "browser {browser}");
        assert!(
            window.find("[data-touch-strip=Kick]").is_none(),
            "browser {browser}: its groups are its own"
        );
    }
}

#[test]
fn a_group_stays_open_while_an_effect_in_it_is_looked_at() {
    for page in [Page::Mix, Page::Tracks] {
        let mut window = opened(page, false);
        tap(&mut window, "[data-touch-into]", 0.0);
        let kick = "[data-touch-strip=Kick]";
        assert!(window.find(kick).is_some());
        tap(&mut window, &format!("{kick} [data-touch=effects]"), 100.0);
        assert!(shown(&window, Page::Fx));
        tap(&mut window, "[data-touch=leave]", 200.0);
        assert!(shown(&window, page) && window.find(kick).is_some(), "{page:?}");
    }
}

#[test]
fn two_quick_jumps_use_the_position_shown_before_the_sound_returns() {
    let mut window = opened_far(Page::Play, false, Some(far(false)));
    NOW.with_borrow_mut(|now| now.1.clear());
    tap(&mut window, "[data-touch=forward]", 0.0);
    tap(&mut window, "[data-touch=forward]", 100.0);
    let jumps = sought();
    assert_eq!(jumps.len(), 2);
    assert!(jumps[1] > jumps[0], "{jumps:?}");
}

#[test]
fn a_song_elsewhere_stands_where_the_finger_let_go_until_its_heard_there() {
    let mut window = opened_far(Page::Play, false, Some(far(false)));
    let line = |window: &Headless| {
        let (x, _, _, _) = window.find("[data-progress-through]").expect("the line");
        x
    };
    let (left, y, wide, high) = window.find("[data-progress-song]").expect("the song");
    let (y, was) = (y + high / 2.0, line(&window));
    window.down((left + 0.3 * wide, y), 0.0);
    for n in 1..=5_u8 {
        window.move_to((left + (0.3 + 0.08 * f32::from(n)) * wide, y), true, 10.0);
    }
    // In a section, not at its start.
    window.move_to((left + 0.75 * wide, y), true, 15.0);
    window.up((left + 0.75 * wide, y), 20.0);
    window.settle(40.0);
    let stands = line(&window);
    assert!(stands > was + 0.3 * wide, "{was} {stands}");
    // Another press is about where it is then.
    window.down((left + 0.05 * wide, y), 60.0);
    window.settle(70.0);
    assert_eq!(line(&window), was);
}

/// The Drums' upright fader, a finger on it and moving, and its gain.
fn held_fader() -> (Headless, (f32, f32), impl Fn() -> f64) {
    let mut window = opened(Page::Mix, false);
    window.by_finger(true);
    let project = with_effects();
    let first = mixer_view_model::strips(&project, None).remove(0);
    let track = crate::mix::track_of(first.id).expect("a track's");
    let from = window
        .middle(&format!("[data-touch-strip={}] [data-touch-fader]", first.name))
        .expect("its fader");
    NOW.with_borrow_mut(|now| *now = (project, Vec::new()));
    window.down(from, 0.0);
    window.settle(5.0);
    for by in [12.0, 40.0] {
        window.move_to((from.0, from.1 + by), true, 10.0);
    }
    (window, from, move || NOW.with_borrow(|now| now.0.mixer.strip(track).gain))
}

#[test]
fn a_second_finger_leaves_the_first_ones_fader_to_it() {
    let (mut window, (x, y), gain) = held_fader();
    window.by_second_finger(true);
    let mute = window.middle("[data-touch-strip=Bass] [data-touch=mute]").expect("another's");
    window.down(mute, 20.0);
    window.up(mute, 30.0);
    window.by_second_finger(false);
    let before = gain();
    window.move_to((x, y + 90.0), true, 40.0);
    assert!(gain() < before, "it still goes with the first: {} {before}", gain());
    window.up((x, y + 90.0), 50.0);
}

#[test]
fn a_fader_keeps_its_finger_off_the_page_and_scrolls_nothing() {
    let (mut window, (x, y), gain) = held_fader();
    let strip = |window: &Headless| window.find("[data-touch-strip=Bass]").expect("a strip");
    let stood = strip(&window);
    // Over the song's name, the thumb drifting to the side, and back.
    for (across, at) in [(-6.0, y - 60.0), (-24.0, 200.0), (-60.0, 20.0)] {
        window.move_to((x + across, at), true, 20.0);
    }
    let top = gain();
    window.move_to((x - 40.0, y + 60.0), true, 30.0);
    window.settle(40.0);
    assert!(gain() < top, "still its: {} {top}", gain());
    assert_eq!(strip(&window), stood, "the strips stand");
    window.up((x - 40.0, y + 60.0), 50.0);
    for n in 0..20_u8 {
        window.settle(60.0 + 16.0 * f64::from(n));
    }
    assert_eq!(strip(&window), stood, "and aren't flung");
    let last = gain();
    window.move_to((x, y), false, 500.0);
    assert_eq!(gain(), last, "let go");
}

#[test]
fn beside_a_notch_a_press_goes_to_the_section_under_it() {
    let mut window = drawn(HeldProps {
        notch: 62.0,
        ..held(Page::Play, SIDEWAYS)
    });
    NOW.with_borrow_mut(|now| now.1.clear());
    let song = progress_view_model::song(&with_effects());
    let (x, y, wide, high) = window.find("[data-progress-song]").expect("the song");
    assert!(x > 62.0 && wide < 750.0, "between the notch and the other edge: {x} {wide}");
    for (n, section) in song.sections.iter().enumerate() {
        let late = section.from + 0.8 * section.width();
        let (to, at) = ((x + late as f32 * wide, y + high / 2.0), 100.0 * f64::from(n as u8));
        window.down(to, at);
        window.settle(at + 5.0);
        window.up(to, at + 10.0);
        window.settle(at + 20.0);
    }
    let mut starts: Vec<f64> = song.sections.iter().map(|section| section.start).collect();
    // The page's margin beside the last is still it.
    window.down((x + wide + 6.0, y + high / 2.0), 2_000.0);
    window.up((x + wide + 6.0, y + high / 2.0), 2_010.0);
    window.settle(2_020.0);
    starts.extend(starts.last().copied());
    assert_eq!(sought(), starts);
}

#[test]
fn a_second_finger_leaves_the_song_where_it_is() {
    let mut window = opened(Page::Play, false);
    window.by_finger(true);
    NOW.with_borrow_mut(|now| now.1.clear());
    let (left, y, wide, high) = window.find("[data-progress-song]").expect("the song");
    let y = y + high / 2.0;
    window.down((left + 0.1 * wide, y), 0.0);
    for n in 1..=5_u8 {
        window.move_to((left + (0.1 + 0.04 * f32::from(n)) * wide, y), true, 10.0);
    }
    window.by_second_finger(true);
    window.down((200.0, 300.0), 20.0);
    window.up((200.0, 300.0), 30.0);
    window.by_second_finger(false);
    window.settle(40.0);
    assert_eq!(sought(), [0.0; 0], "the first is still on it");
    window.up((left + 0.3 * wide, y), 50.0);
    window.settle(60.0);
    assert_eq!(sought().len(), 1);
}

#[test]
fn a_fitting_bank_has_just_the_master_switch() {
    let window = opened(Page::Mix, true);
    assert!(window.find("[data-mixer-master]").is_some());
    assert!(window.find("[data-mixer-overview]").is_none());
    assert_eq!(
        window.find("[data-mixer]").unwrap().1,
        window.find("[data-mixer-master]").unwrap().1
    );
}

#[test]
fn master_switch_and_overview_move_only_the_bank() {
    let mut window = opened(Page::Mix, false);
    let master = "[data-touch-master]";
    let switch = "[data-mixer-master]";
    let before = window.find(master).unwrap();
    let (_, _, w, h) = window.find(switch).unwrap();
    assert!(w >= 44. && h >= 44.);
    tap(&mut window, switch, 10.);
    assert!(window.find(master).is_none());
    tap(&mut window, switch, 200.);
    assert_eq!(window.find(master).unwrap().0, before.0);
    tap(&mut window, "[data-touch-into]", 400.);
    let (x, y, w, h) = window.find("[data-mixer-overview]").unwrap();
    assert!(h >= 44.);
    let first = "[data-touch-strip=Drums]";
    let left = window.find(first).unwrap().0;
    window.down((x + 2., y + h / 2.), 600.);
    window.move_to((x + w - 3., y + h / 2.), true, 620.);
    window.settle(630.);
    assert!(window.find("[data-bank-name]").is_some());
    assert!(window.find(first).is_none_or(|r| r.0 < left));
    window.up((x + w - 3., y + h / 2.), 650.);
    window.settle(670.);
    assert!(window.find("[data-bank-name]").is_none());
    window.wheel((x + w / 2., y + h / 2.), -100., 690.);
    window.settle(730.);
    assert_eq!(window.find(first).unwrap().0, left, "wheel returns to the first strip");
    assert_eq!(window.find(master).unwrap().0, before.0);
    assert!(NOW.with_borrow(|now| now.1.is_empty()));
}

#[test]
fn the_strips_scroll_sideways_and_the_master_stays() {
    let mut window = opened(Page::Mix, false);
    let master = window.find("[data-touch-master]").expect("the master");
    assert!((master.0 + master.2 - PHONE.0 as f32).abs() < 1.0, "at the right: {master:?}");
    // A group's tracks come out beside it.
    let columns = |window: &Headless, name: &str| window.find(&format!("[data-touch-strip={name}]")).map(|at| at.0);
    assert!(columns(&window, "Kick").is_none());
    tap(&mut window, "[data-touch-into]", 0.0);
    let (group, kick) = (
        columns(&window, "Drums").expect("the group"),
        columns(&window, "Kick").expect("its first"),
    );
    assert!(kick > group && kick - group < 90.0, "{group} {kick}");
    keep(&mut window, "mix-open-402.png");
    NOW.with_borrow_mut(|now| now.1.clear());
    window.by_finger(true);
    let (x, y) = window.middle("[data-touch-strip=Kick] [data-touch-fader]").expect("a fader");
    window.down((x, y), 500.0);
    for n in 1..12_u8 {
        window.move_to((x - 10.0 * f32::from(n), y - 2.0 * f32::from(n)), true, 500.0 + 8.0 * f64::from(n));
        window.settle(500.0 + 8.0 * f64::from(n));
    }
    // Measure while the finger is still down. After release, momentum can
    // carry even the overheads out of the visible part of the bank.
    let stood = kick + 2.0 * (kick - group);
    assert!(columns(&window, "Overheads").expect("still there") < stood - 40.0, "it scrolled");
    window.up((x - 110.0, y - 22.0), 600.0);
    window.settle(620.0);
    assert_eq!(NOW.with_borrow(|now| now.1.len()), 0, "and no fader moved");
    assert_eq!(window.find("[data-touch-master]"), Some(master));
}

#[test]
fn a_marker_is_left_where_it_plays_and_stands_among_the_sections() {
    NOW.with_borrow_mut(|now| now.1.clear());
    let mut window = opened(Page::Play, false);
    tap(&mut window, "[data-touch=marker]", 100.0);
    let left = NOW.with_borrow(|now| now.0.marks.markers().iter().any(|mark| mark.at == 5.0));
    assert!(left, "where it plays");
    let name = window.find("[data-touch=marker-name]").expect("its name is asked for");
    assert!(name.1 + name.3 < 200.0, "over the keyboard: {name:?}");
    keep(&mut window, "marker-402.png");
    tap(&mut window, "[data-touch=marker-done]", 300.0);
    assert!(window.find("[data-touch-sheet]").is_none(), "away again");
    keep(&mut window, "marked-402.png");
    tap(&mut window, "[data-touch=edit-marker]", 500.0);
    assert!(window.find("[data-touch=remove-marker]").is_some());
}

/// Where the song was told to go.
fn sought() -> Vec<f64> {
    let seek = |edit: &Edit| match edit {
        Edit::Transport(TransportAction::Seek { seconds }) => Some(*seconds),
        _ => None,
    };
    NOW.with_borrow(|now| now.1.iter().filter_map(seek).collect())
}

/// What the device was last told to remember.
fn shown_kept() -> String {
    KEPT.with_borrow(Clone::clone)
}

#[test]
fn a_phone_on_its_side_has_an_effects_picture_beside_its_controls() {
    for (effect, picture, control) in [
        ("Compressor", "[data-touch-turned]", "[data-touch-slide=threshold]"),
        ("EQ", "[data-touch-curve]", "[data-touch-slide=freq_1]"),
    ] {
        let mut window = at(Page::Tracks, SIDEWAYS);
        to_the_basss_effects(&mut window, 100.0);
        // Bring both rows clear of the section bar in landscape.
        window.wheel((640.0, 250.0), 8.0, 200.0);
        window.settle(250.0);
        tap(&mut window, &format!("[data-touch-effect={effect}]"), 300.0);
        keep(&mut window, &format!("native-{effect}-sideways.png").to_lowercase());
        let (left, top, wide, _) = window.find(picture).expect("its picture");
        let (x, y, ..) = window.find(control).expect("its first control");
        assert!(left + wide <= x && (top - y).abs() < 60.0, "{effect}: {left} {top} {wide}, {x} {y}");
    }
}

/// Weight belongs to the bass channel in the factory set.
fn bass_channel() -> Headless {
    drawn(HeldProps {
        effects: &["fts:bass-channel", "fts:eq"],
        ..held(Page::Tracks, PHONE)
    })
}

fn macro_of_the_bass(name: &str) -> Option<signal::Macro> {
    NOW.with_borrow(|now| {
        let bass = now.0.tracks.all().iter().find(|track| track.name == "Bass")?.id;
        let chain = now.0.effects.chain(effect_chains::Owner::Track(bass))?;
        chain.macros.iter().find(|knob| knob.name == name).cloned()
    })
}

/// A finger along `selector`, `by` px in ten steps, at `at`.
fn slide(window: &mut Headless, selector: &str, by: f32, at: f64) {
    let (x, y) = window.middle(selector).unwrap_or_else(|| panic!("{selector} is there"));
    window.down((x, y), at);
    for n in 1..=10_u8 {
        window.move_to((x + by * f32::from(n) / 10.0, y), true, at + f64::from(n));
    }
    window.up((x + by, y), at + 12.0);
    window.settle(at + 20.0);
    window.settle(at + 60.0);
}

#[test]
fn a_strips_effects_open_as_macros_and_a_finger_turns_one() {
    NOW.with_borrow_mut(|now| now.1.clear());
    let mut window = bass_channel();
    window.by_finger(true);
    tap(&mut window, "[data-touch-strip=Bass] [data-touch=effects]", 100.0);
    assert!(window.find("[data-macro-page=bass]").is_some(), "a bass's");
    assert!(asked_of_effects().is_empty(), "looking writes nothing");
    keep(&mut window, "macros-402.png");
    let (_, _, wide, high) = window.find("[data-macro=Weight]").expect("the bass weight");
    assert!(wide > 60.0 && high >= 44.0, "{wide} x {high}");
    slide(&mut window, "[data-macro=Weight]", 40.0, 300.0);
    let knob = macro_of_the_bass("Weight").expect("it is the bass's now");
    assert!(knob.value.get() > knob.rest().get(), "more of it: {:?}", knob.value);
    let puts = asked_of_effects().iter().filter(|asked| asked.starts_with("PutMacro")).count();
    assert_eq!(puts, 1, "once, with the first turn");
    assert!(window.find("[data-macro=Weight]").is_some(), "and its tile remains");
    keep(&mut window, "macros-turned-402.png");
}

// A press elsewhere rules out a second tap on this tile, so the cells
// deliver the first tap without waiting for the double-tap timer.
fn open_tile(window: &mut Headless, name: &str, other: &str, at: f64) {
    tap(window, &format!("[data-macro={name}]"), at);
    let point = window.middle(&format!("[data-macro={other}]")).expect("another tile");
    window.down(point, at + 80.);
    window.settle(at + 90.);
    window.up(point, at + 100.);
    window.settle(at + 110.);
}

#[test]
fn a_tap_on_a_macro_shows_it_close_up_and_back_goes_out_again() {
    let mut window = bass_channel();
    tap(&mut window, "[data-touch-strip=Bass] [data-touch=effects]", 100.0);
    slide(&mut window, "[data-macro=Weight]", 40.0, 300.0);
    open_tile(&mut window, "Weight", "Growl", 500.0);
    assert!(window.find("[data-macro-close=Weight]").is_some());
    keep(&mut window, "macro-close-402.png");
    assert!(window.find("[data-macro-effect]").is_some(), "from there to the whole effect");
    tap(&mut window, "[data-touch=leave]", 700.0);
    assert!(window.find("[data-macro-close]").is_none() && window.find("[data-macro-page=bass]").is_some());
    tap(&mut window, "[data-touch-side=Effects]", 900.0);
    assert!(window.find("[data-touch-folder=Tone]").is_some(), "the effects by phase");
    keep(&mut window, "macros-effects-402.png");
}

/// From the kick to any strip there is, and back to one of the last.
#[test]
fn any_strip_is_two_taps_away_on_the_fx_page() {
    let mut window = opened(Page::Tracks, false);
    tap(&mut window, "[data-touch-strip=Bass] [data-touch=effects]", 100.0);
    tap(&mut window, "[data-touch=strips]", 300.0);
    assert!(window.find("[data-touch-to-in=Buses] [data-touch-to=Master]").is_some());
    keep(&mut window, "go-to-402.png");
    tap(&mut window, "[data-touch-to-in=Buses] [data-touch-to=Master]", 500.0);
    assert!(window.find("[data-touch-whole=Master]").is_some());
    assert!(
        window.find("[data-touch=strips]").is_some() && window.find("[data-touch-to-in]").is_none(),
        "the list is gone"
    );
    tap(&mut window, "[data-touch=strips]", 700.0);
    tap(&mut window, "[data-touch-to-in=\"Last\u{a0}used\"] [data-touch-to=Bass]", 900.0);
    assert!(window.find("[data-touch-whole=Bass]").is_some());
}

#[test]
fn kick_macros_open_from_inside_the_drums() {
    let mut window = opened(Page::Mix, false);
    tap(&mut window, "[data-touch-into]", 100.0);
    tap(&mut window, "[data-touch-strip=Kick] [data-touch=effects]", 300.0);
    assert!(window.find("[data-macro-page=kick]").is_some());
    keep(&mut window, "empty-kick-402.png");
    window.by_finger(true);
    slide(&mut window, "[data-macro=Mud]", -35.0, 500.0);
    assert!(window.find("[data-macro=Mud]").is_some());
    keep(&mut window, "kick-402.png");
    open_tile(&mut window, "Mud", "Box", 700.0);
    assert!(window.find("[data-macro-close=Mud]").is_some());
    keep(&mut window, "kick-eq-402.png");
}

#[test]
fn listen_names_sections_and_tapping_a_name_seeks_to_its_start() {
    let mut window = opened(Page::Review, false);
    assert!(window.find("[data-touch-tab=Listen]").is_some());
    assert!(window.find("[data-touch-tab=Review]").is_none());
    assert!(window.find("[data-session-touch=Play]").is_some());
    let tree = window.tree();
    let (start, (x, y, w, h)) = tree
        .elements
        .iter()
        .find_map(|e| {
            let start = e.attr("data-wave-section")?.parse::<f64>().ok()?;
            (e.rect.2 > 20. && e.rect.0 > 0.).then_some((start, e.rect))
        })
        .expect("a section in sight");
    assert!(window.find("[data-review-pin]").is_some());
    assert!(window.find("[data-touch-now]").is_some());
    assert!(window.find("[data-touch-tempo]").is_some());
    keep(&mut window, "listen.png");
    let at = (x + w / 2., y + h / 2.);
    window.down(at, 100.);
    window.up(at, 120.);
    window.settle(140.);
    assert!(NOW.with_borrow(|now| {
        now.1
            .iter()
            .any(|edit| matches!(edit, Edit::Transport(TransportAction::Seek { seconds }) if (*seconds - start).abs() < 0.001))
    }));
}

#[test]
fn listen_keeps_the_stage_player_in_live_mode() {
    let mut window = drawn(held(Page::Review, PHONE));
    tap(&mut window, "[data-touch=mode]", 100.);
    tap(&mut window, "[data-touch-mode=Live]", 200.);
    assert!(window.find("[data-touch-section]").is_some());
    assert!(window.find("[data-review-write]").is_none());
    tap(&mut window, "[data-touch=mode]", 300.);
    tap(&mut window, "[data-touch-mode=Mix]", 400.);
    assert!(window.find("[data-review-write]").is_some());
}

fn with_keyboard((size, keyboard): ((u32, u32), u32)) -> Element {
    rsx! {
        div { style: "position:absolute; inset:0 0 {keyboard}px; --st-bars:none;",
            Held { page: Page::Review, size }
        }
    }
}

#[test]
fn review_writes_above_the_keyboard() {
    for (size, keyboard) in [(PHONE, 346), (SIDEWAYS, 220)] {
        let app = VirtualDom::new_with_props(with_keyboard, (size, keyboard));
        let mut window = Headless::new(app, size, 0.);
        window.settle(0.);
        window.settle(50.);
        tap(&mut window, "[data-review-write]", 100.);
        window.key("a", 200.);
        window.settle(240.);
        for field in ["[data-review-write]", "[data-review-send]"] {
            let (_, y) = window.middle(field).expect("ready to send");
            assert!((y + 26. - (size.1 - keyboard) as f32).abs() < 2., "{field} at {y}");
        }
        if size == PHONE {
            keep(&mut window, "review-fit.png");
        }
    }
}

#[test]
fn review_shares_the_section_bar_and_transport() {
    let mut window = opened(Page::Review, false);
    for selector in [
        "[data-review-write]",
        "[data-review-reply]",
        "[data-review-pin]",
        "[data-progress-comment]",
        "[data-progress-section]",
        "[data-progress-through]",
        "[data-touch=play]",
    ] {
        assert!(window.find(selector).is_some(), "missing {selector}");
    }
    tap(&mut window, "[data-review-go]", 100.0);
    assert!(NOW.with_borrow(|now| {
        now.1
            .iter()
            .any(|edit| matches!(edit, Edit::Transport(TransportAction::Seek { seconds }) if *seconds == 4.0))
    }));
}

#[test]
fn review_leaves_a_recording_take_in_place() {
    let mut window = drawn(HeldProps {
        recording: true,
        ..held(Page::Review, PHONE)
    });
    NOW.with_borrow_mut(|now| now.1.clear());
    tap(&mut window, "[data-review-go]", 100.0);
    tap(&mut window, "[data-mix-wave]", 200.0);
    assert!(NOW.with_borrow(|now| {
        !now.1
            .iter()
            .any(|edit| matches!(edit, Edit::Transport(TransportAction::Seek { .. })))
    }));
}

#[test]
fn a_take_that_runs_is_seen_in_every_mode_and_no_press_moves_the_song() {
    let mut window = drawn(HeldProps {
        recording: true,
        ..held(Page::Play, PHONE)
    });
    NOW.with_borrow_mut(|now| now.1.clear());
    let ends = |window: &Headless| window.find("[data-touch=record]").is_some() && window.find("[data-touch=play]").is_some();
    for (n, mode) in ["Live", "Record", "Mix"].into_iter().enumerate() {
        tap(&mut window, "[data-touch=mode]", 1_000.0 * n as f64);
        tap(&mut window, &format!("[data-touch-mode={mode}]"), 1_000.0 * n as f64 + 200.0);
        assert!(ends(&window), "{mode}");
        assert!(window.find("[data-touch=loop]").is_some(), "{mode}: in its place");
    }
    tap(&mut window, "[data-touch=position]", 4_000.0);
    assert!(ends(&window), "the transport stays");
    keep(&mut window, "recording-402.png");
    for (n, press) in ["back", "forward"].into_iter().enumerate() {
        tap(&mut window, &format!("[data-touch={press}]"), 5_000.0 + 200.0 * n as f64);
    }
    tap(&mut window, "[data-touch-section]", 6_000.0);
    let (left, y, wide, high) = window.find("[data-progress-song]").expect("the song");
    for (to, at) in [(0.8, 7_000.0), (0.3, 8_000.0)] {
        window.down((left + to * wide, y + high / 2.0), at);
        window.move_to((left + 0.5 * wide, y + high / 2.0), true, at + 10.0);
        window.up((left + 0.5 * wide, y + high / 2.0), at + 20.0);
        window.settle(at + 30.0);
    }
    assert_eq!(sought(), [0.0; 0], "the take goes on where it is");
}

#[test]
fn no_take_is_offered_of_a_song_on_another_computer() {
    let recorded = |window: &mut Headless| {
        tap(window, "[data-touch=mode]", 0.0);
        window.find("[data-touch-mode=Record]").is_some()
    };
    assert!(recorded(&mut opened(Page::Play, false)));
    let mut there = opened_far(Page::Takes, false, Some(far(false)));
    assert!(shown(&there, Page::Play), "no page of takes");
    assert!(!recorded(&mut there));
}

#[test]
fn a_page_left_with_a_finger_on_it_ends_its_drag() {
    let left = |window: &mut Headless, on: &str, by: (f32, f32)| {
        HELD.with_borrow_mut(Vec::clear);
        window.by_finger(true);
        let (x, y) = window.middle(on).expect("something to drag");
        window.down((x, y), 2_000.0);
        for n in [1.0, 2.0] {
            window.move_to((x + n * by.0, y + n * by.1), true, 2_010.0);
        }
        window.by_second_finger(true);
        // Another finger's lift there isn't this one's.
        window.up((x, y), 2_020.0);
        assert_eq!(HELD.with_borrow(Clone::clone), [true], "{on}: still held");
        tap(window, "[data-touch-tab=Listen]", 2_100.0);
        assert!(shown(window, Page::Play), "{on}");
        HELD.with_borrow(Clone::clone)
    };
    let mut window = opened(Page::Mix, false);
    assert_eq!(left(&mut window, "[data-touch-fader]", (0.0, 30.0)), [true, false]);
    let mut window = opened(Page::Tracks, false);
    to_the_basss_effects(&mut window, 100.0);
    tap(&mut window, "[data-touch-effect=EQ]", 300.0);
    tap(&mut window, "[data-touch=new-band]", 500.0);
    assert_eq!(left(&mut window, "[data-touch-dot=3]", (-20.0, -10.0)), [true, false]);
}

#[test]
fn a_browser_that_waits_for_a_press_says_so_in_words() {
    let sign = |asks: bool, size| {
        let far = Far {
            asks,
            heard: !asks,
            ..far(false)
        };
        let mut window = drawn(HeldProps {
            far: Some(far),
            ..held(Page::Play, size)
        });
        keep(&mut window, if asks { "asks-402.png" } else { "heard-402.png" });
        window.find("[data-touch=line]").expect("the sign").2
    };
    assert!(sign(true, PHONE) > sign(false, PHONE) + 50.0, "its words beside it");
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

#[test]
fn bank_targets_follow_the_drawn_strips() {
    for width in [360, 390, 402] {
        let mut w = at(Page::Mix, (width, 844));
        tap(&mut w, "[data-touch-into]", 100.);
        let check = |w: &Headless, t: f64| {
            let tree = w.tree();
            let canvas = tree.elements.iter().find(|e| e.attr("data-bank-camera").is_some()).unwrap();
            let left = canvas.attr("data-bank-camera").unwrap().parse::<f32>().unwrap() - canvas.rect.0;
            let origin = tree.elements.iter().find(|e| e.attr("data-touch-strip") == Some("Drums")).unwrap();
            assert!(
                (origin.rect.0 + left).abs() < 1.1,
                "{width} at {t}: targets {} camera {}",
                origin.rect.0,
                left
            );
        };
        for n in 0..16 {
            let t = 300. + n as f64 * 400.;
            let (x, y, b, h) = w.find("[data-mixer-overview]").unwrap();
            let pos = (x + b * ((n * 37 + 11) % 100) as f32 / 100., y + h / 2.);
            w.down(pos, t);
            w.settle(t + 2.);
            check(&w, t);
            w.move_to((x + b * 0.8, pos.1), true, t + 8.);
            w.settle(t + 10.);
            check(&w, t + 10.);
            w.up((x + b * 0.8, pos.1), t + 12.);
            w.settle(t + 14.);
            w.by_finger(true);
            w.down((160., 350.), t + 20.);
            for i in 1..5 {
                let at = t + 20. + i as f64 * 8.;
                w.move_to((160. + 25. * i as f32, 350.), true, at);
                w.settle(at);
                check(&w, at);
            }
            w.up((260., 350.), t + 55.);
            for i in 1..=1 + n % 5 {
                let at = t + 55. + i as f64 * 16.;
                w.settle(at);
                check(&w, at);
            }
            let mut at = t + 56. + (1 + n % 5) as f64 * 16.;
            let tree = w.tree();
            let edge = w.find("[data-touch-master]").map_or(width as f32, |r| r.0);
            let mut tested = 0;
            let mut name = "";
            let project = with_effects();
            for e in &tree.elements {
                if let Some(track) = e.attr("data-touch-strip") {
                    name = track;
                }
                if !matches!(e.attr("data-touch"), Some("mute" | "solo")) {
                    continue;
                }
                let (x, y, b, h) = e.rect;
                let pos = (x + b / 2., y + h / 2.);
                if !(0.0..edge).contains(&pos.0) {
                    continue;
                }
                let Some(track) = project.tracks.all().iter().find(|t| t.name == name) else {
                    continue;
                };
                NOW.with_borrow_mut(|now| now.1.clear());
                w.down(pos, at);
                w.up(pos, at + 1.);
                w.settle(at + 2.);
                let hit = NOW.with_borrow(|now| match now.1.last() {
                    Some(Edit::Project(ProjectAction::Mixer(mixer::MixerAction::SetSolo { id, .. }))) => Some(("solo", *id)),
                    Some(Edit::Project(ProjectAction::Mixer(mixer::MixerAction::SetMute {
                        id: StripId::Track(id), ..
                    }))) => Some(("mute", *id)),
                    _ => None,
                });
                assert_eq!(
                    hit,
                    Some((e.attr("data-touch").unwrap(), track.id)),
                    "{width} {n} at {pos:?} {name}"
                );
                tested += 1;
                at += 3.;
            }
            assert!(tested > 1);
            w.by_finger(false);
            tap(&mut w, "[data-mixer-master]", t + 175.);
            check(&w, t + 235.);
            if n % 4 == 1 {
                w.resize((844, width), t + 240.);
                w.settle(t + 260.);
                check(&w, t + 260.);
                w.resize((width, 844), t + 280.);
                w.settle(t + 310.);
                check(&w, t + 310.);
            }
        }
    }
}

#[test]
fn clear_solo_reaches_hidden_strips_in_one_step() {
    for page in [Page::Mix, Page::Tracks, Page::Arrange] {
        let w = at(page, (390, 844));
        assert!(w.find("[data-clear-solo=0]").is_none(), "{page:?}");
    }
    let mut w = at(Page::Mix, (390, 844));
    tap(&mut w, "[data-touch-into]", 100.);
    tap(&mut w, "[data-touch-strip=Kick] [data-touch=solo]", 200.);
    tap(&mut w, "[data-touch-into]", 300.);
    tap(&mut w, "[data-touch-strip=Bass] [data-touch=solo]", 400.);
    let before = NOW.with_borrow(|now| now.0.clone());
    assert!(w.find("[data-clear-solo=2]").is_some());
    tap(&mut w, "[data-clear-solo]", 500.);
    assert!(w.find("[data-clear-solo=0]").is_none());
    let mut history = crate::undo::History::default();
    history.did(&before, &mixer::MixerAction::ClearSolo.into());
    let mut project = NOW.with_borrow(|now| now.0.clone());
    for action in history.step(true) {
        project = project.apply(&action).unwrap();
    }
    assert_eq!(project.mixer, before.mixer);
    assert!(history.step(true).is_empty());
}

#[test]
fn locked_drag_offers_unlock_without_moving() {
    let mut w = drawn(HeldProps {
        locked: true,
        ..held(Page::Mix, (390, 844))
    });
    w.by_finger(true);
    let (x, y) = w.middle("[data-touch-strip=Drums] [data-touch-fader]").unwrap();
    NOW.with_borrow_mut(|now| now.1.clear());
    w.down((x, y), 100.);
    w.move_to((x, y + 21.), true, 120.);
    w.move_to((x, y + 52.), true, 140.);
    w.up((x, y + 52.), 150.);
    w.settle(180.);
    assert!(NOW.with_borrow(|now| now.1.is_empty()));
    tap(&mut w, "[data-unlock-volume]", 200.);
    assert!(NOW.with_borrow(|now| matches!(
        now.1.last(),
        Some(Edit::Project(ProjectAction::Mixer(mixer::MixerAction::SetVolumeLocked {
            locked: false,
            ..
        })))
    )));
}

#[test]
fn track_views_phone_tools_fit_and_recall_without_a_project_edit() {
    for size in [SMALL, PHONE] {
        let mut window = at(Page::Arrange, size);
        assert!(window.find("[data-touch=leave]").is_none());
        assert!(window.find("[data-touch=songs]").is_none());
        let mut edge = 0.;
        for target in [
            "[data-touch=snap]",
            "[data-touch=fit]",
            "[data-touch=insert-track]",
            "[data-touch=position]",
            "[data-touch=line]",
            "[data-track-views=open]",
            "[data-touch=more]",
        ] {
            let (x, _, w, h) = window.find(target).expect(target);
            assert!(
                x >= edge - 0.5 && w >= 39.5 && h >= 39.5 && x + w <= size.0 as f32 + 0.5,
                "{target} at {x} after {edge}, {w} x {h}"
            );
            edge = x + w;
        }
        NOW.with_borrow_mut(|now| now.1.clear());
        tap(&mut window, "[data-track-views=open]", 100.);
        tap(&mut window, "[data-track-view=Overview]", 200.);
        assert!(NOW.with_borrow(|now| matches!(
            now.1.as_slice(),
            [Edit::Timeline(timeline::TimelineAction::ApplyTrackView { layout: Some(_) })]
        )));
    }
}

#[test]
fn stack_folding_is_local_and_power_is_one_gesture() {
    let mut window = opened(Page::Tracks, false);
    tap(&mut window, "[data-touch-strip=Bass] [data-touch=effects]", 100.);
    NOW.with_borrow_mut(|now| now.1.clear());
    HELD.with_borrow_mut(Vec::clear);
    tap(&mut window, "[data-rack-fold=Tone]", 200.);
    assert!(window.find("[data-touch-effect=Compressor]").is_none());
    assert!(asked_of_effects().is_empty());
    tap(&mut window, "[data-rack-power=Tone]", 300.);
    assert_eq!(asked_of_effects().iter().filter(|a| a.starts_with("BypassBlock")).count(), 2);
    assert_eq!(HELD.with_borrow(Clone::clone), [true, false]);
    tap(&mut window, "[data-rack-fold=Tone]", 400.);
    tap(&mut window, "[data-touch-effect=Compressor]", 500.);
    assert!(window.find("[data-touch-effect-page]").is_some());
}

#[test]
fn the_kit_opens_inside_the_track_with_the_pages_still_in_reach() {
    for (size, browser) in [(PHONE, false), (SMALL, true), (SIDEWAYS, false)] {
        let mut window = drawn(HeldProps {
            effects: &["fts:layers"],
            browser,
            ..held(Page::Tracks, size)
        });
        to_the_basss_effects(&mut window, 100.);
        if size == SIDEWAYS {
            window.wheel((640., 250.), 8., 200.);
            window.settle(250.);
        }
        tap(&mut window, "[data-touch-effect]", 300.);

        tap(&mut window, "[data-kit-button=whole-kit]", 500.);
        tap(&mut window, "[data-pad=Kick]", 700.);
        keep(&mut window, &format!("a63-kit-{}.png", size.0));
        assert!(window.find("[data-kit-panel=Kick]").is_some());
        assert_eq!(window.tree().snapshot().matches("data-touch-tab=").count(), 6);
        assert!(window.find("[data-touch=back-out]").is_none());
        let (x, y, w, h) = window.find("[data-pad=Kick]").unwrap();
        assert!(w >= 44. && h >= 44. && x >= 0. && y >= 0. && y + h <= size.1 as f32);
    }
}
