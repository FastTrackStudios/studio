//! The page drawn as the app draws it (Blitz), and touched, over songs that
//! change underneath.

use std::cell::RefCell;

use dioxus::prelude::*;
use effect_chains::{EffectsAction, Owner};
use headless_window::Headless;
use macro_sets::{Page, Place, Sets};
use project::{ProjectAction, ProjectState};
use signal::{Block, Chain, ChainAction};
use track::{Track, TrackId};

use crate::{AllMacros, Host, OneMacro};

const BASS: Owner = Owner::Track(TrackId(1));
const KICK: Owner = Owner::Track(TrackId(2));
/// A track nothing is on yet.
const NEW: Owner = Owner::Track(TrackId(3));

/// What is shown: one of the songs, one of its tracks, close to a macro or not.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    song: usize,
    project: ProjectState,
    owner: Owner,
    close: Option<String>,
}

#[derive(Default)]
struct Seen {
    shown: Option<Signal<Shown>>,
    /// Each edit, with the song it went to.
    written: Vec<(usize, ProjectAction)>,
    /// Drags begun, less those ended.
    held: i32,
}

thread_local! {
    // layout:allow(static) what a test's window shows and wrote
    static SEEN: RefCell<Seen> = RefCell::new(Seen::default());
}

/// A bass and a kick with a compressor and an EQ each, and an empty track.
fn song() -> ProjectState {
    let tracks = [(1, "Bass"), (2, "Kick"), (3, "Thing")].map(|(id, name)| Track::new(TrackId(id), name));
    let project = ProjectState::from_parts(tracks, []);
    [(BASS, 10), (KICK, 20)].into_iter().fold(project, |project, (owner, id)| {
        let comp = Block::signal(id.to_string(), "comp").param("threshold", -20.0);
        let eq = Block::signal((id + 1).to_string(), "eq");
        let chain = Chain::serial("Chain", vec![comp, eq]);
        let action = ChainAction::ReplaceChain { chain };
        project.apply(&EffectsAction { owner, action }.into()).expect("its effects")
    })
}

#[component]
fn Window() -> Element {
    let mut shown = use_signal(|| Shown {
        song: 0,
        project: song(),
        owner: BASS,
        close: None,
    });
    use_hook(|| SEEN.with_borrow_mut(|seen| seen.shown = Some(shown)));
    let project = use_memo(move || shown.read().project.clone());
    let run = use_callback(move |action: ProjectAction| {
        let next = shown.peek().project.apply(&action).expect("it applies");
        let song = shown.peek().song;
        SEEN.with_borrow_mut(|seen| seen.written.push((song, action)));
        shown.write().project = next;
    });
    let held = use_callback(|is_held: bool| SEEN.with_borrow_mut(|seen| seen.held += if is_held { 1 } else { -1 }));
    use_context_provider(|| Host {
        project: project.into(),
        run,
        held,
        picture: None,
        title: Callback::new(|block: signal::Block| block.name),
        works: None,
        on_type: None,
    });
    let Shown { song, owner, close, .. } = shown();
    rsx! {
        div { style: "width:402px; height:640px; display:flex; font-size:14px;",
            match close {
                None => rsx! { AllMacros { key: "{song} {owner:?}", whose: owner, width: 402.0, on_macro: move |name: String| shown.write().close = Some(name) } },
                Some(name) => rsx! {
                    OneMacro { key: "{song} {owner:?} {name}", whose: owner, name, width: 402.0,
                        on_macro: move |name: String| shown.write().close = Some(name),
                        on_effect: |_| {},
                    }
                },
            }
        }
    }
}

fn opened() -> Headless {
    SEEN.set(Seen::default());
    let mut window = Headless::new(VirtualDom::new(Window), (402, 640), 0.0);
    window.by_finger(true);
    window.settle(10.0);
    window
}

fn change(window: &mut Headless, change: impl FnOnce(&mut Shown)) {
    let mut shown = SEEN.with_borrow(|seen| seen.shown).expect("it is open");
    window.in_runtime(|| change(&mut shown.write()));
}

fn shown(window: &mut Headless) -> Shown {
    let shown = SEEN.with_borrow(|seen| seen.shown).expect("it is open");
    window.in_runtime(|| shown.peek().clone())
}

// The headless selector parser uses a nonbreaking space within a value.
fn selector(name: &str) -> String {
    format!("[data-macro=\"{}\"]", name.replace(' ', "\u{a0}"))
}

fn page(shown: &Shown) -> Page {
    Sets::factory().page(&Place::of(&shown.project, shown.owner).expect("a track"))
}

#[test]
fn a_track_with_nothing_on_it_has_macros_too() {
    let mut window = opened();
    change(&mut window, |shown| shown.owner = NEW);
    window.settle(20.0);
    let page = page(&shown(&mut window));
    assert!(!page.cells.is_empty());
    let (_, _, wide, high) = window.find(&selector(&page.cells[0].knob.name)).expect("its first");
    assert!(wide > 60.0 && high >= 44.0, "{wide} x {high}");
    assert!(SEEN.with_borrow(|seen| seen.written.is_empty()), "looking writes nothing");
}

#[test]
fn close_up_a_macros_controls_turn_what_it_moves() {
    let mut window = opened();
    let shown_now = shown(&mut window);
    let page = page(&shown_now);
    let cell = page
        .cells
        .iter()
        .find(|cell| cell.shown.is_some() && cell.knob.targets.iter().any(|t| t.param == "threshold"));
    let name = cell.expect("a compressor's").knob.name.clone();
    change(&mut window, |shown| shown.close = Some(name));
    window.settle(20.0);
    let at = window.middle("[data-macro=threshold]").expect("its threshold");
    window.down(at, 30.0);
    window.move_to((at.0 + 12.0, at.1), true, 35.0);
    window.move_to((at.0 + 40.0, at.1), true, 40.0);
    window.up((at.0 + 40.0, at.1), 50.0);
    window.settle(60.0);
    let now = shown(&mut window).project;
    let (_, _, block) = now.effects.block(10).expect("the compressor");
    assert!(block.params["threshold"] > -20.0, "{:?}", block.params);
    assert_eq!(SEEN.with_borrow(|seen| seen.held), 0);
}

/// The next of a row of numbers that look random and are always the same.
fn next(state: &mut u64) -> usize {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    usize::try_from(*state >> 33).unwrap_or_default()
}

/// Under a finger that holds a cell another device, an agent or an undo may
/// change the track, the song or the macros themselves. What the finger does
/// from then on belongs to nobody: nothing is written to what came under it.
#[test]
fn a_finger_only_ever_writes_to_what_it_took() {
    let mut window = opened();
    let mut numbers = 0x9e37_79b9_7f4a_7c15_u64;
    let mut at = 100.0;
    // Where the finger is, and what it took.
    let mut finger: Option<((f32, f32), usize, Owner)> = None;
    let mut turned = 0;
    for step in 0..3_000 {
        at += 400.0;
        SEEN.with_borrow_mut(|seen| seen.written.clear());
        let what = next(&mut numbers) % 10;
        match (finger, what) {
            (None, 0..=6) => {
                let now = shown(&mut window);
                let cells = page(&now).cells;
                let cell = &cells[next(&mut numbers) % cells.len()];
                let Some(place) = window.middle(&selector(&cell.knob.name)) else {
                    continue;
                };
                if place.1 < 640.0 {
                    window.down(place, at);
                    finger = Some((place, now.song, now.owner));
                }
            }
            (Some((place, song, owner)), 0..=4) => {
                let to = (place.0 + 12.0 + (next(&mut numbers) % 60) as f32, place.1);
                window.move_to(to, true, at);
                finger = Some((to, song, owner));
            }
            (Some((place, ..)), 5) => {
                window.up(place, at);
                window.settle(at + 1.0);
                finger = None;
                assert_eq!(SEEN.with_borrow(|seen| seen.held), 0, "step {step}: let go of");
            }
            (_, 6 | 7) => change(&mut window, |shown| shown.owner = [BASS, KICK, NEW][next(&mut numbers) % 3]),
            (_, 8) => change(&mut window, |shown| shown.song += 1),
            // Undone, all the way.
            _ => change(&mut window, |shown| shown.project = song()),
        }
        window.settle(at + 2.0);
        SEEN.with_borrow(|seen| {
            assert!((0..=1).contains(&seen.held), "step {step}: {} drags", seen.held);
            for (song, action) in &seen.written {
                let ProjectAction::Effects(EffectsAction { owner, .. }) = action else {
                    panic!("step {step}: {action:?}")
                };
                let took = finger.map(|(_, song, owner)| (song, owner));
                assert_eq!(took, Some((*song, *owner)), "step {step}: {action:?}");
                turned += 1;
            }
        });
    }
    assert!(turned > 100, "it turned some: {turned}");
}

/// Where `name`'s cell is: left, top, width, height.
fn cell(window: &Headless, name: &str) -> (f32, f32, f32, f32) {
    let at = window.find(&selector(name));
    at.unwrap_or_else(|| panic!("{name} is on the page"))
}

/// As many rows as it has: a phase never lies over the next.
#[test]
fn no_two_cells_lie_over_each_other() {
    let mut window = opened();
    for owner in [BASS, KICK, NEW] {
        change(&mut window, |shown| shown.owner = owner);
        window.settle(20.0);
        let page = page(&shown(&mut window));
        let cells: Vec<_> = page.cells.iter().map(|of| (&of.knob.name, cell(&window, &of.knob.name))).collect();
        for (n, (name, (left, top, wide, high))) in cells.iter().enumerate() {
            assert!(*wide > 60.0 && *high >= 44.0, "{name}: {wide} x {high}");
            for (other, (x, y, w, h)) in &cells[n + 1..] {
                let apart = left + wide <= x + 0.5 || x + w <= left + 0.5 || top + high <= y + 0.5 || y + h <= top + 0.5;
                assert!(apart, "{name} and {other}");
            }
        }
    }
}

/// Another song comes on under the finger, its track with the same number and
/// the same macros.
#[test]
fn a_drag_ends_with_its_song() {
    let mut window = opened();
    let name = page(&shown(&mut window)).cells[0].knob.name.clone();
    let at = window.middle(&selector(&name)).expect("its first");
    window.down(at, 30.0);
    window.move_to((at.0 + 12.0, at.1), true, 35.0);
    window.move_to((at.0 + 30.0, at.1), true, 40.0);
    window.settle(45.0);
    let written = SEEN.with_borrow(|seen| seen.written.len());
    assert!(written > 0, "it turned");
    change(&mut window, |shown| shown.song = 1);
    window.settle(50.0);
    window.move_to((at.0 + 60.0, at.1), true, 60.0);
    window.up((at.0 + 60.0, at.1), 70.0);
    window.settle(80.0);
    SEEN.with_borrow(|seen| {
        assert_eq!(seen.written.len(), written, "nothing is written to the next song");
        assert_eq!(seen.held, 0, "and the drag is over");
    });
}
