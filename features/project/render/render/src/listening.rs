//! Listening: rendering only what feeds one point of the mix, offline, and
//! measuring it; measuring the whole mix; a drum piece's hits and its mics'
//! alignment; live taps on a point while the song plays; and a track's own
//! audio as samples or peaks. The old engine's `LISTEN*`, `MIX_MEASURE`,
//! `MIX_RENDER`, `AUTOMATION_SECTIONS`, `TRACK_SAMPLES` and `AUDIO_PEAKS`
//! (`engine-listen/src/{listen.rs,listen/live.rs,mix_measure.rs}` at
//! `6985ad98f`), as requests, answers, the rules that refuse a request, and
//! the [`Listening`] service that answers them.
//!
//! Every request here touches neither playback nor the song. Where the old
//! engine took words (`33:2`, `Chorus 1 end`, a track's path or name, a
//! piece's name through the drum template), a request here takes seconds,
//! [`TrackId`]s and times: turning words into those is the front end's,
//! from the tempo map and the marks.
//!
//! A comparison applies its batch only to a frozen song. The existing
//! alignment reads leave the actual edits to mixer and insert actions.
use alloc::{boxed::Box, collections::BTreeSet, string::String, vec, vec::Vec};

use marker::MarkId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::{Format, Loudness, RenderRequest, RenderedFile, SILENCE};

/// Where in a track a point is heard.
/// As JSON a word (`"pre_fx"`) or, with what it names, an object
/// (`{"fx_out": {"place": 2}}`, `{"block_pre": {"block": "tone.comp"}}`).
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tap {
    /// The track's own media alone.
    Input,
    /// Its media, its children's sum and what's sent to it, before its effects.
    PreFx,
    /// Into the effect at `place` (from 1).
    FxIn { place: u32 },
    /// Out of the effect at `place` (from 1).
    FxOut { place: u32 },
    /// After its effects, before its fader.
    PostFx,
    /// What it puts into its parent.
    #[default]
    PostFader,
    /// Arriving at one block of the track's Signal instance (`tone.comp`).
    BlockPre { block: String },
    /// Leaving it.
    BlockPost { block: String },
}

impl Tap {
    /// Whether a live tap can be opened there: a block inside Signal is
    /// rendered on a copy, not tapped live (`listen.rs:134`).
    pub fn is_live(&self) -> bool {
        !matches!(self, Tap::BlockPre { .. } | Tap::BlockPost { .. })
    }

    fn check(&self) -> Result<(), ListenError> {
        match self {
            Tap::FxIn { place: 0 } | Tap::FxOut { place: 0 } => Err(ListenError::NoPlaceZero),
            Tap::BlockPre { block } | Tap::BlockPost { block } if block.is_empty() => Err(ListenError::NoBlock),
            _ => Ok(()),
        }
    }
}

/// One point of the mix: a track and where in it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Point {
    pub track: TrackId,
    #[serde(default)]
    pub at: Tap,
}

impl Point {
    /// After `track`'s fader.
    pub fn post_fader(track: TrackId) -> Point {
        Point { track, at: Tap::PostFader }
    }
}

/// A stretch of the song, seconds: from `from` up to `to`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Span {
    pub from: f64,
    pub to: f64,
}

impl Span {
    pub fn new(from: f64, to: f64) -> Span {
        Span { from, to }
    }

    pub fn seconds(&self) -> f64 {
        self.to - self.from
    }

    /// Refused when either end isn't a time or it has no length.
    pub fn check(&self) -> Result<(), ListenError> {
        if self.from.is_finite() && self.to.is_finite() && self.to > self.from {
            Ok(())
        } else {
            Err(ListenError::EmptySpan {
                from: self.from,
                to: self.to,
            })
        }
    }
}

/// How a spectrum is cut (`engine-core/src/measure/analysis.rs:36`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Bands {
    /// The ten octaves, 31.25 Hz to 16 kHz.
    #[default]
    Octave,
    /// The thirty-one base-2 thirds about 1 kHz, 20 Hz to 20 kHz.
    Third,
}

/// The cube root of 2: a third of an octave.
const THIRD: f64 = 1.259_921_049_894_873_2;

impl Bands {
    /// Each band's centre, Hz, low to high: octaves `31.25·2^i`, thirds
    /// `1000·2^(k/3)` for k from −17 to 13.
    pub fn centres(self) -> Vec<f64> {
        match self {
            Bands::Octave => (0..10).map(|i| 31.25 * f64::from(1u32 << i)).collect(),
            Bands::Third => {
                let mut below: Vec<f64> = (1..=17)
                    .scan(1000.0, |centre, _| {
                        *centre /= THIRD;
                        Some(*centre)
                    })
                    .collect();
                below.reverse();
                below.push(1000.0);
                below.extend((1..=13).scan(1000.0, |centre, _| {
                    *centre *= THIRD;
                    Some(*centre)
                }));
                below
            }
        }
    }
}

/// What's measured of what a point heard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Figures {
    /// Integrated and short-term loudness, true and sample peak.
    pub loudness: Loudness,
    /// Short-term loudness, LUFS: 3 s windows, one a second.
    #[serde(default)]
    pub short_term_lufs: Vec<f64>,
    /// RMS, dBFS (a full-scale sine reads −3).
    pub rms_dbfs: f64,
    /// Peak over RMS, dB.
    pub crest_db: f64,
    /// dB per band, at [`Bands::centres`].
    #[serde(default)]
    pub bands_db: Vec<f64>,
    /// Left against right, −1 to 1.
    pub correlation: f64,
    /// Side over mid.
    pub width: f64,
    /// Left over right, dB.
    pub balance_db: f64,
    /// Mean sample value on the left and right.
    #[serde(default)]
    pub dc: [f64; 2],
    /// Samples at or over full scale, counting each channel separately.
    #[serde(default)]
    pub clipped_samples: i64,
    /// Quiet stretches relative to the start, at least 50 ms below -90 dBFS.
    /// A difference omits intervals.
    #[serde(default)]
    pub silence: Vec<Span>,
}

impl Figures {
    /// What silence measures: everything at the floor, centred, `bands` of
    /// them at the floor.
    pub fn silent(bands: Bands) -> Figures {
        Figures {
            loudness: Loudness {
                integrated_lufs: SILENCE,
                short_term_max_lufs: SILENCE,
                range_lu: 0.0,
                true_peak_dbtp: SILENCE,
                peak_dbfs: SILENCE,
            },
            short_term_lufs: Vec::new(),
            rms_dbfs: SILENCE,
            crest_db: 0.0,
            bands_db: vec![SILENCE; bands.centres().len()],
            correlation: 0.0,
            width: 0.0,
            balance_db: 0.0,
            dc: [0.; 2],
            clipped_samples: 0,
            silence: Vec::new(),
        }
    }

    /// `self − before`: every figure, the bands band by band (as many as
    /// both have). The short-term series isn't differenced: it's left
    /// empty. LISTEN_AB's and LISTEN_BLOCK's `difference`.
    pub fn minus(&self, before: &Figures) -> Figures {
        let (a, b) = (&before.loudness, &self.loudness);
        Figures {
            loudness: Loudness {
                integrated_lufs: b.integrated_lufs - a.integrated_lufs,
                short_term_max_lufs: b.short_term_max_lufs - a.short_term_max_lufs,
                range_lu: b.range_lu - a.range_lu,
                true_peak_dbtp: b.true_peak_dbtp - a.true_peak_dbtp,
                peak_dbfs: b.peak_dbfs - a.peak_dbfs,
            },
            short_term_lufs: Vec::new(),
            rms_dbfs: self.rms_dbfs - before.rms_dbfs,
            crest_db: self.crest_db - before.crest_db,
            bands_db: self.bands_db.iter().zip(&before.bands_db).map(|(b, a)| b - a).collect(),
            correlation: self.correlation - before.correlation,
            width: self.width - before.width,
            balance_db: self.balance_db - before.balance_db,
            dc: [self.dc[0] - before.dc[0], self.dc[1] - before.dc[1]],
            clipped_samples: self.clipped_samples - before.clipped_samples,
            silence: Vec::new(),
        }
    }
}

/// How much an effect before the point turns its signal down.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GainReduction {
    /// Its resting gain, input to output, dB.
    pub makeup_db: f64,
    /// Gain against that rest, dB, ≤ 0.
    pub max_gr_db: f64,
    pub mean_gr_db: f64,
    /// Seconds between readings of `gr_db`.
    pub hop_s: f64,
    /// Gain against the rest at each hop; none where the input is below −60 dBFS.
    #[serde(default)]
    pub gr_db: Vec<Option<f64>>,
}

/// One meter of a Signal block, over the span.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BlockMeter {
    pub id: String,
    /// `gr`, `state`, `gain`…, as the block names it.
    pub kind: String,
    pub unit: String,
    pub min: f64,
    pub max: f64,
    pub mean: f64,
}

/// What one effect before the point did: one that compresses, gates or
/// limits, or a Signal instance (whose blocks' own meters are listed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EffectDynamics {
    /// Its place in the chain, from 1.
    pub place: u32,
    pub name: String,
    pub reduction: GainReduction,
    /// A Signal instance's blocks, each with its meters; empty when the
    /// answer was played back (no render, so no meters).
    #[serde(default)]
    pub blocks: Vec<(String, Vec<BlockMeter>)>,
}

/// How an answer was come by. What's kept between calls is keyed on
/// everything that makes a track's output; an unchanged key plays back.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Answered {
    /// Nothing it hears has changed since an earlier listen: nothing rendered.
    Replayed,
    /// The unchanged tracks played back, the rest rendered.
    Partly,
    #[default]
    Rendered,
    /// The whole song rendered afresh (`full`).
    Full,
}

/// How a render went.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HowRendered {
    pub answered: Answered,
    pub tracks_rendered: u32,
    pub tracks_replayed: u32,
    /// Plug-ins that wouldn't copy (rendered dry), each with why.
    #[serde(default)]
    pub plugin_failures: Vec<String>,
    /// Seconds of song per second of rendering.
    pub realtime_factor: f64,
    pub ms: f64,
    /// How many times a copy of the song was played for it: one for any
    /// number of points heard together, one for each heard alone.
    #[serde(default)]
    pub passes: u32,
    /// Why points asked for together were each rendered alone, when they were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apart: Option<String>,
}

/// LISTEN: render only what feeds each point (the track, what's inside it
/// and what's sent into those) over `span`, in one render, and measure it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Listen {
    pub points: Vec<Point>,
    pub span: Span,
    /// Tracks heard alone inside what's rendered, as the solo buttons would.
    #[serde(default)]
    pub solo: BTreeSet<TrackId>,
    /// Render everything again; play nothing back.
    #[serde(default)]
    pub fresh: bool,
    /// In one piece, to the sample (else a span over 6 s may be rendered in
    /// chunks side by side, within about 0.05 LU).
    #[serde(default)]
    pub exact: bool,
    #[serde(default)]
    pub bands: Bands,
}

impl Listen {
    pub fn check(&self) -> Result<(), ListenError> {
        if self.points.is_empty() {
            return Err(ListenError::NoPoints);
        }
        self.points.iter().try_for_each(|point| point.at.check())?;
        self.span.check()
    }
}

/// What one point heard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PointHeard {
    pub point: Point,
    pub figures: Figures,
    #[serde(default)]
    pub dynamics: Vec<EffectDynamics>,
    /// Samples the point was late, put right.
    pub latency: u32,
}

/// LISTEN's answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Heard {
    pub span: Span,
    pub bands_hz: Vec<f64>,
    pub points: Vec<PointHeard>,
    pub rendered: HowRendered,
}

/// The longest a hit is followed after it, ms: a cymbal's ring.
pub const MAX_HIT_WINDOW_MS: f64 = 8_000.0;
/// How far a hit is followed unless asked, ms: a tom's ring.
pub const HIT_WINDOW_MS: f64 = 2_500.0;
/// The longest stretch of each hit that is averaged and lined up, ms
/// (`listen.rs:71`).
pub const MAX_AVERAGED_MS: f64 = 400.0;
/// A hit's fade is read until this long before the next, ms.
pub const BEFORE_NEXT_HIT_MS: f64 = 10.0;
/// How far before a hit its window starts unless asked, ms.
pub const HIT_PRE_MS: f64 = 10.0;

/// LISTEN_HITS: a drum piece's hits, each cut out of the mix where it
/// plays, averaged, read at the piece's sum and at each mic.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ListenHits {
    /// The piece's sum (its folder).
    pub sum: TrackId,
    /// Its mics; none: every track feeding the sum.
    #[serde(default)]
    pub mics: BTreeSet<TrackId>,
    /// What the others are read against; none: the first close mic.
    #[serde(default)]
    pub reference: Option<TrackId>,
    /// Where each hit is, seconds. Or name them with `of`.
    #[serde(default)]
    pub hits: Vec<f64>,
    /// The hits by name instead of by time: this drum's, in this section.
    #[serde(default)]
    pub of: Option<HitsOf>,
    /// Other hits a fade must end before, seconds (those of the same drum
    /// that aren't asked about). Found by themselves with `of`.
    #[serde(default)]
    pub others: Vec<f64>,
    /// Edits tried on a copy of the song (mixer and routing edits, a
    /// block's parameters and bypass): the same hits are read before and
    /// after them, in `change`. The song itself isn't changed.
    #[serde(default)]
    pub change: Vec<action_call::Call>,
    /// Where the mics are read (the sum is read as it adds them, pre-fx).
    #[serde(default)]
    pub at: Tap,
    #[serde(default = "hit_pre_ms")]
    pub window_pre_ms: f64,
    /// How far each hit is followed, ms, at most 8000; none: 2500. It
    /// always ends before the next hit. (The averaged figures take at most
    /// 400 ms of it, and at most the usual gap to the next hit.)
    #[serde(default)]
    pub window_ms: Option<f64>,
    #[serde(default)]
    pub exact: bool,
}

/// The hits of a drum where the song plays them: what its drum edit found
/// (where each stroke plays now), else its hit items and hit markers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HitsOf {
    /// `Kick`, `Snare`, `Tom 2`, or `Toms` for every tom; none: the drum
    /// `sum` is named for.
    #[serde(default)]
    pub drum: Option<String>,
    /// Only those in every section of this name.
    #[serde(default)]
    pub section: Option<String>,
    /// Only those between two places.
    #[serde(default)]
    pub range: Option<ListenRange>,
}

fn hit_pre_ms() -> f64 {
    HIT_PRE_MS
}

fn check_hits(hits: &[f64]) -> Result<(), ListenError> {
    if hits.is_empty() {
        return Err(ListenError::NoHits);
    }
    match hits.iter().find(|at| !at.is_finite()) {
        Some(at) => Err(ListenError::NotATime { at: *at }),
        None => Ok(()),
    }
}

impl ListenHits {
    /// How far each hit is followed, s.
    #[must_use]
    pub fn reach_s(&self) -> f64 {
        self.window_ms.unwrap_or(HIT_WINDOW_MS) / 1000.0
    }

    pub fn check(&self) -> Result<(), ListenError> {
        match &self.of {
            Some(_) if !self.hits.is_empty() => return Err(ListenError::HitsTwice),
            Some(_) => {}
            None => check_hits(&self.hits)?,
        }
        if let Some(at) = self.others.iter().find(|at| !at.is_finite()) {
            return Err(ListenError::NotATime { at: *at });
        }
        self.at.check()?;
        let pre_ok = self.window_pre_ms.is_finite() && self.window_pre_ms >= 0.0;
        let window_ok = self.window_ms.is_none_or(|ms| ms > 0.0 && ms <= MAX_HIT_WINDOW_MS);
        if pre_ok && window_ok { Ok(()) } else { Err(ListenError::BadWindow) }
    }
}

/// A spectrum's summary: where its weight sits and its bands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Spectrum {
    pub centroid_hz: f64,
    pub bands_db: Vec<f64>,
}

/// One averaged hit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AveragedHit {
    pub peak_db: f64,
    pub rms_db: f64,
    /// From 10 % to 90 % of its peak.
    pub attack_ms: f64,
    /// From its peak until 20 dB down, the whole sound at once; none if
    /// longer than the averaged stretch (at most 400 ms): see `fades`,
    /// which follow each hit further, a range at a time.
    pub decay_20db_ms: Option<f64>,
    /// The first 50 ms.
    pub head: Spectrum,
    /// The rest.
    pub tail: Spectrum,
    /// How much the hits differ: the standard deviation of each hit's
    /// peak, RMS (dB) and centroid (Hz).
    pub spread: (f64, f64, f64),
}

/// The part of a hit's sound a fade is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HitRange {
    /// Everything.
    Whole,
    /// Half an octave each side of the drum's lowest strong note.
    Note,
    /// From an octave above the note (100 Hz without one) to 2 kHz.
    Body,
    /// From 2 to 12 kHz: the stick, and the wires and bronze.
    Attack,
}

/// How a range of a hit fades: each hit read on its own from its own
/// loudest moment until just before the next hit, then the middle one of
/// them (the median). Relative to its own peak, so a level change alone
/// changes none of it but `peak_db`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Fade {
    pub range: HitRange,
    pub from_hz: f64,
    pub to_hz: f64,
    /// Its loudest 10 ms (RMS; longer for a low note: two of its cycles), dBFS.
    pub peak_db: f64,
    /// From there until 20 dB down, ms. None: most hits don't fall that far
    /// before the next one or the window's end.
    pub fade_20db_ms: Option<f64>,
    /// How far it falls in the time there is, dB.
    pub falls_db: f64,
    /// How fast, dB a second, over its first 20 dB (or what there is, from
    /// 6 dB): how to compare rings that are cut off. None: it falls less.
    pub db_per_second: Option<f64>,
}

/// Hits about as loud as each other.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HitGroup {
    /// Where they are, seconds.
    pub hits: Vec<f64>,
    /// Their own peaks, averaged, dBFS.
    pub peak_db: f64,
    pub hit: AveragedHit,
    pub fades: Vec<Fade>,
}

/// How a range's fade changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FadeChange {
    pub range: HitRange,
    /// Against the whole hit's own change of level: how much more of this
    /// range there is, dB.
    pub level_db: f64,
    /// Longer is positive. None when either has no fade time.
    pub fade_20db_ms: Option<f64>,
    /// Faster is positive.
    pub db_per_second: Option<f64>,
}

/// What a change did to the soft hits, or the loud ones.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GroupChanged {
    /// Their level, after less before, dB. Taken out of the fades' levels.
    pub level_db: f64,
    pub fades: Vec<FadeChange>,
}

/// The same hits after the change, and what it did to them at the sum.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HitsChanged {
    /// The hits' level in the sum, after less before, dB. Taken out of
    /// every other difference here.
    pub level_db: f64,
    pub peak_db: f64,
    pub attack_ms: f64,
    /// The first 50 ms and the rest, in `bands_hz`, at matched level, dB.
    pub head_db: Vec<f64>,
    pub tail_db: Vec<f64>,
    pub fades: Vec<FadeChange>,
    /// The soft and the loud hits, the same ones as before the change.
    pub soft: Option<GroupChanged>,
    pub loud: Option<GroupChanged>,
    /// Everything read again after it, at its own level.
    pub after: Box<HitsHeard>,
}

/// One mic of the piece, against the reference and in the sum.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MicHit {
    pub track: TrackId,
    pub hit: AveragedHit,
    pub fades: Vec<Fade>,
    /// Positive: late. Found on the attack, −2 to 30 ms.
    pub offset_samples: i32,
    pub offset_ms: f64,
    /// False when it sits at the search's limit: no clear alignment.
    pub offset_clear: bool,
    pub inverted: bool,
    /// The attack's, at that offset, against the reference.
    pub correlation: f64,
    /// With the sum of the other mics, over the window: negative pulls against them.
    pub against_rest: f64,
    /// The sum with it against the sum without it, dB.
    pub without_db: f64,
    /// Its in-phase part of the sum's power.
    pub share: f64,
}

/// LISTEN_HITS's answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HitsHeard {
    pub bands_hz: Vec<f64>,
    /// The hits read, seconds, and how many of them had room for a fade
    /// (at least 60 ms before the next).
    pub hits: Vec<f64>,
    pub followed: u32,
    /// The drum's lowest strong note, Hz, as the sum has it; none: it has
    /// none (a cymbal), and then `note` isn't among the fades.
    pub note_hz: Option<f64>,
    pub sum: AveragedHit,
    /// How each range of the sum rings out.
    pub fades: Vec<Fade>,
    /// The soft and the loud hits apart, at the sum: none when the hits are
    /// all about as loud (less than 4 dB between the two groups).
    pub soft: Option<HitGroup>,
    pub loud: Option<HitGroup>,
    /// The sum's level, the mics' powers added, and the difference (negative: they cancel), dB.
    pub coherence: (f64, f64, f64),
    pub mics: Vec<MicHit>,
    pub rendered: HowRendered,
    /// With a `change`: the same hits after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<HitsChanged>,
}

/// The widest move an alignment looks at unless asked, ms.
pub const ALIGN_MAX_MS: f64 = 3.0;
/// A fix is chosen only when it gains more than this on the score, dB (`listen.rs:1721`).
pub const ALIGN_LEAST_DB: f64 = 0.2;
/// Within this of the best score, the smaller move wins, dB.
pub const ALIGN_TIE_DB: f64 = 0.1;
/// Most second-order all-pass sections in a fix; plus one first-order.
pub const MAX_ALLPASS: usize = 2;

/// LISTEN_ALIGN: how each mic of a piece should be moved, turned over and
/// phase-shaped so the piece's sum is fullest, scored over the hits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AlignMics {
    pub sum: TrackId,
    #[serde(default)]
    pub mics: BTreeSet<TrackId>,
    #[serde(default)]
    pub reference: Option<TrackId>,
    pub hits: Vec<f64>,
    #[serde(default = "align_max_ms")]
    pub max_ms: f64,
    /// Whether turning a mic over is allowed.
    #[serde(default = "yes")]
    pub invert: bool,
    /// Whether all-pass sections are allowed.
    #[serde(default = "yes")]
    pub allpass: bool,
    #[serde(default)]
    pub exact: bool,
}

fn align_max_ms() -> f64 {
    ALIGN_MAX_MS
}

fn yes() -> bool {
    true
}

impl AlignMics {
    pub fn check(&self) -> Result<(), ListenError> {
        check_hits(&self.hits)?;
        if self.max_ms.is_finite() && self.max_ms > 0.0 {
            Ok(())
        } else {
            Err(ListenError::BadWindow)
        }
    }
}

/// One all-pass section of the Signal `align` block: second order (a `q`,
/// 30–400 Hz, Q 0.5–2) or first order (no `q`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AllPass {
    pub hz: f64,
    #[serde(default)]
    pub q: Option<f64>,
}

impl AllPass {
    pub fn check(&self) -> Result<(), ListenError> {
        let hz_ok = (30.0..=400.0).contains(&self.hz);
        let q_ok = self.q.is_none_or(|q| (0.5..=2.0).contains(&q));
        if hz_ok && q_ok {
            Ok(())
        } else {
            Err(ListenError::BadAllPass { section: *self })
        }
    }
}

/// What a fix gains on the sum, dB against the sum as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Gains {
    /// The sum's power.
    pub level: f64,
    /// Below 150 Hz.
    pub low: f64,
    /// Its transients over the first 10 ms.
    pub attack: f64,
    /// The three added.
    pub score: f64,
}

/// One way to set a mic: a delay, a turn, all-pass sections.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Fix {
    pub delay_samples: i32,
    pub invert: bool,
    #[serde(default)]
    pub allpass: Vec<AllPass>,
    pub gains: Gains,
}

impl Fix {
    /// At most two second-order sections and one first-order, each in range.
    pub fn check(&self) -> Result<(), ListenError> {
        self.allpass.iter().try_for_each(AllPass::check)?;
        let first = self.allpass.iter().filter(|section| section.q.is_none()).count();
        if first > 1 || self.allpass.len() - first > MAX_ALLPASS {
            return Err(ListenError::TooManyAllPass);
        }
        Ok(())
    }

    /// How big a move it is: the delay, then a turn, then each section.
    fn size(&self) -> (u32, bool, usize) {
        (self.delay_samples.unsigned_abs(), self.invert, self.allpass.len())
    }
}

/// The fix to choose: the best score, a smaller move winning within
/// [`ALIGN_TIE_DB`] of it, and only when it gains more than
/// [`ALIGN_LEAST_DB`]; else none.
pub fn choose_fix(candidates: &[Fix]) -> Option<&Fix> {
    let best = candidates.iter().map(|fix| fix.gains.score).fold(f64::NEG_INFINITY, f64::max);
    if best <= ALIGN_LEAST_DB {
        return None;
    }
    candidates
        .iter()
        .filter(|fix| fix.gains.score >= best - ALIGN_TIE_DB)
        .min_by(|a, b| a.size().cmp(&b.size()).then(b.gains.score.total_cmp(&a.gains.score)))
}

/// One mic's alignment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MicAlignment {
    pub track: TrackId,
    /// Where it is now, against the reference, and what it adds.
    pub now: Fix,
    pub candidates: Vec<Fix>,
    /// [`choose_fix`] of the candidates.
    pub chosen: Option<Fix>,
}

/// LISTEN_ALIGN's answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Alignment {
    /// Taken in turn: the most of the sum first, the reference left where it is.
    pub mics: Vec<MicAlignment>,
    /// The whole sum's gains with every chosen fix.
    pub predicted: Gains,
    pub rendered: HowRendered,
}

/// MIX_MEASURE: render a span through the whole mix and measure tracks and the master.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MeasureMix {
    #[serde(default)]
    pub tracks: BTreeSet<TrackId>,
    pub span: Span,
    /// Measure the master too (rendering far more).
    #[serde(default = "yes")]
    pub master: bool,
    /// After the fader; false: after the effects.
    #[serde(default = "yes")]
    pub post_fader: bool,
    #[serde(default)]
    pub bands: Bands,
    /// Also measure with every Signal instance bypassed (`raw`, `signal_gain_db`).
    #[serde(default)]
    pub bypass_signal: bool,
    /// In one piece on fresh copies (the old default); false: chunks on warm copies.
    #[serde(default = "yes")]
    pub exact: bool,
    /// The whole song afresh, nothing played back.
    #[serde(default)]
    pub full: bool,
}

impl MeasureMix {
    pub fn check(&self) -> Result<(), ListenError> {
        self.span.check()?;
        if self.tracks.is_empty() && !self.master {
            return Err(ListenError::NothingToMeasure);
        }
        Ok(())
    }
}

/// One row of a measure: a track, or the master (`track` none).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrackMeasured {
    pub track: Option<TrackId>,
    pub figures: Figures,
    /// Its part of its parent folder's sum, K-weighted dB; none at the top.
    #[serde(default)]
    pub share_db: Option<f64>,
    /// With Signal bypassed, when asked.
    #[serde(default)]
    pub raw: Option<Figures>,
    #[serde(default)]
    pub latency: u32,
}

impl TrackMeasured {
    /// Processed minus raw loudness: Signal's gain-neutral check.
    pub fn signal_gain_db(&self) -> Option<f64> {
        let raw = self.raw.as_ref()?;
        Some(self.figures.loudness.integrated_lufs - raw.loudness.integrated_lufs)
    }
}

/// MIX_MEASURE's answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Measured {
    pub span: Span,
    pub post_fader: bool,
    pub bands_hz: Vec<f64>,
    pub rows: Vec<TrackMeasured>,
    /// The song's plug-in delay, samples.
    pub latency: u32,
    pub rendered: HowRendered,
}

/// One row of the balance: a track's loudness against a reference's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Balance {
    pub track: TrackId,
    pub lufs: f64,
    /// How far above (positive) or below the reference, dB.
    pub rel_db: f64,
    #[serde(default)]
    pub share_db: Option<f64>,
}

/// studio-mcp's `balance`: every measured track against `reference`,
/// loudest first (the master left out). Refused when the reference wasn't measured.
pub fn balance(measured: &Measured, reference: TrackId) -> Result<Vec<Balance>, ListenError> {
    let against = measured
        .rows
        .iter()
        .find(|row| row.track == Some(reference))
        .ok_or(ListenError::NotMeasured { track: reference })?
        .figures
        .loudness
        .integrated_lufs;
    let mut rows: Vec<Balance> = measured
        .rows
        .iter()
        .filter_map(|row| {
            let lufs = row.figures.loudness.integrated_lufs;
            Some(Balance {
                track: row.track?,
                lufs,
                rel_db: lufs - against,
                share_db: row.share_db,
            })
        })
        .collect();
    rows.sort_by(|a, b| b.lufs.total_cmp(&a.lufs).then(a.track.cmp(&b.track)));
    Ok(rows)
}

/// How loud a section is and how much of it is sung, as the engine reads
/// it from the recordings at their faders (a picture of the arrangement,
/// not a meter's reading).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SectionLevel {
    pub region: MarkId,
    pub name: String,
    pub start: f64,
    pub end: f64,
    pub level_db: f64,
    /// Of the section, 0 to 1.
    pub sung: f64,
}

/// AUTOMATION_SECTIONS's row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SectionContent {
    pub section: SectionLevel,
    /// Louder than halfway between the song's quietest and loudest sections.
    pub loud: bool,
    /// Sung through a quarter of it or more.
    pub vocal: bool,
}

/// A section is vocal from this much sung.
pub const VOCAL_FROM: f64 = 0.25;

/// Each section, loud or not and vocal or not.
pub fn section_contents(levels: &[SectionLevel]) -> Vec<SectionContent> {
    let quietest = levels.iter().map(|level| level.level_db).fold(f64::INFINITY, f64::min);
    let loudest = levels.iter().map(|level| level.level_db).fold(f64::NEG_INFINITY, f64::max);
    let halfway = (quietest + loudest) / 2.0;
    levels
        .iter()
        .map(|level| SectionContent {
            section: level.clone(),
            loud: level.level_db > halfway,
            vocal: level.sung >= VOCAL_FROM,
        })
        .collect()
}

/// LISTEN_RENDER: the audio at each point, rendered as a listen renders it,
/// each to a file of its own in [`LISTEN_FORMAT`]: 48 kHz, 32-bit float,
/// stereo WAV. All in one pass that plays only the tracks heard in a point,
/// so several points take about as long as one; with `master` the whole song
/// plays, which takes longer. `span` is in seconds. Each file's `rendered`
/// says how many passes it took, why more than one, and the time in
/// milliseconds for the whole request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RenderPoints {
    pub points: Vec<Point>,
    pub span: Span,
    /// The folder the files go in; none: the engine's own.
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub exact: bool,
    /// The master too, over the same span, as a file of this name in the
    /// folder (`.wav` after it): from the same pass of the mix as the
    /// points when they're tapped, lined up as a mix render's is. None:
    /// the points alone.
    #[serde(default)]
    pub master: Option<String>,
}

/// A point's file: 48 kHz, 32-bit float, stereo WAV.
pub const LISTEN_FORMAT: Format = Format {
    sample_rate: 48_000,
    sample: crate::Sample::Float32,
    channels: crate::Channels::Stereo,
    file_type: crate::FileType::Wav,
};

/// One point's file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PointFile {
    pub point: Point,
    pub path: String,
    pub loudness: Loudness,
    pub latency: u32,
    /// How the files of this request were rendered: the same in each.
    #[serde(default)]
    pub rendered: HowRendered,
}

/// MIX_RENDER: a [`RenderRequest`], rendered as a measure renders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RenderMix {
    pub request: RenderRequest,
    #[serde(default)]
    pub bypass_signal: bool,
    #[serde(default = "yes")]
    pub exact: bool,
    #[serde(default)]
    pub full: bool,
    /// Edits tried on a private copy, which is what's rendered: the same
    /// list as `compare`'s. The song, its history and what plays have
    /// nothing of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub change: Vec<action_call::Call>,
}

/// What listens keep between calls.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ListenCache {
    pub recordings: u32,
    pub bytes: u64,
    /// Past it, the one heard longest ago goes.
    pub limit_bytes: u64,
    /// Let go to stay under the limit, since the engine began.
    pub evicted: u64,
    /// Plug-in copies kept warm.
    pub warm_copies: u32,
}

/// The cache's bound unless set, MB (`listen.rs:116`).
pub const LISTEN_CACHE_MB: u64 = 32_768;
const MB: u64 = 1_048_576;

/// The bound `limit_mb` asks for, bytes: none or 0 is the default again.
pub fn cache_limit_bytes(limit_mb: Option<u64>) -> u64 {
    match limit_mb {
        None | Some(0) => LISTEN_CACHE_MB * MB,
        Some(mb) => mb.saturating_mul(MB),
    }
}

/// At most this many live taps at once (`listen.rs:134`).
pub const MAX_LIVE_TAPS: usize = 8;
/// What a tap keeps unless asked, seconds; it keeps 1 to 120 (`live.rs:128`).
pub const LIVE_KEEP_S: f64 = 10.0;
/// What a read measures unless asked, seconds.
pub const LIVE_READ_S: f64 = 3.0;

/// A live tap: a point copied out of the audio thread while the song plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LiveTap {
    pub point: Point,
    /// Its last this many seconds are kept.
    pub keep_s: f64,
}

/// The open live taps, by the rule for opening and closing them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LiveTaps {
    taps: Vec<LiveTap>,
}

impl LiveTaps {
    pub fn taps(&self) -> &[LiveTap] {
        &self.taps
    }

    pub fn tap(&self, point: &Point) -> Option<&LiveTap> {
        self.taps.iter().find(|tap| tap.point == *point)
    }

    /// Open a tap on `point` keeping `keep_s` (1 to 120 s). One already
    /// open stays as it is. Refused at a Signal block and past
    /// [`MAX_LIVE_TAPS`].
    pub fn open(&self, point: Point, keep_s: Option<f64>) -> Result<LiveTaps, ListenError> {
        point.at.check()?;
        if !point.at.is_live() {
            return Err(ListenError::NotLive);
        }
        if self.tap(&point).is_some() {
            return Ok(self.clone());
        }
        if self.taps.len() >= MAX_LIVE_TAPS {
            return Err(ListenError::TooManyTaps);
        }
        let keep = keep_s.filter(|keep| keep.is_finite()).unwrap_or(LIVE_KEEP_S).clamp(1.0, 120.0);
        let mut next = self.clone();
        next.taps.push(LiveTap { point, keep_s: keep });
        Ok(next)
    }

    /// Close the tap on `point`; closing one that isn't open changes nothing.
    pub fn close(&self, point: &Point) -> LiveTaps {
        let mut next = self.clone();
        next.taps.retain(|tap| tap.point != *point);
        next
    }
}

/// A live tap's state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TapState {
    pub tap: LiveTap,
    /// Audio heard since it opened, seconds.
    pub heard_s: f64,
    /// Heard in the last half second: the song plays through the point.
    pub receiving: bool,
    /// Blocks the ring had no room for.
    pub dropped_blocks: u64,
}

/// LISTEN_LIVE_READ: what the taps heard in their last `seconds`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReadTaps {
    /// Only this tap; none: every one.
    #[serde(default)]
    pub point: Option<Point>,
    #[serde(default)]
    pub seconds: Option<f64>,
}

impl ReadTaps {
    /// How much of `tap` to measure: `seconds` (3 unless given), at most what it keeps.
    pub fn seconds_of(&self, tap: &LiveTap) -> f64 {
        self.seconds
            .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
            .unwrap_or(LIVE_READ_S)
            .min(tap.keep_s)
    }
}

/// One tap's reading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TapReading {
    pub state: TapState,
    /// How much was measured, seconds.
    pub seconds: f64,
    /// None before it has heard anything.
    pub figures: Option<Figures>,
}

/// The most values a track's samples come to (`TRACK_SAMPLES`).
pub const MAX_TRACK_SAMPLES: u64 = 96_000;
/// The rate a track's samples come at unless asked.
pub const TRACK_SAMPLES_RATE: u32 = 8_000;
/// Peaks unless asked, and at most (`AUDIO_PEAKS`).
pub const TRACK_PEAKS: u32 = 400;
pub const MAX_TRACK_PEAKS: u32 = 4_000;

/// TRACK_SAMPLES: a track's playing items mixed as they play into it (the
/// lane that plays, unmuted, through volume and fades), before its effects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrackSamples {
    pub track: TrackId,
    pub span: Span,
    #[serde(default = "track_samples_rate")]
    pub rate: u32,
    /// 1: mixed to mono.
    #[serde(default = "one")]
    pub channels: u16,
}

fn track_samples_rate() -> u32 {
    TRACK_SAMPLES_RATE
}

fn one() -> u16 {
    1
}

impl TrackSamples {
    /// How many values it comes to: frames (rounded up) × channels.
    pub fn values(&self) -> u64 {
        let frames = self.span.seconds() * f64::from(self.rate);
        let whole = frames as u64;
        let frames = if (whole as f64) < frames { whole + 1 } else { whole };
        frames * u64::from(self.channels)
    }

    pub fn check(&self) -> Result<(), ListenError> {
        self.span.check()?;
        if self.rate == 0 || self.channels == 0 {
            return Err(ListenError::BadRate);
        }
        let values = self.values();
        if values > MAX_TRACK_SAMPLES {
            return Err(ListenError::TooManySamples { values });
        }
        Ok(())
    }
}

/// A track's samples, interleaved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Samples {
    pub from: f64,
    pub rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
}

/// AUDIO_PEAKS: a track's audio (as [`TrackSamples`] mixes it, at the
/// engine's rate) as `points` peaks, each the loudest sample of its slice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrackPeaks {
    pub track: TrackId,
    pub span: Span,
    /// 400 unless asked; more than 4000 is 4000.
    #[serde(default)]
    pub points: Option<u32>,
    /// In dBFS rather than 0 to 1.
    #[serde(default)]
    pub db: bool,
}

impl TrackPeaks {
    /// How many peaks it gives.
    pub fn count(&self) -> u32 {
        self.points.filter(|points| *points > 0).unwrap_or(TRACK_PEAKS).min(MAX_TRACK_PEAKS)
    }
}

/// A track's audio as peaks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Peaks {
    pub from: f64,
    /// Seconds a peak stands for.
    pub step: f64,
    pub peaks: Vec<f32>,
}

/// The loudest sample of each of `points` equal slices of `samples` (one
/// channel, or interleaved: a peak is over every channel). A slice past the
/// end is silent.
pub fn peaks_of(samples: &[f32], points: u32) -> Vec<f32> {
    let points = points as usize;
    (0..points)
        .map(|n| {
            let start = n * samples.len() / points.max(1);
            let end = (n + 1) * samples.len() / points.max(1);
            samples
                .get(start..end)
                .unwrap_or(&[])
                .iter()
                .fold(0.0f32, |peak, sample| peak.max(sample.abs()))
        })
        .collect()
}

/// A boundary resolved on the unchanged song. Bars start at one. A section
/// used as the right boundary includes that whole section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum ListenPlace {
    Seconds(f64),
    Bar { bar: i32 },
    Marker { marker: String },
    Section { section: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ListenRange {
    pub from: ListenPlace,
    pub to: ListenPlace,
}

/// The longest one [`ListenAction::ReadBounce`] waits, in seconds, as one
/// wait for comments does: a relay between two machines gives up at 30. A
/// longer one is asked again by the caller's side.
pub const LONGEST_BOUNCE_WAIT: u32 = 25;

/// Compare a proposed batch on a private copy. With no edits, inspect the
/// original alone. The PNG is supplied unless `short`. Audio is opt-in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Compare {
    pub span: ListenRange,
    #[serde(default)]
    pub change: Vec<action_call::Call>,
    #[serde(default)]
    pub source: Option<crate::Hears>,
    /// Return both level-matched excerpts as mono 16 kHz WAVs (up to 10 s).
    #[serde(default)]
    pub inline: bool,
    /// Both passes always render from the start, even when false.
    #[serde(default)]
    pub exact: bool,
    /// Only what matters, in words first, as `compare_sounds` with `short`
    /// answers, and no picture.
    #[serde(default)]
    pub short: bool,
}

/// Everything anyone can ask of listening. As JSON a request is
/// `{"action": "listen", "points": [...], "span": {...}}`. None of them
/// changes the song or playback.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ListenAction {
    /// Render a stretch, a few seconds at best, and measure each point: a track
    /// before its effects, between any two, after them, or after its fader.
    /// Per point: loudness, true peak, crest, level per octave, width and
    /// correlation, and what compressors and gates did. Name all the points
    /// in one call: they're heard together. `solo` hears tracks alone.
    Listen(Listen),
    /// Whether a change helps: a stretch before and after `change`, both at
    /// the same loudness. The edits are tried on a copy, so the song, its
    /// history and what plays stay as they are. `span` is in seconds, bars,
    /// markers or sections, five minutes at most; `source` hears one point,
    /// or some tracks alone. With no change it measures the stretch as it
    /// is. Both passes render from the song's start.
    Compare(Compare),
    /// What's between tracks' sounds and the master, added up, read off the
    /// song at one time: every gain (trim, EQ output, sends, faders with
    /// their automation, folders and buses) and one curve of every EQ on the
    /// way, with each one's share; the other layers of the same drum beside
    /// it, and the ranges several EQs boost or cut together. Findings in
    /// words first. Effects whose gain follows the level, and plug-ins, are
    /// named and left out. It renders nothing and changes nothing.
    TraceSound(crate::TraceSound),
    /// Two of the song, an export and any sound file, lined up in time and at
    /// the same loudness: what differs in words first, then loudness, tone in
    /// thirds of an octave, width, mono and punch (how far the hits stand
    /// out), overall and in each section. For judging by: it changes nothing.
    /// The song is rendered whole, so it takes as long as an export.
    CompareSounds(crate::CompareSounds),
    /// A drum's hits cut out of the mix where they play, at the drum's
    /// folder (`sum`) and at each mic: level, attack, and how long the low
    /// note, the body and the attack each ring, ms to 20 dB down, followed
    /// for up to 8 s but never into the next hit. Give the hits as seconds,
    /// or as `of`: {"drum": "Tom 1", "section": "Chorus"}. Soft and loud
    /// hits are also read apart. With `change` (mixer, routing and block
    /// parameter edits, tried on a copy) the same hits are read again after
    /// it and held against the first at matched level. It reads the piece
    /// alone: what other drums leak into its mics is part of its sound.
    ListenHits(ListenHits),
    /// LISTEN_ALIGN, without `apply`.
    AlignMics(AlignMics),
    /// Render a stretch of the whole mix and measure each of `tracks`, and
    /// the master: loudness (LUFS), true peak (dBTP), crest and spectrum,
    /// after the fader unless `post_fader` is false. A section answers
    /// sooner than the song.
    MeasureMix(MeasureMix),
    /// Each of the song's sections (its regions): how loud, whether it's one
    /// of the loud ones, and whether it's sung. Read from the recordings at
    /// their faders, without effects: a picture of the arrangement, not a
    /// meter's reading.
    MeasureSections,
    /// Write what's heard at each point over a stretch to a file of its own,
    /// for a person to listen to: 48 kHz, 32-bit float, stereo WAV, with its
    /// loudness. `master` names a file for the whole mix from the same pass.
    /// Only the tracks heard at a point are played, so a short stretch takes
    /// seconds even late in a large song.
    RenderPoints(RenderPoints),
    /// Renders files and answers once they're written, which takes minutes
    /// for a long song: [`ListenAction::StartRender`] answers at once and
    /// says how far it is. (Old Studio's MIX_RENDER.)
    RenderMix(RenderMix),
    /// LISTEN_LIVE `on: true`.
    OpenLiveTap {
        point: Point,
        #[serde(default)]
        keep_s: Option<f64>,
    },
    /// LISTEN_LIVE `on: false`.
    CloseLiveTap { point: Point },
    /// LISTEN_LIVE_READ.
    ReadLiveTaps(ReadTaps),
    /// LISTEN_CACHE with nothing set.
    ReadListenCache,
    /// LISTEN_CACHE `limit_mb`: none or 0 is the default again.
    SetListenCacheLimit {
        #[serde(default)]
        limit_mb: Option<u64>,
    },
    /// LISTEN_CACHE `forget: true`.
    ForgetListenCache,
    /// TRACK_SAMPLES.
    ReadTrackSamples(TrackSamples),
    /// AUDIO_PEAKS.
    ReadTrackPeaks(TrackPeaks),
    /// A song's analysis for agents, from its items' files: [`crate::AnalyzeSong`].
    AnalyzeSong(crate::AnalyzeSong),
    /// Every song of a setlist analysed as [`ListenAction::AnalyzeSong`]
    /// does, in the background, and kept beside each song: a job, its
    /// progress in songs. None: the setlist being played.
    AnalyzeSetlist {
        #[serde(default)]
        setlist: Option<String>,
    },
    /// A render started in the background (what the Render window starts):
    /// its report straight away, then [`ListenAction::ReadRender`] as it
    /// goes. One at a time.
    StartRender(RenderMix),
    /// A render's report: the latest (`id` none) or that one. Each file's
    /// audio over time (its series) only when `series` is asked for, and
    /// then only file `file`'s when one is named (what a window showing
    /// one file draws).
    ReadRender {
        #[serde(default)]
        id: Option<crate::RenderId>,
        #[serde(default)]
        series: bool,
        #[serde(default)]
        file: Option<usize>,
    },
    /// Stop a render between blocks: the file being written is left
    /// unwritten. False when it isn't running.
    CancelRender { id: crate::RenderId },
    /// The renders this engine has made, newest first, then those kept
    /// beside the song's files from before (each with where it's kept,
    /// `saved`, to open it by), all without series.
    ListRenders,
    /// A render's report as it was kept beside its files (`saved`, from the
    /// song's folder): a render from before, opened again.
    OpenRender { path: String },
    /// A render's statistics as a page, written beside its files (from the
    /// song's folder): the latest render's, that one's, or a kept one's.
    /// Answers where the page is.
    ExportRenderPage {
        #[serde(default)]
        id: Option<crate::RenderId>,
        #[serde(default)]
        path: Option<String>,
    },
    /// Prepare, measure or audition a set's album, without changing the session.
    Album { command: AlbumCommand },
    /// Something heard before it's kept: a file, a preset, a plug-in, on
    /// this machine's own output. The song isn't changed.
    Audition { command: AuditionCommand },
    /// A bounce started in the background: a song's mix and stems, or a
    /// whole set's songs, each file with its loudness and true peak. Its
    /// report straight away, then [`ListenAction::ReadBounce`] as it goes.
    /// One at a time; `jobs.cancel_job` stops it.
    StartBounce(crate::BounceRequest),
    /// A bounce's report: the latest, or that one. With `within`, once it's
    /// over, or as it is when that time is up (`phase` is still `running`).
    ReadBounce {
        #[serde(default)]
        id: Option<crate::BounceId>,
        /// How long to wait for its end, in seconds; none: not at all.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        within: Option<u32>,
    },
}

impl ListenAction {
    /// A render over "the time selection" made one over the span
    /// `selection` is (start, end seconds). A time selection is a person's
    /// own (presence), never the engine's, so whoever sends the render
    /// fills it in. None selected, or nothing between its ends: as asked
    /// (refused, there being no selection); any other action as it was.
    #[must_use]
    pub fn with_time_selection(self, selection: Option<(f64, f64)>) -> Self {
        let Some((from, to)) = selection.filter(|(from, to)| to > from) else {
            return self;
        };
        let over = |mut mix: RenderMix| {
            if mix.request.range == crate::Range::TimeSelection {
                mix.request.range = crate::Range::Span { from, to };
            }
            mix
        };
        match self {
            ListenAction::StartRender(mix) => ListenAction::StartRender(over(mix)),
            ListenAction::RenderMix(mix) => ListenAction::RenderMix(over(mix)),
            other => other,
        }
    }

    /// Why it would be refused before anything is rendered, if it would.
    pub fn check(&self) -> Result<(), ListenError> {
        match self {
            ListenAction::Compare(compare) => match &compare.source {
                Some(crate::Hears::Point { point }) => point.at.check(),
                Some(crate::Hears::Solo { tracks }) if tracks.is_empty() => Err(ListenError::NothingToMeasure),
                Some(crate::Hears::Version { heard, .. }) if heard.is_empty() => Err(ListenError::NothingToMeasure),
                _ => Ok(()),
            },
            ListenAction::Listen(listen) => listen.check(),
            ListenAction::TraceSound(trace) => trace.check(),
            ListenAction::CompareSounds(compare) => compare.check(),
            ListenAction::ListenHits(hits) => hits.check(),
            ListenAction::AlignMics(align) => align.check(),
            ListenAction::MeasureMix(measure) => measure.check(),
            ListenAction::RenderPoints(render) => {
                if render.points.is_empty() {
                    return Err(ListenError::NoPoints);
                }
                render.points.iter().try_for_each(|point| point.at.check())?;
                render.span.check()
            }
            ListenAction::RenderMix(mix) => crate::check(&mix.request).map_err(ListenError::Render),
            ListenAction::StartRender(mix) => crate::check(&mix.request).map_err(ListenError::Render),
            ListenAction::StartBounce(bounce) => bounce.check().map_err(ListenError::Render),
            ListenAction::OpenLiveTap { point, keep_s } => LiveTaps::default().open(point.clone(), *keep_s).map(drop),
            ListenAction::ReadTrackSamples(samples) => samples.check(),
            ListenAction::ReadTrackPeaks(peaks) => peaks.span.check(),
            ListenAction::AnalyzeSong(analyze) => analyze.check(),
            ListenAction::MeasureSections
            | ListenAction::AnalyzeSetlist { .. }
            | ListenAction::CloseLiveTap { .. }
            | ListenAction::ReadLiveTaps(_)
            | ListenAction::ReadListenCache
            | ListenAction::SetListenCacheLimit { .. }
            | ListenAction::ForgetListenCache
            | ListenAction::ReadRender { .. }
            | ListenAction::CancelRender { .. }
            | ListenAction::ListRenders
            | ListenAction::OpenRender { .. }
            | ListenAction::ExportRenderPage { .. }
            | ListenAction::Album { .. }
            | ListenAction::Audition { .. }
            | ListenAction::ReadBounce { .. } => Ok(()),
        }
    }
}

/// Why a listen was refused or failed.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ListenError {
    #[error("{from} to {to} is nothing to listen to")]
    EmptySpan { from: f64, to: f64 },
    #[error("listen to at least one point")]
    NoPoints,
    #[error("effects are placed from 1")]
    NoPlaceZero,
    #[error("a block point needs the block's id")]
    NoBlock,
    #[error("there's no track {}", track.0)]
    NoSuchTrack { track: TrackId },
    #[error("two sounds are compared: the song and a file, or two files")]
    SameSound,
    #[error("a sound file needs its path")]
    NoFile,
    #[error("a piece needs its hits")]
    NoHits,
    #[error("{at} isn't a time")]
    NotATime { at: f64 },
    #[error("give the hits as times (`hits`) or by name (`of`), not both")]
    HitsTwice,
    #[error("a hit's window is from 0 ms before, and up to 8000 ms after")]
    BadWindow,
    #[error("an all-pass section is 30 to 400 Hz with a Q from 0.5 to 2")]
    BadAllPass { section: AllPass },
    #[error("a fix has at most two second-order all-pass sections and one first-order")]
    TooManyAllPass,
    #[error("measure some tracks or the master")]
    NothingToMeasure,
    #[error("track {} wasn't measured", track.0)]
    NotMeasured { track: TrackId },
    #[error("a block inside Signal can't be tapped live")]
    NotLive,
    #[error("at most 8 live taps at once")]
    TooManyTaps,
    #[error("a rate and a channel count are at least 1")]
    BadRate,
    #[error("{values} values is more than 96000: ask for less")]
    TooManySamples { values: u64 },
    #[error("it failed: {why}")]
    Failed { why: String },
    #[error("stopped part way: no file was left half written")]
    Cancelled,
    #[error("there's no render {id}: none has been made with that number")]
    NoSuchRender { id: crate::RenderId },
    #[error("a render is already running: one at a time")]
    RenderRunning,
    /// What this engine can't do yet, and what it waits on.
    #[error("not yet: {why}")]
    NotYet { why: String },
    /// A render's own refusal, written as it is: a tag around it would be a
    /// second `error` beside its own, and read back as neither.
    #[error(transparent)]
    #[serde(untagged)]
    Render(crate::RenderError),
}

/// The engine's listening: renders only what's asked, offline, beside
/// playback. Each request is checked by its own rule first
/// ([`ListenAction::check`]); a refused one renders nothing.
#[architect::service(fake)]
pub trait Listening {
    fn listen(&self, request: Listen) -> Result<Heard, ListenError>;

    fn listen_hits(&self, request: ListenHits) -> Result<HitsHeard, ListenError>;

    /// [`ListenAction::TraceSound`].
    fn trace_sound(&self, request: crate::TraceSound) -> Result<crate::SoundTraced, ListenError>;

    /// [`ListenAction::CompareSounds`].
    fn compare_sounds(&self, request: crate::CompareSounds) -> Result<crate::SoundsCompared, ListenError>;

    fn align_mics(&self, request: AlignMics) -> Result<Alignment, ListenError>;

    fn measure_mix(&self, request: MeasureMix) -> Result<Measured, ListenError>;

    /// Every region of the song, by [`section_contents`]: its level from
    /// every track, how much is sung from the tracks named as voices.
    fn measure_sections(&self) -> Result<crate::SectionsMeasured, ListenError>;

    fn render_points(&self, request: RenderPoints) -> Result<Vec<PointFile>, ListenError>;

    fn render_mix(&self, request: RenderMix) -> Result<Vec<RenderedFile>, ListenError>;

    /// By [`LiveTaps::open`].
    fn open_live_tap(&self, point: Point, keep_s: Option<f64>) -> Result<TapState, ListenError>;

    /// Whether one was open.
    fn close_live_tap(&self, point: Point) -> bool;

    fn read_live_taps(&self, request: ReadTaps) -> Vec<TapReading>;

    fn listen_cache(&self) -> ListenCache;

    /// By [`cache_limit_bytes`]; what's past it goes now.
    fn set_listen_cache_limit(&self, limit_mb: Option<u64>) -> ListenCache;

    /// Everything kept goes; the next listen renders and copies afresh.
    fn forget_listen_cache(&self) -> ListenCache;

    fn track_samples(&self, request: TrackSamples) -> Result<Samples, ListenError>;

    fn track_peaks(&self, request: TrackPeaks) -> Result<Peaks, ListenError>;

    fn analyze_song(&self, request: crate::AnalyzeSong) -> Result<crate::SongAnalysis, ListenError>;
    /// [`ListenAction::StartRender`]: the report, without series.
    fn start_render(&self, request: RenderMix) -> Result<crate::RenderReport, ListenError>;
    /// [`ListenAction::ReadRender`].
    fn read_render(&self, id: Option<crate::RenderId>, series: bool, file: Option<usize>) -> Result<crate::RenderReport, ListenError>;
    /// [`ListenAction::CancelRender`].
    fn cancel_render(&self, id: crate::RenderId) -> bool;
    /// [`ListenAction::ListRenders`].
    fn list_renders(&self) -> Vec<crate::RenderReport>;
    /// [`ListenAction::OpenRender`].
    fn open_render(&self, path: String) -> Result<crate::RenderReport, ListenError>;
    /// [`ListenAction::ExportRenderPage`]: the page's path, from the song's folder.
    fn export_render_page(&self, id: Option<crate::RenderId>, path: Option<String>) -> Result<String, ListenError>;
}

/// The JSON Schema of [`ListenAction`], for the command line's and MCP's lists.
pub fn listen_action_schema() -> schemars::Schema {
    schemars::schema_for!(ListenAction)
}

#[cfg(test)]
#[path = "listening_tests.rs"]
mod tests;

/// The album monitor plays from a prepared render. A reference is a
/// separate WAV, never included in the album or used to change its gain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AlbumCommand {
    Prepare {
        setlist: String,
        #[serde(default)]
        reference: Option<String>,
    },
    Read,
    /// The set entry's id. None plays the reference. Matched comparisons
    /// play just that song. Ordinary playback continues through the gaps.
    Play {
        entry: Option<u64>,
        #[serde(default)]
        offset_s: f64,
        #[serde(default)]
        matched: bool,
    },
    Stop,
}

/// Measurements of one prepared set entry, or of the reference.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AlbumMeasurement {
    /// Offline effects that passed dry, including track and song position.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub losses: Vec<String>,
    #[serde(default)]
    pub unavailable: Vec<(Option<u64>, String)>,
    #[serde(default)]
    pub spectrum: Vec<f64>,
    #[serde(default)]
    pub rack: String,
    #[serde(default)]
    pub printed: Option<String>,
    #[serde(default)]
    pub waveform: Vec<u8>,
    #[serde(default)]
    pub last_sound: Option<f64>,
    #[serde(default)]
    pub reused: bool,
    pub entry: Option<u64>,
    pub title: String,
    pub artist: String,
    pub isrc: String,
    pub chain: Vec<String>,
    pub from: f64,
    pub to: f64,
    pub loudness: crate::Loudness,
}

/// Preparing a new album invalidates the old comparison immediately.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AlbumReport {
    /// Input/output peak dBFS and linked gain reduction dB, oldest first.
    #[serde(default)]
    pub history: Vec<[f32; 3]>,
    #[serde(default)]
    pub held_gr: f32,
    /// Momentary, short-term and integrated LUFS since play.
    #[serde(default)]
    pub live_lufs: Option<[f64; 3]>,
    #[serde(default)]
    pub matched_lufs: Option<f64>,
    #[serde(default)]
    pub measuring: bool,
    #[serde(default)]
    pub outdated: Vec<u64>,
    /// Entry and percentage of its render completed.
    #[serde(default)]
    pub progress: Vec<(u64, u8)>,
    #[serde(default)]
    pub album: Option<crate::Loudness>,
    #[serde(default)]
    pub duration: f64,
    /// Current entry, offset in seconds and whether the device is still playing.
    #[serde(default)]
    pub cursor: Option<(Option<u64>, f64, bool)>,
    #[serde(default)]
    pub stale: bool,
    pub setlist: String,
    pub preparing: bool,
    pub error: Option<String>,
    pub measured: Vec<AlbumMeasurement>,
}

/// Hearing something before it's kept. One at a time: another `play`, or a
/// `stop`, ends it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AuditionCommand {
    Play {
        source: AuditionSource,
        /// Where in the song, in seconds: whose tempo and key it takes, and
        /// what an effect is heard on.
        #[serde(default)]
        at: f64,
        /// A loop at the song's tempo and in its key, where it says its own.
        #[serde(default = "matches")]
        match_song: bool,
    },
    Stop,
}

fn matches() -> bool {
    true
}

/// What's heard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AuditionSource {
    /// An audio or MIDI file, by its whole path.
    File { path: String },
    /// A block preset, by its id: an instrument's plays a phrase; an
    /// effect's is heard on `track`, in its own of that processor.
    Preset {
        id: String,
        #[serde(default)]
        track: Option<TrackId>,
    },
    /// A plug-in or one of our own (`fts:synth`, `clap:org.example.delay`),
    /// as it opens: heard as a preset is.
    Plugin {
        id: String,
        #[serde(default)]
        track: Option<TrackId>,
    },
}

/// What an audition plays: nothing (0 s) once it's stopped.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Auditioned {
    pub seconds: f64,
    /// How much faster than its own tempo a loop plays.
    pub rate: f64,
    /// How far it was moved to the song's key.
    pub semitones: i32,
}
