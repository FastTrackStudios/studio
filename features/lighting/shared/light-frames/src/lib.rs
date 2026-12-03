//! DMX frame goldens: what a show put on the wire, frame by frame, kept so
//! that every later change to lighting proves itself against it (Ignition
//! plan, issue 01).
//!
//! - [`Golden`]: recorded frames, every universe, at a fixed rate, read from
//!   a deflated file of raw frames (`<frames> × <universes> × 512` bytes).
//!   Out of the Black's golden was recorded from old Studio's own engine
//!   (`6985ad98f`, `ignition-viz`'s playback ticked headless, the recorder
//!   in `old-studio/golden_frames.rs.txt`): see `lighting-data`'s
//!   `data/goldens/README.md`.
//! - [`AudioPlan`] and [`song_clock`]: the clock a golden was recorded
//!   against (a song's beats through its audio's warp markers) as a
//!   project tempo map, so the rewrite's engine plays the same beat at the
//!   same frame.
//! - [`Kinds`] and [`compare`]: two runs of frames compared channel by
//!   channel, each channel named by what it drives (dimmer, colour,
//!   position, beam, strobe), with a tolerance per kind, never one for
//!   all: a difference is counted and listed, not hidden.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::Path;

use fixture::Attribute;
use tempo_map::{TempoMap, TempoPoint, TimeSignature};

/// Channels in a universe.
pub const CHANNELS: usize = 512;

/// Recorded frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Golden {
    /// Frames a second.
    pub hz: u32,
    /// The universes each frame carries, in order.
    pub universes: Vec<u16>,
    /// Every frame: `universes.len() × 512` bytes.
    pub frames: Vec<Vec<u8>>,
}

/// Why a golden couldn't be read.
#[derive(Debug)]
pub enum GoldenError {
    /// The file isn't there or doesn't inflate.
    Read(String),
    /// Its length isn't whole frames.
    Torn { bytes: usize, frame: usize },
}

impl std::error::Error for GoldenError {}

impl std::fmt::Display for GoldenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GoldenError::Read(why) => write!(f, "reading a golden: {why}"),
            GoldenError::Torn { bytes, frame } => write!(f, "{bytes} bytes isn't a whole number of {frame}-byte frames"),
        }
    }
}

impl Golden {
    /// Raw frames deflated (zlib), as `lighting-data`'s goldens are.
    ///
    /// # Errors
    /// The file doesn't read, doesn't inflate, or isn't whole frames.
    pub fn read(path: &Path, hz: u32, universes: &[u16]) -> Result<Golden, GoldenError> {
        let packed = std::fs::read(path).map_err(|e| GoldenError::Read(format!("{}: {e}", path.display())))?;
        let raw = inflate(&packed).map_err(|e| GoldenError::Read(format!("{}: {e}", path.display())))?;
        Golden::from_raw(&raw, hz, universes)
    }

    /// Frames from raw bytes, `universes.len() × 512` each.
    ///
    /// # Errors
    /// The bytes aren't whole frames.
    pub fn from_raw(raw: &[u8], hz: u32, universes: &[u16]) -> Result<Golden, GoldenError> {
        let frame = CHANNELS * universes.len().max(1);
        if raw.len() % frame != 0 {
            return Err(GoldenError::Torn { bytes: raw.len(), frame });
        }
        Ok(Golden {
            hz,
            universes: universes.to_vec(),
            frames: raw.chunks_exact(frame).map(<[u8]>::to_vec).collect(),
        })
    }

    /// Frame `k`'s 512 bytes of `universe`.
    #[must_use]
    pub fn universe(&self, k: usize, universe: u16) -> Option<&[u8]> {
        let slot = self.universes.iter().position(|u| *u == universe)?;
        self.frames.get(k)?.get(slot * CHANNELS..(slot + 1) * CHANNELS)
    }
}

/// Inflate a zlib stream (how `lighting-data` packs its big files).
///
/// # Errors
/// The bytes aren't a zlib stream.
pub fn inflate(packed: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut raw = Vec::new();
    flate2::read::ZlibDecoder::new(packed).read_to_end(&mut raw)?;
    Ok(raw)
}

/// A song's audio against its beats: warp markers `(audio second, clip
/// beat)`, the song beat being the clip beat plus `beat_offset` (old
/// Studio's `<song>.audio.json`).
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct AudioPlan {
    /// The audio's length.
    pub seconds: f64,
    pub beat_offset: f64,
    pub warp: Vec<(f64, f64)>,
}

impl AudioPlan {
    /// The song beat playing at an audio second: straight lines between
    /// markers, the end segments carried on (old Studio's
    /// `cook_timeline::Plan::beat_at`, the same arithmetic).
    #[must_use]
    pub fn beat_at(&self, seconds: f64) -> f64 {
        let pairs: Vec<&[(f64, f64)]> = self.warp.windows(2).collect();
        let Some(pick) = pairs.iter().find(|w| seconds <= w[1].0).or_else(|| pairs.last()) else {
            return self.beat_offset;
        };
        let ((s0, b0), (s1, b1)) = (pick[0], pick[1]);
        let t = if (s1 - s0).abs() < 1e-9 { 0.0 } else { (seconds - s0) / (s1 - s0) };
        (b1 - b0).mul_add(t, b0) + self.beat_offset
    }

    /// The tempo of each warp segment: `(audio second it starts, bpm)`.
    #[must_use]
    pub fn segments(&self) -> Vec<(f64, f64)> {
        self.warp
            .windows(2)
            .map(|w| {
                let ((s0, b0), (s1, b1)) = (w[0], w[1]);
                (s0, (b1 - b0) * 60.0 / (s1 - s0))
            })
            .collect()
    }
}

/// Where every bar starts in song beats, sections laid end to end from beat
/// 0 in 4/4, a section's part bar (16.75 bars) ending on a short bar: old
/// Studio's `cook_timeline::bar_starts`. The last entry is the song's end.
#[must_use]
pub fn bar_starts(section_bars: &[f64]) -> Vec<f64> {
    let mut starts = Vec::new();
    let mut beat = 0.0_f64;
    for &bars in section_bars {
        let whole = bars.floor();
        let mut n = 0.0;
        while n < whole {
            starts.push(beat);
            beat += 4.0;
            n += 1.0;
        }
        let part = (bars - whole) * 4.0;
        if part > 1e-6 {
            starts.push(beat);
            beat += part;
        }
    }
    starts.push(beat);
    starts
}

/// The project tempo map a golden's clock comes to: the audio starts at
/// `lead_frames / hz` seconds (a whole frame, so the golden's frames fall
/// on the engine's), the beats before it (the count-in) spread evenly over
/// the lead, then each warp segment's tempo, and a meter change wherever a
/// bar is not four beats.
#[must_use]
pub fn song_clock(plan: &AudioPlan, bar_starts: &[f64], hz: u32, lead_frames: u32) -> TempoMap {
    let lead = f64::from(lead_frames) / f64::from(hz.max(1));
    let first = plan.beat_at(0.0);
    let count_in = first * 60.0 / lead;
    // Tempo segments in project seconds: (from, bpm, beat at from).
    let mut segments = vec![(0.0, count_in, 0.0)];
    for (s, bpm) in plan.segments() {
        segments.push((lead + s, bpm, plan.beat_at(s)));
    }
    let second_of = |beat: f64| -> (f64, f64) {
        let seg = segments.iter().rev().find(|(_, _, b)| *b <= beat + 1e-9).copied().unwrap_or(segments[0]);
        (seg.0 + (beat - seg.2) * 60.0 / seg.1, seg.1)
    };
    let mut points: Vec<TempoPoint> = segments.iter().skip(1).map(|(at, bpm, _)| TempoPoint::new(*at, *bpm)).collect();
    let mut meter = 4.0_f64;
    for w in bar_starts.windows(2) {
        let length = w[1] - w[0];
        if (length - meter).abs() > 1e-6 {
            meter = length;
            let (at, bpm) = second_of(w[0]);
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a bar of a few whole beats")]
            let numerator = length.round() as u32;
            points.push(TempoPoint {
                signature: Some(TimeSignature::new(numerator, 4)),
                ..TempoPoint::new(at, bpm)
            });
        }
    }
    TempoMap::from_points(count_in, TimeSignature::COMMON, points)
}

/// What a channel drives, for its tolerance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Dimmer,
    Colour,
    Position,
    Beam,
    Strobe,
    Other,
    /// No patched fixture drives it.
    Unpatched,
}

impl Kind {
    /// The kind of an attribute.
    #[must_use]
    pub fn of(attribute: &Attribute) -> Kind {
        match attribute {
            Attribute::Dimmer => Kind::Dimmer,
            Attribute::ColorAdd { .. } | Attribute::ColorWheel { .. } => Kind::Colour,
            Attribute::Pan | Attribute::Tilt | Attribute::PanFine | Attribute::TiltFine => Kind::Position,
            Attribute::GoboWheel { .. } | Attribute::Zoom | Attribute::Focus | Attribute::Iris => Kind::Beam,
            Attribute::Strobe => Kind::Strobe,
            Attribute::Custom(_) => Kind::Other,
        }
    }
}

/// Every patched channel's kind, by `(universe, channel0)`.
#[derive(Debug, Clone, Default)]
pub struct Kinds(BTreeMap<(u16, u16), Kind>);

impl Kinds {
    /// From a patch: each fixture's channel map at each of its addresses.
    #[must_use]
    pub fn of_patch(table: &dmx_encode::PatchTable) -> Kinds {
        let mut kinds = BTreeMap::new();
        for (_, patched) in table.iter() {
            for addr in patched.addresses() {
                for (offset, attribute) in &patched.map.channels {
                    let channel0 = addr.start_channel.saturating_sub(1).saturating_add(*offset);
                    kinds.insert((addr.universe, channel0), Kind::of(attribute));
                }
            }
        }
        Kinds(kinds)
    }

    #[must_use]
    pub fn get(&self, universe: u16, channel0: u16) -> Kind {
        self.0.get(&(universe, channel0)).copied().unwrap_or(Kind::Unpatched)
    }
}

/// How far a byte may be off, per kind (0 = exact).
#[derive(Debug, Clone, Default)]
pub struct Tolerance(pub BTreeMap<Kind, u8>);

impl Tolerance {
    /// Every kind exact.
    #[must_use]
    pub fn exact() -> Tolerance {
        Tolerance::default()
    }

    #[must_use]
    pub fn with(mut self, kind: Kind, bytes: u8) -> Tolerance {
        self.0.insert(kind, bytes);
        self
    }

    fn allows(&self, kind: Kind) -> u8 {
        self.0.get(&kind).copied().unwrap_or(0)
    }
}

/// One channel of one frame that differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Difference {
    pub frame: usize,
    pub universe: u16,
    /// 0-based.
    pub channel0: u16,
    pub kind: Kind,
    pub expected: u8,
    pub actual: u8,
}

/// Two runs compared.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub frames: usize,
    /// Frames identical byte for byte.
    pub exact_frames: usize,
    /// Frames within the tolerance (exact ones included).
    pub within_frames: usize,
    /// Per kind: channel-frames compared, off at all, off beyond the
    /// tolerance, and the largest difference.
    pub by_kind: BTreeMap<Kind, KindCount>,
    /// The first differences beyond the tolerance, in frame order.
    pub first_beyond: Vec<Difference>,
}

/// One kind's counts in a [`Report`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KindCount {
    pub compared: usize,
    pub off: usize,
    pub beyond: usize,
    pub largest: u8,
}

/// How many of the differences beyond tolerance a report keeps.
pub const KEPT: usize = 64;

/// Compare `actual` with `golden`, frame for frame over `frames` (golden
/// indices), `actual(k, bytes)` writing frame `k`'s bytes in the golden's
/// universe order.
pub fn compare(
    golden: &Golden,
    frames: impl IntoIterator<Item = usize>,
    kinds: &Kinds,
    tolerance: &Tolerance,
    mut actual: impl FnMut(usize, &mut [u8]),
) -> Report {
    let mut report = Report::default();
    let mut got = vec![0u8; CHANNELS * golden.universes.len().max(1)];
    for k in frames {
        let Some(expected) = golden.frames.get(k) else { break };
        got.fill(0);
        actual(k, &mut got);
        report.frames += 1;
        let (mut exact, mut within) = (true, true);
        for (slot, universe) in golden.universes.iter().enumerate() {
            for channel0 in 0..CHANNELS {
                let at = slot * CHANNELS + channel0;
                let (e, a) = (expected[at], got[at]);
                #[expect(clippy::cast_possible_truncation, reason = "a channel index is below 512")]
                let kind = kinds.get(*universe, channel0 as u16);
                let count = report.by_kind.entry(kind).or_default();
                count.compared += 1;
                if e == a {
                    continue;
                }
                exact = false;
                let off = e.abs_diff(a);
                count.off += 1;
                count.largest = count.largest.max(off);
                if off > tolerance.allows(kind) {
                    within = false;
                    count.beyond += 1;
                    if report.first_beyond.len() < KEPT {
                        #[expect(clippy::cast_possible_truncation, reason = "a channel index is below 512")]
                        report.first_beyond.push(Difference {
                            frame: k,
                            universe: *universe,
                            channel0: channel0 as u16,
                            kind,
                            expected: e,
                            actual: a,
                        });
                    }
                }
            }
        }
        report.exact_frames += usize::from(exact);
        report.within_frames += usize::from(within);
    }
    report
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "{} frames: {} exact, {} within tolerance", self.frames, self.exact_frames, self.within_frames)?;
        for (kind, c) in &self.by_kind {
            if c.off > 0 {
                writeln!(f, "  {kind:?}: {} of {} channel-frames off (largest {}), {} beyond", c.off, c.compared, c.largest, c.beyond)?;
            }
        }
        for d in self.first_beyond.iter().take(16) {
            writeln!(f, "  frame {} u{} ch{} ({:?}): golden {} got {}", d.frame, d.universe, d.channel0 + 1, d.kind, d.expected, d.actual)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_starts_end_a_part_section_on_a_short_bar() {
        assert_eq!(bar_starts(&[2.0, 0.75, 1.0]), vec![0.0, 4.0, 8.0, 11.0, 15.0]);
    }

    #[test]
    fn the_clock_puts_each_warp_beat_at_its_audio_second() {
        let plan = AudioPlan {
            seconds: 10.0,
            beat_offset: 4.0,
            warp: vec![(0.0, 3.625), (6.0, 19.625), (10.0, 27.625)],
        };
        let map = song_clock(&plan, &bar_starts(&[16.0]), 40, 115);
        let lead = 115.0 / 40.0;
        for s in [0.0, 1.0, 6.0, 8.0] {
            let beats = map.beats_at(time::Seconds(lead + s)).0;
            assert!((beats - plan.beat_at(s)).abs() < 1e-9, "{s}: {beats} vs {}", plan.beat_at(s));
        }
    }

    #[test]
    fn a_short_bar_is_a_meter_change() {
        let plan = AudioPlan {
            seconds: 100.0,
            beat_offset: 0.0,
            warp: vec![(0.0, 2.0), (100.0, 202.0)],
        };
        let map = song_clock(&plan, &bar_starts(&[1.75, 1.0]), 40, 40);
        // Bar 2 is three beats, so bar 3 starts on beat 7.
        let bar3 = map.beats_at_bar(tempo_map::BarPosition { bar: 3, beat: 1, fraction: 0.0 }).0;
        assert!((bar3 - 7.0).abs() < 1e-9, "{bar3}");
    }

    #[test]
    fn compare_counts_by_kind_and_keeps_what_is_beyond() {
        let golden = Golden::from_raw(&[0; 1024], 40, &[1]).unwrap();
        let mut kinds = Kinds::default();
        kinds.0.insert((1, 0), Kind::Dimmer);
        kinds.0.insert((1, 1), Kind::Position);
        let mut frame = vec![0u8; 512];
        frame[0] = 2;
        frame[1] = 1;
        let report = compare(&golden, 0..2, &kinds, &Tolerance::exact().with(Kind::Position, 1), |_, out| out.copy_from_slice(&frame));
        assert_eq!(report.frames, 2);
        assert_eq!(report.exact_frames, 0);
        assert_eq!(report.within_frames, 0);
        assert_eq!(report.by_kind[&Kind::Position].beyond, 0);
        assert_eq!(report.by_kind[&Kind::Dimmer].beyond, 2);
        assert_eq!(report.first_beyond.len(), 2);
    }
}
