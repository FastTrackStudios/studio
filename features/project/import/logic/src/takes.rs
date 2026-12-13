//! Take folders and Quick Swipe comps (`PROJECTDATA_FORMAT.md` §41).
//!
//! Ported from LogicProFormatWriter's `logicx.takes` (see the crate's
//! `NOTICE`), whose decoding was proven on controlled saves, each changing one
//! thing, and whose answer for a Flatten equals Logic's own.
//!
//! Every sequence placement in a track's region list names a *child sequence*.
//! The child is a MIDI region (its events are notes), an automation holder
//! (named `*Automation`), or a **take folder**: a mini-arrangement whose
//! "tracks" are lanes. A lane is a take (a recording pass) or a comp; a comp
//! is a list of sections cut from the takes, so it is the same thing as a
//! Pro Tools comp playlist, and each take lane is an alternate playlist.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::rec::{REC_HEADER_SIZE, Rec, u16_at, u32_at};
use crate::regions::{
    AUDIO_PLACE, AudioRegion, MIDI_PLACE, PLACEMENT_LEN, Placement, RegionRecords, audio_region, is_placement, placement_at, qsve_body,
    seq_of,
};

/// A lane row's type: a take.
const LANE_TAKE: u8 = 1;
/// A lane row's type: a comp.
const LANE_COMP: u8 = 6;
/// A placement's flag bit: not audible (an inactive take or comp).
const INACTIVE: u32 = 0x10;
/// The lane index a stub row ends the list with.
const LANE_STUB: u32 = 0x7FFF_FFFF;

/// What a child sequence is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SequenceKind {
    /// A MIDI region's content.
    Region,
    /// An automation holder.
    Automation,
    /// A take folder.
    TakeFolder,
}

/// What a take folder lane holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaneKind {
    /// A recording pass.
    Take,
    /// A comp.
    Comp,
}

/// A lane of a take folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lane {
    /// 1-based, as the lane's regions name it.
    pub lane: u32,
    /// A take or a comp (other row types are not lanes and are left out).
    pub kind: LaneKind,
    /// Whether the lane is switched on.
    pub active: bool,
}

/// A region of a take folder's lane: its position is relative to the folder, and its track is the lane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneRegion {
    /// The region; `track` is the lane, `position_tick` is folder-relative.
    pub region: AudioRegion,
    /// Whether it is audible (its lane or comp is the active one).
    pub active: bool,
    take_id: u16,
    take_number: u8,
    source_take_id: u16,
    abs_start: u32,
    abs_end: u32,
}

/// A recording pass in a take folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Take {
    /// Its lane.
    pub lane: u32,
    /// The take's number as Logic displays it, when it has regions.
    pub take_number: Option<u8>,
    /// The name of its first region.
    pub name: String,
    /// Whether it is the one playing.
    pub active: bool,
    /// Its regions, in time order.
    pub regions: Vec<LaneRegion>,
}

/// A stretch of a comp, cut from one take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// Ticks from the folder's start.
    pub start_tick: i64,
    /// Ticks from the folder's start, when the section says how long it is.
    pub end_tick: Option<i64>,
    /// The lane of the take it is cut from (`None` when that take was deleted).
    pub source_lane: Option<u32>,
    /// The section's region (a cut of the source take's file).
    pub region: LaneRegion,
}

/// A comp in a take folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comp {
    /// Its lane.
    pub lane: u32,
    /// `A`, `B`, … in lane order.
    pub letter: char,
    /// Its name (`Comp A`, or what the user called it).
    pub name: String,
    /// Whether it is the one playing.
    pub active: bool,
    /// Its sections, in time order.
    pub sections: Vec<Section>,
}

/// Which lane a take folder plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Active {
    /// A take or a comp.
    pub kind: LaneKind,
    /// Its lane.
    pub lane: u32,
    /// A comp's letter.
    pub letter: Option<char>,
}

/// One take folder of the arrangement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakeFolder {
    /// The track it sits on (its place in the arrange list).
    pub track: u16,
    /// Ticks from bar 1 where the folder starts.
    pub position_tick: i64,
    /// Its child sequence: the number that marks its lane placements.
    pub child_seq: u32,
    /// The folder's name.
    pub name: String,
    /// The takes, in lane order.
    pub takes: Vec<Take>,
    /// The comps, in lane order.
    pub comps: Vec<Comp>,
    /// What Logic plays, when something is switched on.
    pub active: Option<Active>,
}

/// What a take folder plays of a take or comp, as a list a DAW can lay out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    /// The playlist's name.
    pub name: String,
    /// What it is.
    pub kind: PlaylistKind,
    /// Whether it is the one Logic plays.
    pub main: bool,
    /// Its clips, at absolute ticks from bar 1, on the folder's track.
    pub clips: Vec<AudioRegion>,
}

/// A playlist's origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistKind {
    /// A comp, with its letter.
    Comp(char),
    /// A take, with the number Logic displays.
    Take(Option<u8>),
}

/// The records of one sequence.
#[derive(Default)]
struct Sequence<'a> {
    qsves: Vec<Rec<'a>>,
    qesm: Option<Rec<'a>>,
    lanes: Vec<Rec<'a>>,
}

/// Every sequence by number (a number can own several `qSvE` records).
fn sequences<'a>(recs: &[Rec<'a>]) -> HashMap<u32, Sequence<'a>> {
    let mut out: HashMap<u32, Sequence<'a>> = HashMap::new();
    for rec in recs
        .iter()
        .filter(|r| (r.is(b"qSvE") || r.is(b"qeSM") || r.is(b"karT")) && r.raw.len() >= 0x24)
    {
        let seq = out.entry(seq_of(rec)).or_default();
        if rec.is(b"qSvE") {
            seq.qsves.push(*rec);
        } else if rec.is(b"qeSM") {
            seq.qesm = seq.qesm.or(Some(*rec));
        } else {
            seq.lanes.push(*rec);
        }
    }
    out
}

/// A sequence's name: a length at +0x34, the name at +0x36.
fn seq_name(qesm: Option<&Rec<'_>>) -> String {
    let Some(q) = qesm else { return String::new() };
    let len = if q.raw.len() > 0x34 { usize::from(q.raw[0x34]) } else { 0 };
    q.slice(0x36, 0x36 + len).iter().map(|&b| char::from(b)).collect()
}

/// The lanes of a take folder: its `karT` lane rows, a stub row ending the list.
fn lane_rows(seq: &Sequence<'_>) -> Vec<Lane> {
    seq.lanes
        .iter()
        .filter_map(|row| {
            let index = row.u32_at(0x12)?;
            if index == LANE_STUB || row.raw.len() <= 0x28 {
                return None;
            }
            let kind = match row.raw[REC_HEADER_SIZE] {
                LANE_TAKE => LaneKind::Take,
                LANE_COMP => LaneKind::Comp,
                _ => return None,
            };
            Some(Lane {
                lane: index + 1,
                kind,
                active: row.raw[0x27] & 0x08 == 0,
            })
        })
        .collect()
}

/// What a child sequence is, or `None` when there is no such sequence.
fn kind_in(seqs: &HashMap<u32, Sequence<'_>>, child: u32) -> Option<SequenceKind> {
    let seq = seqs.get(&child)?;
    Some(if seq_name(seq.qesm.as_ref()).starts_with("*Automation") {
        SequenceKind::Automation
    } else if !seq.qsves.is_empty() && !lane_rows(seq).is_empty() {
        SequenceKind::TakeFolder
    } else {
        SequenceKind::Region
    })
}

/// What the child sequence of a placement is (§41).
#[must_use]
pub fn sequence_kind(recs: &[Rec<'_>], child: u32) -> Option<SequenceKind> {
    kind_in(&sequences(recs), child)
}

/// The sequence kinds of every sequence: a lookup for callers that ask many times.
pub(crate) struct Kinds<'a>(HashMap<u32, Sequence<'a>>);

impl<'a> Kinds<'a> {
    pub(crate) fn of(recs: &[Rec<'a>]) -> Self {
        Self(sequences(recs))
    }

    pub(crate) fn kind(&self, child: u32) -> Option<SequenceKind> {
        kind_in(&self.0, child)
    }
}

/// Every take folder of the arrangement, decoded.
#[must_use]
pub fn take_folders(recs: &[Rec<'_>]) -> Vec<TakeFolder> {
    let seqs = sequences(recs);
    let regions = RegionRecords::of(recs);
    let mut out = Vec::new();
    for rec in recs.iter().filter(|r| r.is(b"qSvE")) {
        let body = qsve_body(rec);
        let seq = seq_of(rec);
        let mut o = 0;
        while o + PLACEMENT_LEN <= body.len() {
            if !is_placement(body, o) {
                o += 4;
                continue;
            }
            let at = placement_at(body, o, seq);
            if u32_at(body, o) == Some(MIDI_PLACE)
                && let Some(child) = at.child
                && kind_in(&seqs, child) == Some(SequenceKind::TakeFolder)
                && let Some(children) = seqs.get(&child)
            {
                out.push(decode(&at, child, children, &regions));
            }
            o += PLACEMENT_LEN;
        }
    }
    out
}

/// The tail of a `gRuA` record that tells takes and comp sections apart (§17, §41).
fn lane_region(placement: &Placement, regions: &RegionRecords<'_>) -> LaneRegion {
    let (found, file) = regions.find(placement.region_index, placement.region_k.unwrap_or(0));
    let region = audio_region(placement, found, file);
    let raw = found.map_or(&[][..], |r| r.raw);
    // The tail starts after the name field, rounded up to even.
    let name_len = usize::from(u16_at(raw, REC_HEADER_SIZE + 0x4a).unwrap_or(0));
    let end = REC_HEADER_SIZE + 0x4c + name_len;
    let tail = end + (end & 1);
    let flags = u16_at(raw, 0x28).unwrap_or(0);
    LaneRegion {
        region,
        active: placement.flags & INACTIVE == 0,
        take_number: (flags & 0xff) as u8,
        take_id: u16_at(raw, tail + 0x6e).unwrap_or(0),
        source_take_id: u16_at(raw, tail + 0x6a).unwrap_or(0),
        abs_start: u32_at(raw, tail + 0x36).unwrap_or(0),
        abs_end: u32_at(raw, tail + 0x3e).unwrap_or(0),
    }
}

fn decode(folder: &Placement, child: u32, seq: &Sequence<'_>, regions: &RegionRecords<'_>) -> TakeFolder {
    let lanes = lane_rows(seq);
    let kind_of: BTreeMap<u32, LaneKind> = lanes.iter().map(|l| (l.lane, l.kind)).collect();

    let mut by_lane: BTreeMap<u32, Vec<LaneRegion>> = BTreeMap::new();
    for q in &seq.qsves {
        let body = qsve_body(q);
        let mut o = 0;
        while o + PLACEMENT_LEN <= body.len() {
            if is_placement(body, o) {
                if u32_at(body, o) == Some(AUDIO_PLACE) {
                    let p = placement_at(body, o, seq_of(q));
                    by_lane.entry(u32::from(p.track)).or_default().push(lane_region(&p, regions));
                }
                o += PLACEMENT_LEN;
            } else {
                o += 4;
            }
        }
    }

    let comp_lanes: Vec<u32> = kind_of.iter().filter(|(_, k)| **k == LaneKind::Comp).map(|(l, _)| *l).collect();
    let all_lanes: BTreeSet<u32> = kind_of.keys().chain(by_lane.keys()).copied().collect();

    let (mut takes, mut comps, mut active) = (Vec::new(), Vec::new(), None::<Active>);
    for lane in all_lanes {
        let mut regs = by_lane.remove(&lane).unwrap_or_default();
        regs.sort_by_key(|r| r.region.position_tick);
        let is_active = regs.iter().any(|r| r.active);
        if kind_of.get(&lane) == Some(&LaneKind::Comp) {
            let letter = char::from(b'A' + comp_lanes.iter().position(|&l| l == lane).unwrap_or(0) as u8);
            let sections: Vec<Section> = regs
                .into_iter()
                .map(|r| {
                    // The absolute [start, end) pair has a project-dependent origin, so only its difference is used.
                    let span = (r.abs_end != 0 && r.abs_start != 0)
                        .then(|| i64::from(r.abs_end) - i64::from(r.abs_start))
                        .filter(|&s| s != 0);
                    let start = r.region.position_tick;
                    Section {
                        start_tick: start,
                        end_tick: span.map(|s| start + s),
                        source_lane: None,
                        region: r,
                    }
                })
                .collect();
            let names: BTreeSet<&str> = sections.iter().map(|s| s.region.region.name.as_str()).collect();
            let name = match names.iter().collect::<Vec<_>>()[..] {
                [only] => (*only).to_owned(),
                _ => format!("Comp {letter}"),
            };
            comps.push(Comp {
                lane,
                letter,
                name,
                active: is_active,
                sections,
            });
            if is_active {
                active = Some(Active {
                    kind: LaneKind::Comp,
                    lane,
                    letter: Some(letter),
                });
            }
        } else {
            takes.push(Take {
                lane,
                take_number: regs.first().map(|r| r.take_number),
                name: regs.first().map(|r| r.region.name.clone()).unwrap_or_default(),
                active: is_active,
                regions: regs,
            });
            if is_active && active.is_none() {
                active = Some(Active {
                    kind: LaneKind::Take,
                    lane,
                    letter: None,
                });
            }
        }
    }

    // A comp's section names the id of the take it was cut from.
    let lane_of_take: HashMap<u16, u32> = takes
        .iter()
        .filter_map(|t| Some((t.regions.first()?.take_id, t.lane)))
        .filter(|(id, _)| *id != 0)
        .collect();
    for comp in &mut comps {
        for section in &mut comp.sections {
            section.source_lane = lane_of_take.get(&section.region.source_take_id).copied();
        }
    }

    TakeFolder {
        track: folder.track,
        position_tick: folder.position_tick,
        child_seq: child,
        name: seq_name(seq.qesm.as_ref()),
        takes,
        comps,
        active,
    }
}

impl TakeFolder {
    /// What the folder actually plays, as plain regions on its track at
    /// absolute ticks: the active comp's sections, else the active take's regions.
    #[must_use]
    pub fn playing_regions(&self) -> Vec<AudioRegion> {
        let Some(active) = self.active else { return Vec::new() };
        let regions: Vec<&LaneRegion> = match active.kind {
            LaneKind::Comp => self
                .comps
                .iter()
                .filter(|c| c.lane == active.lane)
                .flat_map(|c| c.sections.iter().map(|s| &s.region))
                .collect(),
            LaneKind::Take => self
                .takes
                .iter()
                .filter(|t| t.lane == active.lane)
                .flat_map(|t| t.regions.iter())
                .collect(),
        };
        regions
            .into_iter()
            .map(|r| self.on_track(&r.region, self.position_tick + r.region.position_tick))
            .collect()
    }

    /// The folder as playlists: one per comp, then one per take that has regions,
    /// each a list of clips at absolute ticks. `main` marks the one Logic plays.
    #[must_use]
    pub fn playlists(&self) -> Vec<Playlist> {
        let playing = self.active.map(|a| a.lane);
        let comps = self.comps.iter().map(|c| Playlist {
            name: c.name.clone(),
            kind: PlaylistKind::Comp(c.letter),
            main: playing == Some(c.lane),
            clips: c
                .sections
                .iter()
                .map(|s| self.on_track(&s.region.region, self.position_tick + s.start_tick))
                .collect(),
        });
        let takes = self.takes.iter().filter(|t| !t.regions.is_empty()).map(|t| Playlist {
            name: t.name.clone(),
            kind: PlaylistKind::Take(t.take_number),
            main: playing == Some(t.lane),
            clips: t
                .regions
                .iter()
                .map(|r| self.on_track(&r.region, self.position_tick + r.region.position_tick))
                .collect(),
        });
        comps.chain(takes).collect()
    }

    /// A lane's region as a region on the folder's track at `position_tick`.
    fn on_track(&self, region: &AudioRegion, position_tick: i64) -> AudioRegion {
        AudioRegion {
            track: self.track,
            position_tick,
            take_folder: Some(self.child_seq),
            ..region.clone()
        }
    }
}
