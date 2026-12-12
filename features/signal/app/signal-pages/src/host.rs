//! What Signal's pages need from the machine: the set and its songs' rigs,
//! the rig (loaded, unloaded, played here or on the device), and the links
//! the mode keeps. The pages know it only through [`SignalHost`]; an
//! assembly implements it per platform (`apps/signal-assembly`).

use std::rc::Rc;

use launcher_model::{Launcher, RunningOrder};
use setlist::{EntryId, SetlistId};
use signal_arrangement_view::SongOnDisk;
use signal_live_view::Live;

use crate::mode::{Link, Mode};

/// The rig, as the mode bar says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RigNow {
    /// None loaded (the profile shown unplugged); why the last Load
    /// failed, if it did.
    None { failed: Option<String> },
    /// Asked for on the device, not heard yet.
    Asked,
    /// Playing `profile` on `device` (this machine's interface, or the
    /// Signal device's).
    Playing { profile: String, device: String },
}

impl RigNow {
    /// Its kind in a word: none, asked, playing.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            RigNow::None { .. } => "none",
            RigNow::Asked => "asked",
            RigNow::Playing { .. } => "playing",
        }
    }
}

/// What the links brought since the last tick.
#[derive(Debug, Clone, PartialEq)]
pub struct Tick {
    /// The rig changed (loaded, unloaded, or another rig): the pages are
    /// made again.
    pub rig_changed: bool,
    /// How the mode's link stands.
    pub link: Link,
    /// The song Session plays (its set's entry) and whether it plays,
    /// when following.
    pub following: Option<(EntryId, bool)>,
    /// The section on and its patch, in words, when the set is stepped
    /// through from the foot.
    pub cue: Option<String>,
    /// Where the set is stepped to: the song (its entry) and its section
    /// (an index into [`SignalHost::sections`]), when the host has cues.
    pub place: Option<(EntryId, usize)>,
}

/// One of a song's sections, as the cue sheet has it: its name and the
/// patch it plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongSection {
    pub name: String,
    pub patch: String,
}

/// The machine under Signal's pages. Used on the screen's thread only.
pub trait SignalHost {
    /// The mode it runs in.
    fn mode(&self) -> Mode;
    /// What Home lists: the setlists.
    fn launcher(&self) -> Launcher;
    /// The set it opens on, when there is one.
    fn opens_on(&self) -> Option<SetlistId>;
    /// `set`'s running order, each song's rig read with it.
    fn order(&self, set: &SetlistId) -> Option<RunningOrder>;
    /// What the pages show now: the rig playing, or the profile unplugged.
    fn live(&self) -> Rc<Live>;
    /// The rig, as it stands.
    fn rig(&self) -> RigNow;
    /// Load (true) or Unload pressed: the user's choice, the only way a
    /// rig starts.
    fn load(&self, load: bool);
    /// The links polled.
    fn tick(&self) -> Tick;
    /// Song `entry` of the set open chosen on the screen: its first
    /// section's patch played, where the host has cues.
    fn choose(&self, entry: EntryId) {
        let _ = entry;
    }
    /// Song `entry`'s sections, in order (none where the host has no cues).
    fn sections(&self, entry: EntryId) -> Vec<SongSection> {
        let _ = entry;
        Vec::new()
    }
    /// Section `section` of song `entry` chosen on the screen: its patch
    /// played, the way a step of the pedal plays it.
    fn go_to(&self, entry: EntryId, section: usize) {
        let _ = section;
        self.choose(entry);
    }
    /// One section on (`forward`) or back, as the pedal's step switch does.
    fn step(&self, forward: bool) {
        let _ = forward;
    }
    /// Song `entry` as its session on disk has it (sections, markers, the
    /// reference's waveform), for the Arrangement view; none where the host
    /// reads no sessions or the song has none.
    fn song(&self, entry: EntryId) -> Option<SongOnDisk> {
        let _ = entry;
        None
    }
    /// The patches the profile has, by name: what a patch change can play.
    fn patches(&self) -> Vec<String> {
        Vec::new()
    }
    /// Song `entry`'s sections replaced by `sections` (the Arrangement
    /// view's edits), kept in the cue sheet.
    ///
    /// # Errors
    ///
    /// The host keeps no cue sheet, or it couldn't be written.
    fn set_sections(&self, entry: EntryId, sections: Vec<SongSection>) -> Result<(), String> {
        let _ = (entry, sections);
        Err("this Signal keeps no cue sheet".to_owned())
    }
}

/// A host, as a prop.
#[derive(Clone)]
pub struct HostRef(pub Rc<dyn SignalHost>);

impl PartialEq for HostRef {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
