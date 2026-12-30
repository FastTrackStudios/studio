//! What a reverb's panel knows of its tail beyond the feeds: the tail as it
//! was, running off into the distance and dying there, and its decay and
//! pre-delay as places on the picture's axis of time, which a hand can move,
//! with where its decay bands stand on it.

use std::collections::VecDeque;
use std::sync::{Arc, PoisonError, RwLock};

use effect_face::{DEFAULT_TEMPO, Edit, Held, nearest_note, note_beats, tempo};
use frame::surface::runtime::{CurveInputs, Series};
use parameters::Parameter;
use reverb::live::{FIRST_SHOWN, POINTS, RIDGES, SHOWN_S, SOONEST_S};
use reverb::{DECAY_BANDS, id};

/// The addresses of the decay and of the pre-delay as heights on the axis, 0
/// at its foot and 1 at its top. [`RESET`] is neither: a double click.
pub const RING: &str = "reverb/ring";
pub const WAIT: &str = "reverb/wait";
pub const RESET: f64 = -1.0;
/// The addresses, by a band's number, of the height on the axis at its
/// frequency without the bands, where one that changes nothing stands, and
/// of how long it rings there with them, s.
pub const REST: &str = "reverb/rest_";
pub const RINGS: &str = "reverb/rings_";
/// The address of how long the tail rings altogether, s.
pub const OVERALL: &str = "reverb/rings_all";
/// The address of a number that is another one each time the tail was worked
/// out anew: what draws it ([`RING_LINE`]) reads this and no feed, and so
/// stands still while the reverb plays.
pub const TOLD: &str = "reverb/told";
const TOLDS: u32 = 1000;
/// The address of which of [`SHOWN_S`] is shown.
pub const SHOWN: &str = "reverb/show";

/// The provider of the sound running off, in a face's document. Its inputs:
/// feed `tail_past`. Its lines, over the frequencies, on the axis: `ridge_0`
/// (now) and on.
pub const NAME: &str = "reverb.tail";
/// The provider of how long each frequency rings, on the axis. Its inputs:
/// values `show` and `told` ([`TOLD`]).
pub const RING_LINE: &str = "reverb.ring";
/// How much farther than its ends a ridge goes on.
const PAST_THE_END: f64 = 1.1;
/// How tall the loudest ridge stands on the axis.
const TALL: f64 = 0.3;

/// The band of a spectrum's values, Hz.
const LOW_HZ: f64 = 20.0;
const HIGH_HZ: f64 = 20_000.0;
/// What stands on the ground, and as tall as can be, dB.
const FLOOR_DB: f64 = -84.0;
const TOP_DB: f64 = -22.0;
/// A space that doesn't say how long it can ring, s.
const ANY_SPACE: (f64, f64) = (0.2, 12.0);

/// The effect's values, each its default where it isn't held.
struct Values<'a> {
    held: &'a Held,
    all: &'a [Parameter],
}

impl Values<'_> {
    fn default(&self, id: &str) -> f64 {
        let named = |p: &&Parameter| matches!(&p.id, parameters::ParameterId::Name(n) if n == id);
        self.all.iter().find(named).map_or(0.0, |p| p.default)
    }

    fn get(&self, id: &str) -> f64 {
        self.held.get(id).copied().unwrap_or_else(|| self.default(id))
    }

    fn on(&self, id: &str) -> bool {
        self.get(id) >= 0.5
    }

    fn note_s(&self, id: &str) -> f64 {
        note_beats(self.get(id)) * self.beat_s()
    }

    fn beat_s(&self) -> f64 {
        60.0 / if self.held.is_empty() { DEFAULT_TEMPO } else { tempo(self.held) }
    }
}

/// Whether what `address` shows is worked out here.
pub(crate) fn is_place(address: &str) -> bool {
    [RING, WAIT, OVERALL, TOLD].contains(&address) || address.starts_with(REST) || address.starts_with(RINGS)
}

/// Where `seconds` is on the axis up to `shown` seconds.
fn height(seconds: f64, shown: f64) -> f64 {
    (seconds.max(1e-6) / SOONEST_S).ln() / (shown / SOONEST_S).ln()
}

/// The time at `height` on the axis.
fn seconds(height: f64, shown: f64) -> f64 {
    SOONEST_S * (shown / SOONEST_S).powf(height)
}

/// The sound of the reverb at one moment.
struct Moment {
    /// Which one it is, from the first.
    number: u64,
    /// When, ms.
    at: f64,
    /// Its level at each of [`POINTS`] frequencies, dB.
    levels: Vec<f64>,
}

/// How long the tail rings at each of a spectrum's frequencies, s: the
/// panel's, and its drawing's.
type Curve = Arc<RwLock<Vec<f64>>>;

/// A reverb's tail, as its panel has heard it.
pub(crate) struct Tail {
    parameters: Vec<Parameter>,
    /// The shortest and longest decay the space has.
    span: (f64, f64),
    /// How long it rings at each of a spectrum's frequencies, and how long
    /// without its decay bands.
    curve: Curve,
    plain: Vec<f64>,
    /// How long it rings altogether, s, and how many times that was told.
    overall: f64,
    told: u32,
    /// The latest first.
    past: VecDeque<Moment>,
    /// How many moments there have been.
    heard: u64,
    /// Whether the sound that was runs off into the distance. Without, only
    /// the one there is now is shown.
    pub runs_off: bool,
}

impl Tail {
    pub fn new() -> Tail {
        Tail {
            parameters: reverb::parameters(),
            span: ANY_SPACE,
            curve: Curve::default(),
            plain: Vec::new(),
            overall: 0.0,
            told: 0,
            past: VecDeque::new(),
            heard: 0,
            runs_off: true,
        }
    }

    fn values<'a>(&'a self, held: &'a Held) -> Values<'a> {
        Values {
            held,
            all: &self.parameters,
        }
    }

    /// What [`RING_LINE`] draws of it.
    pub fn line(&self) -> impl Fn(&CurveInputs) -> Vec<Series> + Send + Sync + 'static {
        let curve = Arc::clone(&self.curve);
        move |inputs| {
            let most = shown_s(inputs.or("show", FIRST_SHOWN as f64));
            let curve = curve.read().unwrap_or_else(PoisonError::into_inner);
            let heights = curve.iter().map(|s| height(*s, most).clamp(-0.05, 1.1));
            vec![Series::new("ring", over_frequencies(heights.collect()))]
        }
    }

    /// The decay and the pre-delay on the axis, `shown` of [`SHOWN_S`], and
    /// what else is known of the tail as a whole.
    pub fn places(&self, held: &Held, shown: f64) -> [(&'static str, f64); 4] {
        let (ring, wait) = self.times(held);
        let most = shown_s(shown);
        let on_the_axis = |s: f64| height(s, most).clamp(0.0, 1.0);
        [
            (RING, on_the_axis(ring)),
            (WAIT, on_the_axis(wait)),
            (OVERALL, self.overall),
            (TOLD, f64::from(self.told)),
        ]
    }

    fn times(&self, held: &Held) -> (f64, f64) {
        let v = self.values(held);
        let (shortest, longest) = self.span;
        let decay = match v.get(id::DECAY_MODE).round() as i64 {
            1 => v.get(id::DECAY_TIME).clamp(shortest, longest),
            2 => v.note_s(id::DECAY_NOTE).clamp(shortest, longest),
            _ => shortest * (longest / shortest).powf(v.get(id::DECAY)),
        };
        let ring = if v.on(id::FREEZE) {
            f64::INFINITY
        } else {
            decay * v.get(id::DECAY_RATE_ALL)
        };
        let wait = if v.on(id::PREDELAY_SYNC) {
            v.note_s(id::PREDELAY_NOTE)
        } else {
            v.get(id::PREDELAY) / 1000.0
        };
        (ring, wait)
    }

    /// T60 and pre-delay in seconds. Before the first engine reading use
    /// the same parameter, tempo and space range as the full editor.
    pub(crate) fn row_times(&self, held: &Held) -> (f64, f64) {
        let (ring, wait) = self.times(held);
        (
            if ring.is_finite() && self.overall > 0. {
                self.overall
            } else {
                ring
            },
            wait,
        )
    }

    /// Where each decay band stands and how long it rings there, `shown` of
    /// [`SHOWN_S`].
    pub fn bands(&self, held: &Held, shown: f64) -> Vec<(String, f64)> {
        let v = self.values(held);
        let curve = self.curve();
        (0..DECAY_BANDS)
            .flat_map(move |band| {
                let hz = v.get(&reverb::band_id(id::DECAY_FREQ, band));
                let rest = height(at_hz(&self.plain, hz), shown_s(shown));
                [(REST, rest), (RINGS, at_hz(&curve, hz))].map(|(address, value)| (format!("{address}{}", band + 1), value))
            })
            .collect()
    }

    /// The parameter [`RING`] or [`WAIT`] is the place of, by its address:
    /// what a value typed there is.
    pub fn parameter(&self, address: &str, held: &Held) -> Option<String> {
        let v = self.values(held);
        let id = match address {
            RING => [id::DECAY, id::DECAY_TIME, id::DECAY_NOTE][v.get(id::DECAY_MODE).round().clamp(0.0, 2.0) as usize],
            WAIT if v.on(id::PREDELAY_SYNC) => id::PREDELAY_NOTE,
            WAIT => id::PREDELAY,
            _ => return None,
        };
        Some(format!("reverb/{id}"))
    }

    /// The edits for [`RING`] or [`WAIT`] moved to `to`: of what is playing,
    /// a share, a time or the nearest note. None where it already stands: a
    /// press on what is past the axis's end changes nothing.
    pub fn moved(&self, address: &str, to: f64, held: &Held, shown: f64) -> Option<Vec<Edit>> {
        let v = self.values(held);
        let mut places = self.places(held, shown).into_iter();
        if places.any(|(place, at)| place == address && (at - to).abs() < 1e-6) {
            return Some(Vec::new());
        }
        let to_s = seconds(to, shown_s(shown));
        let note = |s: f64| nearest_note(s / v.beat_s());
        let (id, value) = match address {
            RING => {
                let (shortest, longest) = self.span;
                let s = (to_s / v.get(id::DECAY_RATE_ALL)).clamp(shortest, longest);
                match v.get(id::DECAY_MODE).round() as i64 {
                    1 => (id::DECAY_TIME, s),
                    2 => (id::DECAY_NOTE, note(s)),
                    _ => (id::DECAY, (s / shortest).ln() / (longest / shortest).ln()),
                }
            }
            WAIT if v.on(id::PREDELAY_SYNC) => (id::PREDELAY_NOTE, note(to_s)),
            // Its foot is none at all.
            WAIT if to <= 0.0 => (id::PREDELAY, 0.0),
            WAIT => (id::PREDELAY, (to_s * 1000.0).min(reverb::MAX_PREDELAY_S * 1000.0)),
            _ => return None,
        };
        let value = if to <= RESET { v.default(id) } else { value };
        Some(vec![(id.to_string(), value)])
    }

    /// Takes in `values` of `feed` at `t` ms; what [`reverb::live::PAST`] is then, if it
    /// moved on.
    pub fn hear(&mut self, feed: &str, values: &[f64], t: f64, shown: f64) -> Option<Vec<f64>> {
        match (feed, values) {
            ("tail_span", [shortest, longest]) if *shortest > 0.0 && longest > shortest => self.span = (*shortest, *longest),
            ("tail_curve", curve) if *curve != **self.curve() => {
                curve.clone_into(&mut self.curve.write().unwrap_or_else(PoisonError::into_inner));
                self.told = (self.told + 1) % TOLDS;
            }
            ("tail_seconds", [overall]) => self.overall = *overall,
            ("tail_plain", curve) => curve.clone_into(&mut self.plain),
            ("spectrum_wet", levels) if !levels.is_empty() => {
                self.keep(t, smooth(levels), shown_s(shown) * 1000.0);
                return Some(self.ridges(t, shown));
            }
            _ => {}
        }
        None
    }

    fn curve(&self) -> std::sync::RwLockReadGuard<'_, Vec<f64>> {
        self.curve.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps `levels`, and of what came before no more than the picture
    /// tells apart: every second moment from about half a second ago, every
    /// fourth from twice that, and so on.
    fn keep(&mut self, t: f64, levels: Vec<f64>, most_ms: f64) {
        if self.past.front().is_some_and(|m| m.at > t) {
            self.past.clear();
        }
        self.heard += 1;
        self.past.push_front(Moment {
            number: self.heard,
            at: t,
            levels,
        });
        self.past.retain(|m| {
            let age = t - m.at;
            let one_in = 1_u64 << (age / 500.0).max(1.0).log2().ceil() as u32;
            age <= most_ms * 1.2 && m.number.is_multiple_of(one_in)
        });
    }

    /// How high each ridge stands now: its moment's level, less what has
    /// died away since.
    fn ridges(&self, t: f64, shown: f64) -> Vec<f64> {
        let curve = self.curve();
        // How long it rings at each point, s.
        let ring: Vec<f64> = (0..POINTS).map(|p| at_hz(&curve, hz_at(p, POINTS)).max(0.01)).collect();
        (0..RIDGES)
            .flat_map(|k| {
                let age = if k == 0 { 0.0 } else { ridge_s(k, shown) };
                let at = t - age * 1000.0;
                let shows = k == 0 || self.runs_off;
                let moment = (self.past.iter().find(|m| m.at <= at)).filter(|m| shows && at - m.at < 400.0 + 200.0 * age);
                let ring = &ring;
                (0..POINTS).map(move |p| {
                    let level = moment.map_or(f64::NEG_INFINITY, |m| m.levels[p]) - 60.0 * age / ring[p];
                    ((level - FLOOR_DB) / (TOP_DB - FLOOR_DB)).clamp(0.0, 1.0).powf(1.35)
                })
            })
            .collect()
    }
}

/// `curve` (a value at each of a spectrum's frequencies) at `hz`; how long
/// any space rings before one is told.
fn at_hz(curve: &[f64], hz: f64) -> f64 {
    let [.., _] = curve else { return 2.0 };
    let last = curve.len() - 1;
    let at = ((hz / LOW_HZ).max(1e-9).ln() / (HIGH_HZ / LOW_HZ).ln()).clamp(0.0, 1.0) * last as f64;
    let (below, part) = (at.floor() as usize, at.fract());
    curve[below] + (curve[(below + 1).min(last)] - curve[below]) * part
}

/// The frequency of value `i` of `n`: the first is the lowest there is and
/// the last the highest.
fn hz_at(i: usize, n: usize) -> f64 {
    LOW_HZ * (HIGH_HZ / LOW_HZ).powf(i as f64 / (n.max(2) - 1) as f64)
}

/// How long ago ridge `k`'s moment was.
fn ridge_s(k: usize, shown: f64) -> f64 {
    seconds(ridge_height(k), shown_s(shown))
}

/// Where ridge `k` stands on the axis.
fn ridge_height(k: usize) -> f64 {
    k as f64 / RIDGES as f64
}

fn shown_s(shown: f64) -> f64 {
    let i = if shown.is_finite() {
        shown.round().max(0.0) as usize
    } else {
        FIRST_SHOWN
    };
    SHOWN_S[i.min(SHOWN_S.len() - 1)]
}

/// `levels` at [`POINTS`] frequencies, each the power around it, what is
/// nearest the most, a sixth of an octave either way.
fn smooth(levels: &[f64]) -> Vec<f64> {
    let last = levels.len() - 1;
    let reach = (last as f64 / (HIGH_HZ / LOW_HZ).log2() / 6.0).max(1.0);
    let power: Vec<f64> = levels.iter().map(|db| 10.0_f64.powf(db / 10.0)).collect();
    (0..POINTS)
        .map(|p| {
            let middle = p as f64 / (POINTS - 1) as f64 * last as f64;
            let first = (middle - reach).ceil().max(0.0) as usize;
            let end = ((middle + reach).floor() as usize).min(last);
            let (sum, all) = (first..=end).fold((0.0, 0.0), |(sum, all), i| {
                let away = (i as f64 - middle) / reach;
                let part = (1.0 - away * away).powi(2);
                (sum + part * power[i], all + part)
            });
            10.0 * (sum / all.max(1e-12)).max(1e-12).log10()
        })
        .collect()
}

/// `values` from the lowest frequency to the highest.
fn over_frequencies(values: Vec<f64>) -> Vec<(f64, f64)> {
    let n = values.len();
    values.into_iter().enumerate().map(|(i, v)| (hz_at(i, n), v)).collect()
}

/// See [`NAME`].
#[must_use]
pub fn tail(inputs: &CurveInputs) -> Vec<Series> {
    let Some(past) = inputs.feeds.get("tail_past") else {
        return Vec::new();
    };
    let rows = past.values.chunks_exact(POINTS).enumerate();
    rows.map(|(k, row)| {
        let foot = ridge_height(k);
        // Farther off, smaller.
        let tall = TALL * (1.0 - 0.45 * foot);
        let seen = row.iter().any(|h| *h > 0.01);
        let points = if seen {
            let mut points = over_frequencies(row.iter().map(|h| foot + tall * h).collect());
            // On past both ends: its outline's sides are out of sight.
            let (first, last) = (points[0].1, points[POINTS - 1].1);
            points.insert(0, (LOW_HZ / PAST_THE_END, first));
            points.push((HIGH_HZ * PAST_THE_END, last));
            points
        } else {
            Vec::new()
        };
        Series::new(format!("ridge_{k}"), points)
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame::surface::proto::Axis;
    use frame::surface::runtime::FeedValues;

    fn held(pairs: &[(&str, f64)]) -> Held {
        pairs.iter().map(|(id, v)| ((*id).to_string(), *v)).collect()
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} is not {b}");
    }

    /// Where the decay is, s, on the axis up to 8 s.
    fn ring_s(tail: &Tail, held: &Held) -> f64 {
        seconds(tail.places(held, 1.0)[0].1, 8.0)
    }

    #[test]
    fn the_decay_is_on_the_axis_whichever_way_it_is_set() {
        let mut tail = Tail::new();
        tail.hear("tail_span", &[0.4, 6.4], 0.0, 1.0);
        close(ring_s(&tail, &held(&[(id::DECAY, 0.5)])), 1.6);
        close(ring_s(&tail, &held(&[(id::DECAY_MODE, 1.0), (id::DECAY_TIME, 3.0)])), 3.0);
        // No longer than the space can ring.
        close(ring_s(&tail, &held(&[(id::DECAY_MODE, 1.0), (id::DECAY_TIME, 60.0)])), 6.4);
        // A half note at 60, and twice as long over everything.
        let note = held(&[(id::DECAY_MODE, 2.0), (id::DECAY_NOTE, 3.0), (effect_face::TEMPO, 60.0)]);
        close(ring_s(&tail, &note), 2.0);
        close(ring_s(&tail, &held(&[(id::DECAY, 0.5), (id::DECAY_RATE_ALL, 2.0)])), 3.2);
        assert_eq!(tail.places(&held(&[(id::FREEZE, 1.0)]), 1.0)[0].1, 1.0, "for ever");
    }

    #[test]
    fn moving_the_decay_writes_what_is_playing_and_lands_where_it_was_put() {
        let mut tail = Tail::new();
        tail.hear("tail_span", &[0.4, 6.4], 0.0, 1.0);
        for mode in [0.0, 1.0] {
            let mut now = held(&[(id::DECAY_MODE, mode), (id::DECAY_RATE_ALL, 1.5)]);
            let edits = tail.moved(RING, height(2.0, 8.0), &now, 1.0).unwrap();
            assert_eq!(edits[0].0, [id::DECAY, id::DECAY_TIME][mode as usize]);
            now.extend(edits);
            close(ring_s(&tail, &now), 2.0);
        }
        let bars = held(&[(id::DECAY_MODE, 2.0), (effect_face::TEMPO, 120.0)]);
        assert_eq!(
            tail.moved(RING, height(1.1, 8.0), &bars, 1.0).unwrap(),
            [(id::DECAY_NOTE.to_string(), 3.0)]
        );
        let first = reverb::parameters().iter().find(|p| p.id == id::DECAY.into()).unwrap().default;
        assert_eq!(
            tail.moved(RING, RESET, &Held::new(), 1.0).unwrap(),
            [(id::DECAY.to_string(), first)]
        );
    }

    #[test]
    fn a_place_is_named_after_what_it_writes() {
        let tail = Tail::new();
        let library = crate::tests::library();
        let face = &library.pro("reverb").expect("the reverb's Pro").face;
        for (address, now) in [
            (RING, vec![]),
            (RING, vec![(id::DECAY_MODE, 1.0)]),
            (RING, vec![(id::DECAY_MODE, 2.0)]),
            (WAIT, vec![]),
            (WAIT, vec![(id::PREDELAY_SYNC, 1.0)]),
        ] {
            let now = held(&now);
            let named = tail.parameter(address, &now).unwrap();
            let writes = tail.moved(address, 0.5, &now, 1.0).unwrap().remove(0).0;
            assert_eq!(named, format!("reverb/{writes}"));
            assert!(face.control(&named).is_some(), "{named} can be typed into");
        }
        assert_eq!(tail.parameter(SHOWN, &Held::new()), None);
    }

    #[test]
    fn the_pre_delay_is_free_or_a_note() {
        let tail = Tail::new();
        let edits = tail.moved(WAIT, height(0.1, 8.0), &Held::new(), 1.0).unwrap();
        assert_eq!(edits[0].0, id::PREDELAY);
        close(edits[0].1, 100.0);
        let long = held(&[(id::PREDELAY, 100.0)]);
        assert_eq!(tail.moved(WAIT, 0.0, &long, 1.0).unwrap()[0].1, 0.0, "none");
        let synced = held(&[(id::PREDELAY_SYNC, 1.0), (effect_face::TEMPO, 120.0)]);
        assert_eq!(
            tail.moved(WAIT, height(0.06, 8.0), &synced, 1.0).unwrap(),
            [(id::PREDELAY_NOTE.to_string(), 15.0)]
        );
    }

    #[test]
    fn a_band_stands_on_the_decay_without_the_bands() {
        let mut tail = Tail::new();
        tail.hear("tail_plain", &[2.0; 128], 0.0, 1.0);
        // Longer the higher.
        let with: Vec<f64> = (0..128).map(|i| 1.0 + f64::from(i) / 127.0).collect();
        tail.hear("tail_curve", &with, 0.0, 1.0);
        let middle = (LOW_HZ * HIGH_HZ).sqrt();
        let now = held(&[(&reverb::band_id(id::DECAY_FREQ, 1), middle)]);
        let bands = tail.bands(&now, 1.0);
        assert_eq!(bands.len(), 2 * DECAY_BANDS);
        assert_eq!((bands[2].0.as_str(), bands[3].0.as_str()), ("reverb/rest_2", "reverb/rings_2"));
        close(seconds(bands[2].1, 8.0), 2.0);
        close(bands[3].1, 1.5);
    }

    #[test]
    fn a_sound_runs_off_and_dies_as_the_curve_says() {
        let mut tail = Tail::new();
        // Low down it rings 4 s, high up a quarter of one.
        let curve: Vec<f64> = (0..128).map(|i| if i < 64 { 4.0 } else { 0.25 }).collect();
        tail.hear("tail_curve", &curve, 0.0, 1.0);
        let mut past = Vec::new();
        for frame in 0..60 {
            // Under half a second, then nothing.
            let level = if frame < 25 { -30.0 } else { -120.0 };
            past = tail.hear("spectrum_wet", &[level; 128], f64::from(frame) * 16.0, 1.0).unwrap();
        }
        let row = |k: usize| &past[k * POINTS..(k + 1) * POINTS];
        assert!(row(0).iter().all(|h| *h == 0.0), "nothing now");
        let far = (1..RIDGES).filter(|k| row(*k)[10] > 0.2).collect::<Vec<_>>();
        assert!(!far.is_empty(), "the hit is on its way");
        for k in &far {
            assert!(row(*k)[110] < row(*k)[10], "the highs die first");
        }
    }

    #[test]
    fn a_sound_that_does_not_run_off_is_shown_while_it_is_there() {
        let mut tail = Tail::new();
        tail.hear("tail_curve", &[4.0; 128], 0.0, 1.0);
        let mut hear = |frame: u32, level: f64, runs_off: bool| {
            tail.runs_off = runs_off;
            tail.hear("spectrum_wet", &[level; 128], f64::from(frame) * 16.0, 1.0).unwrap()
        };
        let mut past = Vec::new();
        for frame in 0..60 {
            past = hear(frame, -30.0, false);
        }
        assert!(past[..POINTS].iter().all(|h| *h > 0.2), "what there is now");
        assert!(past[POINTS..].iter().all(|h| *h == 0.0), "nothing of what was");
        // Wanted again, it is all there.
        assert!(hear(60, -30.0, true)[POINTS..].iter().any(|h| *h > 0.2));
    }

    #[test]
    fn a_sound_is_kept_as_long_as_it_is_shown_and_no_finer_than_it_shows() {
        // All of it, over 8 s and over two minutes.
        for (shown, frames) in [(1.0, 1200), (3.0, 9000)] {
            let mut tail = Tail::new();
            tail.hear("tail_curve", &[1000.0; 128], 0.0, shown);
            let mut past = Vec::new();
            for frame in 0..frames {
                past = tail.hear("spectrum_wet", &[-30.0; 128], f64::from(frame) * 16.0, shown).unwrap();
            }
            for k in 0..RIDGES {
                assert!(past[k * POINTS] > 0.2, "nothing at ridge {k} of {}", SHOWN_S[shown as usize]);
            }
            assert!(tail.past.len() < 400, "{} kept", tail.past.len());
        }
    }

    /// Inputs with `show` 8 s.
    fn inputs() -> CurveInputs {
        let axis = Axis::Log {
            f_min: LOW_HZ,
            f_max: HIGH_HZ,
        };
        CurveInputs::new(axis).with("show", 1.0)
    }

    #[test]
    fn how_long_it_rings_is_on_the_axis_and_told_when_it_changes() {
        let mut tail = Tail::new();
        let draw = tail.line();
        let told = |tail: &Tail| tail.places(&Held::new(), 1.0)[3];
        let first = told(&tail);
        assert_eq!(first.0, TOLD);
        tail.hear("tail_curve", &[8.0; 128], 0.0, 1.0);
        tail.hear("tail_seconds", &[7.5], 0.0, 1.0);
        let all = draw(&inputs());
        assert!(all[0].points.iter().all(|p| (p.1 - 1.0).abs() < 1e-9), "8 s is the top");
        assert_eq!((all[0].points[0].0, all[0].points.last().unwrap().0), (LOW_HZ, HIGH_HZ));
        assert_eq!(tail.places(&Held::new(), 1.0)[2], (OVERALL, 7.5));
        let then = told(&tail);
        assert_ne!(then, first);
        tail.hear("tail_curve", &[8.0; 128], 20.0, 1.0);
        assert_eq!(told(&tail), then, "the same again is nothing new");
    }

    #[test]
    fn a_press_on_what_stands_past_the_axis_changes_nothing() {
        let mut tail = Tail::new();
        tail.hear("tail_span", &[0.4, 40.0], 0.0, 1.0);
        // The first pre-delay is where the axis starts; the decay is far over its end.
        let now = held(&[(id::PREDELAY, 20.0), (id::DECAY_MODE, 1.0), (id::DECAY_TIME, 30.0)]);
        assert_eq!(tail.moved(WAIT, 0.0, &now, 1.0), Some(Vec::new()));
        assert_eq!(tail.moved(RING, 1.0, &now, 1.0), Some(Vec::new()));
        // Taken down to the foot it is none.
        let now = held(&[(id::PREDELAY, 80.0)]);
        assert_eq!(tail.moved(WAIT, 0.0, &now, 1.0), Some(vec![(id::PREDELAY.to_string(), 0.0)]));
    }

    #[test]
    fn a_ridge_stands_on_its_place_or_isnt_drawn() {
        let mut inputs = inputs();
        let past = FeedValues {
            values: Arc::new([vec![1.0; POINTS], vec![0.0; POINTS * (RIDGES - 1)]].concat()),
            band: None,
        };
        inputs.feeds.insert("tail_past".into(), past);
        let all = super::tail(&inputs);
        assert_eq!(all.len(), RIDGES);
        assert!(all[0].points.iter().all(|p| (p.1 - TALL).abs() < 1e-9));
        assert!(all[1].points.is_empty(), "nothing there");
    }
}
