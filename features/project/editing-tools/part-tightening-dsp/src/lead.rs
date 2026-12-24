//! A double against its lead: the warp between the two takes, read where
//! each note or word starts, and where it ends.
//!
//! The warp ([`alignment_dsp`]) says which moment of the lead a moment of
//! the part is, to a few milliseconds. Each onset is then matched closer: the
//! two takes' loudness around it, in 1 ms steps, slid over each other.

use alignment_dsp::{AlignConfig, FeatureConfig, align_audio, extract};

use super::settle::{Group, Target, groups, settle};
use super::{Move, Note, Settings};

/// The warp's frames, seconds.
const HOP: f64 = 0.005;
/// What each is measured over, seconds.
const WINDOW: f64 = 0.010;
/// The fine loudness's steps, seconds.
const FINE: f64 = 0.001;
/// What of the attack is compared: from this long before the onset, seconds,
const BEFORE: f64 = 0.030;
/// to this long after.
const AFTER: f64 = 0.060;
/// How far from the warp's answer the closer match may be, seconds.
const NEAR: f64 = 0.020;
/// How alike the two attacks must be for the closer match to count.
const ALIKE: f64 = 0.6;
/// Quieter than this under the take's loudest is silence, dB.
const SILENCE: f64 = 45.0;
/// A note has ended when it is this far under its loudest, dB.
const ENDED: f64 = 26.0;
/// This long before the next note may already be its attack, seconds.
const COMING: f64 = 0.020;

/// Where each of `notes`, the onsets of `part`, goes to sit with the `lead`.
///
/// Both takes start at the same moment, time 0 of the notes. A note where the
/// lead is silent keeps its place between its neighbours. Besides one move
/// for each note there is one for each end that both takes have (a note or
/// word with silence, or near it, after it), all in order of time.
#[must_use]
pub fn against_lead(part: &[f32], lead: &[f32], rate: f64, notes: &[Note], settings: &Settings) -> Vec<Move> {
    let played = groups(notes, settings.least_note);
    let warp = Warp::find(part, lead, rate, settings);
    let part = Loudness::of(part, rate);
    let lead = Loudness::of(lead, rate);

    let starts: Vec<Option<Target>> = played
        .iter()
        .map(|note| {
            let about = warp.as_ref()?.at(note.main);
            onset(&part, &lead, note.main, about, settings.window)
        })
        .collect();

    let mut all: Vec<(Group, Option<Target>)> = Vec::with_capacity(played.len());
    for (i, note) in played.iter().enumerate() {
        all.push((note.clone(), starts[i]));
        let last = note.onsets.last().copied().unwrap_or(note.main);
        let next = played.get(i + 1).map_or(part.end(), |n| n.onsets[0]);
        let Some(start) = starts[i] else { continue };
        let lead_next = starts.get(i + 1).copied().flatten().map_or(next + start.at - note.main, |t| t.at);
        let ends = part
            .end_of(last, next, settings.least_note)
            .zip(lead.end_of(start.at, lead_next, settings.least_note));
        if let Some((from, to)) = ends
            && (to - from).abs() <= settings.window
        {
            let end = Group {
                onsets: vec![from],
                main: from,
                strength: note.strength,
            };
            all.push((end, Some(Target { at: to, sure: start.sure })));
        }
    }
    let (all, targets): (Vec<Group>, Vec<Option<Target>>) = all.into_iter().unzip();
    settle(&all, &targets, settings)
}

/// Which moment of the lead each moment of the part is.
struct Warp {
    /// The lead's frame for each of the part's.
    map: Vec<f64>,
}

impl Warp {
    fn find(part: &[f32], lead: &[f32], rate: f64, settings: &Settings) -> Option<Self> {
        // The same length, or the search would lean from one end to the other.
        let long = part.len().max(lead.len());
        let whole = |take: &[f32]| -> Vec<f64> {
            let silence = std::iter::repeat_n(0.0, long - take.len());
            take.iter().map(|&s| f64::from(s)).chain(silence).collect()
        };
        let (part, lead) = (whole(part), whole(lead));
        let hop = samples(HOP, rate);
        let frames = |take: &[f64]| extract(take, rate, hop, samples(WINDOW, rate), FeatureConfig::default());

        let mut config = AlignConfig::for_material(settings.material);
        let window = settings.window;
        // The two were sung to the same song: no more than the window apart,
        // and a phrase later is another phrase.
        config.offset.max_shift_secs = window;
        config.warp.band_secs = (2.0 * window).max(0.1);
        config.anchors.max_shift_secs = window;
        // How far a note really goes is `Settings::strength`, once.
        config.anchors.strength = 1.0;
        let found = align_audio(&frames(&lead), &lead, &frames(&part), &part, rate, &config)?;
        Some(Self { map: found.map })
    }

    /// The lead's moment for the part's moment `at`.
    fn at(&self, at: f64) -> f64 {
        let frame = ((at - WINDOW / 2.0) / HOP).clamp(0.0, (self.map.len() - 1) as f64);
        let (i, part) = (frame as usize, frame.fract());
        let here = self.map[i];
        let next = self.map.get(i + 1).copied().unwrap_or(here);
        at + (here + (next - here) * part - frame) * HOP
    }
}

/// The lead's onset for the part's at `at`, near `about`, if the lead sounds there.
fn onset(part: &Loudness, lead: &Loudness, at: f64, about: f64, window: f64) -> Option<Target> {
    if !lead.sounds(about - BEFORE, about + AFTER) {
        return None;
    }
    let shape = part.around(at);
    let alike = |to: f64| likeness(&shape, &lead.around(to));
    let steps = (NEAR / FINE).round() as i32;
    let (closer, best) = (-steps..=steps)
        .map(|k| about + f64::from(k) * FINE)
        // Alike everywhere is no reason to leave the warp's answer.
        .map(|to| (to, alike(to) - 0.1 * ((to - about) / NEAR).powi(2)))
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let (to, sure) = if best >= ALIKE {
        (closer, best)
    } else {
        (about, 0.8 * best.max(0.0))
    };
    ((to - at).abs() <= window).then_some(Target {
        at: to,
        sure: sure.min(1.0),
    })
}

/// A take's loudness in dB, [`FINE`] by [`FINE`].
struct Loudness {
    db: Vec<f64>,
    silence: f64,
}

impl Loudness {
    fn of(take: &[f32], rate: f64) -> Self {
        let step = rate * FINE;
        let count = (take.len() as f64 / step) as usize;
        // Over 5 ms, so that a low note's own period hardly shows.
        let half = samples(0.0025, rate);
        let mut sums = Vec::with_capacity(take.len() + 1);
        sums.push(0.0_f64);
        let mut sum = 0.0;
        for &s in take {
            sum += f64::from(s) * f64::from(s);
            sums.push(sum);
        }
        let db: Vec<f64> = (0..count)
            .map(|i| {
                let at = (i as f64 * step) as usize;
                let (from, to) = (at.saturating_sub(half), (at + half).min(take.len()));
                let power = (sums[to] - sums[from]) / (to - from).max(1) as f64;
                10.0 * power.max(1e-12).log10()
            })
            .collect();
        let loudest = db.iter().copied().fold(-120.0, f64::max);
        Self {
            db,
            silence: (loudest - SILENCE).max(-90.0),
        }
    }

    /// Where the take ends.
    fn end(&self) -> f64 {
        self.db.len() as f64 * FINE
    }

    fn slice(&self, from: f64, to: f64) -> &[f64] {
        let index = |at: f64| ((at / FINE).round().max(0.0) as usize).min(self.db.len());
        &self.db[index(from)..index(to).max(index(from))]
    }

    fn sounds(&self, from: f64, to: f64) -> bool {
        self.slice(from, to).iter().any(|&db| db > self.silence)
    }

    /// The loudness from [`BEFORE`] to [`AFTER`] an onset, nothing under silence.
    fn around(&self, at: f64) -> Vec<f64> {
        let first = ((at - BEFORE) / FINE).round() as i64;
        let count = ((BEFORE + AFTER) / FINE).round() as i64;
        (first..first + count)
            .map(|i| {
                usize::try_from(i)
                    .ok()
                    .and_then(|i| self.db.get(i))
                    .map_or(self.silence, |db| db.max(self.silence))
            })
            .collect()
    }

    /// Where the note from `start` ends, if it does well before `next`.
    fn end_of(&self, start: f64, next: f64, least: f64) -> Option<f64> {
        let note = self.slice(start, next - COMING);
        let loudest = note.iter().copied().fold(f64::MIN, f64::max);
        if loudest <= self.silence {
            return None;
        }
        let over = (loudest - ENDED).max(self.silence);
        let last = note.iter().rposition(|&db| db > over)?;
        let end = start + (last + 1) as f64 * FINE;
        (end - start >= least && next - end >= least).then_some(end)
    }
}

/// How alike two shapes are, whatever their level: 1 the same, 0 not at all.
fn likeness(a: &[f64], b: &[f64]) -> f64 {
    let mean = |x: &[f64]| x.iter().sum::<f64>() / x.len().max(1) as f64;
    let (ma, mb) = (mean(a), mean(b));
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (x - ma, y - mb);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    if aa.min(bb) < 1e-6 { 0.0 } else { ab / (aa * bb).sqrt() }
}

fn samples(seconds: f64, rate: f64) -> usize {
    ((seconds * rate).round() as usize).max(1)
}
