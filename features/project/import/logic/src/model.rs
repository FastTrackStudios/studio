//! The session as a converter wants it: the timeline, the tracks, every audio
//! and MIDI region with its absolute position and content, and the take
//! folders as playlists.
//!
//! Ported from LogicProFormatWriter's `logicx.session.session_model` (see the
//! crate's `NOTICE`), which ties the verified decoders together. Positions are
//! ticks of 960 per quarter note from bar 1; audio starts and lengths are in
//! samples.

use std::collections::HashSet;
use std::path::Path;

use crate::error::LogicResult;
use crate::parse::bundle::read_bundle;
use crate::rec::{Rec, records};
use crate::regions::{AudioRegion, MIDI_PLACE, Note, audio_regions, midi_notes, placements};
use crate::takes::{Kinds, SequenceKind, TakeFolder, take_folders};
use crate::timeline::Timeline;
use crate::tracks::{Track, arrange_tracks};

/// A MIDI region on a track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidiRegion {
    /// The track's place in the arrange list.
    pub track: u16,
    /// Ticks from bar 1.
    pub position_tick: i64,
    /// Its notes, in the region's own time (empty for a region with no notes).
    pub notes: Vec<Note>,
}

/// A Logic Pro session, read for conversion.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionModel {
    /// The project's sample rate in Hz, when the bundle's metadata says.
    pub sample_rate: Option<u32>,
    /// Tempo map, meter map and markers.
    pub timeline: Timeline,
    /// The arrange list.
    pub tracks: Vec<Track>,
    /// Every audio region on a track, and what each take folder plays (those
    /// carry [`AudioRegion::take_folder`]).
    pub audio_regions: Vec<AudioRegion>,
    /// Every MIDI region.
    pub midi_regions: Vec<MidiRegion>,
    /// The take folders, each with its takes and comps (see [`TakeFolder::playlists`]).
    pub take_folders: Vec<TakeFolder>,
}

impl SessionModel {
    /// The model of already-read records.
    #[must_use]
    pub fn of(recs: &[Rec<'_>], sample_rate: Option<u32>) -> Self {
        let folders = take_folders(recs);
        // Placements inside a take folder are lanes (their track byte is a lane, their
        // position folder-relative), so they are not track-level regions.
        let inside: HashSet<u32> = folders.iter().map(|f| f.child_seq).collect();

        let mut audio = audio_regions(recs, &inside);
        audio.extend(folders.iter().flat_map(TakeFolder::playing_regions));

        // Every sequence placement is a region whose content is its child sequence; automation
        // holders and take folders are not MIDI regions.
        let notes_by_seq = midi_notes(recs);
        let kinds = Kinds::of(recs);
        let midi = placements(recs, MIDI_PLACE)
            .into_iter()
            .filter(|p| {
                !inside.contains(&p.seq)
                    && !p
                        .child
                        .is_some_and(|c| matches!(kinds.kind(c), Some(SequenceKind::TakeFolder | SequenceKind::Automation)))
            })
            .map(|p| {
                let seq = p.child.unwrap_or(p.region_index);
                let notes = notes_by_seq
                    .get(&seq)
                    .or_else(|| notes_by_seq.get(&p.region_index))
                    .cloned()
                    .unwrap_or_default();
                MidiRegion {
                    track: p.track,
                    position_tick: p.position_tick,
                    notes,
                }
            })
            .collect();

        Self {
            sample_rate,
            timeline: Timeline::of(recs),
            tracks: arrange_tracks(recs),
            audio_regions: audio,
            midi_regions: midi,
            take_folders: folders,
        }
    }

    /// The model of a `ProjectData` file.
    ///
    /// # Errors
    ///
    /// The file's records could not be read ([`records`]).
    pub fn from_project_data(project_data: &[u8], sample_rate: Option<u32>) -> LogicResult<Self> {
        Ok(Self::of(&records(project_data)?, sample_rate))
    }
}

/// Read a `.logicx` bundle (its latest alternative) as a [`SessionModel`].
///
/// # Errors
///
/// The bundle or its `ProjectData` could not be read.
pub fn read_model(path: impl AsRef<Path>) -> LogicResult<SessionModel> {
    let bundle = read_bundle(path.as_ref())?;
    let rate = (bundle.meta.sample_rate != 0).then_some(bundle.meta.sample_rate);
    SessionModel::from_project_data(&bundle.project_data, rate)
}
