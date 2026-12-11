//! An edit group's judgement, apart from the engine: which of a class's
//! events a grid line claims, and where the fills are.
//!
//! Ported from old Studio's `editing/src/drums.rs` (tests restored from
//! `b79cf3475^`). The drum knowledge it had as code — which piece a name
//! is (`Piece::of`), each piece's bank of twelve slots (`Piece::shift`),
//! the kick as the feet whose moves are variations and the toms as the
//! bank whose arrival is a fill (`Shape::hands`, `reasons`) — is a
//! [`Bank`] read from the preset's `slot_bank` and the [`FillRules`] passed
//! in, with [`FillRules::drums`] holding the old numbers.
//!
//! The grid scan follows 80icio's Perfect Timing! (a REAPER script for
//! exactly this: multitrack drum quantizing by splits and crossfades):
//! one hit for each grid line, the loudest near it, within a
//! **tolerance** — a flam, a bounce, a ring's second peak are not cut on,
//! and a hit nowhere near a line is not cut at all. The hits themselves
//! are the hit markers' (Session's `hits`).
//!
//! Fills are this module's own. A fill is where the drummer leaves the
//! groove, and it is the part of a performance a blanket quantize ruins:
//! it is played against the grid on purpose, often in another
//! subdivision, so its hits are found and left for a hand to edit.

/// An event of the group: when, and how loud against its own class's
/// loudest (dB, 0 the loudest) — so two classes are weighed alike.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroupEvent {
    pub time: f64,
    pub relative_db: f64,
}

/// One hit for each grid line: the loudest within `tolerance` of it —
/// `line_of` gives a time's nearest line. A hit no line claims is left
/// out, and so not cut on.
#[must_use]
pub fn grid_scan(hits: &[GroupEvent], line_of: impl Fn(f64) -> f64, tolerance: f64) -> Vec<GroupEvent> {
    let mut out: Vec<(f64, GroupEvent)> = Vec::new();
    for hit in hits {
        let line = line_of(hit.time);
        if (hit.time - line).abs() > tolerance {
            continue;
        }
        match out.iter_mut().find(|(l, _)| (l - line).abs() < 1e-6) {
            Some((_, kept)) if hit.relative_db > kept.relative_db => *kept = *hit,
            Some(_) => {}
            None => out.push((line, *hit)),
        }
    }
    let mut out: Vec<GroupEvent> = out.into_iter().map(|(_, h)| h).collect();
    out.sort_by(|a, b| a.time.total_cmp(&b.time));
    out
}

/// Which bank of a beat's slots an event counts in, to a fill's eye: the
/// preset's `slot_bank` for its class (old `Piece`: Kick 0, Snare 1, Tom 2,
/// Other 3; `drums.rs:52`). Four banks of twelve slots fit a beat's shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bank(pub u8);

impl Bank {
    /// The last bank; any higher counts in it.
    pub const LAST: u8 = 3;

    /// A class's bank by its label, from the preset (`Piece::of` read
    /// names; the preset names its classes). A label the preset doesn't
    /// know is in the last bank.
    #[must_use]
    pub fn of(preset: &editing::Preset, label: &str) -> Self {
        preset
            .classes
            .iter()
            .find(|c| c.label.as_str().eq_ignore_ascii_case(label))
            .map_or(Self(Self::LAST), |c| Self(c.slot_bank.min(Self::LAST)))
    }

    /// Where its twelve slots start in a beat's shape (`Piece::shift`).
    const fn shift(self) -> u32 {
        let bank = if self.0 > Self::LAST { Self::LAST } else { self.0 };
        bank as u32 * 12
    }
}

/// What makes a beat a fill, besides being busier: which banks only vary
/// the groove when they move (old `Shape::hands`: every bank but the
/// kick's — a kick moved is a variation, a run on the snare is a fill),
/// and the bank whose arrival where the groove has none is a fill by
/// itself, with the word that says so (old `reasons`: the toms, `toms`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FillRules {
    /// Banks whose slots are left out of `different`.
    pub variation_banks: &'static [u8],
    /// A bank the groove doesn't play: its events make a fill, and the word.
    pub arrival: Option<(u8, &'static str)>,
}

impl FillRules {
    /// The drums: the kick (bank 0) only varies, the toms (bank 2) arrive
    /// as a fill, `toms` (`drums.rs:126` `hands`, `:221` `reasons`).
    #[must_use]
    pub const fn drums() -> Self {
        Self {
            variation_banks: &[0],
            arrival: Some((2, "toms")),
        }
    }

    /// No bank special: every slot counts in `different`, nothing arrives.
    #[must_use]
    pub const fn plain() -> Self {
        Self {
            variation_banks: &[],
            arrival: None,
        }
    }

    /// The bits of the banks that count in `different`.
    fn hands_mask(&self) -> u64 {
        let mut mask = u64::MAX;
        for bank in self.variation_banks {
            mask &= !(0xfff_u64 << Bank(*bank).shift());
        }
        mask
    }
}

/// One beat of the song.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beat {
    pub start: f64,
    pub length: f64,
    /// Which beat of its bar, from 0.
    pub in_bar: u32,
}

/// Where in a beat a hit can be: twelve places, so sixteenths and
/// triplets each have their own.
pub const SLOTS: f64 = 12.0;

/// How many bars either side the groove is learned from.
const AROUND_BARS: usize = 8;

/// A stretch of the song played as a fill, with why it was called one.
#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    pub from: f64,
    pub to: f64,
    pub beats: u32,
    /// `busier`, `different` and the rules' arrival word (the drums:
    /// `toms`) — each beat's reasons, merged.
    pub why: Vec<&'static str>,
}

impl Fill {
    /// Whether the hit at `time` is the fill's: a hit belongs to the beat
    /// it is nearest the start of, as [`fills`] counted it, so a landing
    /// pushed a little early is still the next bar's.
    #[must_use]
    pub fn holds(&self, time: f64, beat_length: f64) -> bool {
        let shift = beat_length / SLOTS / 2.0;
        time >= self.from - shift && time < self.to - shift
    }
}

/// What a beat holds: a bit for each piece's slot, and how many hits.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Shape {
    bits: u64,
    count: u32,
}

impl Shape {
    const fn of(self, bank: Bank) -> u64 {
        (self.bits >> bank.shift()) & 0xfff
    }

    /// The slots that count in `different` (the drums: the snare and
    /// toms', the hands — a kick moved is a variation, a run on the snare
    /// is a fill).
    fn hands(self, rules: &FillRules) -> u64 {
        self.bits & rules.hands_mask()
    }
}

/// The fills among `beats` (in order, covering the song), from the
/// group's events by bank.
///
/// A beat is a fill's when, against the groove (the shape most often
/// played at that place in the bar over the eight bars either side), it
/// has events of the rules' arrival bank the groove does not (the drums:
/// toms, `toms`), three or more hits more than
/// it (`busier`), or its hands play another pattern where the groove is
/// steady (`different`). Beats in a row join into one fill; a lone beat
/// that is only `different` is a variation, not a fill.
#[must_use]
pub fn fills(hits: &[(Bank, f64)], beats: &[Beat], rules: &FillRules) -> Vec<Fill> {
    let shapes = shapes(hits, beats);
    let per_bar = beats
        .iter()
        .map(|b| b.in_bar)
        .max()
        .map_or(4, |m| m.saturating_add(1));
    let around = AROUND_BARS.saturating_mul(usize::try_from(per_bar).unwrap_or(4));
    let marked: Vec<Vec<&'static str>> = beats
        .iter()
        .zip(&shapes)
        .enumerate()
        .map(|(i, (beat, shape))| {
            // The groove before and the groove after, apart: a fill
            // leaves both, where a new section's first bars only leave
            // the one before.
            let side = |after: bool| -> Vec<Shape> {
                beats
                    .iter()
                    .zip(&shapes)
                    .enumerate()
                    .filter(|(j, (b, _))| {
                        (*j > i) == after
                            && *j != i
                            && b.in_bar == beat.in_bar
                            && j.abs_diff(i) <= around
                    })
                    .map(|(_, (_, s))| *s)
                    .collect()
            };
            match (mode(&side(false)), mode(&side(true))) {
                (Some(before), Some(after)) => {
                    let later = reasons(*shape, after, rules);
                    reasons(*shape, before, rules)
                        .into_iter()
                        .filter(|w| later.contains(w))
                        .collect()
                }
                (Some(one), None) | (None, Some(one)) => reasons(*shape, one, rules),
                (None, None) => Vec::new(),
            }
        })
        .collect();
    let mut out: Vec<Fill> = Vec::new();
    let mut run: Option<(Beat, Beat, u32, Vec<&'static str>)> = None;
    for entry in beats.iter().zip(&marked).map(Some).chain([None]) {
        match (entry, run.as_mut()) {
            (Some((beat, why)), Some((_, last, count, all))) if !why.is_empty() => {
                *last = *beat;
                *count = count.saturating_add(1);
                for w in why {
                    if !all.contains(w) {
                        all.push(w);
                    }
                }
            }
            (Some((beat, why)), None) if !why.is_empty() => {
                run = Some((*beat, *beat, 1, why.clone()));
            }
            _ => {
                // A lone beat that is only another pattern is a variation.
                if let Some((first, last, count, why)) = run.take()
                    && !(count == 1 && why == ["different"])
                {
                    out.push(Fill {
                        from: first.start,
                        to: last.start + last.length,
                        beats: count,
                        why,
                    });
                }
            }
        }
    }
    out
}

/// Why a beat of `shape` is a fill's, against the `groove` there (and
/// whether that groove is steady) — none when it is not.
fn reasons(shape: Shape, (groove, steady): (Shape, bool), rules: &FillRules) -> Vec<&'static str> {
    let mut why = Vec::new();
    if shape.count == 0 {
        return why;
    }
    if let Some((bank, word)) = rules.arrival
        && shape.of(Bank(bank)) != 0
        && groove.of(Bank(bank)) == 0
    {
        why.push(word);
    }
    if shape.count >= groove.count.saturating_add(3) {
        why.push("busier");
    }
    let (played, usual) = (shape.hands(rules), groove.hands(rules));
    let union = (played | usual).count_ones();
    if steady && union > 0 && f64::from((played & usual).count_ones()) / f64::from(union) < 0.5 {
        why.push("different");
    }
    why
}

/// Each beat's shape: a hit is the beat's it is nearest the start of, by
/// half a slot, and in the slot it is nearest.
fn shapes(hits: &[(Bank, f64)], beats: &[Beat]) -> Vec<Shape> {
    let mut shapes = vec![Shape::default(); beats.len()];
    for &(bank, time) in hits {
        let at = beats.partition_point(|b| b.start - b.length / SLOTS / 2.0 <= time);
        let Some(i) = at.checked_sub(1) else { continue };
        let (Some(beat), Some(shape)) = (beats.get(i), shapes.get_mut(i)) else {
            continue;
        };
        if time >= beat.start + beat.length - beat.length / SLOTS / 2.0 {
            continue;
        }
        let slot = ((time - beat.start) / beat.length * SLOTS)
            .round()
            .clamp(0.0, SLOTS - 1.0);
        let slot = num_traits::ToPrimitive::to_u32(&slot).unwrap_or(0);
        shape.bits |= 1_u64
            .checked_shl(bank.shift().saturating_add(slot))
            .unwrap_or(0);
        shape.count = shape.count.saturating_add(1);
    }
    shapes
}

/// The most common shape, and whether it is steady (played in at least
/// two in five of them).
fn mode(shapes: &[Shape]) -> Option<(Shape, bool)> {
    let mut counts: Vec<(Shape, usize)> = Vec::new();
    for s in shapes {
        match counts.iter_mut().find(|(c, _)| c == s) {
            Some((_, n)) => *n = n.saturating_add(1),
            None => counts.push((*s, 1)),
        }
    }
    let (shape, n) = counts.into_iter().max_by_key(|(_, n)| *n)?;
    Some((shape, n.saturating_mul(5) >= shapes.len().saturating_mul(2)))
}

/// The group's events: every live source's, merged — events within this
/// of each other are one moment (a flam, a kick under a snare: old
/// `KIT_MERGE`).
pub const MOMENT_MERGE: f64 = 0.015;

/// One live class of the group: its label, its bank, its events.
pub type GroupClass = (String, crate::fills::Bank, Vec<crate::fills::GroupEvent>);

/// One moment of the group: when, which classes, how loud the loudest of
/// them against its own.
#[derive(Clone, Debug)]
pub struct Moment {
    pub time: f64,
    pub classes: Vec<String>,
    pub relative_db: f64,
}

/// How much each moment counts when moments are moved as one gesture
/// ([`crate::quantize::hold_gestures`]): its loudness — and, holding the
/// lead class ([`editing::Settings::lead`]), above every other.
pub fn weights(moments: &[Moment], settings: &editing::Settings) -> Vec<f64> {
    /// Past any difference in loudness a group has, dB.
    const LEADS: f64 = 1_000.0;
    let lead = settings.lead.as_ref().map(|c| c.as_str().trim());
    moments
        .iter()
        .map(|m| {
            let leads =
                lead.is_some_and(|lead| m.classes.iter().any(|p| p.eq_ignore_ascii_case(lead)));
            if leads {
                m.relative_db + LEADS
            } else {
                m.relative_db
            }
        })
        .collect()
}

/// The group's moments: one event per grid line (the loudest), or every
/// event with flams merged to their first.
pub fn moments(group: &[GroupClass], scan: Option<(&dyn Fn(f64) -> f64, f64)>) -> Vec<Moment> {
    let mut hits: Vec<(&str, crate::fills::GroupEvent)> = group
        .iter()
        .flat_map(|(name, _, h)| h.iter().map(move |h| (name.as_str(), *h)))
        .collect();
    hits.sort_by(|a, b| a.1.time.total_cmp(&b.1.time));
    let mut out: Vec<Moment> = Vec::new();
    for (name, hit) in &hits {
        match out.last_mut() {
            Some(m) if hit.time - m.time <= MOMENT_MERGE => {
                if !m.classes.iter().any(|p| p == name) {
                    m.classes.push((*name).to_owned());
                }
                m.relative_db = m.relative_db.max(hit.relative_db);
            }
            _ => out.push(Moment {
                time: hit.time,
                classes: vec![(*name).to_owned()],
                relative_db: hit.relative_db,
            }),
        }
    }
    let Some((line_of, tolerance)) = scan else {
        return out;
    };
    let as_hits: Vec<crate::fills::GroupEvent> = out
        .iter()
        .map(|m| crate::fills::GroupEvent {
            time: m.time,
            relative_db: m.relative_db,
        })
        .collect();
    let kept = crate::fills::grid_scan(&as_hits, line_of, tolerance);
    out.retain(|m| kept.iter().any(|k| (k.time - m.time).abs() < 1e-9));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A class's bank in the drums preset: the old `Piece`s are its data.
    fn piece(label: &str) -> Bank {
        Bank::of(&edit_classes_dsp::presets::drums(), label)
    }

    const DRUMS: FillRules = FillRules::drums();

    #[test]
    fn a_grid_line_keeps_its_loudest_and_far_hits_are_left() {
        let line = |t: f64| (t * 8.0).round() / 8.0;
        let hit = |time, relative_db| GroupEvent { time, relative_db };
        let hits = [
            hit(0.99, -12.0), // a flam's grace note
            hit(1.004, -1.0), // its stroke
            hit(1.06, -3.0),  // halfway: no line's
            hit(1.248, -6.0),
        ];
        let kept = grid_scan(&hits, line, 0.03);
        assert_eq!(kept, vec![hits[1], hits[3]]);
    }

    /// `n` bars of 4/4 at 120…
    fn bars(n: u32) -> Vec<Beat> {
        (0..n.saturating_mul(4))
            .map(|i| Beat {
                start: f64::from(i) * 0.5,
                length: 0.5,
                in_bar: i % 4,
            })
            .collect()
    }

    /// …of a rock groove: kick on 1 and 3, snare on 2 and 4.
    fn groove(beats: &[Beat], skip: impl Fn(usize) -> bool) -> Vec<(Bank, f64)> {
        beats
            .iter()
            .enumerate()
            .filter(|(i, _)| !skip(*i))
            .map(|(_, b)| {
                let piece = if b.in_bar % 2 == 0 {
                    piece("Kick")
                } else {
                    piece("Snare")
                };
                (piece, b.start + 0.004)
            })
            .collect()
    }

    #[test]
    fn a_steady_groove_has_no_fills() {
        let beats = bars(12);
        assert!(fills(&groove(&beats, |_| false), &beats, &DRUMS).is_empty());
    }

    /// Bar 8's last two beats are a tom run in sixteenths: one fill, those
    /// two beats, its landing on the next downbeat outside it.
    #[test]
    fn a_tom_run_is_a_fill_and_its_landing_is_not() {
        let beats = bars(12);
        let fill_beats = [30, 31];
        let mut hits = groove(&beats, |i| fill_beats.contains(&i));
        for &i in &fill_beats {
            for k in 0..4 {
                hits.push((piece("Tom 1"), f64::from(k).mul_add(0.125, beats[i].start)));
            }
        }
        let found = fills(&hits, &beats, &DRUMS);
        assert_eq!(found.len(), 1, "{found:?}");
        let fill = &found[0];
        assert!((fill.from - 15.0).abs() < 1e-9 && (fill.to - 16.0).abs() < 1e-9);
        assert!(fill.why.contains(&"toms") && fill.why.contains(&"busier"));
        assert!(fill.holds(15.6, 0.5));
        assert!(
            !fill.holds(15.99, 0.5),
            "a landing pushed early is the next bar's"
        );
    }

    /// A snare run in sixteenths on beat 4 — no toms — is a fill too.
    #[test]
    fn a_snare_run_is_a_fill() {
        let beats = bars(12);
        let mut hits = groove(&beats, |i| i == 23);
        for k in 0..4 {
            hits.push((piece("Snare"), f64::from(k).mul_add(0.125, beats[23].start)));
        }
        let found = fills(&hits, &beats, &DRUMS);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].beats, 1);
    }

    /// A new section's busier groove is a new groove, not eight bars of
    /// fill: its first bars are like the ones after them.
    #[test]
    fn a_new_groove_is_not_a_fill() {
        let beats = bars(16);
        let mut hits = groove(&beats, |_| false);
        for beat in beats.iter().skip(32).filter(|b| b.in_bar == 1) {
            for k in 1..4 {
                hits.push((piece("Snare"), f64::from(k).mul_add(0.125, beat.start)));
            }
        }
        assert!(
            fills(&hits, &beats, &DRUMS).is_empty(),
            "{:?}",
            fills(&hits, &beats, &DRUMS)
        );
    }

    /// A kick moved off the beat is a variation of the groove, not a fill.
    #[test]
    fn a_moved_kick_is_not_a_fill() {
        let beats = bars(12);
        let mut hits = groove(&beats, |i| i == 20);
        hits.push((piece("Kick"), beats[20].start + 0.25));
        assert!(fills(&hits, &beats, &DRUMS).is_empty());
    }
}
