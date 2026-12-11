//! Flags put on events at detection, for a plan and a person both to see
//! (old `engine-edit/src/hit_flags.rs` at `6985ad98f`, with its tests).
//!
//! **False doubles** — one stroke read twice — are flagged, never removed:
//!
//! - a key-only event within [`REPEAT_WITHIN`] after an event of its own
//!   class and [`REPEAT_DB`] or more quieter (the key track firing twice;
//!   Unbreakable's snare trigger did it 24–46 ms after, 7–15 dB down);
//! - an event heard only on its signal track, unsure, within
//!   [`BLEED_WITHIN`] of a louder event of **another class sharing its
//!   lane** (that class bleeding onto its source). The old rule said "a
//!   tom beside another tom" by the name (`hit_flags.rs:68` `is_tom`); the
//!   drums preset puts every tom in one `Toms` lane, so the general rule
//!   gives the same.
//!
//! The flag is the event's note (`false-double: …`), so a hand can clear
//! it; [`editing::Flag::FalseDouble`] is the same fact as a flag.

use editing::{ClassLabel, Preset};

/// A key-only event this soon after its own class's…
pub const REPEAT_WITHIN: f64 = 0.050;
/// …and this much quieter is the key firing twice.
pub const REPEAT_DB: f64 = 6.0;
/// A signal-only event this near a louder event of a class sharing its lane…
pub const BLEED_WITHIN: f64 = 0.015;
/// …this much quieter is that class's bleed.
pub const BLEED_DB: f64 = 6.0;

/// The flag's name, and how an event's note starts when it has it.
pub const FALSE_DOUBLE: &str = "false-double";

/// A detected event, as the flags need it.
#[derive(Clone, Copy, Debug)]
pub struct Stroke<'a> {
    pub class: &'a str,
    /// Seconds (any one clock for all of them).
    pub time: f64,
    pub peak_db: f64,
    /// Heard by its class's key track (old `from_trigger`).
    pub from_key: bool,
    /// Heard by a signal track (old `from_mic`).
    pub from_signal: bool,
    pub unsure: bool,
}

/// Why an event is a false double.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The key track fired again just after its own event (old `TriggerRepeat`).
    KeyRepeat,
    /// Another class of its lane on this one's source (old `TomBleed`).
    LaneBleed,
}

impl Why {
    /// The event's note that says so.
    #[must_use]
    pub fn note(self) -> String {
        match self {
            Self::KeyRepeat => format!("{FALSE_DOUBLE}: the key again, under {REPEAT_DB} dB below its event"),
            Self::LaneBleed => format!("{FALSE_DOUBLE}: another class of its lane on this one's source"),
        }
    }
}

/// Whether an event's note flags it as a false double.
#[must_use]
pub fn is_false_double(note: &str) -> bool {
    note.starts_with(FALSE_DOUBLE)
}

/// The lane `class` shares with other detected classes, if it shares one.
fn shared_lane<'a>(preset: &'a Preset, class: &str) -> Option<&'a ClassLabel> {
    let spec = preset.classes.iter().find(|c| c.label.as_str() == class)?;
    spec.lane.as_ref().filter(|_| spec.detects)
}

/// The false doubles among `strokes` (one take's, every class, any order):
/// each one's index and why. `preset` says which classes share a lane.
#[must_use]
pub fn false_doubles(strokes: &[Stroke<'_>], preset: &Preset) -> Vec<(usize, Why)> {
    let mut order: Vec<usize> = (0..strokes.len()).collect();
    order.sort_by(|a, b| strokes[*a].time.total_cmp(&strokes[*b].time));
    let mut out = Vec::new();
    for (k, &i) in order.iter().enumerate() {
        let s = &strokes[i];
        let repeat = s.from_key
            && !s.from_signal
            && order[..k]
                .iter()
                .rev()
                .map(|&j| &strokes[j])
                .take_while(|o| s.time - o.time <= REPEAT_WITHIN)
                .any(|o| o.class == s.class && o.peak_db - s.peak_db >= REPEAT_DB);
        if repeat {
            out.push((i, Why::KeyRepeat));
            continue;
        }
        let lane = shared_lane(preset, s.class);
        let bleed = lane.is_some()
            && s.from_signal
            && !s.from_key
            && s.unsure
            && strokes.iter().any(|o| {
                o.class != s.class
                    && shared_lane(preset, o.class) == lane
                    && (o.time - s.time).abs() <= BLEED_WITHIN
                    && o.peak_db - s.peak_db >= BLEED_DB
            });
        if bleed {
            out.push((i, Why::LaneBleed));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use edit_classes_dsp::presets::drums;
    use editing::ClassSpec;

    use super::*;

    fn stroke(class: &str, time: f64, peak_db: f64, key: bool, signal: bool) -> Stroke<'_> {
        Stroke {
            class,
            time,
            peak_db,
            from_key: key,
            from_signal: signal,
            unsure: false,
        }
    }

    #[test]
    fn a_trigger_firing_twice_is_a_false_double() {
        let strokes = [
            stroke("Snare", 1.000, -15.0, true, true),
            // 30 ms after, trigger only, 9 dB down: the trigger again.
            stroke("Snare", 1.030, -24.0, true, false),
            // 30 ms after, but heard by the mic too: a flam, kept.
            stroke("Snare", 2.000, -15.0, true, true),
            stroke("Snare", 2.030, -24.0, true, true),
            // Trigger only but only 3 dB down: a real stroke.
            stroke("Snare", 3.000, -15.0, true, true),
            stroke("Snare", 3.030, -18.0, true, false),
            // Trigger only, 9 dB down, but 70 ms after: a real stroke.
            stroke("Snare", 4.000, -15.0, true, true),
            stroke("Snare", 4.070, -24.0, true, false),
            // Another drum's stroke before it does not count.
            stroke("Kick", 5.000, -10.0, true, true),
            stroke("Snare", 5.020, -24.0, true, false),
        ];
        assert_eq!(false_doubles(&strokes, &drums()), vec![(1, Why::KeyRepeat)]);
    }

    #[test]
    fn a_tom_heard_only_on_its_mic_beside_a_louder_tom_is_bleed() {
        let mut bleed = stroke("Tom 4", 1.004, -36.0, false, true);
        bleed.unsure = true;
        let mut sure = stroke("Tom 4", 2.004, -36.0, false, true);
        sure.unsure = false;
        let mut far = stroke("Tom 4", 3.030, -36.0, false, true);
        far.unsure = true;
        let strokes = [
            stroke("Tom 3", 1.0, -18.0, true, true),
            bleed,
            stroke("Tom 3", 2.0, -18.0, true, true),
            sure,
            stroke("Tom 3", 3.0, -18.0, true, true),
            far,
        ];
        assert_eq!(false_doubles(&strokes, &drums()), vec![(1, Why::LaneBleed)]);
    }

    #[test]
    fn the_flag_is_the_note() {
        assert!(is_false_double(&Why::KeyRepeat.note()));
        assert!(is_false_double(&Why::LaneBleed.note()));
        assert!(!is_false_double("on a written note"));
    }

    /// Two click tracks, `Left` and `Right`, one class each sharing a lane:
    /// the same rules, no drum word anywhere.
    #[test]
    fn clicks_on_two_tracks_are_flagged_by_the_same_rules() {
        let lane = Some(ClassLabel::new("Clicks"));
        let preset = Preset {
            name: "clicks".into(),
            classes: vec![
                ClassSpec {
                    lane: lane.clone(),
                    ..ClassSpec::new("Click Left")
                },
                ClassSpec {
                    lane,
                    ..ClassSpec::new("Click Right")
                },
            ],
            ..Preset::default()
        };
        let mut faint = stroke("Click Right", 1.005, -30.0, false, true);
        faint.unsure = true;
        let strokes = [
            stroke("Click Left", 1.0, -6.0, true, true),
            faint,
            stroke("Click Left", 2.0, -6.0, true, true),
            stroke("Click Left", 2.02, -20.0, true, false),
        ];
        assert_eq!(false_doubles(&strokes, &preset), vec![(1, Why::LaneBleed), (3, Why::KeyRepeat)]);
        // With no shared lane, nothing bleeds.
        assert_eq!(false_doubles(&strokes, &Preset::plain()), vec![(3, Why::KeyRepeat)]);
    }
}
