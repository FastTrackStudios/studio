//! What the bar draws, and what re-renders while a song plays: a window of
//! just the bar, its playhead moved a frame at a time as a window's
//! transport moves it.

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use marker::{MarkId, Marks, Region};
use project::ProjectState;

use super::{ProgressBar, Renders};

/// Intro 0–0.25 s (red), Verse 0.25–8.25 s (green), Chorus 8.25–16.25 s, at 120
/// in 4/4: the playhead crosses into the verse early in its first second.
fn song() -> ProjectState {
    let region = |id, start, end, name, colour| Region {
        color: colour,
        ..Region::new(MarkId(id), start, end, name)
    };
    ProjectState {
        marks: Marks::from_parts(
            [],
            [
                region(1, 0.0, 0.25, "Intro", Some(0xcc3333)),
                region(2, 0.25, 8.25, "Verse", Some(0x33cc33)),
                region(3, 8.25, 16.25, "Chorus", None),
            ],
            [],
        ),
        ..ProjectState::default()
    }
}

/// The handles a test moves the bar with. (The taps are pure functions of
/// the song, tested in `progress-view-model`.)
#[derive(Clone)]
struct Handles {
    project: Signal<ProjectState>,
    playhead: Signal<f32>,
}

/// A window holding only the bar.
struct Window {
    dom: VirtualDom,
    renders: Rc<Renders>,
    handles: Handles,
}

#[component]
fn Host() -> Element {
    let handles: Rc<RefCell<Option<Handles>>> = use_context();
    let project = use_signal(song);
    let playhead = use_signal(|| 0.0_f32);
    use_hook(|| {
        *handles.borrow_mut() = Some(Handles { project, playhead });
    });
    rsx! {
        ProgressBar {
            project,
            playhead,
            on_seek: |_| {},
        }
    }
}

impl Window {
    fn open() -> Window {
        let renders = Rc::new(Renders::default());
        let slot: Rc<RefCell<Option<Handles>>> = Rc::default();
        let mut dom = VirtualDom::new(Host)
            .with_root_context(renders.clone())
            .with_root_context(slot.clone());
        dom.rebuild_in_place();
        let handles = slot.borrow().clone().expect("the host made its handles");
        let mut window = Window { dom, renders, handles };
        window.draw();
        window
    }

    fn draw(&mut self) {
        for _ in 0..4 {
            self.dom.render_immediate(&mut dioxus::dioxus_vdom::NoOpMutations);
        }
    }

    /// Move the playhead to `seconds`, setting it only when it moved (as
    /// the app does), and draw.
    fn playhead_at(&mut self, seconds: f32) {
        let mut playhead = self.handles.playhead;
        self.dom.in_runtime(|| {
            if *playhead.peek() != seconds {
                playhead.set(seconds);
            }
        });
        self.draw();
    }

    fn counts(&self) -> [(&'static str, u32); 5] {
        self.renders.all()
    }

    fn html(&self) -> String {
        dioxus_ssr::render(&self.dom)
    }
}

/// What rendered between `before` and now, by part.
fn since(window: &Window, before: [(&'static str, u32); 5]) -> Vec<(&'static str, u32)> {
    before
        .iter()
        .zip(window.counts())
        .map(|((name, then), (_, now))| (*name, now - then))
        .collect()
}

const FRAMES: u32 = 60;

#[test]
fn over_a_second_of_playing_only_the_two_fills_re_render_and_the_section_change_once() {
    let mut window = Window::open();
    let before = window.counts();
    for frame in 1..=FRAMES {
        window.playhead_at(frame as f32 / 60.0);
    }
    let rendered = since(&window, before);
    eprintln!("over {FRAMES} frames of playing, crossing from Intro into Verse: {rendered:?}");
    assert_eq!(
        rendered,
        [
            ("progress bar", 0),
            ("progress fill", FRAMES),
            // Intro to Verse at 0.25 s: once.
            ("section heading", 1),
            ("section bar", 1),
            ("section fill", FRAMES),
        ]
    );
}

#[test]
fn stopped_nothing_re_renders() {
    let mut window = Window::open();
    window.playhead_at(3.0);
    let before = window.counts();
    for _ in 0..FRAMES {
        window.playhead_at(3.0);
    }
    assert!(since(&window, before).iter().all(|(_, renders)| *renders == 0));
}

#[test]
fn an_edit_to_the_sections_re_renders_the_bar_and_not_the_heading_unless_it_changed() {
    let mut window = Window::open();
    window.playhead_at(3.0);
    let before = window.counts();
    let mut project = window.handles.project;
    window.dom.in_runtime(|| {
        let mut changed = project.peek().clone();
        let chorus = changed
            .marks
            .regions()
            .iter()
            .find(|region| region.name == "Chorus")
            .cloned()
            .expect("a chorus");
        let others: Vec<Region> = changed
            .marks
            .regions()
            .iter()
            .filter(|region| region.name != "Chorus")
            .cloned()
            .collect();
        changed.marks = Marks::from_parts(
            [],
            others.into_iter().chain([Region {
                color: Some(0x3333cc),
                ..chorus
            }]),
            [],
        );
        project.set(changed);
    });
    window.draw();
    let rendered = since(&window, before);
    assert_eq!(
        rendered,
        [
            ("progress bar", 1),
            ("progress fill", 0),
            ("section heading", 0),
            ("section bar", 0),
            ("section fill", 0)
        ]
    );
}

#[test]
fn it_draws_the_sections_their_names_and_the_cards() {
    let mut window = Window::open();
    window.playhead_at(4.25);
    let html = window.html();
    // The chorus has no colour of its own: it's the look's `progress.section`.
    let uncoloured = ::theme::Look::fts().progress.section.css();
    for drawn in ["Verse", "Chorus", "#33cc33", uncoloured.as_str(), "120 bpm", "next: Chorus"] {
        assert!(html.contains(drawn), "{drawn} is drawn: {html}");
    }
    // The intro's span is 0.25 of 16.25 s: too narrow for its name, so only
    // its hover title has it.
    assert_eq!(html.matches("Intro").count(), 1, "Intro only as a title");
    // Half the verse played: 4 of 8 s.
    assert!(html.contains("width: 50%"), "the section bar is half full: {html}");
}
