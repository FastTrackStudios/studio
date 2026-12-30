//! One package drawn and played: its Frame document in frame's `Embed`,
//! shown a block's values through the face's laws, its gestures turned
//! into the block's changes. Every host draws a panel through this: a
//! window (painting into Blitz's scene), a plug-in's editor, a test, a
//! screenshot.

mod row;

use std::collections::BTreeMap;
use std::sync::Arc;

use effect_face::host::{self, Ask};
use effect_face::{Held, Refused, Role};
use eq_regions::Band;
use face_library::Package;
use frame::document::proto::NodeId;
use frame::embed::{Button, DocumentView, Embed, EmbedHost, Handled, Modifiers, PanelLayer, Pointer};
use frame::surface::proto::{
    Axis, Binding, ButtonMode, Chord, Control, ControlKind, DragMode, EntryId, FeedFrame, ParamAddr, ParamValue, SlotRole, Source,
    TextValue,
};
use frame::surface::runtime::{EngineCall, Key, KeyCode, Surface};
use kurbo::Affine;

use crate::modulation::{self, Ring, Set};
use crate::names::{Named, Names};
use crate::rest::{self, Watch};
use crate::sync;
use crate::tail::{self, Tail};
use crate::turning::Pages;
use crate::view::{Change, changes};

/// Later than any edit is held back.
const CLOSING_MS: f64 = 1000.0;

/// Where a file's name goes, while none is chosen.
const NO_FILE: &str = "Choose a file";

/// How far apart paintings are that only the music asks for: 60 a second,
/// with a frame of a fast screen to spare.
const READINGS_MS: f64 = 15.0;

/// What a window has for the header of the face in it
/// ([`effect_face::host`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostBar {
    /// The window can step along the chain in these directions.
    pub has_before: bool,
    pub has_after: bool,
    /// The track the effect is on.
    pub track: String,
    /// Its preset's name.
    pub preset: String,
    /// The second of the two settings compared is heard.
    pub on_b: bool,
    /// It isn't running: what it plays with isn't on this computer.
    pub missing: bool,
}

/// A package, live.
pub struct PanelSurface {
    package: Arc<Package>,
    embed: Embed,
    /// The face's own controls' positions (a meter's source switch).
    local: BTreeMap<String, f64>,
    /// The block's values last shown.
    held: Held,
    /// Where a modulation's slow second movement is.
    slow: f64,
    /// Something changed since the last paint.
    stale: bool,
    /// A reading came since the last paint.
    news: bool,
    /// The last paint left something moving.
    moving: bool,
    /// When (ms) what moves was last painted.
    painted_at: f64,
    /// Until when (ms) its meters fall by themselves.
    falling_until: f64,
    /// The longest trace in it: how many times the same reading still
    /// scrolls it.
    longest_trace: u32,
    /// The tail of a reverb whose face draws it, and the places it was last
    /// shown at.
    tail: Option<(Tail, Vec<(String, f64)>)>,
    pages: Pages,
    /// The levels whose highest reading is a number: its control, the value
    /// that says it is over 0 dB ([`host::over`]), and whether it is.
    highest: Vec<(NodeId, ParamAddr, bool)>,
    /// Each feed's last frame, and how many times over it came the same.
    fed: BTreeMap<String, (Vec<f64>, u32)>,
    watch: Watch,
    /// A press is in the hand.
    pressed: bool,
    /// The keys the face took that are still down.
    keys: Vec<HeldKey>,
    /// The control the pointer last pressed: Space and Enter are for it.
    touched: Option<NodeId>,
    /// What an equaliser's regions and bands are called, where that is said.
    named: Option<Named>,
    /// Frame reports each character. The document gets one change when the field closes.
    typing: Option<(ParamAddr, String)>,
    /// The band a region was moved by, to be picked when it is on the face.
    picks: Option<usize>,
}

impl PanelSurface {
    /// `package` at its designed size.
    #[must_use]
    pub fn new(package: Arc<Package>) -> PanelSurface {
        let view = DocumentView::new(Surface::from_scene(package.scene.clone()), package.catalog.clone(), EmbedHost::Mcp);
        let mut embed = Embed::new(row::View(view, package.face.size()), EmbedHost::Mcp);
        embed.register_curve("comp.bands", crate::bands::curves);
        for (name, curve) in crate::levels::CURVES {
            embed.register_curve(*name, *curve);
        }
        embed.register_curve("sat.bend", crate::bend::bend);
        embed.register_curve("sat.heard", crate::bend::heard);
        embed.register_curve("sat.emphasis", crate::bend::emphasis);
        embed.register_curve("sat.steps", crate::bend::steps);
        embed.register_curve("sat.wave", crate::bend::wave);
        embed.register_curve("sat.envelope", crate::bend::envelope);
        embed.register_curve("modulation.motion", crate::modulation::motion);
        embed.register_curve("modulation.now", crate::modulation::now);
        let (w, h) = package.face.size();
        embed.set_size(w, h);
        embed.register_curve(crate::repeats::NAME, crate::repeats::repeats);
        embed.register_curve(crate::repeats::TAPS, crate::repeats::taps);
        embed.register_curve(tail::NAME, tail::tail);
        let tail = package.face.control(tail::RING).map(|_| (Tail::new(), Vec::new()));
        if let Some((tail, _)) = &tail {
            embed.register_curve(tail::RING_LINE, tail.line());
        }
        let local = package
            .face
            .controls()
            .iter()
            .filter(|c| c.role == Role::Local)
            .map(|c| (c.address.clone(), c.default))
            .collect();
        let watch = Watch::on(&package.scene);
        let pages = Pages::of(embed.runtime().surface().controls.values());
        let longest_trace = (embed.runtime().surface().controls.values())
            .filter_map(|c| match c.kind {
                ControlKind::Plot { x: Axis::Time { len }, .. } => Some(len),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        let highest = (embed.runtime().surface().controls.iter())
            .filter(|(_, c)| c.hold.as_ref().is_some_and(|hold| !hold.lowest))
            .filter_map(|(node, c)| match &c.binding.as_ref()?.source {
                Source::Stream { id, .. } => Some((*node, ParamAddr::new(host::over(&id.0)), false)),
                _ => None,
            })
            .collect();
        let mut panel = PanelSurface {
            package,
            embed,
            local,
            held: Held::new(),
            slow: 0.0,
            stale: true,
            news: false,
            moving: false,
            painted_at: f64::NEG_INFINITY,
            falling_until: 0.0,
            longest_trace,
            tail,
            pages,
            highest,
            fed: BTreeMap::new(),
            watch,
            pressed: false,
            keys: Vec::new(),
            touched: None,
            named: None,
            typing: None,
            picks: None,
        };
        panel.embed.set_key_ups(true);
        panel.show(&Held::new());
        panel
    }

    #[must_use]
    pub fn package(&self) -> &Arc<Package> {
        &self.package
    }

    pub(crate) fn layout_row(&mut self, width: f64, height: f64) {
        self.embed.set_size(width, height);
    }

    /// Its size as designed: a host scales it to fit its box.
    #[must_use]
    pub fn size(&self) -> (f64, f64) {
        self.package.face.size()
    }

    /// The block's values now: every control moves to them.
    pub fn show(&mut self, held: &Held) {
        held.clone_into(&mut self.held);
        self.stand_rings();
        let mut values: Vec<(String, f64)> = self.package.face.values(held);
        if self.tail.is_some() {
            values.retain(|(address, _)| !tail::is_place(address));
        }
        for (address, value) in &mut values {
            if let Some(local) = self.local.get(address) {
                *value = *local;
            }
        }
        self.put(values);
        if let Some((_, places)) = &mut self.tail {
            places.clear();
        }
        self.show_tail();
        self.show_named();
        if let Some(band) = self.picks.take() {
            self.pick(band);
        }
    }

    /// Picks band `band` of an equaliser, as a press on its handle does:
    /// what else there is of it (its frequency, its width) is beside it.
    fn pick(&mut self, band: usize) {
        if let Some(handle) = self.handle(band) {
            self.embed.runtime_mut().select(&[handle]);
            self.stale = true;
        }
    }

    /// The handle of an equaliser's band `band`.
    pub(crate) fn handle(&self, band: usize) -> Option<NodeId> {
        let frequency = eq::band_id(eq::id::BAND_FREQ, band);
        let writes = |control: &&effect_face::Control| control.writes.iter().any(|(parameter, _)| *parameter == frequency);
        let address = &self.package.face.controls().iter().find(writes)?.address;
        let mut controls = self.embed.runtime().surface().controls.iter();
        let is_it = |control: &Control| match &control.kind {
            ControlKind::Handle { x: Some(x), .. } => {
                matches!(&x.source, Source::Param { addr } if addr.0 == *address) && control.interact.as_ref().is_some_and(|i| i.selectable)
            }
            _ => false,
        };
        controls.find(|(_, control)| is_it(control)).map(|(node, _)| *node)
    }

    /// What an equaliser's regions and its bands are called; a face with no
    /// place for it says nothing.
    pub fn show_names(&mut self, names: Names) {
        let news = match &mut self.named {
            Some(named) => named.set(names),
            None => {
                self.named = Some(Named::new(names));
                true
            }
        };
        if news {
            self.show_named();
        }
    }

    /// Puts the names on the face as the block's values have them.
    fn show_named(&mut self) {
        let Some(named) = &mut self.named else { return };
        let (numbers, texts) = named.news(&self.held);
        if !texts.is_empty() {
            let texts = texts.into_iter().map(|(address, text)| TextValue {
                addr: ParamAddr::new(address),
                text,
            });
            self.embed.runtime_mut().apply_texts(texts);
            self.stale = true;
        }
        if !numbers.is_empty() {
            self.put(numbers);
        }
    }

    /// Controls at real values, on the face alone.
    fn put(&mut self, values: impl IntoIterator<Item = (String, f64)>) {
        let catalog = &self.package.catalog;
        let normalized = values.into_iter().filter_map(|(address, real)| {
            let addr = ParamAddr::new(address);
            let value = catalog.param(&addr)?.range.to_normalized(real);
            Some(ParamValue { addr, value })
        });
        self.embed.apply_values(normalized);
        self.stale = true;
    }

    /// Puts what stands on a reverb's axis of time where its settings and the
    /// tail it has have it.
    fn show_tail(&mut self) {
        let shown = self.shown_of_tail();
        let Some((tail, places)) = &mut self.tail else { return };
        let ends = tail.places(&self.held, shown).map(|(address, at)| (address.to_owned(), at));
        let now: Vec<(String, f64)> = ends.into_iter().chain(tail.bands(&self.held, shown)).collect();
        if now == *places {
            return;
        }
        places.clone_from(&now);
        self.put(now);
    }

    /// Which length of its axis is shown.
    fn shown_of_tail(&self) -> f64 {
        self.local.get(tail::SHOWN).copied().unwrap_or(f64::NAN)
    }

    /// Puts a modulation's rings on their lines, and its circuit's number where
    /// it is: their controls and values. None on another effect.
    fn stand_rings(&mut self) -> Vec<(String, f64)> {
        let set = Set {
            schema: self.package.face.schema(),
            held: &self.held,
            slow: self.slow,
        };
        let mut stand = Vec::new();
        for (address, height) in &mut self.local {
            if let Some(ring) = Ring::at(address) {
                *height = ring.height(set);
            } else if address == modulation::CIRCUIT {
                *height = set.circuit() as f64;
            } else {
                continue;
            }
            stand.push((address.clone(), *height));
        }
        stand
    }

    /// What the rings write, moved to these heights (`None`: reset) with
    /// `out` already done: a line's height may depend on that too.
    fn move_rings(&self, rings: Vec<(Ring, Option<f64>)>, out: &mut Vec<Change>) {
        if rings.is_empty() {
            return;
        }
        let mut held = self.held.clone();
        for change in &*out {
            change.apply(&mut held, &mut None);
        }
        let set = Set {
            schema: self.package.face.schema(),
            held: &held,
            slow: self.slow,
        };
        let edits = rings.into_iter().filter_map(|(ring, height)| match height {
            Some(height) => Some(ring.moved(height, set)),
            None => ring.reset(set),
        });
        out.extend(changes(edits.map(|(id, value)| (id.to_owned(), value)).collect()));
    }

    /// The block's files now: each picker shows its file's name, or
    /// [asks for one](NO_FILE).
    pub fn show_files(&mut self, files: &effect_face::Files) {
        let texts: Vec<frame::surface::proto::TextValue> = self
            .package
            .face
            .files()
            .map(|(key, _)| frame::surface::proto::TextValue {
                addr: ParamAddr::new(format!("{key}/name")),
                text: self
                    .package
                    .face
                    .file(key, files)
                    .map_or_else(|| NO_FILE.to_string(), |p| crate::view::file_name(&p)),
            })
            .collect();
        self.embed.runtime_mut().apply_texts(texts);
        self.stale = true;
    }

    /// What the window has for the face's header; `None`: nothing.
    pub fn show_host(&mut self, bar: Option<&HostBar>) {
        let is = |on: bool| if on { 1.0 } else { 0.0 };
        let value = |address: &str, value: f64| ParamValue {
            addr: ParamAddr::new(address),
            value,
        };
        self.embed.apply_values([
            value(host::HAS_BEFORE, is(bar.is_some_and(|b| b.has_before))),
            value(host::HAS_AFTER, is(bar.is_some_and(|b| b.has_after))),
            value(host::HERE, is(bar.is_some())),
            value(host::ON_B, is(bar.is_some_and(|b| b.on_b))),
            value(host::MISSING, is(bar.is_some_and(|b| b.missing))),
        ]);
        let text = |address: &str, text: &str| frame::surface::proto::TextValue {
            addr: ParamAddr::new(address),
            text: text.to_owned(),
        };
        let bar = bar.cloned().unwrap_or_default();
        let texts = vec![text(host::TRACK, &bar.track), text(host::PRESET, &bar.preset)];
        self.embed.runtime_mut().apply_texts(texts);
        self.stale = true;
    }

    /// Whether `less` motion is wanted: then what only decorates stands
    /// still ([`host::LESS_MOTION`]). Where nobody says, it moves.
    pub fn show_less_motion(&mut self, less: bool) {
        self.embed.apply_values([ParamValue {
            addr: ParamAddr::new(host::LESS_MOTION),
            value: if less { 1.0 } else { 0.0 },
        }]);
        if let Some((tail, _)) = &mut self.tail {
            tail.runs_off = !less;
        }
        self.stale = true;
    }

    /// Whether the face draws a header with the window's own things in it.
    #[must_use]
    pub fn has_host_header(&self) -> bool {
        let shows = |c: &frame::surface::proto::Control| matches!(c.binding.as_ref().map(|b| &b.source), Some(Source::Param { addr }) if addr.0 == host::TRACK);
        self.embed.runtime().surface().controls.values().any(shows)
    }

    /// A frame of the effect's analysis feed `feed` (`gain_reduction`…),
    /// to every meter that shows it.
    pub fn feed(&mut self, feed: &str, values: &[f64], t: f64) {
        let shown = self.shown_of_tail();
        if let Some((tail, _)) = &mut self.tail {
            let past = tail.hear(feed, values, t, shown);
            // What moves with every step of a drag is where the decay is, by
            // the block's own values; a tail worked out is told seldom.
            if feed.starts_with("tail_") {
                self.show_tail();
            }
            if let Some(past) = past {
                self.feed(reverb::live::PAST, &past, t);
            }
        }
        // Own the package for the iteration so each stream id can go
        // straight from the catalog lookup to Frame, without a list or copy.
        let package = Arc::clone(&self.package);
        let mut ids = package
            .face
            .meters()
            .filter(|(_, f)| *f == feed)
            .map(|(address, _)| EntryId::new(address))
            .peekable();
        if ids.peek().is_none() {
            return;
        }
        self.news |= self.is_news(feed, values);
        if let (Ring::SLOW, [slow]) = (feed, values) {
            // What stands still is drawn from it: anew only when it moves.
            if *slow == self.slow {
                return;
            }
            self.slow = *slow;
            let stand = self.stand_rings();
            self.put(stand);
        }
        for id in ids {
            if let Some(stream) = package.catalog.stream(&id) {
                self.falling_until = self.falling_until.max(t + rest::falls_for(&stream.kind, values));
            }
            self.embed.apply_frame(
                FeedFrame {
                    id,
                    values: values.to_vec(),
                },
                t,
            );
        }
    }

    /// Whether this frame of `feed` changes the picture: another reading,
    /// or the same one still scrolling a trace.
    fn is_news(&mut self, feed: &str, values: &[f64]) -> bool {
        let same = |a: &[f64], b: &[f64]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits());
        match self.fed.get_mut(feed) {
            Some((last, times)) if same(last, values) => {
                *times = times.saturating_add(1);
                *times <= self.longest_trace
            }
            Some((last, times)) => {
                values.clone_into(last);
                *times = 0;
                true
            }
            None => {
                self.fed.insert(feed.to_string(), (values.to_vec(), 0));
                true
            }
        }
    }

    /// A pointer event, in the panel's designed coordinates: the block's
    /// changes it makes.
    pub fn pointer(&mut self, event: Pointer, t: f64) -> Vec<Change> {
        match event {
            Pointer::Down { button: Button::Left, .. } | Pointer::DoubleClick { button: Button::Left, .. } => self.pressed = true,
            Pointer::Up { button: Button::Left, .. } | Pointer::Leave => self.pressed = false,
            Pointer::Down { .. } | Pointer::DoubleClick { .. } | Pointer::Up { .. } | Pointer::Move { .. } | Pointer::Wheel { .. } => {}
        }
        // The pointer going over it can light a menu's row or move what
        // follows it, which frame doesn't report as a change.
        self.stale = true;
        // First, so that what is touched and pressed is the page's own.
        if let Pointer::Down {
            x,
            y,
            button: Button::Left,
            ..
        }
        | Pointer::DoubleClick {
            x,
            y,
            button: Button::Left,
        } = event
            && self.embed.runtime().open_menus().is_empty()
            && let Some(turn) = self.pages.turned_to(self.embed.runtime(), (x, y))
        {
            self.turn(&turn.address, turn.page);
            if turn.only {
                return Vec::new();
            }
        }
        if let Pointer::Down {
            x,
            y,
            button: Button::Left,
            mods,
        } = event
            && self.embed.runtime().open_menus().is_empty()
            && let Some(node) = self.embed.hit(x, y)
        {
            // With Cmd or Ctrl it may only reset it, and keys stay with the
            // one before: then neither is known to have them.
            self.touched = (!mods.alt).then_some(node);
        }
        let region = match event {
            Pointer::Down {
                x,
                y,
                button: Button::Left,
                ..
            } if self.named.is_some() => self.region_at(x, y),
            _ => None,
        };
        let done = self.embed.pointer(event, t);
        let changes = self.done(done);
        if let Some(band) = region {
            self.pick(band);
        }
        changes
    }

    /// The band of the region whose name is at (`x`, `y`), if it has one.
    fn region_at(&self, x: f64, y: f64) -> Option<usize> {
        let runtime = self.embed.runtime();
        if !runtime.open_menus().is_empty() {
            return None;
        }
        let control = runtime.surface().controls.get(&self.embed.hit(x, y)?)?;
        match &control.binding.as_ref()?.source {
            Source::Param { addr } => match self.named.as_ref()?.band_of(&addr.0, &self.held)? {
                Band::Existing(band) => Some(band),
                Band::Free(_) => None,
            },
            _ => None,
        }
    }

    /// The positions of the face's own controls: what of it no block holds.
    #[must_use]
    pub fn own_values(&self) -> &BTreeMap<String, f64> {
        &self.local
    }

    pub(crate) fn held_values(&self) -> &Held {
        &self.held
    }

    /// Control `address` at `value`, in its own units: what a control
    /// somewhere else on the page (a phone's knob) does to it.
    pub fn set(&mut self, address: &str, value: f64) -> Vec<Change> {
        if self.local.contains_key(address) {
            self.turn(address, value);
            if address == tail::SHOWN {
                self.show_tail();
            }
            self.stale = true;
            return Vec::new();
        }
        let edits = self.package.face.edit(address, value);
        let changes = edits.map(|edits| self.kept(edits)).unwrap_or_default();
        // The next move may come before the block is shown again.
        for change in &changes {
            change.apply(&mut self.held, &mut None);
        }
        changes
    }

    /// The item of the picture that is picked (an EQ's band), by number.
    #[must_use]
    pub fn picked(&self) -> Option<u32> {
        let runtime = self.embed.runtime();
        let (_, n) = runtime.item_of(*runtime.selection().last()?)?;
        Some(n)
    }

    /// Item `n` picked, and no other.
    pub fn pick_item(&mut self, n: u32) {
        let runtime = self.embed.runtime_mut();
        let of_it = |node: &NodeId| runtime.item_of(*node).is_some_and(|(_, of)| of == n);
        // Another page's have the same numbers.
        let there = |node: &NodeId| of_it(node) && runtime.is_shown(*node);
        let nodes: Vec<NodeId> = runtime.surface().controls.keys().copied().filter(there).collect();
        runtime.select(&nodes);
        self.stale = true;
    }

    /// Where to take hold of the handle nearest to `(x, y)`, if one is
    /// within `reach` of it: designed coordinates, as every point here. A
    /// finger is surer across than up and down, where it covers what it
    /// means.
    #[must_use]
    pub fn grip_near(&self, (x, y): (f64, f64), reach: f64) -> Option<(f64, f64)> {
        /// A handle longer than this is a line, held anywhere along it.
        const LINE: f64 = 60.0;
        /// How much less a distance up or down counts than one across.
        const UP: f64 = 0.35;
        let runtime = self.embed.runtime();
        let handles = (runtime.surface().controls.iter())
            .filter(|(node, control)| matches!(control.kind, ControlKind::Handle { .. }) && runtime.is_shown(**node));
        let grips = handles.filter_map(|(node, _)| {
            let b = runtime.hit_box(*node)?;
            let on = |at: f64, from: f64, long: f64| {
                if long > LINE {
                    at.clamp(from + 2.0, from + long - 2.0)
                } else {
                    from + long / 2.0
                }
            };
            let outside = |at: f64, from: f64, long: f64| (from - at).max(at - from - long).max(0.0);
            let (across, up) = (outside(x, b.x, b.width), outside(y, b.y, b.height));
            let grip = (on(x, b.x, b.width), on(y, b.y, b.height));
            let middle = (grip.0 - x).abs() + (grip.1 - y).abs() * UP;
            (across.hypot(up) <= reach).then_some((across + up * UP, middle, grip))
        });
        let nearest = grips.min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        nearest.map(|(_, _, grip)| grip)
    }

    /// Whether nothing is at `(x, y)` but the ground of the picture.
    #[must_use]
    pub fn is_ground(&self, x: f64, y: f64) -> bool {
        let at = self.controls_at(x, y).next();
        at.is_none_or(|control| {
            matches!(
                control.kind,
                ControlKind::Canvas { .. } | ControlKind::Plot { .. } | ControlKind::Curve { .. }
            )
        })
    }

    /// The controls the handle last touched moves: across, then up.
    #[must_use]
    pub fn touched(&self) -> Vec<String> {
        let surface = self.embed.runtime().surface();
        let Some(control) = self.touched.and_then(|node| surface.controls.get(&node)) else {
            return Vec::new();
        };
        let bound = match &control.kind {
            ControlKind::Handle { x, y, .. } => vec![x.as_ref(), y.as_ref()],
            _ => vec![control.binding.as_ref()],
        };
        let addresses = bound.into_iter().flatten().filter_map(|bound| match &bound.source {
            Source::Param { addr } => Some(addr.0.clone()),
            _ => None,
        });
        // A place on a reverb's axis stands for what it writes.
        let written = |address: String| match &self.tail {
            Some((tail, _)) => tail.parameter(&address, &self.held).unwrap_or(address),
            None => address,
        };
        addresses.map(written).collect()
    }

    /// Turn to `page` of the face's own `address`.
    fn turn(&mut self, address: &str, page: f64) {
        let Some(local) = self.local.get_mut(address) else { return };
        let from = std::mem::replace(local, page);
        let addr = ParamAddr::new(address);
        let value = self.package.catalog.param(&addr).map(|p| p.range.to_normalized(page));
        self.embed.apply_values(value.map(|value| ParamValue { addr, value }));
        self.pages.turned(self.embed.runtime_mut(), address, (from, page));
    }

    /// The modifier keys held now: a drag turns fine half-way.
    pub fn modifiers(&mut self, mods: Modifiers) {
        self.embed.set_modifiers(mods);
        self.stale |= self.pressed;
    }

    /// The right button went down: the face's menu there, if it has one.
    pub fn context_click(&mut self, x: f64, y: f64, t: f64) -> Vec<Change> {
        let done = self.embed.context_click(x, y, t);
        self.done(done)
    }

    /// The right button came up: a menu's row it was dragged onto is picked.
    pub fn context_release(&mut self, x: f64, y: f64, t: f64) -> Vec<Change> {
        let done = self.embed.context_release(x, y, t);
        self.done(done)
    }

    /// A key went down, or repeats: what it did, or `None` when it's the
    /// host's. That is settled before the face is asked, which would hand
    /// it to the control last touched: Space flips a switch there, and the
    /// host's Space plays.
    pub fn key(&mut self, press: KeyPress, t: f64) -> Option<Vec<Change>> {
        let held = self.keys.iter().any(|k| k.is(press.key, press.cap));
        let wanted = self.wants_keyboard();
        match press.key {
            // A space typed is a letter.
            Key::Space | Key::Char(_) if self.is_edited() => {}
            // The window's own keys win: a menu open has no use for a
            // letter, and with a band picked `m` would place it.
            Key::Char(_) if press.mods.alt || press.mods.option => {}
            Key::Char(_) => return None,
            Key::Space | Key::Enter if wanted => {}
            // Held on a button: nothing more until it comes up, whatever
            // was touched since.
            Key::Space | Key::Enter if held => return Some(Vec::new()),
            Key::Space | Key::Enter if press.repeats || !self.is_on_a_held_button() => return None,
            _ => {}
        }
        let key = match press.key {
            Key::Space if self.is_edited() => Key::Char(' '),
            key => key,
        };
        let before = self.embed.runtime().ui_mark();
        let done = match press.cap {
            Some(cap) => self.embed.key_at(key, cap, press.mods, t),
            None => self.embed.key(key, press.mods, t),
        };
        // Frame hands every key to the control last touched, even one it
        // makes nothing of: that one is the host's.
        let named = matches!(key, Key::Char(_)) && done.handled;
        let taken = wanted || held || named || !done.calls.is_empty() || self.embed.runtime().ui_mark() != before;
        let changes = self.done(done);
        if taken && !held {
            self.keys.push(HeldKey {
                key: press.key,
                cap: press.cap,
            });
        }
        self.stale |= taken;
        taken.then_some(changes)
    }

    /// The control last touched is held down by a key as by the pointer: a
    /// momentary button, a footswitch.
    fn is_on_a_held_button(&self) -> bool {
        let runtime = self.embed.runtime();
        let on = runtime.selection().last().copied().or(self.touched);
        on.and_then(|node| runtime.surface().controls.get(&node)).is_some_and(|control| {
            matches!(
                control.kind,
                ControlKind::Button {
                    mode: ButtonMode::Momentary
                } | ControlKind::Footswitch { .. }
            )
        })
    }

    /// A key came up: nothing, when it wasn't the face's going down.
    pub fn key_up(&mut self, key: Key, cap: Option<KeyCode>, t: f64) -> Vec<Change> {
        let same = self.keys.iter().position(|k| k.is(key, cap));
        // From a host that doesn't know the key cap, a character nothing
        // went down as is one that Shift changed meanwhile.
        let shifted = || self.keys.iter().position(|k| k.could_be(key, cap));
        let Some(at) = same.or_else(shifted) else { return Vec::new() };
        let went_down = self.keys.remove(at);
        let done = match cap {
            Some(cap) => self.embed.key_up_at(key, cap, t),
            None => self.embed.key_up(went_down.key, t),
        };
        self.done(done)
    }

    /// The keyboard went elsewhere: every key held on the face is let go,
    /// and what was being typed is entered.
    pub fn unfocus(&mut self, t: f64) -> Vec<Change> {
        if self.keys.is_empty() && !self.is_edited() {
            return Vec::new();
        }
        self.keys.clear();
        self.stale = true;
        let mut calls = self.embed.release_keys(t).calls;
        calls.extend(self.embed.runtime_mut().commit_edit());
        self.heard(calls)
    }

    /// Text on the face is being typed into.
    #[must_use]
    pub fn is_edited(&self) -> bool {
        self.embed.runtime().editing().is_some()
    }

    /// The face is using the keyboard: text typed into, a menu open, a
    /// drawing under way. Its keys come before the plug-in's keymap.
    #[must_use]
    pub fn wants_keyboard(&self) -> bool {
        let runtime = self.embed.runtime();
        self.is_edited() || !runtime.open_menus().is_empty() || runtime.is_drawing()
    }

    /// Items of the face (an EQ's bands) are picked: a key that takes one away
    /// is theirs.
    #[must_use]
    pub fn has_picked(&self) -> bool {
        !self.embed.runtime().selection().is_empty()
    }

    /// It goes away, another in its place or none: every key held on it is
    /// let go, what was being typed is entered, and what a gesture held
    /// back is given at last.
    pub fn close(&mut self, t: f64) -> Vec<Change> {
        let mut changes = self.unfocus(t);
        changes.extend(self.poll(t + CLOSING_MS));
        changes
    }

    /// Flush a gesture's coalesced edits (once a frame while one is live).
    pub fn poll(&mut self, t: f64) -> Vec<Change> {
        let calls = self.embed.poll(t);
        self.heard(calls)
    }

    fn done(&mut self, done: Handled) -> Vec<Change> {
        self.stale |= done.redraw;
        self.heard(done.calls)
    }

    /// The picture at `t` ms, its nodes as they stand then.
    #[cfg(test)]
    pub(crate) fn scene(&self, t: f64) -> frame::document::proto::Scene {
        self.embed.runtime().frame(t)
    }

    /// [`Self::scene`] with `node` in it even under a hidden branch (an
    /// unused band's knob), which a frame otherwise leaves out.
    #[cfg(test)]
    pub(crate) fn scene_with(&self, t: f64, node: NodeId) -> frame::document::proto::Scene {
        let runtime = self.embed.runtime();
        let design = &runtime.surface().scene;
        let above: Vec<NodeId> = std::iter::successors(Some(node), |id| design.node(*id)?.parent).collect();
        runtime.draw(t, self.embed.page(), &above).into_scene()
    }

    /// Each control that draws a value arc: its address, and the arc's node.
    #[cfg(test)]
    pub(crate) fn arcs(&self) -> Vec<(String, NodeId)> {
        let arc = |c: &frame::surface::proto::Control| {
            let slot = c.slots.iter().find(|s| s.role == frame::surface::proto::SlotRole::ValueArc)?;
            let Source::Param { addr } = &c.binding.as_ref()?.source else {
                return None;
            };
            Some((addr.0.clone(), NodeId(slot.node)))
        };
        self.embed.runtime().surface().controls.values().filter_map(arc).collect()
    }

    /// Whether the panel should be painted: something changed since it last
    /// was, or something in it moves. `false`: painting it again would draw
    /// the same picture.
    #[must_use]
    pub fn needs_draw(&self) -> bool {
        self.stale || self.news || self.moving
    }

    /// Whether the hand is on it, or something it set off is still under way:
    /// then every frame counts.
    fn is_played(&self) -> bool {
        let runtime = self.embed.runtime();
        runtime.transitioning() || self.pressed || self.keys.iter().any(|k| k.acts_on()) || self.is_edited()
    }

    /// Whether what moves should be painted at `t` ms. What the hand does is
    /// at once; what only the music moves (a level falling between two
    /// readings) as often as readings come, however fast the screen is.
    #[must_use]
    pub fn is_due(&self, t: f64) -> bool {
        self.window_due(t, true)
    }

    /// A busy window can defer analysis by one reading. A hand, keyboard,
    /// menu or change to a setting still takes the very next frame.
    pub(crate) fn window_due(&self, t: f64, room: bool) -> bool {
        self.stale || (self.needs_draw() && (self.is_played() || t - self.painted_at >= if room { READINGS_MS } else { 2.0 * READINGS_MS }))
    }

    /// Small mixer cells share a frame with many neighbours. Limit their
    /// analysis to 30 Hz, but always show a changed control immediately.
    #[cfg(any(feature = "window", test))]
    pub(crate) fn cell_due(&self, t: f64, playing: bool) -> bool {
        self.stale || ((playing || self.needs_draw()) && (self.is_played() || t - self.painted_at >= 1000.0 / 30.0))
    }

    /// Whether something still moves in the picture just painted at `t` ms.
    fn moves(&mut self, t: f64) -> bool {
        let runtime = self.embed.runtime();
        if self.is_played() || t < self.falling_until {
            self.watch.restart();
            return true;
        }
        if !runtime.animating() {
            self.watch.restart();
            return false;
        }
        // A meter once fed, or a picture that reads the clock, counts as
        // animating for good: whether it moves is whether it changes.
        self.watch.changing(self.embed.layer_stale(PanelLayer::Moving), t)
    }

    fn heard(&mut self, calls: Vec<EngineCall>) -> Vec<Change> {
        let mut out = Vec::new();
        let mut rings = Vec::new();
        for call in calls {
            if let EngineCall::Invoke { action } = &call {
                if self.package.face.files().any(|(key, _)| key == action.0) {
                    out.push(Change::Pick(action.0.clone()));
                } else if let Some(ask) = Ask::at(&action.0) {
                    out.push(Change::Ask(ask));
                }
                continue;
            }
            if let EngineCall::SetText { addr, text } = call {
                self.typing = Some((addr, text));
                continue;
            }
            let EngineCall::SetParam { addr, value, .. } = call else { continue };
            let Some(info) = self.package.catalog.param(&addr) else { continue };
            let real = info.range.to_real(value);
            if let Some((tail, _)) = &self.tail
                && let Some(edits) = tail.moved(&addr.0, real, &self.held, self.shown_of_tail())
            {
                out.extend(changes(edits));
                continue;
            }
            if let Some(named) = &mut self.named {
                let band = named.band_of(&addr.0, &self.held);
                if let Some(changes) = named.moved(&addr.0, real, &self.held) {
                    if let Some(Band::Existing(band) | Band::Free(band)) = band.filter(|_| !changes.is_empty()) {
                        self.picks = Some(band);
                    }
                    out.extend(changes);
                    continue;
                }
            }
            if let Some(ring) = Ring::at(&addr.0) {
                rings.push((ring, (value != info.default).then_some(real)));
                continue;
            }
            if addr.0 == modulation::CIRCUIT {
                out.extend(changes(modulation::picking(real)));
                continue;
            }
            if let Some(local) = self.local.get_mut(&addr.0) {
                let from = std::mem::replace(local, real);
                self.pages.turned(self.embed.runtime_mut(), &addr.0, (from, real));
                if addr.0 == tail::SHOWN {
                    self.show_tail();
                }
                continue;
            }
            if let Some(edits) = self.package.face.move_view(&addr.0, real, &self.held) {
                out.extend(changes(edits));
                continue;
            }
            if let Ok(edits) = self.package.face.edit(&addr.0, real) {
                out.extend(self.kept(edits));
            }
        }
        // Commit can be silent if the last character already set the final text.
        // Escape instead reports the original value, replacing the draft above.
        let runtime = self.embed.runtime();
        let editing = runtime.editing().and_then(|(node, _)| {
            let binding = runtime.surface().controls.get(&node)?.binding.as_ref()?;
            match &binding.source {
                Source::Param { addr } => Some(addr),
                _ => None,
            }
        });
        if let Some((addr, text)) = self.typing.take_if(|(addr, _)| Some(&*addr) != editing)
            && let Some(named) = &mut self.named
            && let Some(changes) = named.typed(&addr.0, &text, &self.held)
        {
            if changes.is_empty() {
                self.show_named();
            }
            out.extend(changes);
        }
        self.move_rings(rings, &mut out);
        // The next move may come before the block is shown again.
        for change in &out {
            change.apply(&mut self.held, &mut None);
            if let Some(named) = &mut self.named {
                named.heard(change);
            }
        }
        if !out.is_empty() {
            self.show_named();
        }
        out
    }

    /// The address of the parameter control at `(x, y)`: one the standard
    /// double-click resets or types into. Text shown or typed there isn't
    /// one.
    #[must_use]
    pub fn parameter_at(&self, x: f64, y: f64) -> Option<String> {
        // What reads a length in a knob's face is the knob's own.
        let address = self
            .addresses_at(x, y)
            .find(|address| self.package.face.control(address).is_some())?;
        // A place on a reverb's axis stands for what it writes.
        let of = self.tail.as_ref().and_then(|(tail, _)| tail.parameter(&address, &self.held));
        Some(of.unwrap_or(address)).filter(|address| self.package.face.control(address).is_some())
    }

    /// The effect's parameter that the control at `(x, y)` moves, by its own
    /// id: what is automated by a right press there. Of a point that moves
    /// two, a band's in the EQ, its height: the gain. Of one that only
    /// slides across now, a cut's, its frequency.
    #[must_use]
    pub fn drives_at(&self, x: f64, y: f64) -> Option<String> {
        let runtime = self.embed.runtime();
        let slides_across = |control: &Control| {
            let rules = control.interact.iter().flat_map(|interact| &interact.drag);
            // As a drag with no key held has it: the first that holds.
            rules
                .filter(|rule| rule.chord == Chord::NONE)
                .find(|rule| rule.when.as_ref().is_none_or(|when| runtime.holds(when)))
                .is_some_and(|rule| rule.mode == DragMode::XOnly)
        };
        let mut addresses = self.controls_at(x, y).filter_map(|control| match &control.kind {
            ControlKind::Handle { x, y, .. } => {
                let (first, then) = if slides_across(control) { (x, y) } else { (y, x) };
                address_of(first.as_ref().or(then.as_ref()).or(control.binding.as_ref())?)
            }
            _ => address_of(control.binding.as_ref()?),
        });
        addresses.find_map(|address| {
            let of = self.tail.as_ref().and_then(|(tail, _)| tail.parameter(&address, &self.held));
            let address = of.unwrap_or(address);
            self.package.face.drives(&address, &self.held).map(str::to_owned)
        })
    }

    /// The level that the point at `(x, y)` stands at, of one that moves a
    /// level and something else: in the EQ a band's gain, beside its
    /// frequency. A level has 0 within its range.
    #[must_use]
    pub fn level_at(&self, x: f64, y: f64) -> Option<String> {
        let ControlKind::Handle {
            x: Some(_), y: Some(y), ..
        } = &self.controls_at(x, y).next()?.kind
        else {
            return None;
        };
        let address = address_of(y)?;
        let (low, high) = self.package.face.control(&address)?.bounds();
        (low < 0.0 && high > 0.0).then_some(address)
    }

    /// Whether a double-click at `(x, y)` means something to the face
    /// beyond two presses: a picture, a handle, text, a control the design
    /// gives rules. (A button pressed twice is pressed twice.)
    #[must_use]
    pub fn takes_double_click(&self, x: f64, y: f64) -> bool {
        let hit = self
            .embed
            .hit(x, y)
            .and_then(|node| self.embed.runtime().surface().controls.get(&node));
        hit.is_some_and(|control| {
            control.interact.as_ref().is_some_and(|i| !i.is_empty())
                || matches!(
                    control.kind,
                    ControlKind::Canvas { .. } | ControlKind::TextField { .. } | ControlKind::Handle { .. } | ControlKind::XyPad
                )
        })
    }

    /// The address of the control at `(x, y)` (designed coordinates).
    #[must_use]
    pub fn control_at(&self, x: f64, y: f64) -> Option<String> {
        self.addresses_at(x, y).next()
    }

    /// The action of the button at `(x, y)`.
    #[must_use]
    pub fn action_at(&self, x: f64, y: f64) -> Option<String> {
        self.controls_at(x, y).find_map(|control| match &control.binding.as_ref()?.source {
            Source::Action { id } => Some(id.0.clone()),
            _ => None,
        })
    }

    /// The controls at `(x, y)`, the innermost first.
    fn controls_at(&self, x: f64, y: f64) -> impl Iterator<Item = &Control> + '_ {
        let surface = self.embed.runtime().surface();
        let nodes = std::iter::successors(self.embed.hit(x, y), move |node| surface.scene.node(*node)?.parent);
        nodes.filter_map(move |node| surface.controls.get(&node))
    }

    /// The addresses of the controls at `(x, y)`, the innermost first.
    fn addresses_at(&self, x: f64, y: f64) -> impl Iterator<Item = String> + '_ {
        self.controls_at(x, y).filter_map(move |control| match &control.kind {
            // A place on an axis of time is held by its handle.
            ControlKind::Handle { x: None, y: Some(y), .. } if self.tail.is_some() => address_of(y),
            _ => address_of(control.binding.as_ref()?),
        })
    }

    /// Control `address` reset to the face's default.
    ///
    /// # Errors
    /// No such control, or one with nothing to write.
    pub fn reset(&mut self, address: &str) -> Result<Vec<Change>, Refused> {
        if let Some((tail, _)) = &self.tail
            && let Some(edits) = tail.moved(address, tail::RESET, &self.held, self.shown_of_tail())
        {
            return Ok(changes(edits));
        }
        if let Some(local) = self.local.get_mut(address) {
            *local = self.package.face.control(address).map_or(0.0, |c| c.default);
            let held = std::mem::take(&mut self.held);
            self.show(&held);
            return Ok(Vec::new());
        }
        self.package.face.reset(address).map(|edits| self.kept(edits))
    }

    /// `text` typed into control `address`: a note value on a time at the
    /// tempo of the values last shown ([`effect_face::TEMPO`]).
    ///
    /// # Errors
    /// No such control, an unbound one, or text that isn't a value of it.
    pub fn typed(&self, address: &str, text: &str) -> Result<Vec<Change>, Refused> {
        self.package
            .face
            .typed(address, text, effect_face::tempo(&self.held))
            .map(|edits| self.kept(edits))
    }

    /// `edits` on the values last shown, a time kept where Sync would move it.
    fn kept(&self, edits: Vec<effect_face::Edit>) -> Vec<Change> {
        changes(sync::kept(&self.package.face, &self.held, edits))
    }

    /// What says control `address`'s value where it's drawn: itself, or the
    /// view its readout shows (Hz, on a knob of 0 to 100 %). A value typed
    /// on it is in that.
    #[must_use]
    pub fn said(&self, address: &str) -> String {
        let face = &self.package.face;
        let runtime = self.embed.runtime();
        let surface = runtime.surface();
        let addressed = |control: &frame::surface::proto::Control| match &control.binding.as_ref()?.source {
            Source::Param { addr } => Some(addr.0.clone()),
            _ => None,
        };
        // The control the readout stands on.
        let stands_on = |mut node: NodeId| {
            while let Some(parent) = surface.scene.node(node).and_then(|n| n.parent) {
                if let Some(on) = surface.controls.get(&parent).and_then(addressed) {
                    return Some(on);
                }
                node = parent;
            }
            None
        };
        let says = surface
            .controls
            .iter()
            .filter(|(_, c)| c.slots.iter().any(|s| s.role == SlotRole::Value));
        says.filter_map(|(node, control)| Some((*node, addressed(control)?)))
            .find(|(node, view)| {
                face.view(view).is_some_and(|v| v.synced.is_none())
                    && stands_on(*node).as_deref() == Some(address)
                    && runtime.is_shown(*node)
            })
            .map_or_else(|| address.to_string(), |(_, view)| view)
    }

    /// Control `address`'s name and readout on the values last shown.
    #[must_use]
    pub fn readout(&self, address: &str) -> Option<(String, String)> {
        let control = self.package.face.control(address)?;
        Some((control.label.clone(), self.package.face.text(address, &self.held)?))
    }

    /// Paint into `canvas` at `at` (a host's transform: its offset and
    /// scale), `t` ms in.
    pub fn paint(&mut self, canvas: &mut (impl frame::embed::Canvas + ?Sized), at: Affine, t: f64) {
        for layer in [PanelLayer::Under, PanelLayer::Moving, PanelLayer::Over] {
            self.paint_layer(layer, canvas, at, t);
        }
    }

    /// Paint one layer of it, for a host that keeps a picture of each and
    /// shows them on top of each other: only what moves is drawn again
    /// while nothing else changes ([`Self::layer_needs_draw`]).
    pub fn paint_layer(&mut self, layer: PanelLayer, canvas: &mut (impl frame::embed::Canvas + ?Sized), at: Affine, t: f64) {
        self.embed.set_clock(t / 1000.0);
        if layer == PanelLayer::Moving {
            self.tell_overs(t);
        }
        self.embed.sort_layers(t);
        self.embed.paint_layer(layer, canvas, at, t);
        if layer == PanelLayer::Moving {
            (self.stale, self.news) = (false, false);
            self.painted_at = t;
            self.moving = self.moves(t);
        }
    }

    /// Each highest reading told whether the number it shows at `t` ms is
    /// over 0 dB: by the number, so that a peak that is held says it for as
    /// long as it stands there.
    fn tell_overs(&mut self, t: f64) {
        let runtime = self.embed.runtime();
        let mut told = Vec::new();
        for (node, addr, was) in &mut self.highest {
            let Some(control) = runtime.surface().controls.get(node) else {
                continue;
            };
            let shown = runtime.state(*node, control, t).value_text;
            let over = shown.is_some_and(|number| number.starts_with('+'));
            if over != *was {
                *was = over;
                told.push(ParamValue {
                    addr: addr.clone(),
                    value: if over { 1.0 } else { 0.0 },
                });
            }
        }
        if !told.is_empty() {
            self.embed.apply_values(told);
        }
    }

    /// Whether `layer` should be painted at `t` ms.
    #[must_use]
    pub fn layer_needs_draw(&mut self, layer: PanelLayer, t: f64) -> bool {
        if layer == PanelLayer::Moving {
            return self.is_due(t);
        }
        self.embed.sort_layers(t);
        self.embed.layer_stale(layer)
    }

    /// Painted at `scale` device pixels a point, as a PNG.
    ///
    /// # Errors
    /// When the PNG can't be encoded.
    pub fn png(&mut self, scale: f64, t: f64) -> Result<Vec<u8>, String> {
        self.tell_overs(t);
        let mut raster = frame::embed::cpu::Rasterizer::new();
        frame::embed::cpu::snapshot(&mut raster, &mut self.embed, scale, t).png()
    }

    /// A press, a drag to `to` and a let-go: what a hand does to a knob.
    pub fn drag(&mut self, from: (f64, f64), to: (f64, f64), t: f64) -> Vec<Change> {
        let mut out = self.pointer(
            Pointer::Down {
                x: from.0,
                y: from.1,
                button: Button::Left,
                mods: Modifiers::default(),
            },
            t,
        );
        out.extend(self.pointer(Pointer::Move { x: to.0, y: to.1 }, t + 16.0));
        out.extend(self.pointer(
            Pointer::Up {
                x: to.0,
                y: to.1,
                button: Button::Left,
            },
            t + 32.0,
        ));
        out.extend(self.poll(t + 48.0));
        out
    }

    /// A click at `at`.
    pub fn click(&mut self, at: (f64, f64), t: f64) -> Vec<Change> {
        self.drag(at, at, t)
    }

    #[cfg(test)]
    pub(crate) fn runtime(&self) -> &frame::surface::runtime::Runtime {
        self.embed.runtime()
    }

    /// Where control `address` is drawn: its centre, designed coordinates.
    /// A button that asks something of the window ([`Ask::address`]) too.
    #[must_use]
    pub fn centre_of(&self, address: &str) -> Option<(f64, f64)> {
        let runtime = self.embed.runtime();
        let is_it = |source: &Source| match source {
            Source::Param { addr } => addr.0 == address,
            Source::Action { id } => id.0 == address,
            _ => false,
        };
        let (node, _) = (runtime.surface().controls.iter()).find(|(_, c)| c.binding.as_ref().is_some_and(|b| is_it(&b.source)))?;
        let b = runtime.hit_box(*node)?;
        Some((b.x + b.width / 2.0, b.y + b.height / 2.0))
    }
}

/// A key going down on the panel, or repeating.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyPress {
    pub key: Key,
    /// The key cap, from a host that knows it: what the key types may
    /// change before it comes up (`1` comes up as `!` with Shift down).
    pub cap: Option<KeyCode>,
    pub mods: Modifiers,
    /// It is held, and went down before.
    pub repeats: bool,
}

/// A key that is down on the face.
#[derive(Debug, Clone, Copy)]
struct HeldKey {
    key: Key,
    cap: Option<KeyCode>,
}

impl HeldKey {
    /// Whether this is it: by the key cap where the host knows it, else by
    /// what it types, whatever Shift did in between.
    fn is(self, key: Key, cap: Option<KeyCode>) -> bool {
        match (self.cap, cap, self.key, key) {
            (Some(a), Some(b), _, _) => a == b,
            (_, _, Key::Char(a), Key::Char(b)) => a.to_lowercase().eq(b.to_lowercase()),
            (_, _, a, b) => a == b,
        }
    }

    /// Whether `key`, which nothing went down as, can be it with Shift: a
    /// letter only changes its case, a digit or a sign may become anything.
    fn could_be(self, key: Key, cap: Option<KeyCode>) -> bool {
        match (self.key, key) {
            (Key::Char(a), Key::Char(b)) => (self.cap.is_none() || cap.is_none()) && !(a.is_alphabetic() && b.is_alphabetic()),
            _ => false,
        }
    }

    /// Whether what it does goes on while it is down (a footswitch's hold):
    /// a character acts as it goes down and as it comes up.
    fn acts_on(self) -> bool {
        !matches!(self.key, Key::Char(_))
    }
}

/// The address a control is bound to.
fn address_of(bound: &Binding) -> Option<String> {
    match &bound.source {
        Source::Param { addr } => Some(addr.0.clone()),
        _ => None,
    }
}
