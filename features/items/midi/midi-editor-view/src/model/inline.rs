//! The editor inside an item of the arrangement (#895): where its roll
//! looks, which is where the arrangement does across, and at the item's
//! notes down.

use item::Item;
use midi_editor::PitchRange;
use midi_item::MidiItem;
use tempo_map::TempoMap;
use timebase::Timebase;

use super::TPQ;
use super::camera::Camera;
use super::measure;

/// How many rows an item shows past its highest and its lowest note: room
/// for the next one.
const ROOM: i32 = 2;
/// The fewest rows shown when nobody chose: an octave.
const OCTAVE: i32 = 12;

/// The editor's box in an item, and its roll's time: its left edge in the
/// item's ticks, and its zoom, pixels a quarter note.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inline {
    /// Width and height, pixels, the keys down the left with it.
    pub size: (f64, f64),
    pub keys: f64,
    pub left: f64,
    pub zoom: f64,
}

impl Inline {
    /// `item`'s in a box `size` big, `keys` of it the keys, whose roll
    /// starts at the project's second `from`, each pixel `second_each` of
    /// one: both ends of what's seen of the item are where the arrangement
    /// has them. Between them a tempo change is drawn even, as the editor
    /// draws it.
    #[must_use]
    pub fn of(
        (item, tempo, timebase): (&Item, &TempoMap, Timebase),
        (from, second_each): (f64, f64),
        size: (f64, f64),
        keys: f64,
    ) -> Option<Inline> {
        let to = from + (size.0 - keys) * second_each;
        let (start, end) = (item.position.max(from), item.end().min(to));
        let ticks = |at: f64| measure::ticks_at(item, tempo, timebase, at);
        let (first, last) = (ticks(start)?, ticks(end)?);
        let pixels = (end - start) / second_each;
        if !(pixels > 0.0 && last > first) {
            return None;
        }
        let zoom = pixels * TPQ / (last - first);
        Some(Inline {
            size,
            keys,
            left: first - (start - from) / second_each * TPQ / zoom,
            zoom,
        })
    }

    /// The camera on `rows` in a roll `height` tall, or on all of `lines`
    /// named rows.
    #[must_use]
    pub fn camera(self, rows: PitchRange, lines: Option<usize>, height: f64) -> Camera {
        let (top, shown, lines) = match lines {
            Some(lines) => (lines as f64, lines as f64, lines as f64),
            None => (f64::from(rows.high) + 1.0, f64::from(rows.rows()), super::camera::PITCHES),
        };
        Camera {
            zoom: self.zoom,
            row: height / shown.max(1.0),
            left: self.left,
            top,
            lines,
            // What's left of the item's first tick is on screen too.
            first: self.left.min(0.0),
        }
    }
}

/// The pitches an item shows until someone chooses: its notes', with room
/// for the next, an octave at least.
#[must_use]
pub fn rows_of(content: &MidiItem) -> PitchRange {
    let pitches = || content.notes.values().map(|note| note.pitch);
    let Some((low, high)) = pitches().min().zip(pitches().max()) else {
        return PitchRange { low: 60, high: 71 };
    };
    let range = PitchRange { low, high };
    range.resized((i32::from(range.rows()) + 2 * ROOM).max(OCTAVE))
}

/// The pitches the wheel turned `lines` over the keys goes to (down is
/// positive, and lower), or shows more or fewer of.
#[must_use]
pub fn turned(rows: PitchRange, lines: f64, zooms: bool) -> PitchRange {
    let now = i32::from(rows.rows());
    let step = (now / 8).max(1);
    let down = if lines < 0.0 { -1 } else { 1 };
    if zooms {
        rows.resized(now + 2 * step * down)
    } else {
        rows.from_low(i32::from(rows.low) - step * down)
    }
}
