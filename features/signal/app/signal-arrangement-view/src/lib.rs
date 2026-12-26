//! Signal's arrangement, the main area's other view: the song on, as the
//! shared arrangement draws it (`song-arrangement`: the reference's
//! waveform, the sections and markers), with a **Patches** lane under it,
//! one item per patch change the cue sheet has for the song.
//!
//! - [`patches`]: the lane's maths, pure: the song's parts as the cue
//!   sheet names them, the cue on each, and every edit (add, move, delete,
//!   another patch) as the cue sheet it makes.
//! - [`SignalArrangement`]: the view. A click places the song there and
//!   asks for the cue in force there to play; the edit row under the lanes
//!   changes the patch change at that place. Signal has no transport:
//!   Play, Pause and Loop do nothing.
//! - [`SongOnDisk`]: what the host reads of a song from its session.

pub mod patches;
pub mod timeline;
mod view;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use media::MediaPeaks;
use song_base::SongBase;
use timeline_lanes::bands::Marker;

pub use self::view::{COLOURS, SignalArrangement};
pub use song_arrangement::Ask;

/// A song as its session on disk has it: its base (sections, tempo, the
/// reference's clips), its markers, and the reference's peaks by source.
#[derive(Clone, Default)]
pub struct SongOnDisk {
    pub base: SongBase,
    pub markers: Vec<Marker>,
    pub peaks: HashMap<String, Arc<MediaPeaks>>,
}

/// A song as a prop: equal only to itself.
#[derive(Clone)]
pub struct SongRef(pub Rc<SongOnDisk>);

impl PartialEq for SongRef {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
