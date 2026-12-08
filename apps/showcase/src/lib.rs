//! Studio in pictures, fast: a gallery shot is one view mounted alone on a
//! fixture (the view bench's shell, no engine, no session), drawn headless
//! on the CPU in a theme's look, and cropped to a named element. A one-line
//! edit in a view rebuilds this and the view, not the app.
//!
//! Shots taken from a script's moment need the whole app: those are
//! `studio-showcase shot` (apps/studio, feature `showcase`).

pub mod interactions;

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use headless_window::{Headless, Picture, Tree};
use showcase_kit::{
    chrome::{self, Look},
    film,
    gallery::{Gallery, Shot},
    point::Vocabulary,
};
use view_fixtures::Desk;
use view_shell::{Host, Shell, View};

/// Where the gallery's shots are written down.
pub const GALLERY: &str = include_str!("../gallery.styx");

/// The gallery.
pub fn gallery() -> Gallery {
    Gallery::parse(GALLERY).expect("apps/showcase/gallery.styx reads")
}

/// Every name a one-view shot can be cropped to.
pub fn vocabulary() -> Vocabulary {
    Vocabulary::new()
        .with_pairs("arrangement", timeline_view::POINTING)
        .with_pairs("mixer", mixer_view::POINTING)
        .with_pairs("midi editor", midi_editor_view::POINTING)
        .with_pairs("chart", notation_view::POINTING)
        .with_pairs("cue editor", lighting_item_view::POINTING)
        .with_pairs("stage", stage_view::POINTING)
        .with_pairs("signal", signal_view::POINTING)
}

/// The size a shot is taken at unless it says.
pub const SIZE: (u32, u32) = (1280, 800);

fn now_ms() -> f64 {
    0.0
}

/// The ground behind the view: the loaded look's surface.
#[derive(Clone, PartialEq)]
struct Ground(String);

#[component]
fn Root() -> Element {
    let Ground(ground) = use_context();
    let (w, h): (u32, u32) = use_context();
    rsx! {
        style { "html, body {{ margin: 0; padding: 0; width: 100%; height: 100%; }}" }
        div { style: "position:relative; width:{w}px; height:{h}px; overflow:hidden; background:{ground};", Shell {} }
    }
}

/// Why a shot can't be taken here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotTaken {
    /// It needs the app: a script's moment.
    NeedsTheApp,
    /// What the shot asks for doesn't exist yet: say what.
    NotYet(String),
    /// The theme's pack isn't here (an outside pack not fetched): skipped,
    /// never drawn in another look under its name.
    Skipped(String),
}

impl std::fmt::Display for NotTaken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotTaken::NeedsTheApp => f.write_str("taken from a script: `just showcase-shot <name>` (the app)"),
            NotTaken::NotYet(what) => write!(f, "not yet: {what}"),
            NotTaken::Skipped(why) => f.write_str(why),
        }
    }
}

/// One view on one fixture in one look (its pack's theme, loaded), headless.
pub fn mount(view: View, fixture: &str, look: Look, size: (u32, u32)) -> Result<Screen, NotTaken> {
    let fixture = view_fixtures::named(fixture).ok_or_else(|| NotTaken::NotYet(format!("no fixture named {fixture}")))?;
    let views = chrome::load(&look, chrome::themes_folder().as_deref()).map_err(NotTaken::Skipped)?;
    let desk = Rc::new(RefCell::new(Desk::new(fixture)));
    let ground = Ground(views.chrome.surface.css());
    let host = Host::new(desk, view, now_ms, view_shell::never)
        .with_look(views)
        .with_peaks(golden_peaks());
    let bench = host.bench.clone();
    let vdom = VirtualDom::new(Root)
        .with_root_context(host)
        .with_root_context(size)
        .with_root_context(ground);
    let mut window = Headless::new(vdom, size, 0.0);
    // One frame drawn, as the window draws it: the arrangement's canvas
    // learns its size there and tells its view.
    window.frame_cost(0.0);
    window.settle(0.0);
    until_drawn(&mut window, 0.0);
    let bench = bench.borrow().clone().expect("the shell made its bench");
    Ok(Screen { window, bench })
}

/// Settled until no chart waits for its pages (engraved and painted on a
/// thread of their own, `notation_view::drawing`), then laid out once more
/// with them placed. At most a minute.
pub fn until_drawn(window: &mut Headless, now_ms: f64) {
    if !notation_view::drawing() {
        return;
    }
    let began = std::time::Instant::now();
    while notation_view::drawing() && began.elapsed() < std::time::Duration::from_secs(60) {
        std::thread::sleep(std::time::Duration::from_millis(1));
        window.settle(now_ms);
    }
    window.frame_cost(now_ms);
    window.settle(now_ms);
}

/// A view mounted headless, and the bench it's on.
pub struct Screen {
    pub window: Headless,
    bench: view_shell::Bench,
}

impl Screen {
    /// What's on screen: the window's elements, and what the arrangement's
    /// canvas draws as its anchors (`headless_window::with_anchors`).
    pub fn tree(&self) -> Tree {
        let tree = self.window.tree();
        // What the arrangement's, the mixer's and the MIDI editor's canvases
        // draw, as anchors.
        [
            self.bench.geometry.borrow().clone(),
            self.bench.mixer_geometry.borrow().clone(),
            self.bench.midi_geometry.borrow().clone(),
        ]
        .into_iter()
        .flatten()
        .fold(tree, |tree, geometry| {
            headless_window::with_anchors(tree, &geometry, self.window.size())
        })
    }

    pub fn pixels(&mut self) -> Picture {
        self.window.pixels()
    }
}

/// `shot` in theme `theme`: the picture, and the tree it was cropped from.
pub fn take(shot: &Shot, theme: &str) -> Result<(Picture, Tree), NotTaken> {
    if !shot.is_fast() {
        return Err(NotTaken::NeedsTheApp);
    }
    let look = chrome::look(theme).ok_or_else(|| NotTaken::NotYet(format!("no theme named {theme}")))?;
    let name = shot.view.as_deref().unwrap_or("arrangement");
    let view = View::parse(name).ok_or_else(|| NotTaken::NotYet(format!("no view named {name}")))?;
    let size = (shot.width.unwrap_or(SIZE.0), shot.height.unwrap_or(SIZE.1));
    let mut screen = mount(view, shot.fixture.as_deref().unwrap_or("song"), look, size)?;
    let tree = screen.tree();
    let picture = screen.pixels();
    match &shot.element {
        None => Ok((picture, tree)),
        Some(phrase) => {
            let element = vocabulary()
                .element(phrase, &tree, size)
                .map_err(|why| NotTaken::NotYet(why.to_string()))?;
            // The tree as the crop sees it: what's inside the element only.
            let (x, y, w, h) = element.rect;
            let inside = Tree {
                elements: tree
                    .elements
                    .iter()
                    .filter(|e| e.rect.0 >= x && e.rect.1 >= y && e.rect.0 + e.rect.2 <= x + w + 0.5 && e.rect.1 + e.rect.3 <= y + h + 0.5)
                    .cloned()
                    .collect(),
            };
            Ok((film::crop(&picture, element.rect), inside))
        }
    }
}

/// The golden fixture's waveforms, without an engine: each media file's
/// peaks made once from the same synthesized audio the studio showcase
/// writes, and held.
pub fn golden_peaks() -> media::PeakStoreRef {
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };
    let held: Arc<Mutex<HashMap<String, Option<Arc<media::MediaPeaks>>>>> = Arc::default();
    let store = media::FakePeakStore::new();
    store.on_peaks(move |id| {
        let mut held = held.lock().expect("one view at a time");
        held.entry(id.0.clone())
            .or_insert_with(|| {
                let rate = view_fixtures::golden::RATE;
                view_fixtures::golden::audio(&id.0)
                    .map(|samples| Arc::new(media::MediaPeaks::of(&media::Decoded::new(rate, rate, vec![samples]))))
            })
            .clone()
    });
    store.on_version(|| 1);
    std::sync::Arc::new(store)
}
