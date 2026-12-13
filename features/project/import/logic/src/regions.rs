//! Regions placed on tracks: audio regions with the edit each carries (where
//! in its file it starts, how long, its fades) and the file it plays, and the
//! notes of MIDI regions.
//!
//! Ported from LogicProFormatWriter (see the crate's `NOTICE`):
//! `logicx.session` (`_placements`, `audio_regions`, `_grua_region`,
//! `_lfua_filename`), `logicx.inspect` (`midi_notes`, `audio_files`) and
//! `ProjectData.decode_note_events`, with the layouts of
//! `PROJECTDATA_FORMAT.md` §3, §8, §17, §41.
//!
//! A *placement* is an 80-byte event in a track's region list. It says which
//! track, where, and which region (`gRuA`, with the file in `lFuA`) or which
//! sequence (a MIDI region's notes, or a take folder's lanes) it plays.

use std::collections::{HashMap, HashSet};

use crate::rec::{REC_HEADER_SIZE, REC_SIZE_OFF, Rec, clip, u16_at, u32_at};

/// Where bar 1 sits in a placement's position field.
const REGION_ORIGIN: i64 = 34_560;
/// A placement event's marker: an audio region.
pub(crate) const AUDIO_PLACE: u32 = 0x24;
/// A placement event's marker: a sequence (MIDI region, take folder, automation).
pub(crate) const MIDI_PLACE: u32 = 0x20;
/// A placement event's size.
pub(crate) const PLACEMENT_LEN: usize = 0x50;
/// The word a link holds when there is nothing to link to.
const NO_LINK: u32 = 0xFFFF_FFFF;
/// Records of one sequence share an `idx` that is the sequence number times this.
const SEQ_STRIDE: u32 = 0x4_0000;

/// An event that places a region on a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    /// The 1-based place of its track in the arrange list ([`crate::tracks::Track::number`]).
    pub track: u16,
    /// Ticks from bar 1 (960 per quarter note).
    pub position_tick: i64,
    /// Audio: the file's number in the region pool. MIDI: the content link.
    pub region_index: u32,
    /// Audio only: which region cut from that file (0 is the first).
    pub region_k: Option<u32>,
    /// The sequence whose region list holds this placement.
    pub seq: u32,
    /// The child sequence a MIDI-kind placement plays (a MIDI region, a take folder, automation).
    pub child: Option<u32>,
    /// The placement's flag word (bit `0x10`: not audible).
    pub flags: u32,
}

/// An audio region placed on a track, with its own edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioRegion {
    /// The track's place in the arrange list.
    pub track: u16,
    /// Ticks from bar 1.
    pub position_tick: i64,
    /// The audio file's name.
    pub file: Option<String>,
    /// The file's number in the region pool.
    pub file_index: u32,
    /// Which region cut from that file.
    pub region_k: Option<u32>,
    /// Where in the file the region starts, in samples (0 when the region record is missing).
    pub trim_in_samples: u32,
    /// How long the region plays, in samples (0 when the region record is missing).
    pub length_samples: u32,
    /// The fade in's length, in samples.
    pub fade_in: u32,
    /// The fade out's length, in samples.
    pub fade_out: u32,
    /// The fade in's curve.
    pub in_curve: i8,
    /// The fade out's curve.
    pub out_curve: i8,
    /// The region's name.
    pub name: String,
    /// What the file is (its rate, folder), when its record says.
    pub file_info: Option<FileInfo>,
    /// The take folder (its child sequence) this region is what plays of, when it is one.
    pub take_folder: Option<u32>,
}

/// A region's edit, as its `gRuA` record holds it (§17, §35.1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegionEdit {
    /// Where in the file the region starts, in samples.
    pub trim_in_samples: u32,
    /// How long it plays, in samples.
    pub length_samples: u32,
    /// The fade in's length, in samples.
    pub fade_in: u32,
    /// The fade out's length, in samples.
    pub fade_out: u32,
    /// The fade in's curve.
    pub in_curve: i8,
    /// The fade out's curve.
    pub out_curve: i8,
    /// The region's name.
    pub name: String,
}

/// What an audio file is, from its `lFuA` record (§8.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInfo {
    /// Its sample rate in Hz.
    pub sample_rate: u32,
    /// Its length in frames.
    pub frames: u32,
    /// Its channel count.
    pub channels: u16,
    /// Its bit depth.
    pub bits: u16,
    /// The folder the project keeps it in: relative (`Audio Files`) or absolute.
    pub folder: String,
}

/// A MIDI note, in its region's own time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Note {
    /// Ticks from the start of the region.
    pub tick: i64,
    /// The MIDI pitch.
    pub pitch: u8,
    /// The velocity.
    pub velocity: u8,
    /// How long it sounds, in ticks.
    pub length: u32,
}

/// Whether an 80-byte placement starts at `body[o]` (§3, §41). It is anchored on
/// the event's constant word tags, not on a track-number range: real sessions
/// go past 64 tracks.
pub(crate) fn is_placement(body: &[u8], o: usize) -> bool {
    o + PLACEMENT_LEN <= body.len()
        && matches!(body[o], AUDIO_PLACE_BYTE | MIDI_PLACE_BYTE)
        && body[o + 1..o + 4] == [0, 0, 0]
        && u32_at(body, o + 4).is_some_and(|p| i64::from(p) >= REGION_ORIGIN)
        && body[o + 0x16] == 0
        && body[o + 0x17] == 0x89
        && body[o + 0x37] == 0x8a
        && u16_at(body, o + 0x14).is_some_and(|t| t >= 1)
}

const AUDIO_PLACE_BYTE: u8 = AUDIO_PLACE as u8;
const MIDI_PLACE_BYTE: u8 = MIDI_PLACE as u8;

/// A `qSvE` record's event bytes.
pub(crate) fn qsve_body<'a>(rec: &Rec<'a>) -> &'a [u8] {
    let size = rec.u32_at(REC_SIZE_OFF).unwrap_or(0) as usize;
    clip(rec.raw, REC_HEADER_SIZE, REC_HEADER_SIZE.saturating_add(size))
}

/// The sequence number a record belongs to (`idx` divided by the stride).
pub(crate) fn seq_of(rec: &Rec<'_>) -> u32 {
    rec.u32_at(0x08).unwrap_or(0) / SEQ_STRIDE
}

/// A placement's fields as `body[o..o + 80]` holds them.
pub(crate) fn placement_at(body: &[u8], o: usize, seq: u32) -> Placement {
    let marker = u32_at(body, o).unwrap_or(0);
    let audio = marker == AUDIO_PLACE;
    let link = u32_at(body, o + if audio { 0x2c } else { 0x08 }).unwrap_or(0);
    Placement {
        track: u16_at(body, o + 0x14).unwrap_or(0),
        position_tick: i64::from(u32_at(body, o + 4).unwrap_or(0)) - REGION_ORIGIN,
        region_index: link / 4,
        region_k: audio.then(|| u32_at(body, o + 0x28).unwrap_or(0)),
        seq,
        child: u32_at(body, o + 0x20).filter(|&c| c != NO_LINK).map(|c| c / 4),
        flags: u32_at(body, o + 0x0c).unwrap_or(0),
    }
}

/// Every placement of `marker` across every `qSvE`: real sessions spread them
/// over per-track region lists, not one container (§8.1).
#[must_use]
pub fn placements(recs: &[Rec<'_>], marker: u32) -> Vec<Placement> {
    let mut out = Vec::new();
    for rec in recs.iter().filter(|r| r.is(b"qSvE")) {
        let body = qsve_body(rec);
        let seq = seq_of(rec);
        let mut o = 0;
        while o + PLACEMENT_LEN <= body.len() {
            if u32_at(body, o) == Some(marker) && is_placement(body, o) {
                out.push(placement_at(body, o, seq));
                o += PLACEMENT_LEN;
            } else {
                o += 4;
            }
        }
    }
    out
}

/// The `gRuA` records by (file number, region number) and the `lFuA` records by file number.
pub(crate) struct RegionRecords<'a> {
    grua: HashMap<(u32, u32), Rec<'a>>,
    lfua: HashMap<u32, Rec<'a>>,
}

impl<'a> RegionRecords<'a> {
    pub(crate) fn of(recs: &[Rec<'a>]) -> Self {
        let mut grua = HashMap::new();
        let mut lfua = HashMap::new();
        for rec in recs.iter().filter(|r| (r.is(b"gRuA") || r.is(b"lFuA")) && r.raw.len() >= 0x10) {
            let (Some(id), Some(ordinal)) = (rec.u32_at(0x08), rec.u32_at(0x0c)) else {
                continue;
            };
            if id % SEQ_STRIDE != 0 {
                continue;
            }
            if rec.is(b"gRuA") {
                if ordinal % 0x1_0000 == 0 {
                    grua.insert((id / SEQ_STRIDE, ordinal >> 16), *rec);
                }
            } else {
                lfua.entry(id / SEQ_STRIDE).or_insert(*rec);
            }
        }
        Self { grua, lfua }
    }

    /// The region record of (file, region), and the file's record.
    pub(crate) fn find(&self, file: u32, k: u32) -> (Option<&Rec<'a>>, Option<&Rec<'a>>) {
        (self.grua.get(&(file, k)), self.lfua.get(&file))
    }
}

/// Every placed audio region with its own edit and source file. A placement
/// resolves to the region (file, k), not merely to the file, so several
/// regions cut from one file (comps, edits) each keep their own values; an
/// unknown `k` falls back to the file's first region. Placements in
/// `exclude_seqs` (take-folder lanes: their track byte is a lane and their
/// position folder-relative) are skipped.
#[must_use]
pub fn audio_regions(recs: &[Rec<'_>], exclude_seqs: &HashSet<u32>) -> Vec<AudioRegion> {
    let records = RegionRecords::of(recs);
    placements(recs, AUDIO_PLACE)
        .into_iter()
        .filter(|p| !exclude_seqs.contains(&p.seq))
        .map(|p| {
            let k = p.region_k.unwrap_or(0);
            let (found, file_rec) = records.find(p.region_index, k);
            let found = found.or_else(|| records.find(p.region_index, 0).0);
            audio_region(&p, found, file_rec)
        })
        .collect()
}

/// A region from its placement and its records.
pub(crate) fn audio_region(p: &Placement, region: Option<&Rec<'_>>, file: Option<&Rec<'_>>) -> AudioRegion {
    let edit = region.map(|r| region_edit(r.raw)).unwrap_or_default();
    AudioRegion {
        track: p.track,
        position_tick: p.position_tick,
        file: file.map(|f| file_name(f.raw)),
        file_index: p.region_index,
        region_k: p.region_k,
        trim_in_samples: edit.trim_in_samples,
        length_samples: edit.length_samples,
        fade_in: edit.fade_in,
        fade_out: edit.fade_out,
        in_curve: edit.in_curve,
        out_curve: edit.out_curve,
        name: edit.name,
        file_info: file.and_then(|f| file_info(f.raw)),
        take_folder: None,
    }
}

/// A region's edit from its `gRuA` record (§17, §35.1): the start in the file at
/// +0x06 and the length at +0x16 of the payload, the name after +0x4c, and the
/// fades in the `EDAF` block that follows.
pub(crate) fn region_edit(raw: &[u8]) -> RegionEdit {
    let pay = clip(raw, REC_HEADER_SIZE, raw.len());
    let name_len = usize::from(u16_at(pay, 0x4a).unwrap_or(0));
    let (mut fade_in, mut fade_out, mut in_curve, mut out_curve) = (0, 0, 0u8, 0u8);
    if let Some(e) = raw.windows(4).position(|w| w == b"EDAF") {
        fade_in = u32_at(raw, e + 0x10).unwrap_or(0);
        fade_out = u32_at(raw, e + 0x14).unwrap_or(0);
        in_curve = raw.get(e + 0x1c).copied().unwrap_or(0);
        out_curve = raw.get(e + 0x1d).copied().unwrap_or(0);
    }
    RegionEdit {
        trim_in_samples: u32_at(pay, 0x06).unwrap_or(0),
        length_samples: u32_at(pay, 0x16).unwrap_or(0),
        fade_in,
        fade_out,
        in_curve: i8::from_ne_bytes([in_curve]),
        out_curve: i8::from_ne_bytes([out_curve]),
        name: clip(pay, 0x4c, 0x4c + name_len).iter().map(|&b| char::from(b)).collect(),
    }
}

/// The file name an `lFuA` record holds: a length at +0x08 of the payload and
/// that many UTF-16 code units from +0x0a.
pub(crate) fn file_name(raw: &[u8]) -> String {
    let pay = clip(raw, REC_HEADER_SIZE, raw.len());
    let units = usize::from(u16_at(pay, 0x08).unwrap_or(0));
    let text = clip(pay, 0x0a, 0x0a + units * 2);
    char::decode_utf16(text.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)))
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// An audio file's descriptor from its `lFuA` record (§8.7): found by the
/// container's four-character code, which the record stores reversed.
pub(crate) fn file_info(raw: &[u8]) -> Option<FileInfo> {
    let d = [&b"EVAW"[..], b"ffac", b"FFIA", b" A4M"]
        .iter()
        .find_map(|tag| raw.windows(4).position(|w| w == *tag))?;
    let folder: String = d.checked_sub(0x13e).map_or_else(String::new, |at| {
        clip(raw, at, at + 220)
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| char::from(b))
            .collect()
    });
    Some(FileInfo {
        sample_rate: u32_at(raw, d + 0x14)?,
        frames: u32_at(raw, d + 0x0c)?,
        channels: u16_at(raw, d + 0x18)?,
        bits: u16_at(raw, d + 0x1a)?,
        folder: folder.trim().to_owned(),
    })
}

/// The notes of every MIDI region, by the sequence number that holds them
/// (§8.5, §20): each role-`0x17` `qSvE` whose payload starts with a note event
/// (32 bytes: `90 00 00 00`, position at +4, velocity at +0x0b, pitch at +0x0c,
/// length at +0x1c), positions in the region's own time.
#[must_use]
pub fn midi_notes(recs: &[Rec<'_>]) -> HashMap<u32, Vec<Note>> {
    const NOTE_ORIGIN: i64 = 38_400;
    let mut out = HashMap::new();
    for rec in recs
        .iter()
        .filter(|r| r.is(b"qSvE") && r.u16_at(0x06) == Some(0x17) && r.slice(0x24, 0x28) == [0x90, 0, 0, 0])
    {
        let body = qsve_body(rec);
        let notes: Vec<Note> = body
            .as_chunks::<0x20>()
            .0
            .iter()
            .take_while(|e| e[..4] == [0x90, 0, 0, 0])
            .map(|e| Note {
                tick: i64::from(u32_at(e, 4).unwrap_or(0)) - NOTE_ORIGIN,
                pitch: e[0x0c],
                velocity: e[0x0b],
                length: u32_at(e, 0x1c).unwrap_or(0),
            })
            .collect();
        if !notes.is_empty() {
            out.insert(seq_of(rec), notes);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `gRuA` for region `k` of file `file`, the way the reference's own test builds one.
    fn grua(file: u32, k: u32, trim: u32, length: u32, name: &str) -> Vec<u8> {
        let mut raw = vec![0u8; REC_HEADER_SIZE + 0x4c + name.len() + (name.len() & 1) + 0x80];
        raw[..4].copy_from_slice(b"gRuA");
        raw[0x08..0x0c].copy_from_slice(&(file << 18).to_le_bytes());
        raw[0x0c..0x10].copy_from_slice(&(k << 16).to_le_bytes());
        let pay = REC_HEADER_SIZE;
        raw[pay + 0x06..pay + 0x0a].copy_from_slice(&trim.to_le_bytes());
        raw[pay + 0x16..pay + 0x1a].copy_from_slice(&length.to_le_bytes());
        raw[pay + 0x4a..pay + 0x4c].copy_from_slice(&(name.len() as u16).to_le_bytes());
        raw[pay + 0x4c..pay + 0x4c + name.len()].copy_from_slice(name.as_bytes());
        raw
    }

    /// A `qSvE` holding one audio placement.
    fn place(tick: u32, track: u16, file: u32, k: u32) -> Vec<u8> {
        let mut ev = vec![0u8; PLACEMENT_LEN];
        ev[..4].copy_from_slice(&AUDIO_PLACE.to_le_bytes());
        ev[4..8].copy_from_slice(&(REGION_ORIGIN as u32 + tick).to_le_bytes());
        ev[0x14..0x16].copy_from_slice(&track.to_le_bytes());
        ev[0x17] = 0x89;
        ev[0x37] = 0x8a;
        ev[0x20..0x24].copy_from_slice(&NO_LINK.to_le_bytes());
        ev[0x28..0x2c].copy_from_slice(&k.to_le_bytes());
        ev[0x2c..0x30].copy_from_slice(&(file * 4).to_le_bytes());
        let mut raw = vec![0u8; REC_HEADER_SIZE];
        raw[..4].copy_from_slice(b"qSvE");
        raw[REC_SIZE_OFF..REC_SIZE_OFF + 4].copy_from_slice(&(ev.len() as u32).to_le_bytes());
        raw.extend_from_slice(&ev);
        raw
    }

    fn with<'a>(tag: &[u8; 4], raw: &'a [u8]) -> Rec<'a> {
        Rec { tag: *tag, raw }
    }

    #[test]
    fn a_placement_resolves_to_the_region_it_names_not_its_sibling_cut_from_the_same_file() {
        let (whole, cut, at) = (
            grua(3, 0, 0, 352_800, "whole"),
            grua(3, 1, 88_200, 44_100, "cut"),
            place(1920, 2, 3, 1),
        );
        let recs = [with(b"gRuA", &whole), with(b"gRuA", &cut), with(b"qSvE", &at)];
        let found = audio_regions(&recs, &HashSet::new());
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].region_k, found[0].trim_in_samples, found[0].length_samples),
            (Some(1), 88_200, 44_100)
        );
        assert_eq!((found[0].name.as_str(), found[0].track, found[0].position_tick), ("cut", 2, 1920));
    }

    #[test]
    fn region_zero_is_the_files_first_and_an_unknown_one_falls_back_to_it() {
        let (whole, cut) = (grua(3, 0, 0, 352_800, "whole"), grua(3, 1, 88_200, 44_100, "cut"));
        let (first, unknown) = (place(0, 2, 3, 0), place(0, 2, 3, 9));
        for at in [&first, &unknown] {
            let recs = [with(b"gRuA", &whole), with(b"gRuA", &cut), with(b"qSvE", at)];
            assert_eq!(audio_regions(&recs, &HashSet::new())[0].name, "whole");
        }
    }

    #[test]
    fn placements_inside_an_excluded_sequence_are_skipped() {
        let at = place(0, 1, 3, 0);
        let recs = [with(b"qSvE", &at)];
        assert_eq!(audio_regions(&recs, &HashSet::new()).len(), 1);
        assert!(audio_regions(&recs, &HashSet::from([0])).is_empty());
    }

    #[test]
    fn a_region_s_fades_come_from_its_edaf_block() {
        let mut raw = grua(3, 0, 0, 100, "r");
        let e = raw.len() - 0x40;
        raw[e..e + 4].copy_from_slice(b"EDAF");
        raw[e + 0x10..e + 0x14].copy_from_slice(&480u32.to_le_bytes());
        raw[e + 0x14..e + 0x18].copy_from_slice(&960u32.to_le_bytes());
        raw[e + 0x1c] = 0xfe; // a signed curve: -2
        raw[e + 0x1d] = 3;
        let edit = region_edit(&raw);
        assert_eq!((edit.fade_in, edit.fade_out, edit.in_curve, edit.out_curve), (480, 960, -2, 3));
    }
}
