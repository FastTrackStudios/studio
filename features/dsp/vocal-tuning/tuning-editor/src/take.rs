//! An audio item's notes laid out in the song.

use std::collections::BTreeSet;
use std::rc::Rc;

use audio_item::{AudioItem, warp::Warp};
use item::{Item, ItemId};
use media::MediaId;
use vocal_tuning::{Curve, Doubt, Note, NoteId, Snap, Tuning, TuningAction, TuningError};

/// A note of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub item: ItemId,
    pub note: NoteId,
}

pub type Picked = BTreeSet<Key>;

/// A recording's pitch and loudness, as [`Curve`] says them, ready to draw.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sung {
    pub hop: f64,
    /// Not a number where nothing's sung.
    pub pitch: Vec<f32>,
    /// 0 to 1: from 36 dB under the loudest up to it.
    pub level: Vec<f32>,
}

impl From<&Curve> for Sung {
    fn from(curve: &Curve) -> Sung {
        let loudest = curve.loudness.iter().copied().filter(|x| x.is_finite()).fold(f32::MIN, f32::max);
        Sung {
            hop: curve.hop,
            pitch: curve
                .pitch
                .iter()
                .map(|pitch| if *pitch > 0.0 { *pitch } else { f32::NAN })
                .collect(),
            level: curve
                .loudness
                .iter()
                .map(|x| ((x - loudest) / 36.0 + 1.0).clamp(0.0, 1.0))
                .collect(),
        }
    }
}

impl Sung {
    /// The points from one second of the recording to another.
    #[must_use]
    pub fn points(&self, from: f64, to: f64) -> std::ops::Range<usize> {
        let end = self.pitch.len();
        let first = ((from / self.hop).ceil().max(0.0) as usize).min(end);
        first..((to / self.hop).floor().max(0.0) as usize + 1).clamp(first, end)
    }

    /// The middle pitch from one second to another; none where nothing's sung.
    #[must_use]
    pub fn centre(&self, from: f64, to: f64) -> Option<f64> {
        let mut pitches: Vec<f32> = self.pitch[self.points(from, to)]
            .iter()
            .copied()
            .filter(|pitch| !pitch.is_nan())
            .collect();
        pitches.sort_by(f32::total_cmp);
        pitches.get(pitches.len() / 2).map(|pitch| f64::from(*pitch))
    }
}

/// An audio item, as the editor holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Take {
    pub item: ItemId,
    /// Where it plays, seconds of the song.
    pub from: f64,
    pub to: f64,
    pub source: MediaId,
    /// None until its notes have been heard.
    pub tuning: Option<Tuning>,
    /// None until it has come from the engine.
    pub sung: Option<Rc<Sung>>,
    warp: Warp,
}

impl Take {
    /// `item`, when it's audio.
    #[must_use]
    pub fn of(item: &Item, sung: impl FnOnce(&MediaId) -> Option<Rc<Sung>>) -> Option<Take> {
        let audio = (item.kind == audio_item::KIND)
            .then(|| AudioItem::from_data(&item.data))
            .flatten()?;
        Some(Take {
            item: item.id,
            from: item.position,
            to: item.end(),
            sung: sung(&audio.source),
            source: audio.source,
            tuning: Tuning::from_data(&item.data),
            warp: Warp::of(item),
        })
    }

    /// The recording's second playing at `at` of the song.
    #[must_use]
    pub fn second_at(&self, at: f64) -> f64 {
        self.warp.at(at - self.from)
    }

    /// Whether it plays from the recording's end to its start.
    #[must_use]
    pub fn backwards(&self) -> bool {
        self.second_at(self.to) < self.second_at(self.from)
    }

    /// Where a second of the recording plays in the song.
    #[must_use]
    pub fn plays_at(&self, second: f64) -> f64 {
        if self.warp.is_straight() {
            return self.from + (second - self.warp.offset) / self.warp.rate.max(1e-9);
        }
        // Stretched or reversed: only ever one way, so halve towards it.
        let (mut low, mut high) = (0.0, self.to - self.from);
        let rising = self.warp.at(high) >= self.warp.at(low);
        for _ in 0..40 {
            let middle = (low + high) / 2.0;
            if (self.warp.at(middle) < second) == rising {
                low = middle
            } else {
                high = middle
            }
        }
        self.from + (low + high) / 2.0
    }

    /// Where `note` plays in the song, first to last.
    #[must_use]
    pub fn span(&self, note: &Note) -> (f64, f64) {
        let (from, to) = note.plays();
        let (a, b) = (self.plays_at(from), self.plays_at(to));
        if a <= b { (a, b) } else { (b, a) }
    }

    /// Whether any of `note` plays: the item may be trimmed past it.
    #[must_use]
    pub fn shows(&self, note: &Note) -> bool {
        let (from, to) = self.span(note);
        to > self.from + 1e-6 && from < self.to - 1e-6
    }
}

/// A note as it's drawn and found by the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blob {
    pub key: Key,
    /// Which of the takes it's in.
    pub take: usize,
    pub note: Note,
    /// Where it plays in the song, kept to its item.
    pub from: f64,
    pub to: f64,
    pub doubt: Option<Doubt>,
}

/// Every note that plays, in time order a take, its doubt by `snap`.
#[must_use]
pub fn blobs(takes: &[Take], snap: &Snap) -> Vec<Blob> {
    let of = |(n, take): (usize, &Take)| -> Vec<Blob> {
        let notes = take.tuning.iter().flat_map(|tuning| &tuning.notes);
        let shown = notes.filter(|note| take.shows(note)).map(|note| {
            let (from, to) = take.span(note);
            Blob {
                key: Key {
                    item: take.item,
                    note: note.id,
                },
                take: n,
                note: *note,
                from: from.max(take.from),
                to: to.min(take.to),
                doubt: snap.propose(note).doubt,
            }
        });
        shown.collect()
    };
    takes.iter().enumerate().flat_map(of).collect()
}

/// The lowest and highest pitch among `blobs`, as sung or as they play.
#[must_use]
pub fn range(blobs: &[Blob]) -> Option<(f64, f64)> {
    let pitches = blobs.iter().flat_map(|blob| [blob.note.sung, blob.note.pitch()]);
    pitches.fold(None, |held, pitch| {
        Some(held.map_or((pitch, pitch), |(low, high): (f64, f64)| (low.min(pitch), high.max(pitch))))
    })
}

/// The takes `actions` change, as they come out; refused whole when one is.
pub fn applied(takes: &[Take], actions: &[TuningAction]) -> Result<Vec<(ItemId, Tuning)>, TuningError> {
    let mut out: Vec<(ItemId, Tuning)> = Vec::new();
    for action in actions {
        let id = action.item();
        let held = out.iter().position(|(item, _)| *item == id);
        let was = match held {
            Some(n) => &out[n].1,
            None => {
                let take = takes.iter().find(|take| take.item == id).ok_or(TuningError::NoSuchItem { id })?;
                take.tuning.as_ref().ok_or(TuningError::NotAnalysed { id })?
            }
        };
        let next = action.apply(was)?;
        match held {
            Some(n) => out[n].1 = next,
            None => out.push((id, next)),
        }
    }
    Ok(out)
}
