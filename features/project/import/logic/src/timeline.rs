//! The song's timeline: its starting tempo, tempo map, meter (time
//! signature) map and markers.
//!
//! Ported from LogicProFormatWriter (see the crate's `NOTICE`):
//! `ProjectData.get_tempo_map`, `get_meter_map`, `logicx.session.markers` and
//! `logicx.inspect.song_info`, with the layouts of `PROJECTDATA_FORMAT.md`
//! §3, §6, §21. Positions are ticks of 960 per quarter note from bar 1.

use crate::error::LogicResult;
use crate::rec::{REC_HEADER_SIZE, Rec, records, u32_at, u64_at};

/// Ticks per quarter note.
pub const PPQ: u32 = 960;

/// Where bar 1 sits in the position field of a tempo, meter or marker event.
const ORIGIN: i64 = 38_400;

/// The tail every event list ends with.
const TAIL_LEN: usize = 16;

/// A tempo from `tick` on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoPoint {
    /// Ticks from bar 1.
    pub tick: i64,
    /// Beats per minute.
    pub bpm: f64,
}

/// A time signature from `tick` on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeterPoint {
    /// Ticks from bar 1.
    pub tick: i64,
    /// Beats per bar.
    pub numerator: u8,
    /// The note value of a beat (4 = quarter note).
    pub denominator: u32,
}

/// A marker on the song's ruler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    /// Ticks from bar 1.
    pub tick: i64,
    /// What the marker says (empty when its name record is missing).
    pub name: String,
}

/// Everything on the song's timeline.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Timeline {
    /// The tempo the song starts at, when the song record says one.
    pub initial_bpm: Option<f64>,
    /// Every tempo from tick 0 (empty when the song has no tempo track).
    pub tempo_map: Vec<TempoPoint>,
    /// Every time signature from tick 0 (empty when the song has no signature track).
    pub meter_map: Vec<MeterPoint>,
    /// The markers, in ruler order.
    pub markers: Vec<Marker>,
}

impl Timeline {
    /// The timeline of a `ProjectData` file.
    ///
    /// # Errors
    ///
    /// The file's records could not be read ([`records`]).
    pub fn read(project_data: &[u8]) -> LogicResult<Self> {
        Ok(Self::of(&records(project_data)?))
    }

    /// The timeline of already-read records.
    #[must_use]
    pub fn of(recs: &[Rec<'_>]) -> Self {
        Self {
            initial_bpm: initial_bpm(recs),
            tempo_map: tempo_map(recs),
            meter_map: meter_map(recs),
            markers: markers(recs),
        }
    }
}

/// The song's starting tempo: the authoritative slot `@0x3a6` of the root
/// `gnoS` record (§21), not the slot that follows the playhead.
#[must_use]
pub fn initial_bpm(recs: &[Rec<'_>]) -> Option<f64> {
    let song = recs.iter().find(|r| r.is(b"gnoS"))?;
    let slot = song.u32_at(0x3a6).filter(|&v| v != 0)?;
    Some(f64::from(slot) / 10_000.0)
}

/// The tempo map (§3): the one `qSvE` whose payload starts with a tempo event,
/// 32 bytes each (`60 00 00 00`, position `u64` at +4, tempo × 10,000 at +0x10).
#[must_use]
pub fn tempo_map(recs: &[Rec<'_>]) -> Vec<TempoPoint> {
    let Some(rec) = recs
        .iter()
        .find(|r| r.is(b"qSvE") && r.raw.len() > 0x38 && r.slice(0x24, 0x28) == [0x60, 0, 0, 0])
    else {
        return Vec::new();
    };
    let body = rec.payload();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 0x20 <= body.len() && body[i..i + 4] == [0x60, 0, 0, 0] {
        if let (Some(pos), Some(tempo)) = (u64_at(body, i + 4), u32_at(body, i + 0x10)) {
            out.push(TempoPoint {
                tick: pos as i64 - ORIGIN,
                bpm: f64::from(tempo) / 10_000.0,
            });
        }
        i += 0x20;
    }
    out
}

/// The meter map (§3): the one `qSvE` whose payload starts `30 00 00 00`. An
/// 80-byte header holds the first signature (denominator exponent at +0x0b,
/// numerator at +0x0c); each change is a 48-byte event after it.
#[must_use]
pub fn meter_map(recs: &[Rec<'_>]) -> Vec<MeterPoint> {
    const HEADER: usize = 80;
    let Some(rec) = recs
        .iter()
        .find(|r| r.is(b"qSvE") && r.raw.len() > REC_HEADER_SIZE + HEADER && r.slice(0x24, 0x28) == [0x30, 0, 0, 0])
    else {
        return Vec::new();
    };
    let body = rec.payload();
    let mut out = Vec::new();
    if let Some(first) = meter(body, 0, 0) {
        out.push(first);
    }
    let end = body.len().saturating_sub(TAIL_LEN);
    let mut off = HEADER;
    while off + 48 <= end && body[off..off + 4] == [0x30, 0, 0, 0] {
        if let Some(pos) = u32_at(body, off + 4)
            && let Some(change) = meter(body, off, i64::from(pos) - ORIGIN)
        {
            out.push(change);
        }
        off += 48;
    }
    out
}

/// The signature held in the event at `at`, placed at `tick`.
fn meter(body: &[u8], at: usize, tick: i64) -> Option<MeterPoint> {
    let exponent = *body.get(at + 0x0b)?;
    Some(MeterPoint {
        tick,
        numerator: *body.get(at + 0x0c)?,
        denominator: 1u32.checked_shl(u32::from(exponent))?,
    })
}

/// The markers (§6): 48-byte events from the start of the marker `qSvE`
/// (`12 00 00 00`, position at +4, link id at +0x10), their names in `qSxT`
/// records that hold an RTF document, paired by link id.
#[must_use]
pub fn markers(recs: &[Rec<'_>]) -> Vec<Marker> {
    let Some(rec) = recs.iter().find(|r| r.is(b"qSvE") && r.slice(0x24, 0x28) == [0x12, 0, 0, 0]) else {
        return Vec::new();
    };
    let body = rec.payload();
    let mut events = Vec::new();
    let mut o = 0;
    while o + 48 <= body.len() && body[o..o + 4] == [0x12, 0, 0, 0] {
        if let (Some(link), Some(pos)) = (u32_at(body, o + 0x10), u32_at(body, o + 4)) {
            events.push((link, i64::from(pos) - ORIGIN));
        }
        o += 48;
    }

    let names: Vec<(u16, String)> = recs
        .iter()
        .filter(|r| r.is(b"qSxT"))
        .filter_map(|r| Some((r.u16_at(0x0a)?, rtf_name(r.raw)?)))
        .collect();
    events
        .into_iter()
        .map(|(link, tick)| Marker {
            tick,
            // The link id is a `u32` on the event and a `u16` on the name record.
            name: names
                .iter()
                .rev()
                .find(|(l, _)| u32::from(*l) == link)
                .map(|(_, n)| n.clone())
                .unwrap_or_default(),
        })
        .collect()
}

/// The text after `\cf2 ` up to the first `}` in a marker name's RTF.
fn rtf_name(raw: &[u8]) -> Option<String> {
    const START: &[u8] = b"\\cf2 ";
    let from = raw.windows(START.len()).position(|w| w == START)? + START.len();
    let len = raw[from..].iter().position(|&b| b == b'}')?;
    // Latin-1, which is what the format stores; trimmed as the format's readers trim.
    let text: String = raw[from..from + len].iter().map(|&b| char::from(b)).collect();
    Some(text.trim().to_owned())
}
