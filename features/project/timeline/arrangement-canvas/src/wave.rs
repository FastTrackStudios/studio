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

use kurbo::{Affine, BezPath, Rect, Shape as _};
use peniko::{Brush, Fill};
use theme::pages::{Canvas, SlotAt};

/// An item's audio as a waveform: how loud it gets over a stretch of the
/// item's own time.
pub trait Wave {
    /// What it's drawn from, as a number: another once its peaks arrive or
    /// change, so what was kept of the old ones isn't drawn.
    fn key(&self) -> u64;

    /// How long the item is, seconds.
    fn length(&self) -> f64;

    /// The loudest it reaches (0 to 1) over each of `out.len()` columns
    /// `step` seconds wide, the first `from` seconds into the item; false
    /// while its peaks aren't here.
    fn columns(&self, from: f64, step: f64, out: &mut [f32]) -> bool;
}

/// Columns a chunk: a path short enough to build in a fraction of a frame,
/// long enough that a screen is a handful of them (old Studio's `CHUNK`).
const CHUNK: usize = 256;

/// How many levels of waveforms are kept before they start again: every
/// item on several screens at a few zooms.
const KEPT: usize = 8_192;

/// The level `pixels_per_second` draws from: the coarsest whose columns are
/// no wider than a pixel, so a level is good for every zoom up to twice it.
fn level_for(pixels_per_second: f64) -> i32 {
    (1.0 / pixels_per_second.max(1e-9)).log2().floor() as i32
}

/// Seconds a column at `level`.
fn step_of(level: i32) -> f64 {
    2f64.powi(level)
}

/// Every item's waveforms kept, by what it's drawn from and its level.
#[derive(Default)]
pub struct Waves {
    kept: HashMap<(u64, i32), Vec<Option<Chunk>>>,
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
    /// mirrored about the slot's middle, in `slot`'s ink.
    pub fn draw(&mut self, wave: &dyn Wave, canvas: &mut dyn Canvas, slot: &SlotAt<'_>, (from, pixels_per_second): (f64, f64)) {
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
        let place = slot.at * Affine::translate((-from * pixels_per_second, mid)) * Affine::scale_non_uniform(pixels_per_second, -0.96 * half);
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
        // The centre line, at half the ink: an empty stretch still reads as
        // audio (REAPER's way).
        let line = Rect::new(at.x0, mid - 0.015 * half, at.x1, mid + 0.015 * half);
        canvas.fill(slot.at, Fill::NonZero, &Brush::Solid(slot.ink.multiply_alpha(0.5)), None, &line.to_path(0.1));
    }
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
}
