//! The master's loudness along the song: its short-term reading kept by
//! where in the song it was heard, so a part played again is measured again
//! and the rest stays, and drawn as one curve with the song's length.

/// Readings a second of the song: enough for a 3 s window.
pub const PER_SECOND: f64 = 4.0;

/// Quieter than this, LUFS, nothing was heard (the meters' own gate).
pub const GATE: f32 = -70.0;

/// The short-term loudness heard at each part of the song.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct History {
    heard: Vec<Option<f32>>,
    last: Option<usize>,
}

impl History {
    /// `short_term` LUFS heard with the playhead at `seconds`. Parts passed
    /// since the last reading (a slow frame) take it too; a jump doesn't.
    /// Whether anything changed.
    pub fn hear(&mut self, seconds: f64, short_term: f32) -> bool {
        if !seconds.is_finite() || seconds < 0.0 {
            return false;
        }
        let at = (seconds * PER_SECOND) as usize;
        let from = match self.last {
            Some(last) if last == at => return false,
            Some(last) if last < at && at - last <= PER_SECOND as usize => last + 1,
            _ => at,
        };
        self.last = Some(at);
        if self.heard.len() <= at {
            self.heard.resize(at + 1, None);
        }
        self.heard[from..=at].fill(Some(short_term).filter(|lufs| *lufs > GATE));
        true
    }

    /// A loudness known all along the song: `lufs` read every `each` seconds.
    #[must_use]
    pub fn known(each: f64, lufs: &[f64]) -> History {
        let readings = (lufs.len() as f64 * each * PER_SECOND).ceil().max(0.0) as usize;
        let at = |reading: usize| {
            lufs.get((reading as f64 / PER_SECOND / each) as usize)
                .map(|lufs| *lufs as f32)
                .filter(|lufs| *lufs > GATE)
        };
        History {
            heard: (0..readings).map(at).collect(),
            last: None,
        }
    }

    /// How far `reference` is moved to be as loud as this, dB: both taken
    /// over the parts where both were heard. None under three seconds of them.
    #[must_use]
    pub fn to_match(&self, reference: &History) -> Option<f64> {
        let power = |lufs: f32| 10_f64.powf(f64::from(lufs) / 10.0);
        let both = self
            .heard
            .iter()
            .zip(&reference.heard)
            .filter_map(|(mix, reference)| Some((power((*mix)?), power((*reference)?))));
        let (parts, mix, reference) = both.fold((0, 0.0, 0.0), |(parts, mix, reference), (a, b)| (parts + 1, mix + a, reference + b));
        (f64::from(parts) >= 3.0 * PER_SECOND).then(|| 10.0 * (mix / reference).log10())
    }

    /// Everything heard forgotten.
    pub fn clear(&mut self) {
        *self = History::default();
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.heard.iter().all(Option::is_none)
    }

    /// The loudest heard in each of `columns` equal parts of a song
    /// `length` seconds long; none where nothing was.
    #[must_use]
    pub fn curve(&self, columns: usize, length: f64) -> Vec<Option<f32>> {
        let each = length * PER_SECOND / columns.max(1) as f64;
        (0..columns)
            .map(|column| {
                let (from, to) = ((column as f64 * each) as usize, ((column + 1) as f64 * each).ceil() as usize);
                let part = self.heard.get(from.min(self.heard.len())..to.min(self.heard.len()))?;
                part.iter().flatten().copied().reduce(f32::max)
            })
            .collect()
    }
}

/// Where a loudness is on a graph from `low` to `high` LUFS, 0 at the
/// bottom to 1.
#[must_use]
pub fn height(lufs: f32, low: f32, high: f32) -> f64 {
    f64::from((lufs - low) / (high - low)).clamp(0.0, 1.0)
}

/// The curve as an SVG path over `width` by `tall`: one line for each
/// unbroken run.
#[must_use]
pub fn path(curve: &[Option<f32>], (low, high): (f32, f32), (width, tall): (f64, f64)) -> String {
    use std::fmt::Write as _;
    let step = width / curve.len().max(1) as f64;
    let mut out = String::new();
    let mut drawing = false;
    for (column, lufs) in curve.iter().enumerate() {
        let Some(lufs) = lufs else {
            drawing = false;
            continue;
        };
        let (x, y) = ((column as f64 + 0.5) * step, tall * (1.0 - height(*lufs, low, high)));
        let _ = write!(out, "{}{x:.1},{y:.1} ", if drawing { "L" } else { "M" });
        drawing = true;
    }
    out
}

/// A loudness as it reads: one decimal, or `–` for none.
#[must_use]
pub fn said(lufs: f32) -> String {
    if lufs > GATE { format!("{lufs:.1}") } else { "–".to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_played_again_is_measured_again_and_the_rest_stays() {
        let mut history = History::default();
        for tick in 0..40 {
            history.hear(f64::from(tick) * 0.25, -14.0);
        }
        history.hear(5.0, -10.0);
        let curve = history.curve(10, 10.0);
        assert_eq!((curve[4], curve[5], curve[6]), (Some(-14.0), Some(-10.0), Some(-14.0)));
    }

    #[test]
    fn a_jump_leaves_a_gap_and_a_slow_frame_doesnt() {
        let mut history = History::default();
        history.hear(0.0, -20.0);
        history.hear(0.9, -18.0);
        history.hear(8.0, -12.0);
        let curve = history.curve(10, 10.0);
        assert_eq!((curve[0], curve[4], curve[8]), (Some(-18.0), None, Some(-12.0)));
        assert_eq!(path(&curve, (-40.0, 0.0), (100.0, 40.0)).matches('M').count(), 2, "two runs");
    }

    #[test]
    fn a_reference_is_matched_over_the_parts_both_were_heard_in() {
        // The reference: a quiet verse, then a chorus 10 dB louder.
        let reference = History::known(1.0, &[&[-20.0; 20][..], &[-10.0; 20][..]].concat());
        let mut mix = History::default();
        for tick in 0..20 {
            mix.hear(25.0 + f64::from(tick) * 0.25, -14.0);
        }
        let db = mix.to_match(&reference).expect("five seconds of the chorus");
        assert!((db + 4.0).abs() < 1e-3, "against the chorus alone: {db}");
        assert_eq!(History::default().to_match(&reference), None, "nothing of the mix heard");
        assert_eq!(mix.to_match(&History::known(1.0, &[-200.0; 40])), None, "a silent reference");
    }

    #[test]
    fn silence_is_nothing_heard() {
        let mut history = History::default();
        history.hear(1.0, -200.0);
        assert!(history.is_empty());
        assert_eq!((said(-200.0), said(-13.96)), ("–".to_owned(), "-14.0".to_owned()));
    }

    #[test]
    fn a_curve_reaches_the_songs_end_only_as_far_as_it_was_heard() {
        let mut history = History::default();
        history.hear(1.0, -9.0);
        assert_eq!(history.curve(4, 400.0), [Some(-9.0), None, None, None]);
        assert_eq!(history.curve(0, 0.0), []);
    }
}
