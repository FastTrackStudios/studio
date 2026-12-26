//! What plays when: a take's tuning worked out against what was heard in it.
//!
//! Out comes a list of stretches of the recording played as they are
//! ([`Copy`], moved by whole samples only) and one of single periods
//! ([`Grain`]). Side by side they always add up to one: where a copy meets a
//! grain, both play the same samples while one fades into the other.

use vocal_tuning::{Note, Tuning};

use crate::listen::{CURVE_HOP, Heard, Mark, Run};
use crate::notes::shape;
use crate::sinc;

/// Within this gap, leave the natural drift at a join with the note before
/// or after it alone.
const GLIDE: f64 = 0.04;
/// Less than this isn't worth a grain: a thousandth of a semitone.
const NOTHING: f64 = 1e-3;
/// How long two copies of the recording fade into each other where they're
/// spliced, in seconds.
const SPLICE: f64 = 0.012;
/// What's before a note's start in a pause and belongs to it (its
/// consonant), and what's after its end, in seconds: they move with it.
const CONSONANT: f64 = 0.18;
const RELEASE: f64 = 0.06;
/// The most a period's rounding leaves over, in seconds: half the longest.
const LEFT_OVER: f64 = 0.011;
/// Quieter than this, in decibels, nobody hears a splice.
const QUIET: f32 = -55.0;
/// Voiced moments outside every note go with the note they touch for this
/// long, in seconds, and are as sung after twice that.
const TOUCHING: f64 = 0.08;
/// Periods in a row with nothing asked before the recording plays again.
const ALONE: usize = 8;

/// A stretch of the recording as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Copy {
    /// Where it's heard, in samples; it fades in over `fade.0` samples from
    /// `from`, and out over `fade.1` samples up to `to`.
    pub from: f64,
    pub to: f64,
    pub fade: (f64, f64),
    /// What's heard at `t` is the recording at `t - shift`.
    pub shift: i64,
}

/// One period of the voice either side of a mark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Grain {
    /// Where its mark is heard, and where it's in the recording, in samples.
    pub at: f64,
    pub source: f64,
    /// How far it reaches before and after, in samples heard.
    pub before: f64,
    pub after: f64,
    /// Samples of the recording per sample heard: over 1, formants up.
    pub speed: f64,
}

/// What plays when. Made whenever a take's tuning changes; read by the
/// audio thread and never changed.
#[derive(Clone, Debug)]
pub struct Plan {
    pub(crate) copies: Vec<Copy>,
    pub(crate) grains: Vec<Grain>,
    /// The furthest any grain reaches from its mark.
    pub(crate) reach: f64,
    /// The level every [`CURVE_HOP`], straight lines between; empty when
    /// it's 1 throughout.
    pub(crate) gains: Vec<f32>,
    /// Samples between two of them.
    pub(crate) gain_step: f64,
    pub(crate) table: &'static [[f32; sinc::TAPS]],
    frames: usize,
}

impl Plan {
    /// Work out how `heard` plays as `tuning` asks. Never on the audio
    /// thread.
    pub fn new(heard: &Heard, tuning: &Tuning) -> Plan {
        let mut plan = Plan {
            copies: Vec::new(),
            grains: Vec::new(),
            reach: 0.0,
            gains: Vec::new(),
            gain_step: CURVE_HOP * heard.rate,
            table: sinc::table(),
            frames: heard.frames,
        };
        if tuning.is_heard() {
            Layout {
                heard,
                asked: Asked::new(heard, &tuning.notes),
                copying: 0.0,
                fade: 0.0,
                shift: 0,
            }
            .lay(&mut plan);
            plan.gains = gains(&tuning.notes, heard.frames, heard.rate);
            plan.reach = plan.grains.iter().map(|grain| grain.before.max(grain.after)).fold(0.0, f64::max);
        } else {
            plan.copies.push(Copy {
                from: 0.0,
                to: heard.frames as f64,
                fade: (0.0, 0.0),
                shift: 0,
            });
        }
        plan
    }

    /// How long it plays, in samples: as long as the recording.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// How many single periods it lays out.
    pub fn grains(&self) -> usize {
        self.grains.len()
    }
}

/// What's asked at one instant of the recording.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ask {
    /// The pitch moved, in semitones.
    pitch: f64,
    formant: f64,
}

impl Ask {
    const NOTHING: Ask = Ask { pitch: 0.0, formant: 0.0 };

    fn is_nothing(&self) -> bool {
        self.pitch.abs() < NOTHING && self.formant.abs() < NOTHING
    }
}

/// The notes' edits as curves over the recording's time.
struct Asked<'a> {
    notes: &'a [Note],
    /// At every point of the take's curve.
    asks: Vec<Ask>,
    rate: f64,
}

impl<'a> Asked<'a> {
    fn new(heard: &Heard, notes: &'a [Note]) -> Asked<'a> {
        Asked {
            notes,
            asks: asks(&heard.curve, notes),
            rate: heard.rate,
        }
    }

    fn at(&self, sample: f64) -> Ask {
        let at = (sample / self.rate / CURVE_HOP).max(0.0);
        let below = (at as usize).min(self.asks.len() - 1);
        let (a, b) = (self.asks[below], self.asks[(below + 1).min(self.asks.len() - 1)]);
        let along = at - below as f64;
        Ask {
            pitch: a.pitch + (b.pitch - a.pitch) * along,
            formant: a.formant + (b.formant - a.formant) * along,
        }
    }

    /// Where a sample of the recording is heard, by its note's edges: past
    /// them it moves with the nearer one, or between two.
    fn heard_at(&self, sample: f64) -> f64 {
        let at = sample / self.rate;
        let next = self.notes.partition_point(|note| note.end < at);
        let seconds = match (next.checked_sub(1).map(|n| &self.notes[n]), self.notes.get(next)) {
            (_, Some(note)) if at >= note.start => {
                let (from, to) = note.plays();
                from + (to - from) * (at - note.start) / note.seconds()
            }
            (Some(before), Some(after)) => {
                let (gap, along) = (after.start - before.end, at - before.end);
                let part = if gap > 0.0 { along / gap } else { 0.0 };
                at + before.edit.end + (after.edit.start - before.edit.end) * part
            }
            (Some(before), None) => at + before.edit.end,
            (None, Some(after)) => at + after.edit.start,
            (None, None) => at,
        };
        seconds * self.rate
    }

    /// Whether anything's asked between two samples: a pitch, a formant, or
    /// another pace.
    fn leaves_alone(&self, from: f64, to: f64) -> bool {
        self.at(from).is_nothing()
            && self.at(to).is_nothing()
            && ((self.heard_at(to) - self.heard_at(from)) - (to - from)).abs() < 1e-4 * (to - from)
    }
}

/// What's asked at every point of a take's pitch curve.
fn asks(curve: &[f32], notes: &[Note]) -> Vec<Ask> {
    let mut asks = vec![Ask::NOTHING; curve.len()];
    for (n, note) in notes.iter().enumerate() {
        let shape = shape(curve, note);
        let joined = |other: Option<&Note>, gap: f64| other.is_some() && gap < GLIDE;
        let before = joined(
            n.checked_sub(1).map(|n| &notes[n]),
            n.checked_sub(1).map_or(f64::MAX, |n| note.start - notes[n].end),
        );
        let after = joined(notes.get(n + 1), notes.get(n + 1).map_or(f64::MAX, |next| next.start - note.end));
        for (k, (drift, vibrato)) in shape.drift.iter().zip(&shape.vibrato).enumerate() {
            let at = (shape.first + k) as f64 * CURVE_HOP;
            // Where a note leads into another its curve is the glide
            // between them, not drift: that stays as sung.
            let glide = |on: bool, away: f64| if on { smooth(away / (2.0 * GLIDE)) } else { 1.0 };
            let own = glide(before, at - note.start).min(glide(after, note.end - at));
            let drift = (note.edit.drift - 1.0) * f64::from(*drift);
            let vibrato = (note.edit.vibrato - 1.0) * f64::from(*vibrato);
            asks[shape.first + k] = Ask {
                pitch: note.edit.shift + (drift + vibrato) * own,
                formant: note.edit.formant,
            };
        }
    }
    ease(&mut asks, curve, notes);
    asks
}

/// A take's pitch curve ([`Heard::curve`]) as `notes` ask for it: what's
/// heard once it's rendered, over the time it was sung.
pub fn asked_curve(curve: &[f32], notes: &[Note]) -> Vec<f32> {
    curve
        .iter()
        .zip(asks(curve, notes))
        .map(|(pitch, ask)| pitch + ask.pitch as f32)
        .collect()
}

/// 0 to 1 as `x` goes 0 to 1, level at both ends.
fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Between one note and the next what's asked goes over smoothly: across
/// the glide between them, and by the outgoing note’s setting on either side of where they
/// meet.
fn ease(asks: &mut [Ask], curve: &[f32], notes: &[Note]) {
    let point = |seconds: f64| ((seconds / CURVE_HOP).round().max(0.0) as usize).min(asks.len() - 1);
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for pair in notes.windows(2) {
        // A pause between them: nothing to go over.
        let voiced = (point(pair[0].end)..=point(pair[1].start)).all(|n| !curve[n].is_nan());
        if voiced {
            let transition = pair[0].edit.transition_ms / 1000.0;
            let reach = |note: &Note| transition.min(note.seconds() * 0.3);
            spans.push((point(pair[0].end - reach(&pair[0])), point(pair[1].start + reach(&pair[1]))));
        }
    }
    for (from, to) in spans.into_iter().filter(|(from, to)| to > from) {
        let (a, b) = (asks[from], asks[to]);
        for (n, ask) in asks[from..=to].iter_mut().enumerate() {
            let along = smooth(n as f64 / (to - from) as f64);
            *ask = Ask {
                pitch: a.pitch + (b.pitch - a.pitch) * along,
                formant: a.formant + (b.formant - a.formant) * along,
            };
        }
    }
    hold(asks, curve, notes);
}

/// Voiced moments outside every note (a slide into one, a tail) go with the
/// note they touch.
fn hold(asks: &mut [Ask], curve: &[f32], notes: &[Note]) {
    let end = asks.len() - 1;
    let point = |seconds: f64| ((seconds / CURVE_HOP).round().max(0.0) as usize).min(end);
    let voiced = |n: usize| !curve[n].is_nan();
    let kept = |ask: Ask, away: usize| {
        let part = 1.0 - smooth(away as f64 * CURVE_HOP / TOUCHING - 1.0);
        Ask {
            pitch: ask.pitch * part,
            formant: ask.formant * part,
        }
    };
    for (n, note) in notes.iter().enumerate() {
        let (first, last) = (point(note.start), point(note.end));
        let floor = n.checked_sub(1).map_or(0, |before| point(notes[before].end) + 1);
        let ceiling = notes.get(n + 1).map_or(end, |after| point(after.start).saturating_sub(1));
        let (before, after) = (asks[first], asks[last]);
        for k in (floor..first).rev().take_while(|k| voiced(*k)) {
            if asks[k].is_nothing() {
                asks[k] = kept(before, first - k);
            }
        }
        for k in (last + 1..=ceiling).take_while(|k| voiced(*k)) {
            if asks[k].is_nothing() {
                asks[k] = kept(after, k - last);
            }
        }
    }
}

/// Lays the pieces out in the order they're heard.
struct Layout<'a> {
    heard: &'a Heard,
    asked: Asked<'a>,
    /// The copy being played: where it's heard from, how long it fades in,
    /// and how far it's moved.
    copying: f64,
    fade: f64,
    shift: i64,
}

impl Layout<'_> {
    fn lay(mut self, plan: &mut Plan) {
        let mut before = 0.0;
        for n in 0..self.heard.runs.len() {
            let run = &self.heard.runs[n];
            let (from, _) = run.span();
            let shift = (self.asked.heard_at(from) - from).round() as i64;
            self.pause(before, from, shift, plan);
            self.run(run, plan);
            before = run.span().1;
        }
        self.pause(before, self.heard.frames as f64, 0, plan);
        let end = self.heard.frames as f64;
        plan.copies.push(Copy {
            from: self.copying,
            to: end,
            fade: (self.fade, 0.0),
            shift: self.shift,
        });
    }

    /// A pause of the recording from sample `from` to `to`, by whose end the
    /// copy is moved by `shift`: spliced where it's quietest, away from the
    /// consonants either side, repeating or leaving out what it must.
    fn pause(&mut self, from: f64, to: f64, shift: i64, plan: &mut Plan) {
        let more = shift - self.shift;
        if more == 0 {
            return;
        }
        let rate = self.heard.rate;
        let length = to - from;
        // What a period's rounding left over is taken back in the next quiet
        // moment, never in the middle of a consonant or a breath.
        if more.unsigned_abs() as f64 <= LEFT_OVER * rate && self.heard.loudness_at(self.quietest(from, to)) > QUIET {
            return;
        }
        let (release, consonant) = ((RELEASE * rate).min(length * 0.25), (CONSONANT * rate).min(length * 0.6));
        let fade = (SPLICE * rate).min(length * 0.5).max(2.0);
        let last = to - consonant;
        let first = (from + release).min(last);
        // The quietest place: here one copy goes over to the next.
        let quiet = self.quietest(first, last);
        if more < 0 {
            // Leave out that much of the pause, either side of the quietest.
            let out = (more.unsigned_abs() as f64).min(length);
            let start = (quiet - out * 0.5).clamp(from.min(to - out), (to - out).max(from));
            self.splice(start + self.shift as f64, fade, shift, plan);
            return;
        }
        // Play some of it again, no more than is there at a time.
        let room = (last - first).max(length * 0.3).max(fade * 2.0);
        let times = (more as f64 / room).ceil().max(1.0);
        let start = self.shift;
        // Each copy starts a step before the place, and is left when it's
        // back there.
        let place = quiet.max(first + more as f64 / times).min(last.max(from + fade));
        for time in 1..=times as i64 {
            let next = start + (more as f64 * time as f64 / times).round() as i64;
            self.splice(place + self.shift as f64, fade.min((next - self.shift) as f64), next, plan);
        }
    }

    /// From `heard` on, play another copy, the two fading over `fade`.
    fn splice(&mut self, heard: f64, fade: f64, shift: i64, plan: &mut Plan) {
        let from = heard.max(self.copying + self.fade);
        plan.copies.push(Copy {
            from: self.copying,
            to: from + fade,
            fade: (self.fade, fade),
            shift: self.shift,
        });
        (self.copying, self.fade, self.shift) = (from, fade, shift);
    }

    fn quietest(&self, from: f64, to: f64) -> f64 {
        let point = |sample: f64| self.heard.point(sample);
        let (first, last) = (point(from), point(to));
        // Of the points within a decibel or two of the quietest, the middle.
        let least = self.heard.loudness[first..=last].iter().copied().fold(f32::MAX, f32::min);
        let near: Vec<usize> = (first..=last).filter(|n| self.heard.loudness[*n] <= least + 2.0).collect();
        (near[near.len() / 2] as f64 * CURVE_HOP * self.heard.rate).clamp(from, to.max(from))
    }

    /// A voiced stretch: copied where nothing's asked, laid out period by
    /// period where something is.
    fn run(&mut self, run: &Run, plan: &mut Plan) {
        let marks = &run.marks;
        let mut n = 0;
        while n + 1 < marks.len() {
            if self.asked.leaves_alone(marks[n].at, marks[n + 1].at) {
                n += 1;
                continue;
            }
            // On to where nothing's asked for a while: a vibrato going through
            // its centre isn't that.
            let last = marks.len() - 1;
            let alone = |k: usize| (k..(k + ALONE).min(last)).all(|k| self.asked.leaves_alone(marks[k].at, marks[k + 1].at));
            let end = (n + 1..last).find(|k| alone(*k)).unwrap_or(last);
            n = self.edited(marks, n, end, plan);
        }
    }

    /// Lay out marks `first` to `last`; answers the mark the copy after them
    /// goes on from.
    fn edited(&mut self, marks: &[Mark], first: usize, last: usize, plan: &mut Plan) -> usize {
        let start = marks[first].at + self.shift as f64;
        let lead = (marks[first].period).min(start - self.copying - self.fade).max(1.0);
        plan.copies.push(Copy {
            from: self.copying,
            to: start,
            fade: (self.fade, lead),
            shift: self.shift,
        });
        // How far this stretch is from where the notes' edges say: under a
        // period, left from the last time grains met a copy.
        let end = self.asked.heard_at(marks[last].at);
        let mut laid = Laid {
            at: start,
            mark: first,
            before: lead,
            follows_grain: false,
        };
        loop {
            let mark = &marks[laid.mark];
            let ask = self.asked.at(mark.at);
            let spacing = self.spacing(marks, laid.mark) / 2f64.powf(ask.pitch / 12.0);
            let next = laid.at + spacing;
            let speed = 2f64.powf(ask.formant / 12.0);
            let most = self.spacing(marks, laid.mark) / speed;
            let done = next > end - 0.5 * spacing || laid.mark >= last;
            if done {
                return self.meet_copy(marks, laid, last, speed, plan);
            }
            let after = spacing.min(most);
            plan.grains.push(Grain {
                at: laid.at,
                source: mark.at,
                before: laid.before.min(most),
                after,
                speed,
            });
            let mark = self.nearest(marks, next, laid.mark, last);
            laid = Laid {
                at: next,
                mark,
                before: spacing,
                follows_grain: true,
            };
        }
    }

    /// The last grain before the recording goes on as it is, a whole number
    /// of samples from where it was, one period fading into the other.
    fn meet_copy(&mut self, marks: &[Mark], laid: Laid, last: usize, speed: f64, plan: &mut Plan) -> usize {
        let mark = laid.mark.max(last);
        let source = marks[laid.mark].at;
        let shift = (laid.at - source).round();
        let after = self.spacing(marks, laid.mark);
        // Up to half a sample to a whole one: the grain before reaches as
        // much further.
        let nudge = source + shift - laid.at;
        if let Some(grain) = plan
            .grains
            .last_mut()
            .filter(|grain| laid.follows_grain && grain.after == laid.before)
        {
            grain.after += nudge;
        }
        plan.grains.push(Grain {
            at: source + shift,
            source,
            before: (laid.before + nudge).min(after / speed),
            after,
            speed: 1.0,
        });
        (self.copying, self.fade, self.shift) = (source + shift, after, shift as i64);
        mark
    }

    /// From a mark to the next, in samples of the recording.
    fn spacing(&self, marks: &[Mark], n: usize) -> f64 {
        match marks.get(n + 1) {
            Some(next) => next.at - marks[n].at,
            None => marks[n].at - marks[n - 1].at,
        }
    }

    /// The mark whose period is nearest being heard at `at`.
    fn nearest(&self, marks: &[Mark], at: f64, from: usize, last: usize) -> usize {
        let away = |n: usize| (self.asked.heard_at(marks[n].at) - at).abs();
        let mut best = from;
        while best < last && away(best + 1) <= away(best) {
            best += 1;
        }
        best
    }
}

/// Where the next grain goes.
struct Laid {
    at: f64,
    mark: usize,
    /// How far it is after the one before it, or the copy's fade.
    before: f64,
    follows_grain: bool,
}

/// The level at every [`CURVE_HOP`] of the time the notes are heard, each
/// note's eased into over 20 ms; empty when none is asked for.
fn gains(notes: &[Note], frames: usize, rate: f64) -> Vec<f32> {
    if notes.iter().all(|note| note.edit.gain == 0.0) {
        return Vec::new();
    }
    let mut levels = vec![1.0f32; (frames as f64 / rate / CURVE_HOP) as usize + 2];
    let end = levels.len();
    for note in notes {
        let (from, to) = note.plays();
        let point = |seconds: f64| ((seconds / CURVE_HOP).round().max(0.0) as usize).min(end);
        levels[point(from)..point(to)].fill(10f32.powf(note.edit.gain as f32 / 20.0));
    }
    (0..end)
        .map(|n| {
            let near = &levels[n.saturating_sub(2)..(n + 3).min(end)];
            near.iter().sum::<f32>() / near.len() as f32
        })
        .collect()
}

#[test]
fn transition_changes_only_the_voiced_join() {
    use vocal_tuning::{NoteEdit, NoteId};
    let note = |n, start, shift| Note {
        id: NoteId(n),
        start,
        end: start + 0.5,
        sung: 60.0,
        confidence: 1.0,
        edit: NoteEdit { shift, ..NoteEdit::NONE },
    };
    let mut pair = [note(1, 0.0, 0.0), note(2, 0.5, 2.0)];
    let point = |at: f64| (at / CURVE_HOP).round() as usize;
    let mut curve = vec![60.0; point(1.0) + 1];
    let short = asked_curve(&curve, &pair);
    pair[0].edit.transition_ms = 125.0;
    let long = asked_curve(&curve, &pair);
    assert_eq!(short[point(0.42)], 60.0);
    assert!(long[point(0.42)] > 60.0);
    assert_eq!(long[point(0.8)], 62.0);
    curve[point(0.5)] = f32::NAN;
    assert_eq!(asked_curve(&curve, &pair)[point(0.42)], 60.0);
}
