//! Two sounds against each other ([`render::CompareSounds`]): where one
//! lies in the other, then each stretch of both measured the same way
//! ([`measure`]) and held together at the same loudness.
//!
//! - **Lined up** ([`line_up`]): the rises and falls in level, 10 ms at a
//!   time, slid over each other give the likely places; the waveforms
//!   themselves choose among them, to the sample. How alike they are there
//!   says whether it's one recording.
//! - **Tone**: each third of an octave against the stretch's own loudness,
//!   K-weighted from those same thirds. So a change of level alone is no
//!   change of tone, and a quiet intro doesn't tilt a whole song.
//! - **Punch** ([`Levels`]): a hit is a jump in the highs-first signal; it
//!   stands as far out as its peak is above the middle level around it.
//!   One recording's hits are found in both, and each is read at the same
//!   place in both: a hit one has lost is still asked about.

use std::sync::Arc;

use marker::Region;
use render::{Bands, LinedUp, RangeChange, SAME_RECORDING, SILENCE, SoundFigures, SoundsCompared, Span, StretchCompared};

use crate::measure;

/// Which sound's beginning is known in the song, seconds.
#[derive(Debug, Clone, Copy)]
pub enum From {
    A(f64),
    B(f64),
}

/// A section shorter than this has no loudness to match, seconds.
const SHORTEST_S: f64 = 1.0;
/// A third this far under its stretch's loudness isn't heard, dB.
const UNHEARD_DB: f64 = -70.0;
/// The named ranges, Hz.
const RANGES: [(&str, f64, f64); 6] = [
    ("sub", 20.0, 60.0),
    ("lows", 60.0, 200.0),
    ("low mids", 200.0, 600.0),
    ("mids", 600.0, 2_500.0),
    ("high mids", 2_500.0, 6_000.0),
    ("highs", 6_000.0, 20_000.0),
];

fn db(power: f64) -> f64 {
    if power > 0.0 {
        (10.0 * power.log10()).max(SILENCE)
    } else {
        SILENCE
    }
}

fn power_of(db: f64) -> f64 {
    10_f64.powf(db / 10.0)
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let half = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        (values[half - 1] + values[half]) / 2.0
    } else {
        values[half]
    })
}

/// The stretch `span` of the song in `samples`, which begin at `from` in
/// it: cut out, and where it now begins. None when it isn't in them.
#[must_use]
pub fn cut(samples: &[f32], from: f64, rate: u32, span: Span) -> Option<(Arc<Vec<f32>>, f64)> {
    let frame = |at: f64| (((at - from) * f64::from(rate)).round().max(0.0) as usize).min(samples.len() / 2);
    let (start, end) = (frame(span.from), frame(span.to));
    (end > start).then(|| {
        (
            Arc::new(samples[2 * start..2 * end].to_vec()),
            from + start as f64 / f64::from(rate),
        )
    })
}

// Lining up.

/// Mono, each `by` samples averaged into one.
fn slower(stereo: &[f32], by: usize) -> Vec<f32> {
    stereo
        .chunks_exact(2 * by)
        .map(|frames| frames.iter().sum::<f32>() / frames.len() as f32)
        .collect()
}

/// How the level of `mono` moves from each `hop` to the next, dB.
fn movement(mono: &[f32], hop: usize) -> Vec<f32> {
    let powers: Vec<f64> = mono
        .chunks(hop)
        .map(|hop| hop.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / hop.len() as f64)
        .collect();
    let floor = db(powers.iter().copied().fold(0.0, f64::max)) - 60.0;
    let levels: Vec<f64> = powers.into_iter().map(|power| db(power).max(floor)).collect();
    levels.windows(2).map(|pair| (pair[1] - pair[0]) as f32).collect()
}

/// The frames of `a` that `b`, `lag` later, has too.
fn shared(a: usize, b: usize, lag: i64) -> (usize, usize) {
    let start = (-lag).max(0) as usize;
    let end = (b as i64 - lag).clamp(0, a as i64) as usize;
    (start, end.max(start))
}

/// How alike `a` and `b` are over `a`'s `start..end`, `b` `lag` later: -1
/// to 1, and none when both are silent there.
fn alike(a: &[f32], b: &[f32], (start, end): (usize, usize), lag: i64) -> Option<f64> {
    let from = (start as i64 + lag) as usize;
    let (mut ab, mut aa, mut bb) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (x, y) in a[start..end].iter().zip(&b[from..from + end - start]) {
        let (x, y) = (f64::from(*x), f64::from(*y));
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    match (aa > 0.0, bb > 0.0) {
        (false, false) => None,
        (true, true) => Some(ab / (aa * bb).sqrt()),
        _ => Some(0.0),
    }
}

/// How alike the waveforms are with `b` `lag` later: the mean over three
/// windows of up to `window` frames across what they share.
fn alike_at(a: &[f32], b: &[f32], window: usize, lag: i64) -> f64 {
    let (start, end) = shared(a.len(), b.len(), lag);
    let length = window.min(end - start);
    let heard: Vec<f64> = (0..3)
        .filter_map(|n| {
            let at = start + (end - start - length) * (2 * n + 1) / 6;
            alike(a, b, (at, at + length), lag)
        })
        .collect();
    heard.iter().sum::<f64>() / heard.len().max(1) as f64
}

/// The likeliest lags, in hops, from how the levels move: the peaks of how
/// alike they are, best first, and no lag at all (two exports of one song).
fn likely(a: &[f32], b: &[f32]) -> Vec<i64> {
    let least = (a.len().min(b.len()) / 2).max(1);
    let (low, high) = (least as i64 - a.len() as i64, b.len() as i64 - least as i64);
    let scores: Vec<f64> = (low..=high)
        .map(|lag| {
            let (start, end) = shared(a.len(), b.len(), lag);
            let covered = (end - start) as f64 / (2 * least) as f64;
            alike(a, b, (start, end), lag).unwrap_or(0.0) * covered.min(1.0).sqrt()
        })
        .collect();
    let mut peaks: Vec<usize> = (0..scores.len())
        .filter(|n| n.checked_sub(1).is_none_or(|m| scores[m] <= scores[*n]) && scores.get(n + 1).is_none_or(|next| *next <= scores[*n]))
        .collect();
    peaks.sort_by(|x, y| scores[*y].total_cmp(&scores[*x]));
    core::iter::once(0)
        .chain(peaks.into_iter().take(12).map(|n| low + n as i64))
        .collect()
}

/// How many frames later in `b` the same moment comes than in `a`, and how
/// alike they are there (negative: upside down).
#[must_use]
pub fn line_up(a: &[f32], b: &[f32], rate: u32) -> (i64, f64) {
    let by = (rate as usize / 6_000).max(1);
    let (slow_a, slow_b) = (slower(a, by), slower(b, by));
    if slow_a.is_empty() || slow_b.is_empty() {
        return (0, 0.0);
    }
    let slow_rate = rate as usize / by;
    // Sliding takes the square of this many: longer sounds, longer hops.
    let hop = (slow_rate / 100).max(slow_a.len().max(slow_b.len()) / 30_000).max(1);
    let window = 4 * slow_rate;
    let reach = (hop + hop / 2) as i64;
    let mostly = |lags: &mut dyn Iterator<Item = i64>, a: &[f32], b: &[f32], window: usize| {
        lags.filter(|lag| shared(a.len(), b.len(), *lag).1 > shared(a.len(), b.len(), *lag).0)
            .map(|lag| (lag, alike_at(a, b, window, lag)))
            .max_by(|x, y| x.1.abs().total_cmp(&y.1.abs()).then(y.0.abs().cmp(&x.0.abs())))
            .unwrap_or((0, 0.0))
    };
    let places = likely(&movement(&slow_a, hop), &movement(&slow_b, hop));
    let (near, _) = mostly(
        &mut places
            .into_iter()
            .flat_map(|lag| (-reach..=reach).map(move |more| lag * hop as i64 + more)),
        &slow_a,
        &slow_b,
        window,
    );
    let (near, by) = (near * by as i64, by as i64);
    let (mono_a, mono_b) = (slower(a, 1), slower(b, 1));
    mostly(&mut (near - by..=near + by), &mono_a, &mono_b, 4 * rate as usize)
}

// The hits.

/// A sound's level every 5 ms.
struct Levels {
    /// The highest sample of either side.
    peak: Vec<f64>,
    /// The mean power of both.
    power: Vec<f64>,
    /// The same with the lows held down: where an attack shows.
    attack: Vec<f64>,
}

/// Hops of a level a second.
const HOPS: usize = 200;
/// A hit jumps this far over the 30 ms before it, dB.
const JUMP_DB: f64 = 3.0;
/// Hits are at least this many hops apart.
const APART: usize = 16;
/// The level around a hit is read this many hops each way.
const AROUND: usize = 80;
/// Out of near silence a hit stands out this much and no more, dB.
const MOST_PUNCH_DB: f64 = 40.0;

impl Levels {
    fn of(stereo: &[f32], rate: u32) -> Levels {
        let hop = (rate as usize / HOPS).max(1);
        let (mut before, mut levels) = (
            0.0_f64,
            Levels {
                peak: Vec::new(),
                power: Vec::new(),
                attack: Vec::new(),
            },
        );
        for frames in stereo.chunks(2 * hop) {
            let (mut peak, mut power, mut attack) = (0.0_f64, 0.0, 0.0);
            for frame in frames.chunks_exact(2) {
                let (l, r) = (f64::from(frame[0]), f64::from(frame[1]));
                peak = peak.max(l.abs()).max(r.abs());
                power += l.mul_add(l, r * r) / 2.0;
                let mid = (l + r) / 2.0;
                attack += (mid - 0.95 * before).powi(2);
                before = mid;
            }
            let n = (frames.len() / 2).max(1) as f64;
            levels.peak.push(peak);
            levels.power.push(power / n);
            levels.attack.push(attack / n);
        }
        levels
    }

    /// The hop each hit starts in.
    fn hits(&self) -> Vec<usize> {
        let loudest = self.attack.iter().copied().fold(0.0, f64::max);
        let floor = loudest * 1e-5;
        let jump = |n: usize| {
            let before = self.attack[n.saturating_sub(6)..n].iter().copied().fold(floor, f64::max);
            db(self.attack[n]) - db(before)
        };
        let mut hits: Vec<usize> = Vec::new();
        for n in 1..self.attack.len() {
            if self.attack[n] > floor && jump(n) >= JUMP_DB && hits.last().is_none_or(|last| n - last >= APART) {
                hits.push(n);
            }
        }
        hits
    }

    /// How far what's at `hop` stands out of what's around it, dB.
    fn stands(&self, hop: usize) -> Option<f64> {
        let around = hop.saturating_sub(AROUND)..(hop + AROUND).min(self.power.len());
        let top = self.peak[hop.saturating_sub(1)..(hop + 7).min(self.peak.len())]
            .iter()
            .copied()
            .fold(0.0, f64::max);
        let level = median(self.power[around].to_vec())?;
        (top > 0.0).then(|| (db(top * top) - db(level)).min(MOST_PUNCH_DB))
    }
}

/// `a`'s and `b`'s hits as one list: those within 50 ms are one.
fn together(a: Vec<usize>, b: Vec<usize>) -> Vec<usize> {
    let mut all: Vec<usize> = a.into_iter().chain(b).collect();
    all.sort_unstable();
    all.dedup_by(|next, kept| *next - *kept < 10);
    all
}

// The tone.

/// BS.1770's K weighting at `hz`, dB, from its two filters at 48 kHz.
fn k_weight_db(hz: f64) -> f64 {
    let w = std::f64::consts::TAU * hz / 48_000.0;
    let power = |c: [f64; 3]| {
        let re = c[0] + c[1] * w.cos() + c[2] * (2.0 * w).cos();
        let im = c[1] * w.sin() + c[2] * (2.0 * w).sin();
        re * re + im * im
    };
    let shelf = power([1.535_124_859_586_97, -2.691_696_189_406_38, 1.198_392_810_852_85])
        / power([1.0, -1.690_659_293_182_41, 0.732_480_774_215_85]);
    let low_cut = power([1.0, -2.0, 1.0]) / power([1.0, -1.990_047_454_833_98, 0.990_072_250_366_21]);
    db(shelf * low_cut)
}

/// Each third against all of them K-weighted together, dB, no lower than
/// what isn't heard.
fn shape(thirds_db: &[f64]) -> Vec<f64> {
    let heard: f64 = Bands::Third
        .centres()
        .into_iter()
        .zip(thirds_db)
        .map(|(hz, level)| power_of(level + k_weight_db(hz)))
        .sum();
    thirds_db.iter().map(|level| (level - db(heard)).max(UNHEARD_DB)).collect()
}

/// The change in each third and in each named range, from `a`'s shape to `b`'s.
fn tone(a: &[f64], b: &[f64]) -> (Vec<Option<f64>>, Vec<RangeChange>) {
    let (a, b) = (shape(a), shape(b));
    let thirds = a.iter().zip(&b).map(|(a, b)| (a.max(*b) > UNHEARD_DB).then_some(b - a)).collect();
    let centres = Bands::Third.centres();
    let sum = |shape: &[f64], from: f64, to: f64| {
        let inside = centres.iter().zip(shape).filter(|(hz, _)| (from..to).contains(*hz));
        db(inside.map(|(_, level)| power_of(*level)).sum())
    };
    let ranges = RANGES
        .iter()
        .map(|(name, from, to)| RangeChange {
            name: (*name).into(),
            from_hz: *from,
            to_hz: *to,
            // The lowest third's centre is a hair under 20 Hz.
            db: sum(&b, from - 1.0, to - 1.0) - sum(&a, from - 1.0, to - 1.0),
        })
        .collect();
    (thirds, ranges)
}

// Together.

/// What `stereo` measures, with the hits already found in it.
fn figures(stereo: &[f32], rate: u32, stands: &[f64]) -> SoundFigures {
    let measured = measure::figures(stereo, rate, Bands::Octave);
    let folded: Vec<f32> = stereo.as_chunks::<2>().0.iter().flat_map(|[l, r]| [(l + r) / 2.0; 2]).collect();
    let mono = measure::loudness(&folded, rate).integrated_lufs;
    SoundFigures {
        mono_db: if measured.loudness.integrated_lufs > SILENCE {
            mono - measured.loudness.integrated_lufs
        } else {
            0.0
        },
        loudness: measured.loudness,
        thirds_db: measure::both_sides(stereo, rate, Bands::Third),
        width: measured.width,
        correlation: measured.correlation,
        hits: stands.len() as u32,
        punch_db: median(stands.to_vec()),
    }
}

/// Both sounds' hits and how far each stands out: by pairs when `paired`.
struct Hits {
    a: Vec<(usize, f64)>,
    b: Vec<(usize, f64)>,
    paired: bool,
}

impl Hits {
    fn of(a: &[f32], b: &[f32], rate: u32, paired: bool) -> Hits {
        let (a, b) = (Levels::of(a, rate), Levels::of(b, rate));
        let (mut at_a, mut at_b) = (a.hits(), b.hits());
        if paired {
            at_a = together(at_a, at_b);
            at_a.retain(|hop| *hop < a.peak.len().min(b.peak.len()) && a.stands(*hop).is_some() && b.stands(*hop).is_some());
            at_b = at_a.clone();
        }
        let read = |levels: &Levels, at: Vec<usize>| at.into_iter().filter_map(|hop| Some((hop, levels.stands(hop)?))).collect();
        Hits {
            a: read(&a, at_a),
            b: read(&b, at_b),
            paired,
        }
    }

    /// How far those from frame `from` up to `to` stand out, in each.
    fn within(&self, rate: u32, from: usize, to: usize) -> (Vec<f64>, Vec<f64>) {
        let hop = (rate as usize / HOPS).max(1);
        let pick = |hits: &[(usize, f64)]| -> Vec<f64> {
            hits.iter()
                .filter(|(at, _)| (from..to).contains(&(at * hop)))
                .map(|(_, stands)| *stands)
                .collect()
        };
        (pick(&self.a), pick(&self.b))
    }
}

/// One stretch of both, `matched` the gain that brings the whole of `b` to `a`.
fn stretch(
    (a, b): (&[f32], &[f32]),
    rate: u32,
    (in_a, in_b): (Vec<f64>, Vec<f64>),
    paired: bool,
    section: Option<&str>,
    span: Span,
    matched: Option<f64>,
) -> StretchCompared {
    let (a, b) = std::thread::scope(|scope| {
        let other = scope.spawn(|| figures(b, rate, &in_b));
        (figures(a, rate, &in_a), other.join().expect("measuring doesn't panic"))
    });
    let (thirds_db, ranges) = tone(&a.thirds_db, &b.thirds_db);
    let punch_db = if paired {
        median(in_a.iter().zip(&in_b).map(|(a, b)| b - a).collect())
    } else {
        a.punch_db.zip(b.punch_db).map(|(a, b)| b - a)
    };
    StretchCompared {
        section: section.map(Into::into),
        span,
        level_db: matched.map_or(0.0, |gain| b.loudness.integrated_lufs + gain - a.loudness.integrated_lufs),
        thirds_db,
        ranges,
        punch_db,
        a,
        b,
    }
}

/// `b` against `a` (interleaved stereo at `rate`), and in each of
/// `regions`, which are placed by where `from` says a sound begins.
#[must_use]
pub fn compared(a: &[f32], b: &[f32], rate: u32, from: From, regions: Option<&[Region]>) -> SoundsCompared {
    let fps = f64::from(rate);
    let (lag, alike) = line_up(a, b, rate);
    let same = alike.abs() >= SAME_RECORDING;
    let a_from = match from {
        From::A(at) => at,
        From::B(at) if same => at + lag as f64 / fps,
        From::B(_) => 0.0,
    };
    let (start, end) = shared(a.len() / 2, b.len() / 2, lag);
    let (heard_a, heard_b, begins) = if same {
        let in_b = (start as i64 + lag) as usize;
        (
            &a[2 * start..2 * end],
            &b[2 * in_b..2 * (in_b + end - start)],
            a_from + start as f64 / fps,
        )
    } else {
        (a, b, a_from)
    };
    let frames = heard_a.len() / 2;
    let hits = Hits::of(heard_a, heard_b, rate, same);
    let all = Span::new(begins, begins + frames as f64 / fps);
    let every = hits.within(rate, 0, usize::MAX);
    let whole = stretch((heard_a, heard_b), rate, every, hits.paired, None, all, None);
    let matched = whole.a.loudness.integrated_lufs - whole.b.loudness.integrated_lufs;

    let mut notes = Vec::new();
    if same {
        let short = a.len() / 2 - frames;
        if short as f64 / fps > SHORTEST_S {
            notes.push(format!("compared from {:.1} to {:.1} s: that's what both have", all.from, all.to));
        }
    } else {
        notes.push("these aren't one recording: overall tone, width and punch only, no sections, each sound's own hits".into());
    }
    let mut sections = Vec::new();
    for region in regions.filter(|_| same).unwrap_or_default() {
        let frame = |at: f64| (((at - begins) * fps).round().max(0.0) as usize).min(frames);
        let (from, to) = (frame(region.start), frame(region.end));
        if ((to - from.min(to)) as f64) < SHORTEST_S * fps {
            notes.push(format!("{}: under a second of it is in both, so it isn't compared", region.name));
            continue;
        }
        let span = Span::new(begins + from as f64 / fps, begins + to as f64 / fps);
        let both = (&heard_a[2 * from..2 * to], &heard_b[2 * from..2 * to]);
        let inside = hits.within(rate, from, to);
        sections.push(stretch(both, rate, inside, true, Some(&region.name), span, Some(matched)));
    }
    if same && regions.is_some_and(<[Region]>::is_empty) {
        notes.push("the song has no sections (regions): compared as a whole".into());
    }
    SoundsCompared {
        findings: render::findings(&whole, &sections),
        warnings: if same { render::warnings(&whole, &sections) } else { Vec::new() },
        same_recording: same,
        lined_up: LinedUp {
            b_later_s: lag as f64 / fps,
            alike: alike.abs(),
            inverted: alike < 0.0,
        },
        matched_db: matched,
        thirds_hz: Bands::Third.centres(),
        whole,
        sections,
        notes,
        ms: 0.0,
    }
}
