//! A view test in a few lines: mount one view headless on a fixture, send
//! it what a person does (a pointer pressed, moved and let go at a time and
//! a track, a key, a wheel), and assert on
//!
//! - **what it sent**: [`Mounted::sent`], every edit to its `execute`;
//! - **the project after**: [`Mounted::project`], [`Mounted::timeline`],
//!   the edits applied by the contracts' own rules (`view_fixtures::Desk`);
//! - **what it drew**: [`Mounted::tree`], the element tree with positions
//!   and texts, checked with `assert_snapshot`; and [`Mounted::pixels`],
//!   drawn on the CPU, checked with `assert_pixels` with a tolerance;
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
//! Snapshots live in the testing crate's `tests/snapshots/`, checked with
//! `headless_window::{assert_snapshot, assert_pixels}`; run with
//! `UPDATE_SNAPSHOTS=1` to write them anew. The window itself is
//! `headless-window`'s, as every view's tests have it; this kit adds the
//! bench (one view on a fixture, its desk and its clock).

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

use dioxus::prelude::*;
use headless_window::Headless;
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

/// The window size a view is mounted at unless told.
pub const SIZE: (u32, u32) = (1280, 800);

/// A point in the window, in pixels.
pub type At = headless_window::At;

/// One view, mounted headless on a desk.
pub struct Mounted {
    window: Headless,
    pub bench: Bench,
    pub desk: Rc<RefCell<Desk>>,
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

    /// `view` on `fixture`, the arrangement drawing lighting items'
    /// pictures from `pictures`.
    pub fn with_item_pictures(view: View, fixture: Fixture, size: (u32, u32), pictures: timeline_view::ItemPictures) -> Mounted {
        Mounted::hosted_by(view, fixture, size, |host| host.with_item_pictures(pictures))
    }

    /// The arrangement on `fixture` as a phone's page of tracks, `size` pixels.
    pub fn tracks_alone(fixture: Fixture, size: (u32, u32)) -> Mounted {
        Mounted::hosted_by(View::Arrangement, fixture, size, Host::with_tracks_alone)
    }

    /// `view` on `fixture`, `size` pixels, with the multi-tool on.
    pub fn multi_tool(view: View, fixture: Fixture, size: (u32, u32)) -> Mounted {
        Mounted::hosted_by(view, fixture, size, Host::with_multi_tool)
    }

    fn hosted(
        view: View,
        fixture: Fixture,
        size: (u32, u32),
        peaks: Option<media::PeakStoreRef>,
        media: Option<media::MediaStoreRef>,
    ) -> Mounted {
        Mounted::hosted_with(view, fixture, size, peaks, media, None)
    }

    fn hosted_with(
        view: View,
        fixture: Fixture,
        size: (u32, u32),
        peaks: Option<media::PeakStoreRef>,
        media: Option<media::MediaStoreRef>,
        pictures: Option<view_shell::Pictures>,
    ) -> Mounted {
        Mounted::hosted_by(view, fixture, size, |host| {
            let host = match peaks {
                Some(peaks) => host.with_peaks(peaks),
                None => host,
            };
            let host = match media {
                Some(media) => host.with_media(media),
                None => host,
            };
            match pictures {
                Some(pictures) => host.with_pictures(pictures),
                None => host,
            }
        })
    }

    /// `view` on `fixture` in a window `size` pixels, its host as `host` makes it.
    fn hosted_by(view: View, fixture: Fixture, size: (u32, u32), host: impl FnOnce(Host) -> Host) -> Mounted {
        NOW_MS.with(|now| now.set(0.0));
        let desk = Rc::new(RefCell::new(Desk::new(fixture)));
        let host = host(Host::new(desk.clone(), view, now_ms, view_shell::never));
        let slot = host.bench.clone();
        let vdom = VirtualDom::new(Root).with_root_context(host).with_root_context(size);
        let mut window = Headless::new(vdom, size, now_ms());
        // One frame drawn, as the window draws it before anyone can point:
        // what's drawn by a widget learns the size layout gave it there
        // (the arrangement's canvas tells its view), and what that sets runs.
        window.frame_cost(now_ms());
        window.settle(now_ms());
        let bench = slot.borrow().clone().expect("the shell made its bench");
        Mounted { window, bench, desk }
    }

    /// Run what's due (mounted handlers, spawned tasks, re-renders) and
    /// lay out again, until nothing changes.
    pub fn settle(&mut self) {
        self.window.settle(now_ms());
    }

    /// One frame, `ms` on: the view takes in what changed, as the window's
    /// frame loop does.
    pub fn tick(&mut self, ms: f64) {
        NOW_MS.with(|now| now.set(now.get() + ms));
        let bench = self.bench.clone();
        self.window.in_runtime(|| bench.tick());
        self.settle();
    }

    // ── gestures ─────────────────────────────────────────────────────────

    /// Hold `held` (Ctrl, Alt, Shift, Meta) for the events after, until
    /// [`Mounted::hold`] again.
    pub fn hold(&mut self, held: Modifiers) -> &mut Mounted {
        self.window.hold(held);
        self
    }

    /// The pointer pressed at `at`.
    pub fn down(&mut self, at: At) -> &mut Mounted {
        self.window.down(at, now_ms());
        self
    }

    /// The pointer moved to `at`, pressed or not.
    pub fn move_to(&mut self, at: At, pressed: bool) -> &mut Mounted {
        self.window.move_to(at, pressed, now_ms());
        self
    }

    /// The pointer let go at `at`.
    pub fn up(&mut self, at: At) -> &mut Mounted {
        self.window.up(at, now_ms());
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

    /// `input` given to the arrangement's agent pointer (`session point`'s
    /// way in), inside the window's runtime as its frame loop does, then
    /// settled: what it committed, and where it went.
    ///
    /// # Errors
    /// When its target isn't drawn.
    pub fn point(&mut self, input: timeline_view::PointerInput) -> Result<timeline_view::Pointed, timeline_view_model::pointing::Unplaced> {
        let pointer = self.bench.pointer.clone();
        let pointed = self.window.in_runtime(|| pointer.feed(input));
        self.settle();
        pointed
    }

    /// Finger `id` put on the screen at `at`, beside those already there.
    pub fn finger_down(&mut self, id: u64, at: At) -> &mut Mounted {
        self.window.finger_down(id, at, now_ms());
        self
    }

    /// Finger `id` moved to `at`.
    pub fn finger_moved(&mut self, id: u64, at: At) -> &mut Mounted {
        self.window.finger_moved(id, at, now_ms());
        self
    }

    /// Finger `id` lifted.
    pub fn finger_up(&mut self, id: u64) -> &mut Mounted {
        self.window.finger_up(id, now_ms());
        self
    }

    /// `ms` of real time, the window going on meanwhile: a finger's rest and
    /// a fling are timed by the clock on the wall.
    pub fn wait(&mut self, ms: u64) -> &mut Mounted {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        while std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.settle();
        }
        self
    }

    /// The wheel turned at `at`: `lines` down (negative: up).
    pub fn wheel(&mut self, at: At, lines: f64) -> &mut Mounted {
        self.window.wheel(at, lines, now_ms());
        self
    }

    /// The wheel turned `lines` at `at`, a frame's time on (16 ms), and what
    /// the frame after it cost to lay out and build: the whole window's.
    pub fn wheel_frame(&mut self, at: At, lines: f64) -> headless_window::FrameCost {
        NOW_MS.with(|now| now.set(now.get() + 16.0));
        self.window.wheel_frame(at, lines, now_ms())
    }

    /// A key pressed and let go, by its name (`"s"`, `"Enter"`, `"ArrowLeft"`),
    /// to whatever has the focus: click the view first to give it the focus.
    pub fn key(&mut self, name: &str) -> &mut Mounted {
        self.window.key(name, now_ms());
        self
    }

    /// The cursor the window shows where the pointer is (`Crosshair`).
    #[must_use]
    pub fn cursor(&self) -> String {
        self.window.cursor()
    }

    /// A key pressed and held (`"Control"`), `held` the keys down with it.
    pub fn key_down(&mut self, name: &str, held: Modifiers) -> &mut Mounted {
        self.window.hold(held);
        self.window.key_down(name, now_ms());
        self
    }

    /// A key let go, `held` the keys still down.
    pub fn key_up(&mut self, name: &str, held: Modifiers) -> &mut Mounted {
        self.window.hold(held);
        self.window.key_up(name, now_ms());
        self
    }

    /// Send `edit` as the view would (an undo, say), then draw what changed.
    pub fn run(&mut self, edit: Edit) -> Result<(), timeline_view_model::Refusal> {
        let bench = self.bench.clone();
        let done = self.window.in_runtime(|| bench.run(edit));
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
        self.sent()
            .into_iter()
            .filter(|sent| sent.refused.is_none())
            .map(|sent| sent.edit)
            .collect()
    }

    pub fn project(&self) -> ProjectState {
        self.desk.borrow().project().clone()
    }

    pub fn timeline(&self) -> Timeline {
        self.desk.borrow().timeline().clone()
    }

    /// The playhead, in seconds, now.
    pub fn playhead(&self) -> f64 {
        self.desk.borrow().playhead(view_fixtures::desk_clock(now_ms()))
    }

    /// `f` with the bench, inside the view's runtime (where its signals
    /// may be read and set), then what's due run.
    pub fn with_bench<R>(&mut self, f: impl FnOnce(&Bench) -> R) -> R {
        let bench = self.bench.clone();
        let out = self.window.in_runtime(|| f(&bench));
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
        self.renders()
            .iter()
            .zip(&before)
            .map(|((name, now), (_, then))| (*name, now - then))
            .filter(|(_, n)| *n > 0)
            .collect()
    }

    /// The box of the first element whose attribute `name` is `value`:
    /// left, top, width and height in window pixels.
    pub fn find(&self, name: &str, value: &str) -> Option<(f32, f32, f32, f32)> {
        self.shown()
            .elements
            .iter()
            .find(|element| element.attr(name) == Some(value))
            .map(|element| element.rect)
    }

    /// The window's elements, and what the MIDI editor's canvas draws as
    /// its anchors (under the `data-` names its parts are found by).
    fn shown(&self) -> headless_window::Tree {
        let tree = self.window.tree();
        match self.bench.midi_geometry.borrow().clone() {
            Some(geometry) => headless_window::with_anchors(tree, &geometry, self.window.size()),
            None => tree,
        }
    }

    /// The middle of the first element whose attribute `name` is `value`.
    pub fn middle(&self, name: &str, value: &str) -> Option<At> {
        self.find(name, value).map(|(x, y, w, h)| (x + w / 2.0, y + h / 2.0))
    }

    /// What the arrangement last published of what it draws: its lanes,
    /// items, hit areas and the rest, in the lanes' own coordinates
    /// (`tool::Geometry`). The arrangement is one painted widget; this is
    /// what a test aims by.
    ///
    /// # Panics
    /// When the view isn't the arrangement.
    /// What the arrangement last said this person is in the middle of.
    #[must_use]
    pub fn gesture(&self) -> Option<timeline::Gesture> {
        self.bench.gesture.borrow().clone()
    }

    pub fn geometry(&self) -> Arc<tool::Geometry> {
        self.bench
            .geometry
            .borrow()
            .clone()
            .expect("the arrangement has published its geometry")
    }

    /// Where a point in the lanes' coordinates is in the window: right of
    /// the lanes' left edge it scrolls across with the lanes, left of it
    /// (the track panel) it doesn't; below their top it scrolls down with
    /// them, above it (the ruler and bands) it doesn't.
    fn placed(&self, (x, y): (f64, f64)) -> At {
        let (left, top, _, _) = self.find("data-lanes", "origin").expect("the arrangement's lanes");
        let visible = self.geometry().visible;
        let across = if x >= 0.0 { x - visible.x } else { x };
        let down = if y >= 0.0 { y - visible.y } else { y };
        (left + across as f32, top + down as f32)
    }

    /// The box of anchor `id` in the window (`item:7`, `lane:3`,
    /// `tcp:3@mute`): left, top, width and height.
    pub fn anchor(&self, id: &str) -> Option<(f32, f32, f32, f32)> {
        let rect = self.geometry().get(id)?.rect;
        let (x, y) = self.placed((rect.x, rect.y));
        Some((x, y, rect.w as f32, rect.h as f32))
    }

    /// The id of the first anchor of `kind` whose field `field` is `value`
    /// (a number or a text, compared as text): `("item", "name", "Kick
    /// Intro")`.
    pub fn anchor_of(&self, kind: &str, field: &str, value: &str) -> Option<String> {
        let geometry = self.geometry();
        let matches = |anchor: &&tool::Anchor| match anchor.fields.iter().find(|(name, _)| name == field).map(|(_, value)| value) {
            Some(tool::Value::Text(text)) => text == value,
            Some(tool::Value::Num(n)) => n.to_string() == value,
            Some(tool::Value::Flag(flag)) => flag.to_string() == value,
            _ => false,
        };
        geometry.of_kind(kind).find(matches).map(|anchor| anchor.id.to_string())
    }

    /// The box of the first anchor of `kind` whose field `field` is
    /// `value`, in the window.
    pub fn find_anchor(&self, kind: &str, field: &str, value: &str) -> Option<(f32, f32, f32, f32)> {
        self.anchor(&self.anchor_of(kind, field, value)?)
    }

    /// Where `seconds` on `track`'s lane is in the arrangement, at the
    /// middle of the lane's height.
    ///
    /// # Panics
    /// When the view isn't the arrangement, or the track has no lane shown.
    pub fn at(&self, seconds: f64, track: TrackId) -> At {
        self.at_height(seconds, track, 0.5)
    }

    /// The same, at `fraction` of the lane's height from its top (a lane
    /// of a track whose lanes are shown).
    pub fn at_height(&self, seconds: f64, track: TrackId, fraction: f32) -> At {
        let lane = self
            .geometry()
            .get(&format!("lane:{}", track.0))
            .map(|anchor| anchor.rect)
            .unwrap_or_else(|| panic!("track {} has a lane", track.0));
        let zoom = self.timeline().view.zoom;
        self.placed((seconds * zoom, lane.y + lane.h * f64::from(fraction)))
    }

    /// The window as a structural snapshot: one line per element that
    /// carries a `data-` attribute or text of its own, indented by depth,
    /// with its box rounded to whole pixels. Stable across runs; check it
    /// with `headless_window::assert_snapshot`.
    pub fn tree(&self) -> String {
        self.shown().snapshot()
    }

    /// The window drawn on the CPU: RGBA, `width × height`.
    pub fn pixels(&mut self) -> (u32, u32, Vec<u8>) {
        let picture = self.window.pixels();
        (picture.width, picture.height, picture.rgba)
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

#[cfg(test)]
mod tests;
