//! A view test in a few lines: mount one view headless on a fixture, send
//! it what a person does (a pointer pressed, moved and let go at a time and
//! a track, a key, a wheel), and assert on
//!
//! - **what it sent**: [`Mounted::sent`], every edit to its `execute`;
//! - **the project after**: [`Mounted::project`], [`Mounted::timeline`],
//!   the edits applied by the contracts' own rules (`view_fixtures::Desk`);
//! - **what it drew**: [`Mounted::tree`], the element tree with positions
//!   and texts, checked with [`assert_snapshot`]; and [`Mounted::pixels`],
//!   drawn on the CPU, checked with [`assert_pixels`] with a tolerance;
//! - **what re-rendered**: [`Mounted::renders`] and [`Mounted::rendered`].
//!
//! ```ignore
//! let mut view = Mounted::new(View::Arrangement, view_fixtures::song());
//! let (from, to) = (view.at(1.0, song::BASS), view.at(3.0, song::BASS));
//! view.drag(from, to);
//! assert_eq!(view.project().items.get(song::BASS_INTRO).map(|item| item.position), Some(2.0));
//! ```
//!
//! The view runs in Blitz's own document (`dioxus-native-dom`), laid out as
//! the window lays it out, and the events go through Blitz's event driver:
//! hit-testing, bubbling and the view's own handlers, as in the window.
//! Snapshots live in the testing crate's `tests/snapshots/`; run with
//! `UPDATE_SNAPSHOTS=1` to write them anew.

mod snapshot;

pub use snapshot::{assert_pixels, assert_snapshot};

/// A look unlike the default in every area the views draw: light grounds,
/// dark ink, other accents. For a test that a switch of look is drawn.
pub fn light_look() -> Arc<theme::Look> {
    const MANIFEST: &str = "name test\nspec 2\nthemes {\n  light { title Light, layers (themes/light.frame), mode light }\n}\n";
    const LIGHT: &str = r##"<Document><Variables modes="light">
        <Var name="surface" value="#e8e8e8" /><Var name="surface.raised" value="#f4f4f4" /><Var name="surface.sunken" value="#d4d4d4" />
        <Var name="surface.deep" value="#c0c0c0" /><Var name="surface.bar" value="#dedede" /><Var name="border" value="#9a9a9a" />
        <Var name="text" value="#111111" /><Var name="text.dim" value="#444444" /><Var name="text.bright" value="#000000" />
        <Var name="accent" value="#ff6a00" /><Var name="selected" value="#0057ff" /><Var name="hardware" value="#cfcfcf" />
        <Var name="hardware.mark" value="#202020" /><Var name="tcp.tint" value="#f0e6d8" /><Var name="tcp.column" value="#e0d6c8" />
        <Var name="rail.ground" value="#d8d8d8" /><Var name="arrange.ground" value="#fafafa" /><Var name="arrange.row" value="#f2f2f2" />
        <Var name="arrange.divider" value="#bbbbbb" /><Var name="grid.bar" value="#888888" /><Var name="grid.beat" value="#bdbdbd" />
        <Var name="grid.sub" value="#dddddd" /><Var name="ruler.ground" value="#e2e2e2" /><Var name="ruler.ink" value="#222222" />
        <Var name="ruler.ink_dim" value="#555555" /><Var name="playhead" value="#d00000" /><Var name="cursor.edit" value="#0050d0" />
        <Var name="mixer.strip" value="#ececec" /><Var name="meter.safe" value="#00a040" /><Var name="meter.well" value="#bcbcbc" />
        <Var name="mute" value="#ffb000" /><Var name="solo" value="#00b0ff" /><Var name="rec" value="#e00000" />
        <Var name="transport.ground" value="#f6f6f6" /><Var name="transport.button" value="#e4e4e4" />
        <Var name="progress.ground" value="#e6e6e6" /><Var name="progress.section" value="#c8d8ff" />
    </Variables></Document>"##;
    Arc::new(
        theme::Look::from_sources(MANIFEST, &[("themes/light.frame", LIGHT)], None, Some(&theme::Look::fts()))
            .unwrap_or_else(|why| panic!("the test's light look reads: {why}")),
    )
}
/// What [`Mounted::hold`] takes: `Modifiers::CONTROL`, `ALT`, `SHIFT`, `META`.
pub use blitz_traits::events::Modifiers;

use std::{cell::Cell, cell::RefCell, rc::Rc, sync::Arc};

use blitz_dom::{BaseDocument, Document as _, DocumentConfig, Node};
use blitz_traits::events::{
    BlitzKeyEvent, BlitzPointerEvent, BlitzPointerId, BlitzWheelDelta, BlitzWheelEvent, Code, Key, KeyState, Location, MouseEventButton,
    MouseEventButtons, PointerCoords, PointerDetails, UiEvent,
};
use blitz_traits::shell::{ColorScheme, Viewport};
use dioxus::prelude::*;
use dioxus_native_dom::DioxusDocument;
use project::ProjectState;
use timeline::Timeline;
use timeline_view_model::Edit;
use track::TrackId;
use view_fixtures::{Desk, Fixture, Sent};
use view_shell::{Bench, Host, Shell, View};

thread_local! {
    // layout:allow(static) a test's clock: one per test thread, moved by the test, read by the view through `Host::now_ms`
    static NOW_MS: Cell<f64> = const { Cell::new(0.0) };
}

fn now_ms() -> f64 {
    NOW_MS.with(Cell::get)
}

/// The one font every view test draws with, whatever the machine has:
/// FreeSans (GPL with the font exception), the engraver's copy. Every
/// family a view names falls back to it, so text has the same size and
/// shape on every machine, and no system font library is loaded.
const FONT: &[u8] = include_bytes!("../../../../music/engraving/engraver/fonts/FreeSans.ttf");

/// The window size a view is mounted at unless told.
pub const SIZE: (u32, u32) = (1280, 800);

/// A point in the window, in pixels.
pub type At = (f32, f32);

/// One view, mounted headless on a desk.
pub struct Mounted {
    document: DioxusDocument,
    pub bench: Bench,
    pub desk: Rc<RefCell<Desk>>,
    size: (u32, u32),
    /// The modifiers held for the next events.
    held: Modifiers,
}

impl Mounted {
    /// `view` on `fixture`, at [`SIZE`].
    pub fn new(view: View, fixture: Fixture) -> Mounted {
        Mounted::sized(view, fixture, SIZE)
    }

    /// `view` on `fixture`, in a window `size` pixels.
    pub fn sized(view: View, fixture: Fixture, size: (u32, u32)) -> Mounted {
        Mounted::hosted(view, fixture, size, None, None)
    }

    /// `view` on `fixture`, in a window `size` pixels, the arrangement's
    /// waveforms drawn from `peaks`.
    pub fn with_peaks(view: View, fixture: Fixture, size: (u32, u32), peaks: media::PeakStoreRef) -> Mounted {
        Mounted::hosted(view, fixture, size, Some(peaks), None)
    }

    /// [`Mounted::with_peaks`], `media` saying whether each item's media is
    /// here (an offline item drawn so).
    pub fn with_media(view: View, fixture: Fixture, size: (u32, u32), peaks: media::PeakStoreRef, media: media::MediaStoreRef) -> Mounted {
        Mounted::hosted(view, fixture, size, Some(peaks), Some(media))
    }

    /// `view` on `fixture`, the video panel showing what `pictures` says
    /// at each playhead.
    pub fn with_pictures(view: View, fixture: Fixture, size: (u32, u32), pictures: view_shell::Pictures) -> Mounted {
        Mounted::hosted_with(view, fixture, size, None, None, Some(pictures))
    }

    fn hosted(view: View, fixture: Fixture, size: (u32, u32), peaks: Option<media::PeakStoreRef>, media: Option<media::MediaStoreRef>) -> Mounted {
        Mounted::hosted_with(view, fixture, size, peaks, media, None)
    }

    fn hosted_with(view: View, fixture: Fixture, size: (u32, u32), peaks: Option<media::PeakStoreRef>, media: Option<media::MediaStoreRef>, pictures: Option<view_shell::Pictures>) -> Mounted {
        NOW_MS.with(|now| now.set(0.0));
        let desk = Rc::new(RefCell::new(Desk::new(fixture)));
        let host = Host::new(desk.clone(), view, now_ms, view_shell::never);
        let host = match peaks {
            Some(peaks) => host.with_peaks(peaks),
            None => host,
        };
        let host = match media {
            Some(media) => host.with_media(media),
            None => host,
        };
        let host = match pictures {
            Some(pictures) => host.with_pictures(pictures),
            None => host,
        };
        let slot = host.bench.clone();
        let vdom = VirtualDom::new(Root).with_root_context(host).with_root_context(size);
        let mut document = DioxusDocument::new(
            vdom,
            DocumentConfig {
                viewport: Some(Viewport::new(size.0, size.1, 1.0, ColorScheme::Dark)),
                font_ctx: Some(blitz_dom::build_single_font_ctx(FONT)),
                // Inner HTML parsed as the window parses it: the pages a
                // view hosts are SVG markup.
                html_parser_provider: Some(std::sync::Arc::new(blitz_html::HtmlProvider)),
                ..Default::default()
            },
        );
        document.initial_build();
        let bench = slot.borrow().clone().expect("the shell made its bench");
        let mut mounted = Mounted {
            document,
            bench,
            desk,
            size,
            held: Modifiers::empty(),
        };
        mounted.settle();
        mounted
    }

    /// Run what's due (mounted handlers, spawned tasks, re-renders) and
    /// lay out again, until nothing changes.
    pub fn settle(&mut self) {
        for _ in 0..8 {
            let worked = self.document.poll(None);
            self.document.inner_mut().resolve(now_ms());
            if !worked {
                break;
            }
        }
    }

    /// One frame, `ms` on: the view takes in what changed, as the window's
    /// frame loop does.
    pub fn tick(&mut self, ms: f64) {
        NOW_MS.with(|now| now.set(now.get() + ms));
        let bench = self.bench.clone();
        self.document.vdom.in_runtime(|| bench.tick());
        self.settle();
    }

    // ── gestures ─────────────────────────────────────────────────────────

    /// Hold `held` (Ctrl, Alt, Shift, Meta) for the events after, until
    /// [`Mounted::hold`] again.
    pub fn hold(&mut self, held: Modifiers) -> &mut Mounted {
        self.held = held;
        self
    }

    fn pointer(&self, at: At, buttons: MouseEventButtons) -> BlitzPointerEvent {
        BlitzPointerEvent {
            id: BlitzPointerId::Mouse,
            is_primary: true,
            coords: PointerCoords {
                page_x: at.0,
                page_y: at.1,
                screen_x: at.0,
                screen_y: at.1,
                client_x: at.0,
                client_y: at.1,
            },
            button: MouseEventButton::Main,
            buttons,
            mods: self.held,
            details: PointerDetails::default(),
            element: Default::default(),
            active_pointers: Arc::default(),
        }
    }

    fn send(&mut self, event: UiEvent) {
        self.document.handle_ui_event(event);
        self.settle();
    }

    /// The pointer pressed at `at`.
    pub fn down(&mut self, at: At) -> &mut Mounted {
        self.send(UiEvent::PointerDown(self.pointer(at, MouseEventButtons::Primary)));
        self
    }

    /// The pointer moved to `at`, pressed or not.
    pub fn move_to(&mut self, at: At, pressed: bool) -> &mut Mounted {
        let buttons = if pressed { MouseEventButtons::Primary } else { MouseEventButtons::None };
        self.send(UiEvent::PointerMove(self.pointer(at, buttons)));
        self
    }

    /// The pointer let go at `at`.
    pub fn up(&mut self, at: At) -> &mut Mounted {
        self.send(UiEvent::PointerUp(self.pointer(at, MouseEventButtons::None)));
        self
    }

    /// Pressed and let go at `at`.
    pub fn click(&mut self, at: At) -> &mut Mounted {
        self.move_to(at, false).down(at).up(at)
    }

    /// Pressed at `from`, moved to `to` in a few steps, let go there.
    pub fn drag(&mut self, from: At, to: At) -> &mut Mounted {
        self.move_to(from, false).down(from);
        for step in 1..=4 {
            let t = step as f32 / 4.0;
            self.move_to((from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t), true);
        }
        self.up(to)
    }

    /// The wheel turned at `at`: `lines` down (negative: up).
    pub fn wheel(&mut self, at: At, lines: f64) -> &mut Mounted {
        self.move_to(at, false);
        let event = BlitzWheelEvent {
            delta: BlitzWheelDelta::Lines(0.0, lines),
            coords: self.pointer(at, MouseEventButtons::None).coords,
            buttons: MouseEventButtons::None,
            mods: self.held,
            element: Default::default(),
        };
        self.send(UiEvent::Wheel(event));
        self
    }

    /// A key pressed and let go, by its name (`"s"`, `"Enter"`, `"ArrowLeft"`),
    /// to whatever has the focus: click the view first to give it the focus.
    pub fn key(&mut self, name: &str) -> &mut Mounted {
        let key = if name.chars().count() == 1 { Key::Character(name.into()) } else { name.parse().unwrap_or_else(|_| Key::Character(name.into())) };
        for state in [KeyState::Pressed, KeyState::Released] {
            let event = BlitzKeyEvent {
                key: key.clone(),
                code: Code::Unidentified,
                modifiers: self.held,
                location: Location::Standard,
                is_auto_repeating: false,
                is_composing: false,
                state,
                text: (name.chars().count() == 1).then(|| name.into()),
            };
            self.send(if state == KeyState::Pressed { UiEvent::KeyDown(event) } else { UiEvent::KeyUp(event) });
        }
        self
    }

    /// Send `edit` as the view would (an undo, say), then draw what changed.
    pub fn run(&mut self, edit: Edit) -> Result<(), timeline_view_model::Refusal> {
        let bench = self.bench.clone();
        let done = self.document.vdom.in_runtime(|| bench.run(edit));
        self.settle();
        done
    }

    // ── what's there ─────────────────────────────────────────────────────

    /// Every edit the view sent since the last call, refused ones too.
    pub fn sent(&mut self) -> Vec<Sent> {
        self.desk.borrow_mut().take_sent()
    }

    /// The edits the view sent since the last call that were applied.
    pub fn applied(&mut self) -> Vec<Edit> {
        self.sent().into_iter().filter(|sent| sent.refused.is_none()).map(|sent| sent.edit).collect()
    }

    pub fn project(&self) -> ProjectState {
        self.desk.borrow().project().clone()
    }

    pub fn timeline(&self) -> Timeline {
        self.desk.borrow().timeline().clone()
    }

    /// The playhead, in seconds, now.
    pub fn playhead(&self) -> f64 {
        self.desk.borrow().playhead(view_shell::desk_clock(now_ms()))
    }

    /// `f` with the bench, inside the view's runtime (where its signals
    /// may be read and set), then what's due run.
    pub fn with_bench<R>(&mut self, f: impl FnOnce(&Bench) -> R) -> R {
        let bench = self.bench.clone();
        let out = self.document.vdom.in_runtime(|| f(&bench));
        self.settle();
        out
    }

    /// Draw in `look` from now on (as the window's `set_theme` does): which
    /// components read the look while the switch settled, and how often
    /// each.
    pub fn set_look(&mut self, look: Arc<theme::Look>) -> std::collections::BTreeMap<(dioxus::prelude::ScopeId, String), u32> {
        let reads = self.bench.renders.looks.clone();
        let from = reads.len();
        let mut current = self.bench.look;
        self.with_bench(move |_| current.set(look));
        reads.since(from)
    }

    /// How often each part has rendered, by name.
    pub fn renders(&self) -> Vec<(&'static str, u32)> {
        self.bench.renders.all()
    }

    /// What rendered while `f` ran, by part, leaving out what didn't.
    pub fn rendered(&mut self, f: impl FnOnce(&mut Mounted)) -> Vec<(&'static str, u32)> {
        let before = self.renders();
        f(self);
        self.renders().iter().zip(&before).map(|((name, now), (_, then))| (*name, now - then)).filter(|(_, n)| *n > 0).collect()
    }

    /// The box of the first element whose attribute `name` is `value`:
    /// left, top, width and height in window pixels.
    pub fn find(&self, name: &str, value: &str) -> Option<(f32, f32, f32, f32)> {
        let doc = self.document.inner();
        let mut found = None;
        walk(&doc, doc.root_node(), 0, &mut |node, _| {
            if found.is_none() && attribute(node, name) == Some(value) {
                found = Some(rect(node));
            }
        });
        found
    }

    /// The middle of the first element whose attribute `name` is `value`.
    pub fn middle(&self, name: &str, value: &str) -> Option<At> {
        self.find(name, value).map(|(x, y, w, h)| (x + w / 2.0, y + h / 2.0))
    }

    /// Where `seconds` on `track`'s lane is in the arrangement, at the
    /// middle of the lane's height.
    ///
    /// # Panics
    /// When the view isn't the arrangement, or the track has no lane shown.
    pub fn at(&self, seconds: f64, track: TrackId) -> At {
        let (x, _, _, _) = self.find("data-lanes", "origin").expect("the arrangement's lanes");
        let (_, y, _, h) = self.find("data-track", &track.0.to_string()).unwrap_or_else(|| panic!("track {} has a lane", track.0));
        (x + (seconds * self.timeline().view.zoom) as f32, y + h / 2.0)
    }

    /// The same, at `fraction` of the lane's height from its top (a lane
    /// of a track whose lanes are shown).
    pub fn at_height(&self, seconds: f64, track: TrackId, fraction: f32) -> At {
        let (x, _) = self.at(seconds, track);
        let (_, y, _, h) = self.find("data-track", &track.0.to_string()).expect("the track's lane");
        (x, y + h * fraction)
    }

    /// The window as a structural snapshot: one line per element that
    /// carries a `data-` attribute or text of its own, indented by depth,
    /// with its box rounded to whole pixels. Stable across runs; check it
    /// with [`assert_snapshot`].
    pub fn tree(&self) -> String {
        let doc = self.document.inner();
        let mut out = String::new();
        walk(&doc, doc.root_node(), 0, &mut |node, depth| {
            let Some(element) = node.element_data() else { return };
            // A stylesheet's text isn't something drawn.
            if matches!(&*element.name.local, "style" | "script" | "head" | "title") {
                return;
            }
            let data: Vec<String> = element
                .attrs()
                .iter()
                .filter(|attr| attr.name.local.starts_with("data-") && &*attr.name.local != "data-dioxus-id")
                .map(|attr| format!("{}={}", attr.name.local, attr.value))
                .collect();
            let text: String = node
                .children
                .iter()
                .filter_map(|child| doc.get_node(*child))
                .filter_map(|child| child.text_data().map(|text| text.content.trim().to_owned()))
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if data.is_empty() && text.is_empty() {
                return;
            }
            let (x, y, w, h) = rect(node);
            let indent = "  ".repeat(depth.min(40));
            let text = if text.is_empty() { String::new() } else { format!(" {text:?}") };
            out.push_str(&format!("{indent}{} [{}] @{:.0},{:.0} {:.0}x{:.0}{text}\n", element.name.local, data.join(" "), x, y, w, h));
        });
        out
    }

    /// The window drawn on the CPU: RGBA, `width × height`.
    pub fn pixels(&mut self) -> (u32, u32, Vec<u8>) {
        use anyrender::ImageRenderer as _;
        let (w, h) = self.size;
        let mut renderer = anyrender_vello_cpu::VelloCpuImageRenderer::new(w, h);
        let mut buffer = Vec::new();
        let document = &mut self.document;
        renderer.render_to_vec(
            |painter| {
                let mut inner = document.inner_mut();
                blitz_paint::paint_scene(painter, &mut inner, 1.0, w, h, 0, 0);
            },
            &mut buffer,
        );
        (w, h, buffer)
    }
}

/// The shell in a box the window's size, so `position:absolute; inset:0`
/// has something to fill.
#[component]
fn Root() -> Element {
    let (w, h): (u32, u32) = use_context();
    rsx! {
        style { "html, body {{ margin: 0; padding: 0; width: 100%; height: 100%; }}" }
        div { style: "position:relative; width:{w}px; height:{h}px; overflow:hidden;", Shell {} }
    }
}

fn attribute<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    node.element_data()?.attrs().iter().find(|attr| &*attr.name.local == name).map(|attr| &*attr.value)
}

fn rect(node: &Node) -> (f32, f32, f32, f32) {
    let at = node.absolute_position(0.0, 0.0);
    let size = node.final_layout().size;
    (at.x, at.y, size.width, size.height)
}

/// Every node under `node`, depth first, with its depth among elements.
fn walk(doc: &BaseDocument, node: &Node, depth: usize, visit: &mut dyn FnMut(&Node, usize)) {
    visit(node, depth);
    let below = depth + usize::from(node.is_element());
    for child in &node.children {
        if let Some(child) = doc.get_node(*child) {
            walk(doc, child, below, visit);
        }
    }
}
