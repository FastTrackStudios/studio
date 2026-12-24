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
//! - The clock a golden was recorded against (a song's beats through its
//!   audio's warp markers) is `show-import`'s `song_clock`.
//! - [`Kinds`] and [`compare`]: two runs of frames compared channel by
//!   channel, each channel named by what it drives (dimmer, colour,
//!   position, beam, strobe), with a tolerance per kind, never one for
//!   all: a difference is counted and listed, not hidden.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::Path;

use fixture::Attribute;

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
        if !raw.len().is_multiple_of(frame) {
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
        writeln!(
            f,
            "{} frames: {} exact, {} within tolerance",
            self.frames, self.exact_frames, self.within_frames
        )?;
        for (kind, c) in &self.by_kind {
            if c.off > 0 {
                writeln!(
                    f,
                    "  {kind:?}: {} of {} channel-frames off (largest {}), {} beyond",
                    c.off, c.compared, c.largest, c.beyond
                )?;
            }
        }
        for d in self.first_beyond.iter().take(16) {
            writeln!(
                f,
                "  frame {} u{} ch{} ({:?}): golden {} got {}",
                d.frame,
                d.universe,
                d.channel0 + 1,
                d.kind,
                d.expected,
                d.actual
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod compare_tests {
    use super::*;

    #[test]
    fn compare_counts_by_kind_and_keeps_what_is_beyond() {
        let golden = Golden::from_raw(&[0; 1024], 40, &[1]).unwrap();
        let mut kinds = Kinds::default();
        kinds.0.insert((1, 0), Kind::Dimmer);
        kinds.0.insert((1, 1), Kind::Position);
        let mut frame = vec![0u8; 512];
        frame[0] = 2;
        frame[1] = 1;
        let report = compare(&golden, 0..2, &kinds, &Tolerance::exact().with(Kind::Position, 1), |_, out| {
            out.copy_from_slice(&frame)
        });
        assert_eq!(report.frames, 2);
        assert_eq!(report.exact_frames, 0);
        assert_eq!(report.within_frames, 0);
        assert_eq!(report.by_kind[&Kind::Position].beyond, 0);
        assert_eq!(report.by_kind[&Kind::Dimmer].beyond, 2);
        assert_eq!(report.first_beyond.len(), 2);
    }
}

/// The screen and broadcast photosensitivity guidance (3 flashes a second),
/// what a flash report measures against: a show over it wants a strobe
/// warning. Not a default ceiling (there is none; a venue sets one).
pub const STROBE_CEILING_HZ: f64 = 3.0;

/// A stretch of frames where a fixture (or the rig) flashes faster than a
/// ceiling.
#[derive(Debug, Clone, PartialEq)]
pub struct Flashing {
    /// The dimmer channel (universe, 0-based channel), or `None` for the
    /// rig as a whole.
    pub channel: Option<(u16, u16)>,
    pub from_frame: usize,
    pub to_frame: usize,
    /// The most flashes in any one second of the stretch.
    pub peak_hz: f64,
}

/// Where `frames` flash faster than `ceiling_hz`: a flash is a dimmer
/// channel rising from below a quarter to above half (hysteresis, so a
/// shimmer near one level isn't counted), counted over a sliding second;
/// the rig flashes when any of its dimmers does in a frame. Shutter strobe
/// channels are found by [`strobe_channel_frames`].
#[must_use]
pub fn flashing(golden: &Golden, kinds: &Kinds, ceiling_hz: f64) -> Vec<Flashing> {
    let window = usize::try_from(golden.hz.max(1)).unwrap_or(40);
    let dimmers: Vec<(u16, u16)> = kinds.0.iter().filter(|(_, k)| **k == Kind::Dimmer).map(|(at, _)| *at).collect();
    let mut flashes: Vec<Vec<bool>> = vec![vec![false; golden.frames.len()]; dimmers.len() + 1];
    for (d, (universe, channel)) in dimmers.iter().enumerate() {
        let mut lit = false;
        #[expect(
            clippy::needless_range_loop,
            reason = "k is the frame, read from the golden and set in each flashes row"
        )]
        for k in 0..golden.frames.len() {
            let level = golden.universe(k, *universe).map_or(0, |u| u[usize::from(*channel)]);
            if !lit && level >= 128 {
                lit = true;
                flashes[d][k] = true;
                flashes[dimmers.len()][k] = true;
            } else if lit && level < 64 {
                lit = false;
            }
        }
    }
    let mut out = Vec::new();
    for (d, rises) in flashes.iter().enumerate() {
        let channel = dimmers.get(d).copied();
        let mut stretch: Option<Flashing> = None;
        let mut count = 0usize;
        for k in 0..rises.len() {
            count += usize::from(rises[k]);
            if k >= window {
                count -= usize::from(rises[k - window]);
            }
            #[expect(clippy::cast_precision_loss, reason = "a count of frames in a second")]
            let rate = count as f64;
            if rate > ceiling_hz {
                let s = stretch.get_or_insert(Flashing {
                    channel,
                    from_frame: k.saturating_sub(window - 1),
                    to_frame: k,
                    peak_hz: rate,
                });
                s.to_frame = k;
                s.peak_hz = s.peak_hz.max(rate);
            } else if let Some(done) = stretch.take() {
                out.push(done);
            }
        }
        out.extend(stretch);
    }
    out
}

/// Frames in which any shutter strobe channel is open past its closed
/// range (a non-zero byte: what a strobe means is the fixture's own).
#[must_use]
pub fn strobe_channel_frames(golden: &Golden, kinds: &Kinds) -> usize {
    let strobes: Vec<(u16, u16)> = kinds.0.iter().filter(|(_, k)| **k == Kind::Strobe).map(|(at, _)| *at).collect();
    (0..golden.frames.len())
        .filter(|k| {
            strobes
                .iter()
                .any(|(u, c)| golden.universe(*k, *u).is_some_and(|b| b[usize::from(*c)] != 0))
        })
        .count()
}

#[cfg(test)]
mod strobe_tests {
    use super::*;

    #[test]
    fn a_dimmer_flashing_at_five_hertz_is_over_three_and_at_two_is_not() {
        let hz = 40;
        let frame = |on: bool| {
            let mut f = vec![0u8; 512];
            f[0] = if on { 255 } else { 0 };
            f
        };
        let run = |period: usize| {
            let raw: Vec<u8> = (0..hz as usize * 4).flat_map(|k| frame(k % period < period / 2)).collect();
            Golden::from_raw(&raw, hz, &[1]).unwrap()
        };
        let mut kinds = Kinds::default();
        kinds.0.insert((1, 0), Kind::Dimmer);
        let fast = flashing(&run(8), &kinds, STROBE_CEILING_HZ);
        assert_eq!(fast.iter().filter(|f| f.channel.is_some()).count(), 1);
        assert!((fast[0].peak_hz - 5.0).abs() < 1e-9, "{fast:?}");
        assert!(flashing(&run(20), &kinds, STROBE_CEILING_HZ).is_empty());
    }
}

#[cfg(test)]
mod tests;
