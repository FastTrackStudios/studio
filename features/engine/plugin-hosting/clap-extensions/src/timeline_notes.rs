//! `com.fasttrackstudio.timeline-notes.draft/1` (draft): the notes that will
//! reach a plug-in, read ahead of the playhead in quarter notes and
//! seconds, and the plug-in told which range of them changed.
//!
//! The C side is `include/fts/timeline-notes.h`; the contract is the
//! studio repository's `docs/specs/clap-timeline-notes.md`. Both sides are
//! here over clap-sys:
//!
//! | side | answers | calls the other |
//! |---|---|---|
//! | host | [`HostTimelineNotesVtable`] over a [`HostTimelineNotes`] | [`PluginTimelineNotesClient`] (`changed`) |
//! | plug-in | [`PluginTimelineNotesVtable`] over a [`PluginTimelineNotes`] | [`HostTimelineNotesClient`] (`revision`, `read`, the claim) |
//!
//! [`NotesTimeline`] is the data, [`NotesTimeline::encode`] /
//! [`NotesTimeline::decode`] its stream, [`NotesTimeline::range`] what a
//! range read returns.

use std::ffi::{CStr, c_char, c_void};
use std::marker::PhantomData;
use std::sync::Arc;

use clap_sys::host::clap_host;
use clap_sys::plugin::clap_plugin;
use clap_sys::stream::clap_ostream;

use crate::ExtError;
use crate::stream::{VecOstream, write_all};
use crate::timeline::{Control, Tempo, TempoShape, count, put, section, take};

// ── The C header's types ─────────────────────────────────────────────────

/// `FTS_EXT_TIMELINE_NOTES`: version 1's id, of both sides.
pub const FTS_EXT_TIMELINE_NOTES: &CStr = c"com.fasttrackstudio.timeline-notes.draft/1";
/// `FTS_EXT_TIMELINE_NOTES_2`: version 2's id: version 1, and each note's
/// typed articulation.
pub const FTS_EXT_TIMELINE_NOTES_2: &CStr = c"com.fasttrackstudio.timeline-notes.draft/2";

/// REAPER's answer to a hosted CLAP's `get_extension` for its API
/// (`reaper_plugin.h`): a [`reaper_plugin_info`].
pub const REAPER_EXTENSION: &CStr = c"cockos.reaper_extension";
/// What a REAPER extension registers (`API_FTS_TimelineNotesForClap`) to
/// serve this interface in REAPER, whose CLAP host can't answer our id
/// (`docs/specs/reaper-timeline-notes.md`): given the plug-in's own
/// `clap_host` and a version, the same table a host's `get_extension`
/// returns for that version, or NULL.
pub const FTS_TIMELINE_NOTES_FOR_CLAP: &CStr = c"FTS_TimelineNotesForClap";
/// [`FTS_TIMELINE_NOTES_FOR_CLAP`]'s signature.
pub type TimelineNotesForClap = unsafe extern "C" fn(host: *const clap_host, version: u32) -> *const fts_host_timeline_notes;

/// `reaper_plugin_info_t`, as far as `GetFunc` (`reaper_plugin.h`): what
/// REAPER hands an extension at load and a CLAP plug-in for
/// [`REAPER_EXTENSION`].
#[repr(C)]
#[derive(Debug, Clone, Copy)]
#[allow(non_camel_case_types)]
pub struct reaper_plugin_info {
    pub caller_version: i32,
    pub hwnd_main: *mut c_void,
    /// `Register(name, info)`: 1 when registered.
    pub register: Option<unsafe extern "C" fn(name: *const c_char, info: *mut c_void) -> i32>,
    /// `GetFunc(name)`: an API function, NULL when there is none.
    pub get_func: Option<unsafe extern "C" fn(name: *const c_char) -> *mut c_void>,
}
/// `FTS_TIMELINE_NOTES_MAGIC`: "FTN1", little-endian.
pub const FTS_TIMELINE_NOTES_MAGIC: u32 = 0x314E_5446;
/// `FTS_TIMELINE_NOTES_MAGIC_2`: "FTN2", little-endian: a version 2 stream.
pub const FTS_TIMELINE_NOTES_MAGIC_2: u32 = 0x324E_5446;
/// `FTS_TIMELINE_NOTES_NO_ARTICULATION`: a note with no typed articulation.
pub const FTS_TIMELINE_NOTES_NO_ARTICULATION: u16 = u16::MAX;
/// `FTS_TIMELINE_NOTES_ARTICULATION_NAME_SIZE`: an articulation's name, UTF-8,
/// NUL-terminated (a longer name is cut at a character's edge).
pub const FTS_TIMELINE_NOTES_ARTICULATION_NAME_SIZE: usize = 64;
pub const FTS_TIMELINE_NOTES_PROCESSED: u32 = 1 << 0;
pub const FTS_TIMELINE_NOTES_LOOP_ACTIVE: u32 = 1 << 1;
pub const FTS_TIMELINE_NOTES_RANGE_SECONDS: u32 = 1 << 0;
pub const FTS_TIMELINE_NOTES_CC: u8 = 0;
pub const FTS_TIMELINE_NOTES_PITCH_BEND: u8 = 1;
pub const FTS_TIMELINE_NOTES_CHANNEL_PRESSURE: u8 = 2;
pub const FTS_TIMELINE_NOTES_POLY_PRESSURE: u8 = 3;
pub const FTS_TIMELINE_NOTES_PROGRAM: u8 = 4;
pub const FTS_TIMELINE_NOTES_TEMPO_RAMP: u32 = 1 << 0;

/// `fts_timeline_notes_note_t`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[allow(non_camel_case_types)]
pub struct fts_timeline_notes_note {
    pub start_qn: f64,
    pub end_qn: f64,
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub note_id: i32,
    pub port: u16,
    pub channel: u8,
    pub key: u8,
    pub velocity: u8,
    pub release_velocity: u8,
    pub reserved: [u8; 6],
}

/// `fts_timeline_notes_note2_t`: version 2's note, version 1's and its
/// typed articulation (an index into the stream's articulations, or
/// [`FTS_TIMELINE_NOTES_NO_ARTICULATION`]).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[allow(non_camel_case_types)]
pub struct fts_timeline_notes_note2 {
    pub note: fts_timeline_notes_note,
    pub articulation: u16,
    pub reserved: [u16; 3],
}

/// `fts_timeline_notes_articulation_t`: one articulation's name.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(non_camel_case_types)]
pub struct fts_timeline_notes_articulation {
    pub name: [u8; FTS_TIMELINE_NOTES_ARTICULATION_NAME_SIZE],
}

impl Default for fts_timeline_notes_articulation {
    fn default() -> Self {
        Self {
            name: [0; FTS_TIMELINE_NOTES_ARTICULATION_NAME_SIZE],
        }
    }
}

/// `fts_timeline_notes_ctrl_t`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[allow(non_camel_case_types)]
pub struct fts_timeline_notes_ctrl {
    pub qn: f64,
    pub seconds: f64,
    pub port: u16,
    pub kind: u8,
    pub channel: u8,
    pub number: u8,
    pub reserved: u8,
    pub value: u16,
}

/// `fts_timeline_notes_expression_t`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[allow(non_camel_case_types)]
pub struct fts_timeline_notes_expression {
    pub qn: f64,
    pub seconds: f64,
    pub value: f64,
    pub note_index: u32,
    pub expression_id: i16,
    pub reserved: u16,
}

/// `fts_timeline_notes_tempo_t`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[allow(non_camel_case_types)]
pub struct fts_timeline_notes_tempo {
    pub qn: f64,
    pub seconds: f64,
    pub bpm: f64,
    pub numerator: u16,
    pub denominator: u16,
    pub flags: u32,
}

/// `fts_timeline_notes_region_t`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[allow(non_camel_case_types)]
pub struct fts_timeline_notes_region {
    pub start_qn: f64,
    pub end_qn: f64,
    pub start_seconds: f64,
    pub end_seconds: f64,
}

/// `fts_timeline_notes_header_t`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[allow(non_camel_case_types)]
pub struct fts_timeline_notes_header {
    pub magic: u32,
    pub header_size: u32,
    pub revision: u64,
    pub from_qn: f64,
    pub to_qn: f64,
    pub end_qn: f64,
    pub loop_start_qn: f64,
    pub loop_end_qn: f64,
    pub flags: u32,
    pub note_count: u32,
    pub ctrl_count: u32,
    pub expression_count: u32,
    pub tempo_count: u32,
    pub region_count: u32,
    pub note_size: u32,
    pub ctrl_size: u32,
    pub expression_size: u32,
    pub tempo_size: u32,
    pub region_size: u32,
    pub reserved: u32,
}

/// `fts_timeline_notes_header2_t`: version 2's header, version 1's and the
/// articulations' count and size (their array follows the regions).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[allow(non_camel_case_types)]
pub struct fts_timeline_notes_header2 {
    pub header: fts_timeline_notes_header,
    pub articulation_count: u32,
    pub articulation_size: u32,
}

/// `fts_host_timeline_notes_t`: the host's side, which the plug-in calls.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
#[allow(non_camel_case_types)]
pub struct fts_host_timeline_notes {
    pub revision: Option<unsafe extern "C" fn(host: *const clap_host) -> u64>,
    pub read: Option<unsafe extern "C" fn(host: *const clap_host, from: f64, to: f64, flags: u32, out: *const clap_ostream) -> bool>,
    pub set_playback_claimed: Option<unsafe extern "C" fn(host: *const clap_host, claimed: bool) -> bool>,
}

/// `fts_plugin_timeline_notes_t`: the plug-in's side, which the host calls.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
#[allow(non_camel_case_types)]
pub struct fts_plugin_timeline_notes {
    pub changed: Option<unsafe extern "C" fn(plugin: *const clap_plugin, revision: u64, from_qn: f64, to_qn: f64)>,
}

// The header's sizes, held at compile time: no padding holes, so a struct
// can be written as its bytes.
const _: () = assert!(size_of::<fts_timeline_notes_note>() == 48);
const _: () = assert!(size_of::<fts_timeline_notes_ctrl>() == 24);
const _: () = assert!(size_of::<fts_timeline_notes_expression>() == 32);
const _: () = assert!(size_of::<fts_timeline_notes_tempo>() == 32);
const _: () = assert!(size_of::<fts_timeline_notes_region>() == 32);
const _: () = assert!(size_of::<fts_timeline_notes_header>() == 104);
const _: () = assert!(size_of::<fts_timeline_notes_note2>() == 56);
const _: () = assert!(size_of::<fts_timeline_notes_header2>() == 112);
const _: () = assert!(size_of::<fts_timeline_notes_articulation>() == 64);

// ── The data ─────────────────────────────────────────────────────────────

/// One note that will reach the plug-in, in both time bases.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineNote {
    pub start_qn: f64,
    pub end_qn: f64,
    pub start_seconds: f64,
    pub end_seconds: f64,
    /// Stable across edits that keep the note; -1 when the host has none.
    pub note_id: i32,
    pub port: u16,
    /// 0..15.
    pub channel: u8,
    pub key: u8,
    /// 1..127.
    pub velocity: u8,
    /// 0..127; 64 when the source has none.
    pub release_velocity: u8,
    /// Its typed articulation (version 2): an index into
    /// [`NotesTimeline::articulations`]. Version 1 has none.
    pub articulation: Option<u16>,
}

/// A channel controller, in both time bases.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineCtrl {
    pub qn: f64,
    pub seconds: f64,
    pub port: u16,
    /// 0..15.
    pub channel: u8,
    pub control: Control,
}

/// A CLAP note expression on one note of the same read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineExpression {
    pub qn: f64,
    pub seconds: f64,
    /// Index into [`NotesTimeline::notes`].
    pub note_index: u32,
    /// `CLAP_NOTE_EXPRESSION_*`.
    pub expression_id: i16,
    pub value: f64,
}

/// A stretch the host will play.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub start_qn: f64,
    pub end_qn: f64,
    pub start_seconds: f64,
    pub end_seconds: f64,
}

/// What a read returns: the notes, controllers and expressions of a
/// range, the whole tempo map, the loop and the regions.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NotesTimeline {
    pub revision: u64,
    /// The range this read covers, in QN (`-inf..inf`: everything).
    pub from_qn: f64,
    pub to_qn: f64,
    /// Where the content ends.
    pub end_qn: f64,
    /// The loop, when it's on: `(start_qn, end_qn)`.
    pub loop_qn: Option<(f64, f64)>,
    /// The host's own MIDI processing is applied (the normal case).
    pub processed: bool,
    /// Sorted by start.
    pub notes: Vec<TimelineNote>,
    /// Sorted by time.
    pub ctrls: Vec<TimelineCtrl>,
    /// Sorted by time.
    pub expressions: Vec<TimelineExpression>,
    /// The whole map, sorted; the first point at QN 0 (empty: 120 bpm 4/4).
    pub tempo: Vec<Tempo>,
    pub regions: Vec<Region>,
    /// The articulations notes name (version 2), by index.
    pub articulations: Vec<String>,
}

/// Seconds at `qn` on `tempo` (the points' own `seconds` are the anchors;
/// a ramp is linear in QN, integrated exactly). Empty: 120 bpm.
#[must_use]
pub fn seconds_at(tempo: &[Tempo], qn: f64) -> f64 {
    if !qn.is_finite() {
        return qn;
    }
    let i = tempo.partition_point(|p| p.qn <= qn);
    let Some(p) = i.checked_sub(1).and_then(|i| tempo.get(i)) else {
        let bpm = tempo.first().map_or(120.0, |p| p.bpm);
        return qn * 60.0 / bpm;
    };
    let dq = qn - p.qn;
    match (p.shape, tempo.get(i)) {
        (TempoShape::Ramp, Some(next)) if next.qn > p.qn && (next.bpm - p.bpm).abs() > 1e-12 => {
            // bpm(q) = b0 + k·(q − q0); ∫ 60 / bpm dq = 60/k · ln(bpm(q)/b0)
            let k = (next.bpm - p.bpm) / (next.qn - p.qn);
            p.seconds + 60.0 / k * ((p.bpm + k * dq) / p.bpm).ln()
        }
        _ => p.seconds + dq * 60.0 / p.bpm,
    }
}

/// QN at `seconds` on `tempo`: the inverse of [`seconds_at`].
#[must_use]
pub fn qn_at(tempo: &[Tempo], seconds: f64) -> f64 {
    if !seconds.is_finite() {
        return seconds;
    }
    let i = tempo.partition_point(|p| p.seconds <= seconds);
    let Some(p) = i.checked_sub(1).and_then(|i| tempo.get(i)) else {
        let bpm = tempo.first().map_or(120.0, |p| p.bpm);
        return seconds * bpm / 60.0;
    };
    let ds = seconds - p.seconds;
    match (p.shape, tempo.get(i)) {
        (TempoShape::Ramp, Some(next)) if next.qn > p.qn && (next.bpm - p.bpm).abs() > 1e-12 => {
            let k = (next.bpm - p.bpm) / (next.qn - p.qn);
            p.qn + p.bpm * ((k * ds / 60.0).exp() - 1.0) / k
        }
        _ => p.qn + ds * p.bpm / 60.0,
    }
}

/// Which controller a [`TimelineCtrl`] sets: a range read carries in the
/// latest value of each from before its start.
fn ctrl_slot(c: &TimelineCtrl) -> (u16, u8, u8, u8) {
    let (kind, number) = match c.control {
        Control::Cc { controller, .. } => (FTS_TIMELINE_NOTES_CC, controller),
        Control::PitchBend(_) => (FTS_TIMELINE_NOTES_PITCH_BEND, 0),
        Control::ChannelPressure(_) => (FTS_TIMELINE_NOTES_CHANNEL_PRESSURE, 0),
        Control::PolyPressure { key, .. } => (FTS_TIMELINE_NOTES_POLY_PRESSURE, key),
        Control::Program(_) => (FTS_TIMELINE_NOTES_PROGRAM, 0),
    };
    (c.port, c.channel, kind, number)
}

impl NotesTimeline {
    /// The read of `from_qn..to_qn`: the notes sounding in it (so a note
    /// that started before `from_qn` is there), the controllers in it plus
    /// the latest of each controller before it, the expressions of the
    /// notes it keeps, the whole tempo map and the regions that overlap.
    #[must_use]
    pub fn range(&self, from_qn: f64, to_qn: f64) -> Self {
        let mut kept = Vec::new();
        let notes: Vec<TimelineNote> = self
            .notes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.start_qn < to_qn && n.end_qn > from_qn)
            .map(|(i, n)| {
                kept.push(i);
                *n
            })
            .collect();
        let mut before: Vec<TimelineCtrl> = Vec::new();
        for c in self.ctrls.iter().filter(|c| c.qn < from_qn) {
            match before.iter_mut().find(|b| ctrl_slot(b) == ctrl_slot(c)) {
                Some(b) => *b = *c,
                None => before.push(*c),
            }
        }
        before.sort_by(|a, b| a.qn.total_cmp(&b.qn));
        let ctrls = before
            .into_iter()
            .chain(self.ctrls.iter().filter(|c| c.qn >= from_qn && c.qn < to_qn).copied())
            .collect();
        let expressions = self
            .expressions
            .iter()
            .filter_map(|e| {
                let at = kept.binary_search(&(e.note_index as usize)).ok()?;
                Some(TimelineExpression {
                    note_index: count(at),
                    ..*e
                })
            })
            .collect();
        let regions = self
            .regions
            .iter()
            .filter(|r| r.start_qn < to_qn && r.end_qn > from_qn)
            .copied()
            .collect();
        Self {
            revision: self.revision,
            from_qn,
            to_qn,
            end_qn: self.end_qn,
            loop_qn: self.loop_qn,
            processed: self.processed,
            notes,
            ctrls,
            expressions,
            tempo: self.tempo.clone(),
            regions,
            articulations: self.articulations.clone(),
        }
    }

    /// The range a host tells a plug-in changed between `self` and
    /// `other`, in QN: `None` when nothing did. A tempo change reaches to
    /// the end (every later position moved); a change of the loop, the
    /// regions or the expressions is the whole timeline.
    #[must_use]
    pub fn changed_range(&self, other: &Self) -> Option<(f64, f64)> {
        if self.tempo != other.tempo {
            let from = self.tempo.iter().zip(&other.tempo).find(|(a, b)| a != b).map_or_else(
                || {
                    let n = self.tempo.len().min(other.tempo.len());
                    self.tempo.get(n).or_else(|| other.tempo.get(n)).map_or(0.0, |p| p.qn)
                },
                |(a, b)| a.qn.min(b.qn),
            );
            return Some((from, f64::INFINITY));
        }
        if self.expressions != other.expressions
            || self.regions != other.regions
            || self.loop_qn != other.loop_qn
            || self.articulations != other.articulations
        {
            return Some((f64::NEG_INFINITY, f64::INFINITY));
        }
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        let mut widen = |a: f64, b: f64| {
            lo = lo.min(a);
            hi = hi.max(b);
        };
        for n in self.notes.iter().filter(|n| !other.notes.contains(n)) {
            widen(n.start_qn, n.end_qn);
        }
        for n in other.notes.iter().filter(|n| !self.notes.contains(n)) {
            widen(n.start_qn, n.end_qn);
        }
        for c in self.ctrls.iter().filter(|c| !other.ctrls.contains(c)) {
            widen(c.qn, c.qn);
        }
        for c in other.ctrls.iter().filter(|c| !self.ctrls.contains(c)) {
            widen(c.qn, c.qn);
        }
        if self.end_qn != other.end_qn {
            widen(self.end_qn.min(other.end_qn), self.end_qn.max(other.end_qn));
        }
        (lo <= hi).then_some((lo, hi))
    }

    /// The stream version 1's `read` writes: the header, then each array.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        self.encode_version(1)
    }

    /// The stream version `version`'s `read` writes (1 or 2): version 2's
    /// header and notes are version 1's with their articulations after,
    /// and the articulations' names follow the regions.
    #[must_use]
    pub fn encode_version(&self, version: u32) -> Vec<u8> {
        let two = version >= 2;
        let (loop_start_qn, loop_end_qn) = self.loop_qn.unwrap_or((0.0, 0.0));
        let header = fts_timeline_notes_header {
            magic: if two {
                FTS_TIMELINE_NOTES_MAGIC_2
            } else {
                FTS_TIMELINE_NOTES_MAGIC
            },
            header_size: count(if two {
                size_of::<fts_timeline_notes_header2>()
            } else {
                size_of::<fts_timeline_notes_header>()
            }),
            revision: self.revision,
            from_qn: self.from_qn,
            to_qn: self.to_qn,
            end_qn: self.end_qn,
            loop_start_qn,
            loop_end_qn,
            flags: if self.processed { FTS_TIMELINE_NOTES_PROCESSED } else { 0 }
                | if self.loop_qn.is_some() {
                    FTS_TIMELINE_NOTES_LOOP_ACTIVE
                } else {
                    0
                },
            note_count: count(self.notes.len()),
            ctrl_count: count(self.ctrls.len()),
            expression_count: count(self.expressions.len()),
            tempo_count: count(self.tempo.len()),
            region_count: count(self.regions.len()),
            note_size: count(if two {
                size_of::<fts_timeline_notes_note2>()
            } else {
                size_of::<fts_timeline_notes_note>()
            }),
            ctrl_size: count(size_of::<fts_timeline_notes_ctrl>()),
            expression_size: count(size_of::<fts_timeline_notes_expression>()),
            tempo_size: count(size_of::<fts_timeline_notes_tempo>()),
            region_size: count(size_of::<fts_timeline_notes_region>()),
            reserved: 0,
        };
        let mut out = Vec::with_capacity(
            size_of::<fts_timeline_notes_header>()
                + self.notes.len() * size_of::<fts_timeline_notes_note>()
                + self.ctrls.len() * size_of::<fts_timeline_notes_ctrl>()
                + (self.expressions.len() + self.tempo.len() + self.regions.len()) * 32,
        );
        if two {
            put(
                &mut out,
                &fts_timeline_notes_header2 {
                    header,
                    articulation_count: count(self.articulations.len()),
                    articulation_size: count(size_of::<fts_timeline_notes_articulation>()),
                },
            );
        } else {
            put(&mut out, &header);
        }
        for n in &self.notes {
            let note = fts_timeline_notes_note {
                start_qn: n.start_qn,
                end_qn: n.end_qn,
                start_seconds: n.start_seconds,
                end_seconds: n.end_seconds,
                note_id: n.note_id,
                port: n.port,
                channel: n.channel,
                key: n.key,
                velocity: n.velocity,
                release_velocity: n.release_velocity,
                reserved: [0; 6],
            };
            if two {
                put(
                    &mut out,
                    &fts_timeline_notes_note2 {
                        note,
                        articulation: n.articulation.unwrap_or(FTS_TIMELINE_NOTES_NO_ARTICULATION),
                        reserved: [0; 3],
                    },
                );
            } else {
                put(&mut out, &note);
            }
        }
        for c in &self.ctrls {
            let (_, _, kind, number) = ctrl_slot(c);
            let value = match c.control {
                Control::Cc { value, .. } | Control::ChannelPressure(value) | Control::PolyPressure { value, .. } => u16::from(value),
                Control::PitchBend(v) => v,
                Control::Program(p) => u16::from(p),
            };
            put(
                &mut out,
                &fts_timeline_notes_ctrl {
                    qn: c.qn,
                    seconds: c.seconds,
                    port: c.port,
                    kind,
                    channel: c.channel,
                    number,
                    reserved: 0,
                    value,
                },
            );
        }
        for e in &self.expressions {
            put(
                &mut out,
                &fts_timeline_notes_expression {
                    qn: e.qn,
                    seconds: e.seconds,
                    value: e.value,
                    note_index: e.note_index,
                    expression_id: e.expression_id,
                    reserved: 0,
                },
            );
        }
        for t in &self.tempo {
            put(
                &mut out,
                &fts_timeline_notes_tempo {
                    qn: t.qn,
                    seconds: t.seconds,
                    bpm: t.bpm,
                    numerator: t.numerator,
                    denominator: t.denominator,
                    flags: match t.shape {
                        TempoShape::Step => 0,
                        TempoShape::Ramp => FTS_TIMELINE_NOTES_TEMPO_RAMP,
                    },
                },
            );
        }
        for r in &self.regions {
            put(
                &mut out,
                &fts_timeline_notes_region {
                    start_qn: r.start_qn,
                    end_qn: r.end_qn,
                    start_seconds: r.start_seconds,
                    end_seconds: r.end_seconds,
                },
            );
        }
        if two {
            for name in &self.articulations {
                let mut record = fts_timeline_notes_articulation::default();
                // Cut at a character's edge, leaving the NUL.
                let mut end = name.len().min(FTS_TIMELINE_NOTES_ARTICULATION_NAME_SIZE - 1);
                while !name.is_char_boundary(end) {
                    end -= 1;
                }
                record.name[..end].copy_from_slice(&name.as_bytes()[..end]);
                put(&mut out, &record);
            }
        }
        out
    }

    /// Read what [`encode`](Self::encode), or a C host, wrote. Elements of
    /// a size other than this version's are read by the fields it knows;
    /// a controller kind it doesn't know is skipped.
    ///
    /// # Errors
    ///
    /// When the stream isn't one (wrong magic) or is cut short.
    pub fn decode(bytes: &[u8]) -> Result<Self, ExtError> {
        let header2: fts_timeline_notes_header2 = take(bytes);
        let header = header2.header;
        let two = header.magic == FTS_TIMELINE_NOTES_MAGIC_2;
        if bytes.len() < 8 || !(two || header.magic == FTS_TIMELINE_NOTES_MAGIC) {
            return Err(ExtError::Failed("timeline-notes: not a timeline-notes stream".into()));
        }
        let mut at = header.header_size as usize;
        if at < 8 || at > bytes.len() {
            return Err(ExtError::Failed("timeline-notes: bad header".into()));
        }
        let notes = section(bytes, &mut at, header.note_count, header.note_size)?
            .map(|b| {
                let r2: fts_timeline_notes_note2 = take(b);
                let r = r2.note;
                let articulation =
                    (two && b.len() >= size_of::<fts_timeline_notes_note2>() && r2.articulation != FTS_TIMELINE_NOTES_NO_ARTICULATION)
                        .then_some(r2.articulation);
                TimelineNote {
                    start_qn: r.start_qn,
                    end_qn: r.end_qn,
                    start_seconds: r.start_seconds,
                    end_seconds: r.end_seconds,
                    note_id: r.note_id,
                    port: r.port,
                    channel: r.channel & 0x0f,
                    key: r.key & 0x7f,
                    velocity: r.velocity.clamp(1, 127),
                    release_velocity: r.release_velocity & 0x7f,
                    articulation,
                }
            })
            .collect();
        let ctrls = section(bytes, &mut at, header.ctrl_count, header.ctrl_size)?
            .filter_map(|b| {
                let r: fts_timeline_notes_ctrl = take(b);
                let seven = r.value.min(127) as u8;
                let control = match r.kind {
                    FTS_TIMELINE_NOTES_CC => Control::Cc {
                        controller: r.number & 0x7f,
                        value: seven,
                    },
                    FTS_TIMELINE_NOTES_PITCH_BEND => Control::PitchBend(r.value.min(16_383)),
                    FTS_TIMELINE_NOTES_CHANNEL_PRESSURE => Control::ChannelPressure(seven),
                    FTS_TIMELINE_NOTES_POLY_PRESSURE => Control::PolyPressure {
                        key: r.number & 0x7f,
                        value: seven,
                    },
                    FTS_TIMELINE_NOTES_PROGRAM => Control::Program(seven),
                    _ => return None,
                };
                Some(TimelineCtrl {
                    qn: r.qn,
                    seconds: r.seconds,
                    port: r.port,
                    channel: r.channel & 0x0f,
                    control,
                })
            })
            .collect();
        let expressions = section(bytes, &mut at, header.expression_count, header.expression_size)?
            .map(|b| {
                let r: fts_timeline_notes_expression = take(b);
                TimelineExpression {
                    qn: r.qn,
                    seconds: r.seconds,
                    note_index: r.note_index,
                    expression_id: r.expression_id,
                    value: r.value,
                }
            })
            .collect();
        let tempo = section(bytes, &mut at, header.tempo_count, header.tempo_size)?
            .map(|b| {
                let r: fts_timeline_notes_tempo = take(b);
                Tempo {
                    qn: r.qn,
                    seconds: r.seconds,
                    bpm: r.bpm,
                    numerator: r.numerator,
                    denominator: r.denominator,
                    shape: if r.flags & FTS_TIMELINE_NOTES_TEMPO_RAMP != 0 {
                        TempoShape::Ramp
                    } else {
                        TempoShape::Step
                    },
                }
            })
            .collect();
        let regions = section(bytes, &mut at, header.region_count, header.region_size)?
            .map(|b| {
                let r: fts_timeline_notes_region = take(b);
                Region {
                    start_qn: r.start_qn,
                    end_qn: r.end_qn,
                    start_seconds: r.start_seconds,
                    end_seconds: r.end_seconds,
                }
            })
            .collect();
        let articulations = if two {
            section(bytes, &mut at, header2.articulation_count, header2.articulation_size)?
                .map(|b| {
                    let r: fts_timeline_notes_articulation = take(b);
                    let end = r.name.iter().position(|byte| *byte == 0).unwrap_or(r.name.len());
                    String::from_utf8_lossy(&r.name[..end]).into_owned()
                })
                .collect()
        } else {
            Vec::new()
        };
        let notes: Vec<TimelineNote> = notes;
        // An index past the table names nothing.
        let notes = notes
            .into_iter()
            .map(|note| TimelineNote {
                articulation: note.articulation.filter(|index| usize::from(*index) < articulations.len()),
                ..note
            })
            .collect();
        Ok(Self {
            revision: header.revision,
            from_qn: header.from_qn,
            to_qn: header.to_qn,
            end_qn: header.end_qn,
            loop_qn: (header.flags & FTS_TIMELINE_NOTES_LOOP_ACTIVE != 0).then_some((header.loop_start_qn, header.loop_end_qn)),
            processed: header.flags & FTS_TIMELINE_NOTES_PROCESSED != 0,
            notes,
            ctrls,
            expressions,
            tempo,
            regions,
            articulations,
        })
    }
}

// ── The host's side ──────────────────────────────────────────────────────

/// A range to read, in either time base.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReadRange {
    Qn(f64, f64),
    Seconds(f64, f64),
}

/// What a host implements to answer `timeline-notes.draft/1` for ONE instance.
pub trait HostTimelineNotes: Send + Sync {
    /// 0: no timeline for this instance. Thread-safe, lock-free.
    fn revision(&self) -> u64;
    /// The read of `range` (see [`NotesTimeline::range`]); `None` when
    /// there is no timeline. Main thread.
    fn read(&self, range: ReadRange) -> Option<NotesTimeline>;
    /// Claim (`true`) or give back the timeline's playback. `false` when
    /// the host can't stop sending the timeline's events. Main thread.
    fn set_playback_claimed(&self, claimed: bool) -> bool;
}

/// How the vtable finds the [`HostTimelineNotes`] behind a raw host.
pub trait HostTimelineNotesLookup: 'static {
    /// # Safety
    ///
    /// `host` is the `clap_host` the plug-in called the vtable with.
    unsafe fn lookup(host: *const clap_host) -> Option<Arc<dyn HostTimelineNotes>>;
}

/// The host's `timeline-notes.draft/1` vtable, as a `'static`.
pub struct HostTimelineNotesVtable<L>(PhantomData<L>);

/// The host's `timeline-notes.draft/2` vtable: the same calls, its `read`
/// writing the version 2 stream.
pub struct HostTimelineNotes2Vtable<L>(PhantomData<L>);

impl<L: HostTimelineNotesLookup> HostTimelineNotes2Vtable<L> {
    pub const VTABLE: fts_host_timeline_notes = fts_host_timeline_notes {
        revision: Some(HostTimelineNotesVtable::<L>::revision),
        read: Some(Self::read),
        set_playback_claimed: Some(HostTimelineNotesVtable::<L>::set_playback_claimed),
    };

    /// What `get_extension` returns for [`FTS_EXT_TIMELINE_NOTES_2`].
    #[must_use]
    pub fn as_ptr() -> *const c_void {
        let v: &'static fts_host_timeline_notes = &Self::VTABLE;
        std::ptr::from_ref(v).cast()
    }

    unsafe extern "C" fn read(host: *const clap_host, from: f64, to: f64, flags: u32, out: *const clap_ostream) -> bool {
        // SAFETY: the plug-in's call, its host and stream.
        unsafe { HostTimelineNotesVtable::<L>::read_version(host, from, to, flags, out, 2) }
    }
}

impl<L: HostTimelineNotesLookup> HostTimelineNotesVtable<L> {
    pub const VTABLE: fts_host_timeline_notes = fts_host_timeline_notes {
        revision: Some(Self::revision),
        read: Some(Self::read),
        set_playback_claimed: Some(Self::set_playback_claimed),
    };

    /// What `get_extension` returns for [`FTS_EXT_TIMELINE_NOTES`].
    #[must_use]
    pub fn as_ptr() -> *const c_void {
        let v: &'static fts_host_timeline_notes = &Self::VTABLE;
        std::ptr::from_ref(v).cast()
    }

    unsafe extern "C" fn revision(host: *const clap_host) -> u64 {
        // SAFETY: the plug-in's call, with its host.
        unsafe { L::lookup(host) }.map_or(0, |t| t.revision())
    }

    unsafe extern "C" fn read(host: *const clap_host, from: f64, to: f64, flags: u32, out: *const clap_ostream) -> bool {
        // SAFETY: the plug-in's call, its host and stream.
        unsafe { Self::read_version(host, from, to, flags, out, 1) }
    }

    /// `read`, writing version `version`'s stream.
    ///
    /// # Safety
    ///
    /// `host` is the plug-in's host; `out` its stream.
    unsafe fn read_version(host: *const clap_host, from: f64, to: f64, flags: u32, out: *const clap_ostream, version: u32) -> bool {
        let range = if flags & FTS_TIMELINE_NOTES_RANGE_SECONDS != 0 {
            ReadRange::Seconds(from, to)
        } else {
            ReadRange::Qn(from, to)
        };
        // SAFETY: the plug-in's call, with its host.
        let Some(timeline) = (unsafe { L::lookup(host) }).and_then(|t| t.read(range)) else {
            return false;
        };
        // SAFETY: the plug-in's stream.
        unsafe { write_all(out, &timeline.encode_version(version)) }
    }

    unsafe extern "C" fn set_playback_claimed(host: *const clap_host, claimed: bool) -> bool {
        // SAFETY: the plug-in's call, with its host.
        unsafe { L::lookup(host) }.is_some_and(|t| t.set_playback_claimed(claimed))
    }
}

/// A plug-in's `timeline-notes.draft/1`, from the host's side: telling it what
/// changed. Main thread only.
#[derive(Clone, Copy)]
pub struct PluginTimelineNotesClient {
    plugin: *const clap_plugin,
    ext: *const fts_plugin_timeline_notes,
}

// SAFETY: the plug-in and its extension live as long as the instance, and
// `changed` is [main-thread]: a host only calls it from its main thread.
unsafe impl Send for PluginTimelineNotesClient {}
// SAFETY: as above.
unsafe impl Sync for PluginTimelineNotesClient {}

impl PluginTimelineNotesClient {
    /// Ask `plugin` for its side. `None` from a plug-in without it.
    ///
    /// # Safety
    ///
    /// `plugin` is a valid, initialized `clap_plugin`; main thread.
    #[must_use]
    pub unsafe fn query(plugin: *const clap_plugin) -> Option<Self> {
        if plugin.is_null() {
            return None;
        }
        // SAFETY: the caller's contract.
        let get = unsafe { (*plugin).get_extension }?;
        // Version 2's half is version 1's: either id.
        [FTS_EXT_TIMELINE_NOTES_2, FTS_EXT_TIMELINE_NOTES].into_iter().find_map(|id| {
            // SAFETY: as above; the id is NUL-terminated.
            let ext = unsafe { get(plugin, id.as_ptr()) }.cast::<fts_plugin_timeline_notes>();
            (!ext.is_null()).then_some(Self { plugin, ext })
        })
    }

    /// Tell the plug-in `from_qn..to_qn` changed, now at `revision`.
    pub fn changed(&self, revision: u64, from_qn: f64, to_qn: f64) {
        // SAFETY: non-null (`query`), the plug-in's own vtable.
        if let Some(f) = unsafe { (*self.ext).changed } {
            // SAFETY: as above, on the main thread (the caller's contract).
            unsafe { f(self.plugin, revision, from_qn, to_qn) };
        }
    }
}

// ── The plug-in's side ───────────────────────────────────────────────────

/// What a plug-in implements to be told the timeline changed.
pub trait PluginTimelineNotes: Send + Sync {
    /// `from_qn..to_qn` changed; `revision` is the new one. Main thread.
    fn changed(&self, revision: u64, from_qn: f64, to_qn: f64);
}

/// How the vtable finds the [`PluginTimelineNotes`] behind a raw plug-in
/// (nice-plug: `clap_extension_state`).
pub trait PluginTimelineNotesLookup: 'static {
    /// # Safety
    ///
    /// `plugin` is the `clap_plugin` the host called the vtable with.
    unsafe fn lookup(plugin: *const clap_plugin) -> Option<Arc<dyn PluginTimelineNotes>>;
}

/// The plug-in's `timeline-notes.draft/1` vtable, as a `'static`.
pub struct PluginTimelineNotesVtable<L>(PhantomData<L>);

impl<L: PluginTimelineNotesLookup> PluginTimelineNotesVtable<L> {
    pub const VTABLE: fts_plugin_timeline_notes = fts_plugin_timeline_notes {
        changed: Some(Self::changed),
    };

    /// What the plug-in's `get_extension` returns for the id.
    #[must_use]
    pub fn as_ptr() -> *const c_void {
        let v: &'static fts_plugin_timeline_notes = &Self::VTABLE;
        std::ptr::from_ref(v).cast()
    }

    unsafe extern "C" fn changed(plugin: *const clap_plugin, revision: u64, from_qn: f64, to_qn: f64) {
        // SAFETY: the host's call, with the plug-in it queried.
        if let Some(p) = unsafe { L::lookup(plugin) } {
            p.changed(revision, from_qn, to_qn);
        }
    }
}

/// The host's `timeline-notes.draft/1`, from the plug-in's side. `revision` from
/// any thread; `read` and the claim on the main thread only. Never from
/// `process`: the plug-in reads on the main thread and plays its copy.
#[derive(Clone, Copy)]
pub struct HostTimelineNotesClient {
    host: *const clap_host,
    ext: *const fts_host_timeline_notes,
    version: u32,
}

// SAFETY: `revision` is [thread-safe] by contract; the rest is called only
// where the main thread calls it.
unsafe impl Send for HostTimelineNotesClient {}
// SAFETY: as above.
unsafe impl Sync for HostTimelineNotesClient {}

impl HostTimelineNotesClient {
    /// Ask `host` for `timeline-notes.draft`: the newest version it
    /// offers (2, then 1). `None` from a host without it.
    ///
    /// # Safety
    ///
    /// `host` is the plug-in's valid `clap_host`; main thread.
    #[must_use]
    pub unsafe fn query(host: *const clap_host) -> Option<Self> {
        if host.is_null() {
            return None;
        }
        // SAFETY: the caller's contract.
        let get = unsafe { (*host).get_extension }?;
        [(FTS_EXT_TIMELINE_NOTES_2, 2), (FTS_EXT_TIMELINE_NOTES, 1)]
            .into_iter()
            .find_map(|(id, version)| {
                // SAFETY: as above; the id is NUL-terminated.
                let ext = unsafe { get(host, id.as_ptr()) }.cast::<fts_host_timeline_notes>();
                (!ext.is_null()).then_some(Self { host, ext, version })
            })
            // SAFETY: as above.
            .or_else(|| unsafe { Self::query_reaper(host, get) })
    }

    /// REAPER, whose CLAP host doesn't answer our id: its API, and the
    /// function an extension registered to serve the same table
    /// ([`FTS_TIMELINE_NOTES_FOR_CLAP`]), version 2 then 1.
    ///
    /// # Safety
    ///
    /// As [`query`](Self::query); `get` is `host`'s `get_extension`.
    unsafe fn query_reaper(
        host: *const clap_host,
        get: unsafe extern "C" fn(*const clap_host, *const c_char) -> *const c_void,
    ) -> Option<Self> {
        // SAFETY: the caller's contract; the id is NUL-terminated.
        let rec = unsafe { get(host, REAPER_EXTENSION.as_ptr()) }.cast::<reaper_plugin_info>();
        if rec.is_null() {
            return None;
        }
        // SAFETY: REAPER's `reaper_plugin_info_t`, valid while it runs.
        let get_func = unsafe { (*rec).get_func }?;
        // SAFETY: REAPER's `GetFunc`; the name is NUL-terminated.
        let found = unsafe { get_func(FTS_TIMELINE_NOTES_FOR_CLAP.as_ptr()) };
        if found.is_null() {
            return None;
        }
        // SAFETY: what the extension registered under this name has this
        // signature (`docs/specs/reaper-timeline-notes.md`).
        let for_clap = unsafe { std::mem::transmute::<*mut c_void, TimelineNotesForClap>(found) };
        [2, 1].into_iter().find_map(|version| {
            // SAFETY: the extension's function, with the plug-in's host.
            let ext = unsafe { for_clap(host, version) };
            (!ext.is_null()).then_some(Self { host, ext, version })
        })
    }

    /// The version the host offered: 2 carries each note's typed
    /// articulation, 1 none.
    #[must_use]
    pub fn version(&self) -> u32 {
        self.version
    }

    fn ext(&self) -> &fts_host_timeline_notes {
        // SAFETY: non-null, valid for the plug-in's life (`query`).
        unsafe { &*self.ext }
    }

    /// 0 while the host has none. Any thread, lock-free.
    #[must_use]
    pub fn revision(&self) -> u64 {
        // SAFETY: the host's function and host.
        self.ext().revision.map_or(0, |f| unsafe { f(self.host) })
    }

    /// Read `range`. Main thread.
    ///
    /// # Errors
    ///
    /// When the host has no timeline, or its stream doesn't decode.
    pub fn read(&self, range: ReadRange) -> Result<NotesTimeline, ExtError> {
        let f = self.ext().read.ok_or(ExtError::Unsupported)?;
        let (from, to, flags) = match range {
            ReadRange::Qn(a, b) => (a, b, 0),
            ReadRange::Seconds(a, b) => (a, b, FTS_TIMELINE_NOTES_RANGE_SECONDS),
        };
        let out = VecOstream::new();
        // SAFETY: the host's function, its host, our stream.
        if !unsafe { f(self.host, from, to, flags, out.as_raw()) } {
            return Err(ExtError::NotFound("timeline".into()));
        }
        NotesTimeline::decode(&out.into_bytes())
    }

    /// Claim the timeline's playback, or give it back. Main thread.
    #[must_use]
    pub fn set_playback_claimed(&self, claimed: bool) -> bool {
        // SAFETY: the host's function and host.
        self.ext().set_playback_claimed.is_some_and(|f| unsafe { f(self.host, claimed) })
    }
}
