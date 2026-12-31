//! A pack's pages, drawn: what the views host instead of drawing in code.
//!
//! The views draw every row, item, band and control by asking for a page
//! of the spec ([`crate::spec::PARTS`]) by name, handing it the fields the
//! spec lists for it ([`Values`]) and the size it is laid out at, and
//! putting what comes back ([`Drawn`]) in the window: the picture (SVG),
//! where each named hit area (`@mute`) is, and where each slot (`%peaks`)
//! is. The same mechanism as old Studio's arrangement (`skin::row_fields`,
//! `Theme::record_with`, `Theme::hit`, `6985ad98f`
//! `views/arrangement/view/src/arrangement.rs`), on Frame's theme runtime.
//!
//! **The base layer.** A pack's pages are compiled over FTS's
//! (`fts-theme`): a page, a component or a token the pack doesn't define is
//! FTS's, by name, never code. So any pack draws everything, and a pack
//! is only the pages it changes.
//!
//! **Slots.** Content only the engine has (an audio item's peaks, a MIDI
//! item's notes, a lighting item's swatches, a meter's level) is a node
//! named `%name`: the page lays it out and says its colour in its slot
//! arguments (`arg:ink`, Frame's); the view draws its content there.

use std::fmt;
use std::sync::{Arc, LazyLock, OnceLock};

use frame::theme::runtime::{Fields, Rgba, Schema, TextAlign, TextRun, Theme, Value};
use kurbo::{Affine, Point, Rect};

/// What a page is painted into: Frame's painting seam. A view's slot
/// painter draws through it, so the same painter serves the window's scene
/// (a custom widget, `theme-widget`) and the SVG a test reads.
pub use frame::theme::runtime::Canvas;

use crate::look::Color;
use crate::spec::{self, Moving};

mod svg;

pub use svg::escape;

/// A slot to paint: its name (no `%`), its box in the instance's space, the
/// transform the instance is painted under, and its ink (the slot's
/// `arg:ink`, else the page's default).
#[derive(Clone, Copy, Debug)]
pub struct SlotAt<'a> {
    pub name: &'a str,
    pub rect: Rect,
    pub at: Affine,
    pub ink: peniko::Color,
}

/// What fills a page's slots: called for each one shown, in paint order.
pub type SlotPaint<'a> = dyn FnMut(&mut dyn Canvas, &SlotAt<'_>) + 'a;

/// The colour of whoever wrote something, from the text that names them: the
/// same on every device. An agent has one of its own.
#[must_use]
pub fn writer_color(id: &str, agent: bool) -> Color {
    if agent {
        return Color::rgb(0xff, 0xb4, 0x8f);
    }
    // A step of the golden angle for each: people one apart in number are
    // never alike.
    let number = id
        .bytes()
        .fold(0_u32, |all, byte| all.wrapping_mul(31).wrapping_add(u32::from(byte)));
    let turn = f64::from(number) * 0.618_033_988_749_895;
    person_color((turn.fract() * 360.0) as u16)
}

/// Someone's colour from their hue (0 to 359, the session's): what every
/// presence page is handed as `person.color` (`hsl(hue 70% 60%)`).
#[must_use]
pub fn person_color(hue: u16) -> Color {
    let h = f32::from(hue % 360) / 60.0;
    let (s, l) = (0.7f32, 0.6f32);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let byte = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color::rgb(byte(r), byte(g), byte(b))
}

/// A colour of the look as paint.
#[must_use]
pub fn paint_of(c: Color) -> peniko::Color {
    peniko::Color::from_rgba8(c.r, c.g, c.b, c.a)
}

// layout:allow(static) Frame's bundled face, made once: its outlines are cached inside it
static FONT: LazyLock<frame::theme::runtime::Font> = LazyLock::new(frame::theme::runtime::Font::default);

/// Fit a static label once while building a view’s fields. Keep both ends
/// when the compact face still does not fit.
#[must_use]
pub fn fit_label(text: &str, width: f64, size: f64, compact: f64, spacing: f64) -> (std::borrow::Cow<'_, str>, f64) {
    let face = Default::default();
    if FONT.width_of(&face, text, size, 0.) <= width {
        return (std::borrow::Cow::Borrowed(text), size);
    }
    (
        FONT.fit(&face, text, compact, spacing, width, frame::document::proto::TextTruncate::Middle),
        compact,
    )
}

/// One line of text in a slot, its box's top-left at `left, top`: the
/// canvas's own text where it draws text (SVG), Frame's outlines (Inter)
/// where it doesn't (a scene).
pub fn text(canvas: &mut dyn Canvas, at: Affine, (left, top): (f64, f64), size: f64, color: peniko::Color, line: &str) {
    let run = TextRun {
        text: line.to_owned(),
        left,
        top,
        width: 10_000.0,
        align: TextAlign::Left,
        size,
        weight: None,
        family: None,
        letter_spacing: 0.0,
        color,
        cut: None,
    };
    if canvas.text(at, &run) {
        return;
    }
    let outline = FONT.line(line, size, 0.0, 400.0);
    let placed = at * Affine::translate((left, top + FONT.ascent(size)));
    canvas.fill(placed, peniko::Fill::NonZero, &peniko::Brush::Solid(color), None, &outline.path);
}

/// The schema every page compiles against.
// layout:allow(static) the spec's schema, built once: every page instance a view draws looks its fields up in it
static SCHEMA: LazyLock<Schema> = LazyLock::new(spec::schema);

/// FTS's pages, compiled once.
// layout:allow(static) the built-in pack's pages, compiled once: every look without a pack of its own, and every pack's base layer, draws from them
static FTS: LazyLock<Pages> =
    LazyLock::new(|| Pages::compile(&[], None).unwrap_or_else(|why| panic!("the built-in FTS pages compile (its test holds it): {why}")));

/// A look's pages: one compiled theme, or (a pack that doesn't compile
/// over FTS's) the pack's and FTS's, asked in that order.
#[derive(Clone)]
pub struct Pages {
    themes: Vec<Arc<Theme>>,
    /// What they were compiled from, and with less of them live
    /// ([`Pages::moving`]), once asked for.
    from: Arc<Source>,
    /// Why the pack's pages didn't layer over FTS's, when they didn't.
    pub layering: Option<String>,
}

/// A pack's files (label and markup) and its mode, and its pages compiled
/// with only what moves by itself live.
#[derive(Default)]
struct Source {
    files: Vec<(String, String)>,
    mode: Option<String>,
    metered: OnceLock<Vec<Arc<Theme>>>,
    ridden: OnceLock<Vec<Arc<Theme>>>,
}

impl PartialEq for Pages {
    /// The same compiled pages: a look switched to another is a new value.
    fn eq(&self, other: &Self) -> bool {
        self.themes.len() == other.themes.len() && self.themes.iter().zip(&other.themes).all(|(a, b)| Arc::ptr_eq(a, b))
    }
}

impl fmt::Debug for Pages {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pages")
            .field("roles", &self.roles())
            .field("layering", &self.layering)
            .finish()
    }
}

impl Pages {
    /// FTS's pages: the default look's, and every pack's base.
    #[must_use]
    pub fn fts() -> Pages {
        FTS.clone()
    }

    /// The pages of a pack's files (`(label, markup)`, its layers in
    /// order) over FTS's, in `mode`.
    ///
    /// # Errors
    /// The pack's own files don't compile.
    pub fn compile(files: &[(&str, &str)], mode: Option<&str>) -> Result<Pages, String> {
        let (themes, layering) = Self::themes(files, mode, &SCHEMA, || FTS.themes[0].clone())?;
        let owned = files.iter().map(|(label, markup)| ((*label).to_owned(), (*markup).to_owned()));
        let from = Arc::new(Source {
            files: owned.collect(),
            mode: mode.map(str::to_owned),
            ..Source::default()
        });
        Ok(Pages { themes, from, layering })
    }

    /// These pages with only `what` live ([`spec::Moving`]): for a view whose
    /// still parts are kept by all their other fields ([`Values::still_key`]),
    /// so that a moving meter paints the meter and not the buttons beside it.
    /// Compiled the first time they are asked for; these pages themselves
    /// should that fail.
    #[must_use]
    pub fn moving(&self, what: Moving) -> Pages {
        let once = match what {
            Moving::Meters => &self.from.metered,
            Moving::Ridden => &self.from.ridden,
        };
        let themes = once.get_or_init(|| {
            let files: Vec<(&str, &str)> = self
                .from
                .files
                .iter()
                .map(|(label, markup)| (label.as_str(), markup.as_str()))
                .collect();
            let below = || Pages::fts().moving(what).themes[0].clone();
            Self::themes(&files, self.from.mode.as_deref(), &what.schema(), below)
                .map_or_else(|_| self.themes.clone(), |(themes, _)| themes)
        });
        Pages {
            themes: themes.clone(),
            ..self.clone()
        }
    }

    /// The themes of a pack's files over FTS's, compiled for `schema`, and why
    /// they didn't layer when they didn't: then `below` is FTS's own.
    fn themes(
        files: &[(&str, &str)],
        mode: Option<&str>,
        schema: &Schema,
        below: impl FnOnce() -> Arc<Theme>,
    ) -> Result<(Vec<Arc<Theme>>, Option<String>), String> {
        let mut layered: Vec<(&str, &str)> = fts_theme::FILES.to_vec();
        layered.extend_from_slice(files);
        let joined = |errors: Vec<frame::theme::runtime::Diagnostic>| errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ");
        match Theme::from_sources(&layered, schema.clone(), mode) {
            Ok(theme) => Ok((vec![Arc::new(theme)], None)),
            Err(over) if !files.is_empty() => {
                // The pack's pages alone, then FTS's for what it lacks.
                let own = Theme::from_sources(files, schema.clone(), mode).map_err(joined)?;
                Ok((vec![Arc::new(own), below()], Some(joined(over))))
            }
            Err(errors) => Err(joined(errors)),
        }
    }

    /// Every page it draws, by name.
    #[must_use]
    pub fn roles(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .themes
            .iter()
            .flat_map(|t| t.roles().map(str::to_owned).collect::<Vec<_>>())
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Whether it draws page `role`.
    #[must_use]
    pub fn has(&self, role: &str) -> bool {
        self.themes.iter().any(|t| t.has_role(role))
    }

    /// The compiled theme that draws `role`.
    #[must_use]
    pub fn theme_of(&self, role: &str) -> Option<&Theme> {
        self.themes.iter().find(|t| t.has_role(role)).map(AsRef::as_ref)
    }

    /// Paint page `role` at `size` with `values` into `canvas` under `at`
    /// (canvas ← instance space), `slots` filling its slots. `ink` is a
    /// slot's colour when it names none. False: no such page.
    #[expect(
        clippy::too_many_arguments,
        reason = "a page is painted from its parts by position; a struct would only rename them"
    )]
    pub fn paint<C: Canvas>(
        &self,
        role: &str,
        size: (f64, f64),
        values: &Values,
        canvas: &mut C,
        at: Affine,
        ink: peniko::Color,
        slots: &mut SlotPaint<'_>,
    ) -> bool {
        let Some(theme) = self.theme_of(role) else { return false };
        theme.record_slots(role, size, values, canvas, at, &mut |canvas, slot| {
            let ink = slot.color("ink").map_or(ink, |c| {
                let [r, g, b, a] = c.to_rgba8();
                peniko::Color::from_rgba8(r, g, b, a)
            });
            slots(
                canvas,
                &SlotAt {
                    name: &slot.name,
                    rect: slot.rect,
                    at,
                    ink,
                },
            );
        });
        theme.live(role, size, values, canvas, at);
        true
    }

    /// Page `role`'s parts that read no live field, recorded once
    /// ([`Pages::paint`]'s first half): what a host keeps by
    /// [`Values::static_key`] and paints [`Pages::live`] over each frame.
    /// False: no such page.
    #[allow(clippy::too_many_arguments)]
    pub fn record<C: Canvas>(
        &self,
        role: &str,
        size: (f64, f64),
        values: &Values,
        canvas: &mut C,
        at: Affine,
        ink: peniko::Color,
        slots: &mut SlotPaint<'_>,
    ) -> bool {
        let Some(theme) = self.theme_of(role) else { return false };
        theme.record_slots(role, size, values, canvas, at, &mut |canvas, slot| {
            let ink = slot.color("ink").map_or(ink, |c| {
                let [r, g, b, a] = c.to_rgba8();
                peniko::Color::from_rgba8(r, g, b, a)
            });
            slots(
                canvas,
                &SlotAt {
                    name: &slot.name,
                    rect: slot.rect,
                    at,
                    ink,
                },
            );
        });
        true
    }

    /// Page `role`'s parts that read live fields (a meter, a fader),
    /// painted with `values` over its recording ([`Pages::paint`]'s second
    /// half). False: no such page.
    pub fn live<C: Canvas>(&self, role: &str, size: (f64, f64), values: &Values, canvas: &mut C, at: Affine) -> bool {
        let Some(theme) = self.theme_of(role) else { return false };
        theme.live(role, size, values, canvas, at);
        true
    }

    /// Where page `role`'s hit areas (topmost first) and slots (in paint
    /// order) are at `size` with `values`, by name without `@` or `%`, and
    /// each slot's ink.
    #[must_use]
    pub fn places(&self, role: &str, size: (f64, f64), values: &Values) -> Places {
        let Some(theme) = self.theme_of(role) else {
            return Places::default();
        };
        let targets = theme
            .targets(role, size, values)
            .into_iter()
            .filter_map(|name| {
                let at = theme.target_rect(role, size, values, &name)?;
                Some((name.trim_start_matches('@').to_owned(), at))
            })
            .collect();
        let slots = theme
            .slot_list(role, size, values)
            .into_iter()
            .map(|slot| (slot.name.trim_start_matches('%').to_owned(), slot.rect, slot.color("ink")))
            .collect();
        Places { targets, slots }
    }

    /// Page `role` at `size` with `values` as SVG, with its hit areas and
    /// its slots: for what reads markup (SSR tests, a picture). `key` starts
    /// every id the picture defines. `None`: no such page.
    pub fn draw(&self, role: &str, size: (f64, f64), values: &Values, key: &str, ink: Color, slots: &mut SlotPaint<'_>) -> Option<Drawn> {
        let mut canvas = svg::Svg::new(key, size);
        let mut inks = Vec::new();
        if !self.paint(
            role,
            size,
            values,
            &mut canvas,
            Affine::IDENTITY,
            paint_of(ink),
            &mut |canvas, slot| {
                inks.push((slot.name.to_owned(), svg::css(slot.ink)));
                slots(canvas, slot);
            },
        ) {
            return None;
        }
        let places = self.places(role, size, values);
        let svg = canvas.finish(size.0, size.1);
        Some(Drawn {
            svg,
            targets: places.targets,
            slots: places.slots.into_iter().map(|(name, at, _)| (name, at)).collect(),
            inks,
        })
    }

    /// The hit area under `point` (instance space), by name without its `@`.
    #[must_use]
    pub fn hit(&self, role: &str, size: (f64, f64), values: &Values, point: kurbo::Point) -> Option<String> {
        self.theme_of(role)?
            .hit(role, size, values, point)
            .map(|name| name.trim_start_matches('@').to_owned())
    }
}

/// Where a page instance's hit areas and slots are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Places {
    /// Each hit area shown, topmost first: its name (no `@`) and box.
    pub targets: Vec<(String, Rect)>,
    /// Each slot shown, in paint order: its name (no `%`), box and ink.
    pub slots: Vec<(String, Rect, Option<Rgba>)>,
}

impl Places {
    /// Hit area `name`'s box, when it's shown.
    #[must_use]
    pub fn target(&self, name: &str) -> Option<Rect> {
        self.targets.iter().find(|(n, _)| n == name).map(|(_, at)| *at)
    }

    /// The hit area under `point`, topmost first.
    #[must_use]
    pub fn hit(&self, point: Point) -> Option<&str> {
        self.targets
            .iter()
            .find(|(_, at)| at.contains(point))
            .map(|(name, _)| name.as_str())
    }
}

/// One page instance, drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    /// The picture: one `<svg>` the instance's size.
    pub svg: String,
    /// Each hit area shown, topmost first: its name (no `@`) and box.
    pub targets: Vec<(String, Rect)>,
    /// Each slot shown, in paint order: its name (no `%`) and box.
    pub slots: Vec<(String, Rect)>,
    /// Each slot's ink (CSS colour), by name: for content the view draws
    /// over the picture on its own clock (a meter).
    pub inks: Vec<(String, String)>,
}

impl Drawn {
    /// Slot `name`'s box and ink, when it's shown.
    #[must_use]
    pub fn slot(&self, name: &str) -> Option<(Rect, &str)> {
        let at = self.slots.iter().find(|(n, _)| n == name).map(|(_, at)| *at)?;
        let ink = self
            .inks
            .iter()
            .find(|(n, _)| n == name)
            .map_or("currentColor", |(_, ink)| ink.as_str());
        Some((at, ink))
    }

    /// Hit area `name`'s box, when it's shown.
    #[must_use]
    pub fn target(&self, name: &str) -> Option<Rect> {
        self.targets.iter().find(|(n, _)| n == name).map(|(_, at)| *at)
    }
}

/// One instance's fields, in the spec's slot order: what its page binds.
/// Shared until written: a copy (an item drawn again unchanged) costs a
/// count, not every field again.
#[derive(Clone, Debug)]
pub struct Values(std::sync::Arc<Vec<Value>>);

/// Two copies sharing their fields are equal without looking at them.
impl PartialEq for Values {
    fn eq(&self, other: &Values) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl Default for Values {
    fn default() -> Self {
        Self::new()
    }
}

impl Fields for Values {
    fn field(&self, slot: u32) -> Value {
        self.0.field(slot)
    }
}

impl Values {
    /// Every field missing.
    #[must_use]
    pub fn new() -> Self {
        // Every field missing, shared: the first field set makes it its own.
        // layout:allow(static) an immutable empty value shared by every new `Values`; never written, so nothing to hand in
        static NONE: std::sync::LazyLock<std::sync::Arc<Vec<Value>>> =
            std::sync::LazyLock::new(|| std::sync::Arc::new(vec![Value::Missing; SCHEMA.names().count()]));
        Values(NONE.clone())
    }

    /// Field `name` set to `value`.
    ///
    /// # Panics
    /// `name` is not a field of the spec: a view hands only the spec's
    /// fields, and its test lists them against it.
    #[must_use]
    pub fn set(mut self, name: &str, value: Value) -> Self {
        let slot = SCHEMA
            .slot(name)
            .and_then(|s| usize::try_from(s).ok())
            .unwrap_or_else(|| panic!("`{name}` is a field of the spec"));
        if let Some(at) = std::sync::Arc::make_mut(&mut self.0).get_mut(slot) {
            *at = value;
        }
        self
    }

    /// The fields set, as text that differs when any of them does: what a
    /// view caches a drawn instance by.
    #[must_use]
    pub fn key(&self) -> String {
        self.key_where(|_| true)
    }

    /// [`Values::key`] without the live fields (a meter, a fader: painted
    /// over a page's recording each frame, [`Pages::live`]): what a
    /// recording of the page's other parts ([`Pages::record`]) is kept by,
    /// so a meter moving never records it again.
    #[must_use]
    pub fn static_key(&self) -> String {
        self.key_where(|slot| {
            crate::spec::FIELDS
                .get(slot)
                .is_none_or(|field| field.class != crate::spec::Class::Live)
        })
    }

    /// [`Values::key`] without the meters: what a recording of a page's still
    /// parts is kept by where only the meters are live ([`Pages::moving`]).
    #[must_use]
    pub fn still_key(&self) -> String {
        self.key_where(|slot| crate::spec::FIELDS.get(slot).is_none_or(|field| !Moving::Meters.has(field.name)))
    }

    fn key_where(&self, keep: impl Fn(usize) -> bool) -> String {
        use std::fmt::Write as _;
        let mut out = String::with_capacity(64);
        for (slot, value) in self.0.iter().enumerate().filter(|(slot, _)| keep(*slot)) {
            let _ = match value {
                Value::Missing => continue,
                Value::Num(n) => write!(out, "{slot}={:x};", n.to_bits()),
                Value::Bool(b) => write!(out, "{slot}={};", u8::from(*b)),
                Value::Color(c) => write!(out, "{slot}=#{:?};", c.to_rgba8()),
                Value::Text(t) => write!(out, "{slot}=\"{}\";", t.replace('"', "\\\"")),
            };
        }
        out
    }

    /// The fields set, by name: what a view's test holds to the spec's
    /// list for its page.
    #[must_use]
    pub fn named(&self) -> Vec<&str> {
        SCHEMA
            .names()
            .zip(self.0.iter())
            .filter(|(_, v)| !v.is_missing())
            .map(|(name, _)| name)
            .collect()
    }

    #[must_use]
    pub fn num(self, name: &str, value: f64) -> Self {
        self.set(name, Value::Num(value))
    }

    #[must_use]
    pub fn flag(self, name: &str, value: bool) -> Self {
        self.set(name, Value::Bool(value))
    }

    /// Whether flag `name` is set and true (false for a field that isn't
    /// set, isn't a flag or isn't the spec's): what a canvas reads back of
    /// an item's state (`item.selected`).
    #[must_use]
    pub fn flag_of(&self, name: &str) -> bool {
        SCHEMA
            .slot(name)
            .and_then(|s| usize::try_from(s).ok())
            .and_then(|slot| self.0.get(slot))
            .is_some_and(|value| matches!(value, Value::Bool(true)))
    }

    /// Number `name`, when it's set to one: what a canvas reads back of a
    /// mark's size (`tag.width`).
    #[must_use]
    pub fn num_of(&self, name: &str) -> Option<f64> {
        SCHEMA
            .slot(name)
            .and_then(|s| usize::try_from(s).ok())
            .and_then(|slot| self.0.get(slot))
            .and_then(|value| match value {
                Value::Num(n) => Some(*n),
                _ => None,
            })
    }

    /// Text `name`, when it's set to some: what an accessibility tree reads
    /// back of a row's track name (`track.name`).
    #[must_use]
    pub fn text_of(&self, name: &str) -> Option<&str> {
        SCHEMA
            .slot(name)
            .and_then(|s| usize::try_from(s).ok())
            .and_then(|slot| self.0.get(slot))
            .and_then(|value| match value {
                Value::Text(text) => Some(&**text),
                _ => None,
            })
    }

    /// Colour `name`, when it's set to one: what a canvas reads back to stand
    /// in for an item it hasn't drawn yet (`item.color`).
    #[must_use]
    pub fn color_of(&self, name: &str) -> Option<Color> {
        SCHEMA
            .slot(name)
            .and_then(|s| usize::try_from(s).ok())
            .and_then(|slot| self.0.get(slot))
            .and_then(|value| match value {
                Value::Color(c) => {
                    let [r, g, b, a] = c.to_rgba8();
                    Some(Color::rgba(r, g, b, a))
                }
                _ => None,
            })
    }

    #[must_use]
    pub fn text(self, name: &str, value: &str) -> Self {
        self.set(name, Value::text(value))
    }

    #[must_use]
    pub fn color(self, name: &str, value: Color) -> Self {
        self.set(name, Value::Color(Rgba::from_rgba8(value.r, value.g, value.b, value.a)))
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_colour_reads_back_as_set() {
        let own = crate::look::Color::rgba(12, 200, 90, 255);
        let item = Values::new().color("item.color", own).flag("item.selected", true);
        assert_eq!(item.color_of("item.color"), Some(own));
        assert_eq!(item.color_of("item.selected"), None);
        assert_eq!(Values::new().color_of("item.color"), None);
    }

    #[test]
    fn a_flag_reads_back_as_set() {
        let item = Values::new().flag("item.selected", true).text("item.name", "Kick");
        assert!(item.flag_of("item.selected"));
        assert!(!Values::new().flag("item.selected", false).flag_of("item.selected"));
        assert!(!item.flag_of("item.muted"), "not set");
        assert!(!item.flag_of("item.name"), "not a flag");
        assert!(!item.flag_of("no.such.field"));
        assert_eq!(item.text_of("item.name"), Some("Kick"));
        assert_eq!(item.text_of("item.selected"), None, "not text");
        assert_eq!(item.text_of("no.such.field"), None);
    }

    #[test]
    fn a_static_key_leaves_out_the_live_fields() {
        let at = |meter: f64, name: &str| {
            Values::new()
                .text("track.name", name)
                .num("meter.left", meter)
                .num("track.fader", meter)
        };
        assert_eq!(
            at(0.1, "Kick").static_key(),
            at(0.9, "Kick").static_key(),
            "a meter or a fader moving keeps the recording"
        );
        assert_ne!(
            at(0.1, "Kick").static_key(),
            at(0.1, "Snare").static_key(),
            "a static field changing doesn't"
        );
        assert_ne!(at(0.1, "Kick").key(), at(0.9, "Kick").key(), "the whole key still sees them");
    }

    use super::*;

    #[test]
    fn a_muted_item_and_someone_idle_are_drawn_faded() {
        let pages = Pages::fts();
        let draw = |role: &str, values: &Values| {
            pages
                .draw(role, (100.0, 60.0), values, "probe", Color::rgb(255, 255, 255), &mut |_, _| {})
                .expect("drawn")
                .svg
        };
        let muted = draw("item.audio", &Values::new().flag("item.muted", true));
        assert!(muted.contains("opacity=\"0.45\""), "{muted}");
        let idle = draw(
            "selection.time",
            &Values::new()
                .flag("person.active", false)
                .color("person.color", Color::rgb(82, 177, 224)),
        );
        assert!(idle.contains("opacity=\"0.45\""), "{idle}");
    }

    /// The base layer draws every page of the spec and places every hit
    /// area each lists, so a pack that lacks a page is never drawn by code.
    #[test]
    fn fts_draws_every_page_of_the_spec_with_its_hit_areas() {
        let pages = Pages::fts();
        let theme = pages.theme_of("tcp.row").expect("FTS draws the track panel");
        let report = crate::check::check_compiled(theme);
        assert_eq!(report.missing_pages, Vec::<String>::new(), "pages the base pack lacks");
        assert_eq!(report.missing_targets, Vec::<String>::new(), "hit areas the base pack leaves out");
        assert!(report.is_clean(), "{report:?}");
    }

    #[test]
    fn a_pack_that_lacks_a_page_draws_ftss() {
        let pack = r##"<Document><Page name="zz.test"><Frame name="Row" w=10 h=10><Rectangle name="Ground" w=10 h=10 fill="#ff00ff" /></Frame></Page></Document>"##;
        let pages = Pages::compile(&[("mine.frame", pack)], None).expect("compiles over FTS");
        assert!(pages.has("tcp.row"), "FTS's track panel row");
        let drawn = pages
            .draw("zz.test", (10.0, 10.0), &Values::new(), "k", Color::rgb(0, 0, 0), &mut |_, _| {})
            .expect("its own page");
        assert!(drawn.svg.contains("rgb(255,0,255)"), "{}", drawn.svg);
    }

    #[test]
    fn finger_and_mouse_views_draw_the_same_installed_pages() {
        let files: Vec<_> = fts_theme::FILES
            .iter()
            .map(|&(file, source)| {
                let band = r#"bind:fill="(track.has_color ? track.band : #d9dce3)""#;
                let own = if file.ends_with("tcp.frame") {
                    r##"fill="#f012a8""##
                } else {
                    r##"fill="#db7312""##
                };
                let changed = source.replace(band, own).replace(
                    r#"bind:fill="alpha(item.color, item.folder ? 0.17 : (item.in_lane ? 0.38 : 0.42))""#,
                    r##"fill="#1bdacf""##,
                );
                (file, changed)
            })
            .collect();
        let files: Vec<_> = files.iter().map(|(file, source)| (*file, source.as_str())).collect();
        let look = crate::Look::from_sources(&fts_theme::MANIFEST.replace("name fts", "name custom"), &files, None, None).unwrap();
        for (page, desktop, phone, colour) in [
            ("tcp.row", (343., 70.), (402., 72.), "rgb(240,18,168)"),
            ("item.audio", (180., 70.), (90., 72.), "rgb(27,218,207)"),
            ("mcp.strip", (86., 800.), (67., 656.), "rgb(219,115,18)"),
            ("lane.track", (1000., 70.), (402., 72.), "rect"),
            ("ruler", (1000., 20.), (402., 20.), "rect"),
        ] {
            for (fingers, size) in [(false, desktop), (true, phone)] {
                let fields = Values::new().flag("ui.fingers", fingers).flag("ui.mixing", fingers);
                let picture = look
                    .pages
                    .draw(page, size, &fields, "test", Color::rgb(255, 255, 255), &mut |_, _| {})
                    .unwrap();
                assert!(picture.svg.contains(colour), "{page} at {size:?}: expected {colour}");
            }
        }
    }

    #[test]
    fn a_page_says_where_its_hit_areas_and_slots_are() {
        let pack = r##"<Document><Page name="zz.test"><Frame name="Row" w=40 h=10 bind:w="w"><Frame name="%peaks" x=2 y=2 w=6 h=6 /><Frame name="@mute" x=30 y=0 w=10 h=10 bind:x="w - 10" /></Frame></Page></Document>"##;
        let pages = Pages::compile(&[("mine.frame", pack)], None).expect("compiles");
        let mut asked = Vec::new();
        let drawn = pages
            .draw(
                "zz.test",
                (80.0, 10.0),
                &Values::new(),
                "k",
                Color::rgb(1, 2, 3),
                &mut |canvas, slot| {
                    asked.push((slot.name.to_owned(), slot.rect));
                    canvas.fill(
                        slot.at,
                        peniko::Fill::NonZero,
                        &peniko::Brush::Solid(slot.ink),
                        None,
                        &kurbo::Shape::to_path(&slot.rect, 0.1),
                    );
                },
            )
            .expect("drawn");
        assert_eq!(
            drawn.target("mute"),
            Some(Rect::new(70.0, 0.0, 80.0, 10.0)),
            "laid out at the size asked"
        );
        assert_eq!(asked, [("peaks".to_owned(), Rect::new(2.0, 2.0, 8.0, 8.0))]);
        assert!(
            drawn.svg.contains("fill=\"rgb(1,2,3)\""),
            "no ink of its own: the default ink: {}",
            drawn.svg
        );
        assert_eq!(
            pages
                .hit("zz.test", (80.0, 10.0), &Values::new(), kurbo::Point::new(75.0, 5.0))
                .as_deref(),
            Some("mute")
        );
    }

    #[test]
    fn values_that_differ_have_different_keys() {
        let a = Values::new().text("item.name", "Kick").flag("item.selected", false);
        assert_eq!(a.key(), a.clone().key());
        assert_ne!(a.key(), a.clone().flag("item.selected", true).key());
        assert_ne!(
            a.key(),
            Values::new().text("item.name", "Kick\";").flag("item.selected", false).key()
        );
    }

    #[test]
    #[should_panic(expected = "is a field of the spec")]
    fn a_field_the_spec_lacks_is_a_bug() {
        let _ = Values::new().num("no.such.field", 1.0);
    }

    /// What every host says of its window and its track: a mouse's, nothing
    /// hidden, and a plain track with nothing on.
    fn on_a_desktop() -> Values {
        let window = ["ui.fingers", "ui.mixing", "ui.compact", "ui.automation", "ui.rack", "row.renaming"];
        let track = [
            "track.folder",
            "track.collapsed",
            "track.selected",
            "track.mute",
            "track.solo",
            "track.armed",
            "track.hits",
            "track.takes",
            "track.volume_locked",
            "track.vca_control",
            "track.vca_muted",
            "track.has_edge",
        ];
        let off = window
            .into_iter()
            .chain(track)
            .fold(Values::new(), |all, name| all.flag(name, false));
        let none = ["track.depth", "track.lanes", "track.fx", "track.sends", "track.receives"];
        let off = none.into_iter().fold(off, |all, name| all.num(name, 0.));
        off.flag("ui.recording", true).flag("track.has_color", true)
    }

    /// `over` as it looks on `ground`, `part` of it (0 to 1).
    fn laid(over: Color, part: f64, ground: Color) -> Color {
        let mix = |over: u8, ground: u8| (f64::from(over) * part + f64::from(ground) * (1.0 - part)).round() as u8;
        Color::rgb(mix(over.r, ground.r), mix(over.g, ground.g), mix(over.b, ground.b))
    }

    /// The ink `says` is written in.
    fn ink_of(svg: &str, says: &str) -> Color {
        let (before, _) = svg
            .split_once(&format!(">{says}</text>"))
            .unwrap_or_else(|| panic!("{says} in {svg}"));
        let (_, text) = before.rsplit_once("<text").expect("its text element");
        let fill = text.split_once("fill=\"rgb").and_then(|(_, fill)| fill.split_once(')'));
        let (fill, _) = fill.unwrap_or_else(|| panic!("its fill in {text}"));
        let parts: Vec<f64> = fill
            .trim_start_matches(['a', '('])
            .split(',')
            .map(|part| part.trim().parse().expect("a number"))
            .collect();
        let alpha = parts.get(3).map_or(255, |alpha| (alpha * 255.).round() as u8);
        Color {
            a: alpha,
            ..Color::rgb(parts[0] as u8, parts[1] as u8, parts[2] as u8)
        }
    }

    #[test]
    fn folder_tools_read_on_pale_yellow_and_red_rows_and_have_room_to_press() {
        let pages = Pages::fts();
        for tint in [Color::rgb(169, 172, 174), Color::rgb(166, 134, 24), Color::rgb(157, 54, 66)] {
            let fields = on_a_desktop()
                .color("track.tint", tint)
                .flag("track.folder", true)
                .flag("track.hits", true)
                .flag("track.takes", true)
                .flag("track.collapsed", true)
                // (In hand: on a track that isn't, they're quieter.)
                .flag("track.selected", true)
                .num("row.lead", 80.)
                .num("row.less", 0.);
            let size = (343., 58.);
            let places = pages.places("tcp.row", size, &fields);
            let svg = pages
                .draw("tcp.row", size, &fields, "row", Color::rgb(255, 255, 255), &mut |_, _| {})
                .unwrap()
                .svg;
            for (id, label) in [("hits", "Hits"), ("best-comp", "Best comp"), ("lanes", "Lanes")] {
                let rect = places.target(id).unwrap();
                if id == "hits" {
                    assert_eq!(rect.x0, 78.);
                    assert_eq!(places.target("best-comp").unwrap().x0 - rect.x1, 4.);
                }
                let switches = places.target("mute").unwrap();
                assert!(rect.height() >= 20. && rect.y0 >= switches.y1 && rect.y1 <= size.1, "{id} {rect:?}");
                let (before, _) = svg.split_once(&format!(">{label}</text>")).unwrap();
                assert!(before.rsplit_once("<text").unwrap().1.contains("rgb(244,244,245)"));
            }
        }
    }

    /// "Hits" is a kit's folder's, and "Best comp" a row's with takes to
    /// choose from: a folder of neither has the line to itself.
    #[test]
    fn a_folders_tools_are_there_where_theyre_of_use() {
        let pages = Pages::fts();
        let shown = |hits: bool, takes: bool, armed: bool| {
            let fields = on_a_desktop()
                .flag("track.folder", !armed)
                .flag("track.hits", hits)
                .flag("track.takes", takes);
            let places = pages.places(
                "tcp.row",
                (343., 70.),
                &fields.flag("track.armed", armed).num("row.lead", 80.).num("row.less", 0.),
            );
            ["hits", "best-comp"].map(|tool| places.target(tool).map(|place| place.x0))
        };
        assert_eq!(shown(false, false, false), [None, None]);
        assert_eq!(shown(true, true, false), [Some(78.), Some(116.)]);
        assert_eq!(shown(false, true, false), [None, Some(78.)], "in the first one's place");
        assert_eq!(shown(false, true, true), [None, None], "an armed track's input is there");
    }

    /// The name and its fader have the row's left, the switches the line
    /// beside them, whatever the row's height.
    #[test]
    fn track_switches_share_a_line_beside_the_name_and_leave_the_last_line() {
        let pages = Pages::fts();
        let fields = on_a_desktop().num("row.lead", 56.).num("row.less", 0.);
        for height in [26., 36., 58., 70.] {
            let places = pages.places("tcp.row", (343., height), &fields);
            let target = |name| places.target(name).unwrap_or_else(|| panic!("{name} at {height}"));
            let [arm, mute, solo] = ["arm", "mute", "solo"].map(target);
            let name = target("name");
            assert!(arm.x1 <= mute.x0 && mute.x1 <= solo.x0 && solo.x1 <= 343.);
            for rect in [arm, mute, solo] {
                assert!(rect.width() >= 20. && rect.height() >= 20., "{height}: {rect:?}");
                assert_eq!(rect.center().y, arm.center().y, "{height}: one line");
                assert!(rect.x0 >= name.x1, "{height}: {rect:?} beside {name:?}");
                assert!(rect.y0 >= 0. && rect.y1 <= height.min(38.), "{height}: {rect:?}");
            }
        }
    }

    #[test]
    fn armed_inputs_clear_the_nested_icon_and_leave_room_for_automation() {
        let pages = Pages::fts();
        for automation in [false, true] {
            let fields = on_a_desktop()
                .flag("ui.automation", automation)
                .flag("track.armed", true)
                .num("row.lead", 80.)
                .num("row.less", 0.);
            let places = pages.places("tcp.row", (343., 70.), &fields);
            let monitor = places.target("monitor").unwrap();
            let input = places.target("input").unwrap();
            assert_eq!(monitor.x0, 78.);
            assert!(monitor.x1 < input.x0);
            for rect in [monitor, input] {
                assert!(rect.height() >= 20. && rect.y0 >= places.target("mute").unwrap().y1);
            }
            assert_eq!(input.x1, if automation { 246. } else { 286. });
        }
    }

    #[test]
    fn short_strips_use_the_hidden_inputs_space_for_fader_travel() {
        let pages = Pages::fts();
        let values = on_a_desktop().flag("track.armed", true).num("track.number", 1.);
        for h in [260., 300., 339., 340., 500.] {
            let places = pages.places("mcp.strip", (86., h), &values);
            let fader = places.target("fader").unwrap();
            let arm = places.target("arm").unwrap();
            let input = places.target("input");
            assert_eq!(input.is_some(), h >= 340., "{h}: {input:?}");
            let next = input.unwrap_or(arm);
            assert!((0.0..=7.).contains(&(next.y0 - fader.y1)), "{h} {fader:?} {next:?}");
            if h == 300. {
                assert!(fader.height() >= 110.);
            }
        }
    }

    /// The number is white at the strip's foot, where the track's colour is
    /// a light on the dark strip: read there on the palest colour too.
    #[test]
    fn mixer_numbers_read_on_light_and_dark_track_bands() {
        let pages = Pages::fts();
        for band in [Color::rgb(244, 211, 60), Color::rgb(241, 245, 249), Color::rgb(45, 53, 86)] {
            let values = on_a_desktop().num("track.number", 121.).color("track.band", band);
            let svg = pages
                .draw(
                    "mcp.strip",
                    (86., 300.),
                    &values,
                    "strip",
                    Color::rgb(255, 255, 255),
                    &mut |_, _| {},
                )
                .unwrap()
                .svg;
            let ink = ink_of(&svg, "121");
            assert_eq!((ink.r, ink.g, ink.b), (255, 255, 255));
            let strip = laid(band, 0.30, Color::rgb(18, 18, 21));
            // The foot's light over it, darkest where the number is: half of it at most.
            let ground = laid(band, 0.29 / 2., strip);
            assert!(ink.contrast(ground) >= 3., "{band:?}: {}", ink.contrast(ground));
        }
    }

    /// A track's name is near-white on its row, whose colour is mixed into
    /// the dark so far that the palest one never hides it.
    #[test]
    fn a_tracks_name_reads_on_any_row_colour() {
        let pages = Pages::fts();
        for band in [
            Color::rgb(0xf1, 0xf5, 0xf9),
            Color::rgb(0x94, 0xa3, 0xb8),
            Color::rgb(0x11, 0x11, 0x14),
        ] {
            let values = on_a_desktop()
                .color("track.band", band)
                .text("row.name", "GUIDE")
                .flag("track.selected", false);
            let svg = pages
                .draw("tcp.row", (343.0, 70.0), &values, "k", Color::rgb(255, 255, 255), &mut |_, _| {})
                .expect("FTS draws a row")
                .svg;
            let ground = laid(band, 0.53, Color::rgb(18, 18, 21));
            let ink = ink_of(&svg, "GUIDE");
            assert!(ink.contrast(ground) >= 3., "{band:?}: {ink:?}, {}", ink.contrast(ground));
        }
    }
}
