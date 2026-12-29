//! Waveforms kept as old Studio kept them: an item's audio folded into
//! columns at a zoom level (a power of two seconds a column), built a chunk
//! at a time and only where the view looks, as one path in the item's own
//! seconds; drawn into its page's `%peaks` slot under the zoom. A zoom
//! within a level, a scroll, or the item recorded again at another width
//! draws the same paths moved and scaled: nothing is read from the peaks
//! again. Peaks that aren't here yet draw nothing (the page's own centre
//! line is drawn as ever); their arrival is another [`Wave::key`].

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use kurbo::{Affine, BezPath, Rect, Shape as _};
use peniko::{Brush, Fill};
use theme::pages::{Canvas, SlotAt};

/// An item's audio as a waveform: how loud it gets over a stretch of the
/// item's own time.
pub trait Wave: Send + Sync {
    /// What it's drawn from, as a number: another once its peaks arrive or
    /// change, so what was kept of the old ones isn't drawn.
    fn key(&self) -> u64;

    /// How long the item is, seconds.
    fn length(&self) -> f64;

    /// The loudest it reaches (0 to 1) over each of `out.len()` columns
    /// `step` seconds wide, the first `from` seconds into the item; false
    /// while its peaks aren't here.
    fn columns(&self, from: f64, step: f64, out: &mut [f32]) -> bool;

    /// Waves drawn over one another in its slot instead, first to last,
    /// each in its own ink (none: the slot's): a folder item's drums, the
    /// kick in red over the snare in blue ([`Layered`]).
    fn layers(&self) -> Option<&[WaveLayer]> {
        None
    }

    /// Stereo folder layers share the width, left above right.
    fn stereo(&self) -> bool {
        false
    }

    /// Where its sound is pinned (stretch markers), seconds into the item,
    /// in order: a line down the waveform at each.
    fn pins(&self) -> &[f64] {
        &[]
    }
}

pub(crate) fn layer_rect(rect: Rect, stereo: bool, index: usize) -> Rect {
    if !stereo {
        return rect;
    }
    let mid = rect.y0 + rect.height() * 0.5;
    if index == 0 {
        Rect { y1: mid, ..rect }
    } else {
        Rect { y0: mid, ..rect }
    }
}

#[test]
fn stereo_sides_split_the_slot_and_kit_layers_share_it() {
    let slot = Rect::new(10., 5., 110., 46.);
    assert_eq!(layer_rect(slot, true, 0), Rect::new(10., 5., 110., 25.5));
    assert_eq!(layer_rect(slot, true, 1), Rect::new(10., 25.5, 110., 46.));
    assert_eq!(layer_rect(slot, false, 1), slot);
}

/// Closer than this to the one before, pixels, a pin isn't drawn: far out,
/// a part full of them stays a waveform.
const PIN_APART: f64 = 7.0;

/// The pins of `wave` drawn in a slot `width` wide that shows it from
/// `from` seconds at `pixels_per_second`: how far across each is.
pub(crate) fn pins_shown(wave: &dyn Wave, width: f64, (from, pixels_per_second): (f64, f64)) -> impl Iterator<Item = f64> + '_ {
    let mut last = f64::NEG_INFINITY;
    wave.pins().iter().map(move |at| (at - from) * pixels_per_second).filter(move |x| {
        let clear = x - last >= PIN_APART;
        if clear {
            last = *x;
        }
        clear && (0.0..=width).contains(x)
    })
}

/// A pin's line and its foot, `x` across `slot`, a pixel `px` wide.
pub(crate) fn pin_at(slot: Rect, x: f64, px: f64) -> [Rect; 2] {
    let x = slot.x0 + x;
    [
        Rect::new(x - 0.5 * px, slot.y0, x + 0.5 * px, slot.y1),
        Rect::new(x - 2.5 * px, (slot.y1 - 4.0 * px).max(slot.y0), x + 2.5 * px, slot.y1),
    ]
}

/// A pin's ink over a waveform in `ink`.
pub(crate) fn pin_ink(ink: peniko::Color) -> peniko::Color {
    let [r, g, b, a] = ink.components;
    let lift = |c: f32| c + (1.0 - c) * 0.65;
    peniko::Color::new([lift(r), lift(g), lift(b), a * 0.85])
}

/// A wave drawn over others in its ink (none: the slot's) ([`Wave::layers`]).
pub type WaveLayer = (Arc<dyn Wave>, Option<peniko::Color>);

/// Waves drawn over one another, each in its ink ([`Wave::layers`]); as a
/// wave of its own, the loudest of them (where layers aren't drawn).
pub struct Layered {
    stereo: bool,
    layers: Vec<WaveLayer>,
    length: f64,
    key: u64,
}

impl Layered {
    #[must_use]
    pub fn sides(left: Arc<dyn Wave>, right: Arc<dyn Wave>, length: f64) -> Self {
        let mut wave = Self::new(vec![(left, None), (right, None)], length);
        wave.stereo = true;
        wave.key = !wave.key;
        wave
    }

    /// `layers`, first drawn first (under the rest), over `length` seconds.
    #[must_use]
    pub fn new(layers: Vec<WaveLayer>, length: f64) -> Layered {
        let key = {
            use std::hash::{Hash as _, Hasher as _};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            for (wave, ink) in &layers {
                (wave.key(), ink.map(|ink| ink.components.map(f32::to_bits))).hash(&mut hasher);
            }
            length.to_bits().hash(&mut hasher);
            hasher.finish()
        };
        Layered {
            layers,
            length,
            key,
            stereo: false,
        }
    }
}

impl Wave for Layered {
    fn stereo(&self) -> bool {
        self.stereo
    }

    fn key(&self) -> u64 {
        self.key
    }

    fn length(&self) -> f64 {
        self.length
    }

    fn columns(&self, from: f64, step: f64, out: &mut [f32]) -> bool {
        out.fill(0.0);
        let mut own = vec![0.0f32; out.len()];
        let mut any = false;
        for (wave, _) in &self.layers {
            if wave.columns(from, step, &mut own) {
                any = true;
                for (slot, amp) in out.iter_mut().zip(&own) {
                    *slot = slot.max(*amp);
                }
            }
        }
        any
    }

    fn layers(&self) -> Option<&[WaveLayer]> {
        Some(&self.layers)
    }
}

/// Several items' waveforms as one: a run of them ([`crate::Lanes::join_runs`]),
/// each where it starts in the run; where two overlap (a cross-fade), the
/// louder.
pub struct Joined {
    members: Vec<(f64, Arc<dyn Wave>)>,
    length: f64,
    key: u64,
}

impl Joined {
    /// `members` (where each starts in the run, seconds, in order) over `length` seconds.
    #[must_use]
    pub fn new(members: Vec<(f64, Arc<dyn Wave>)>, length: f64) -> Joined {
        let key = {
            use std::hash::{Hash as _, Hasher as _};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            for (at, wave) in &members {
                (at.to_bits(), wave.key()).hash(&mut hasher);
            }
            hasher.finish()
        };
        Joined { members, length, key }
    }
}

impl Wave for Joined {
    fn key(&self) -> u64 {
        self.key
    }

    fn length(&self) -> f64 {
        self.length
    }

    fn columns(&self, from: f64, step: f64, out: &mut [f32]) -> bool {
        out.fill(0.0);
        let to = from + step * out.len() as f64;
        // The first that may reach `from`: members are in order of start.
        let first = self
            .members
            .partition_point(|(at, wave)| at + wave.length() < from - step)
            .saturating_sub(1);
        let mut own = Vec::new();
        let mut any = false;
        for (at, wave) in &self.members[first..] {
            if *at >= to {
                break;
            }
            let end = at + wave.length();
            if end <= from {
                continue;
            }
            // The columns it covers, and its own seconds at the first.
            let a = (((at - from) / step).ceil().max(0.0)) as usize;
            let b = ((((end - from) / step).ceil()) as usize).min(out.len());
            if b <= a {
                continue;
            }
            own.clear();
            own.resize(b - a, 0.0);
            if wave.columns(from + a as f64 * step - at, step, &mut own) {
                any = true;
                for (slot, amp) in out[a..b].iter_mut().zip(&own) {
                    *slot = slot.max(*amp);
                }
            }
        }
        any
    }
}

/// Columns a chunk: a path short enough to build in a fraction of a frame,
/// long enough that a screen is a handful of them (old Studio's `CHUNK`).
const CHUNK: usize = 256;

/// The narrow style's waveform, a bar with round ends a column: how wide a
/// column is at most (twice as far zoomed out, half that), pixels, and how
/// much of it the bar takes.
pub(crate) const BAR: f64 = 4.0;
pub(crate) const BAR_WIDE: f32 = 0.62;

/// The layers `wave` is drawn as, each by itself. As bars its two sides are
/// one: there's no room for a row of bars each.
pub(crate) fn layers_drawn(wave: &dyn Wave, bars: bool) -> Option<&[WaveLayer]> {
    wave.layers().filter(|_| !(bars && wave.stereo()))
}

/// How many levels of waveforms are kept before they start again: every
/// item on several screens at a few zooms.
const KEPT: usize = 8_192;

/// The level `pixels_per_second` draws from: the coarsest whose columns are
/// no wider than a pixel, so a level is good for every zoom up to twice it.
pub(crate) fn level_for(pixels_per_second: f64) -> i32 {
    (1.0 / pixels_per_second.max(1e-9)).log2().floor() as i32
}

/// Seconds a column at `level`.
pub(crate) fn step_of(level: i32) -> f64 {
    2f64.powi(level)
}

/// Every item's waveforms kept, by what it's drawn from and its level.
#[derive(Default)]
pub struct Waves {
    kept: HashMap<(u64, i32), Vec<Option<Chunk>>>,
    /// The same as bars: a chunk's columns, their amplitudes.
    bars: HashMap<(u64, i32, usize), Option<Rc<[f32]>>>,
    /// Columns read from peaks since [`Waves::take_read`].
    read: usize,
}

/// A chunk built: its path, or none for a chunk whose peaks aren't here.
type Chunk = Option<Rc<BezPath>>;

impl Waves {
    #[must_use]
    pub fn new() -> Waves {
        Waves::default()
    }

    /// Columns read from peaks since the last call.
    pub fn take_read(&mut self) -> usize {
        std::mem::take(&mut self.read)
    }

    /// `wave` in `slot`, its page recorded from `from` seconds into the item
    /// (an item longer than the view is recorded cut to it) at
    /// `pixels_per_second`: the chunks the slot shows, as one shape each
    /// mirrored about the slot's middle, in `slot`'s ink; as `bars`, a bar
    /// with round ends a column ([`BAR`]).
    pub fn draw(&mut self, wave: &dyn Wave, canvas: &mut dyn Canvas, slot: &SlotAt<'_>, (from, pixels_per_second): (f64, f64), bars: bool) {
        // Layers, each in its ink, then the one centre line.
        if let Some(layers) = layers_drawn(wave, bars) {
            for (index, (layer, ink)) in layers.iter().enumerate() {
                let own = SlotAt {
                    rect: layer_rect(slot.rect, wave.stereo(), index),
                    ink: ink.unwrap_or(slot.ink),
                    ..*slot
                };
                if bars {
                    self.draw_bars(&**layer, canvas, &own, (from, pixels_per_second));
                } else {
                    self.draw_shape(&**layer, canvas, &own, (from, pixels_per_second));
                }
            }
            if !bars {
                self.centre_line(canvas, slot);
            }
            return;
        }
        if bars {
            self.draw_bars(wave, canvas, slot, (from, pixels_per_second));
        } else {
            self.draw_shape(wave, canvas, slot, (from, pixels_per_second));
            self.centre_line(canvas, slot);
        }
        if slot.rect.height() > 3.0 {
            let ink = Brush::Solid(pin_ink(slot.ink));
            // (The slot starts a little into the item: its edge.)
            let shown = (from + slot.rect.x0 / pixels_per_second, pixels_per_second);
            for x in pins_shown(wave, slot.rect.width(), shown) {
                for part in pin_at(slot.rect, x, 1.0) {
                    canvas.fill(slot.at, Fill::NonZero, &ink, None, &part.to_path(0.1));
                }
            }
        }
    }

    /// `wave`'s shape in `slot` ([`Waves::draw`]), no centre line.
    fn draw_shape(&mut self, wave: &dyn Wave, canvas: &mut dyn Canvas, slot: &SlotAt<'_>, (from, pixels_per_second): (f64, f64)) {
        let at = slot.rect;
        if at.height() <= 3.0 || at.width() <= 0.0 {
            return;
        }
        if self.kept.len() > KEPT {
            self.kept.clear();
        }
        let level = level_for(pixels_per_second);
        let step = step_of(level);
        // The item's seconds the slot shows.
        let (first, last) = (from + at.x0 / pixels_per_second, from + at.x1 / pixels_per_second);
        let (first, last) = (first.max(0.0), last.min(wave.length()));
        if last <= first {
            return;
        }
        let span = CHUNK as f64 * step;
        let (a, b) = ((first / span).floor() as usize, (last / span).ceil() as usize);
        let (mid, half) = (at.y0 + at.height() / 2.0, at.height() / 2.0);
        // Item seconds and amplitude to the slot: up is louder, either way.
        let place =
            slot.at * Affine::translate((-from * pixels_per_second, mid)) * Affine::scale_non_uniform(pixels_per_second, -0.96 * half);
        let chunks = self.kept.entry((wave.key(), level)).or_default();
        if chunks.len() < b {
            chunks.resize(b, None);
        }
        let brush = Brush::Solid(slot.ink);
        for (n, kept) in chunks.iter_mut().enumerate().take(b).skip(a) {
            let read = &mut self.read;
            let built = kept.get_or_insert_with(|| {
                let (built, columns) = chunk(wave, n, step);
                *read += columns;
                built
            });
            if let Some(path) = built {
                canvas.fill(place, Fill::NonZero, &brush, None, path);
            }
        }
    }

    /// `wave` as bars in `slot`: one a column, each where its time is, so a
    /// scroll moves them and changes none; a dot where it's silent.
    fn draw_bars(&mut self, wave: &dyn Wave, canvas: &mut dyn Canvas, slot: &SlotAt<'_>, (from, pixels_per_second): (f64, f64)) {
        let at = slot.rect;
        let (first, last) = (from + at.x0 / pixels_per_second, from + at.x1 / pixels_per_second);
        let (first, last) = (first.max(0.0), last.min(wave.length()));
        if at.height() <= 3.0 || last <= first {
            return;
        }
        if self.bars.len() > KEPT {
            self.bars.clear();
        }
        let level = level_for(pixels_per_second / BAR);
        let step = step_of(level);
        let (mid, full) = (at.y0 + at.height() / 2.0, 0.96 * at.height() / 2.0);
        let mut shape = BezPath::new();
        for column in (first / step).floor() as usize..(last / step).ceil() as usize {
            let n = column / CHUNK;
            let read = &mut self.read;
            let kept = self.bars.entry((wave.key(), level, n)).or_insert_with(|| {
                let (from, mut columns) = ((n * CHUNK) as f64 * step, vec![0.0f32; CHUNK]);
                *read += CHUNK;
                wave.columns(from, step, &mut columns).then(|| columns.into())
            });
            let Some(amp) = kept.as_ref().and_then(|columns| columns.get(column % CHUNK)) else {
                continue;
            };
            let x = (column as f64 * step - from) * pixels_per_second;
            shape.extend(bar((x, step * pixels_per_second), *amp, (mid, full)).path_elements(0.1));
        }
        canvas.fill(slot.at, Fill::NonZero, &Brush::Solid(slot.ink), None, &shape);
    }

    /// The centre line, at half the ink: an empty stretch still reads as
    /// audio (REAPER's way).
    fn centre_line(&self, canvas: &mut dyn Canvas, slot: &SlotAt<'_>) {
        let at = slot.rect;
        if at.height() <= 3.0 || at.width() <= 0.0 {
            return;
        }
        let (mid, half) = (at.y0 + at.height() / 2.0, at.height() / 2.0);
        let line = Rect::new(at.x0, mid - 0.015 * half, at.x1, mid + 0.015 * half);
        canvas.fill(
            slot.at,
            Fill::NonZero,
            &Brush::Solid(slot.ink.multiply_alpha(0.5)),
            None,
            &line.to_path(0.1),
        );
    }
}

/// The bar of a column `wide` at `x`, `amp` loud where full scale reaches
/// `full` from the middle, `mid`: never less than its round ends.
fn bar((x, wide): (f64, f64), amp: f32, (mid, full): (f64, f64)) -> kurbo::RoundedRect {
    let (centre, round) = (x + wide / 2.0, wide * f64::from(BAR_WIDE) / 2.0);
    let reach = (f64::from(amp.clamp(0.0, 1.0)) * full).max(round);
    Rect::new(centre - round, mid - reach, centre + round, mid + reach).to_rounded_rect(round)
}

/// Chunk `n` of `wave` at `step` seconds a column, as a closed shape in
/// the item's seconds across and amplitude down (1 at the top): with the
/// next chunk's first column, so neighbours meet. None while the peaks
/// aren't here.
fn chunk(wave: &dyn Wave, n: usize, step: f64) -> (Chunk, usize) {
    let from = n as f64 * CHUNK as f64 * step;
    let count = (((wave.length() - from) / step).ceil().max(0.0) as usize).min(CHUNK + 1);
    if count == 0 {
        return (Some(Rc::new(BezPath::new())), 0);
    }
    let mut columns = vec![0.0f32; count];
    if !wave.columns(from, step, &mut columns) {
        return (None, 0);
    }
    let x = |i: usize| (from + i as f64 * step).min(wave.length());
    let mut shape = BezPath::new();
    for (i, amp) in columns.iter().enumerate() {
        let point = (x(i), f64::from(amp.clamp(0.0, 1.0)));
        if i == 0 { shape.move_to(point) } else { shape.line_to(point) }
    }
    for (i, amp) in columns.iter().enumerate().rev() {
        shape.line_to((x(i), -f64::from(amp.clamp(0.0, 1.0))));
    }
    shape.close_path();
    (Some(Rc::new(shape)), count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_is_the_coarsest_whose_columns_fit_a_pixel() {
        assert_eq!(level_for(1.0), 0, "a second a pixel: a second a column");
        assert_eq!(level_for(100.0), -7, "1/128 s a column at 100 px a second");
        assert_eq!(level_for(150.0), -8);
        assert!(step_of(level_for(100.0)) <= 1.0 / 100.0 && step_of(level_for(100.0)) * 2.0 > 1.0 / 100.0);
    }

    #[test]
    fn a_bar_is_as_loud_as_its_column_and_a_dot_where_it_is_silent() {
        let dot = bar((20.0, 4.0), 0.0, (30.0, 25.0)).rect();
        assert!((dot.width() - dot.height()).abs() < 1e-9 && dot.width() < 4.0, "{dot:?}");
        let loud = bar((20.0, 4.0), 1.0, (30.0, 25.0)).rect();
        assert_eq!((loud.y0, loud.y1), (5.0, 55.0));
        assert!((loud.center().x - 22.0).abs() < 1e-9, "in the middle of its column");
        for zoom in [3.0, 40.0, 700.0] {
            let wide = step_of(level_for(zoom / BAR)) * zoom;
            assert!(wide <= BAR && wide * 2.0 > BAR, "at {zoom}: {wide}");
        }
    }

    #[test]
    fn as_bars_a_wave_s_two_sides_are_one() {
        struct Side;
        impl Wave for Side {
            fn key(&self) -> u64 {
                1
            }
            fn length(&self) -> f64 {
                1.0
            }
            fn columns(&self, _: f64, _: f64, _: &mut [f32]) -> bool {
                true
            }
        }
        let both = Layered::sides(Arc::new(Side), Arc::new(Side), 1.0);
        assert_eq!(layers_drawn(&both, false).map(<[_]>::len), Some(2));
        assert!(layers_drawn(&both, true).is_none());
    }

    #[test]
    fn a_pin_is_shown_where_it_is_and_crowded_ones_thin_out() {
        struct Pinned;
        impl Wave for Pinned {
            fn key(&self) -> u64 {
                1
            }
            fn length(&self) -> f64 {
                4.0
            }
            fn columns(&self, _: f64, _: f64, _: &mut [f32]) -> bool {
                false
            }
            fn pins(&self) -> &[f64] {
                &[1.0, 1.0625, 2.0, 3.9]
            }
        }
        let at = |from, zoom| pins_shown(&Pinned, 300.0, (from, zoom)).collect::<Vec<_>>();
        assert_eq!(at(0.0, 100.0), [100.0, 200.0], "one 6 px on isn't drawn, nor one past the slot");
        assert_eq!(at(1.0, 200.0), [0.0, 12.5, 200.0], "nearer, it is; cut to the view, from there");
        let [line, foot] = pin_at(Rect::new(10.0, 0.0, 310.0, 40.0), 100.0, 1.0);
        assert_eq!((line.x0, line.x1, line.height()), (109.5, 110.5, 40.0));
        assert_eq!((foot.width(), foot.y1), (5.0, 40.0));
    }
}
