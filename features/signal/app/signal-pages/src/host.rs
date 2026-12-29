//! What Signal's pages need from the machine: the set and its songs' rigs,
//! the rig (loaded, unloaded, played here or on the device), and the links
//! the mode keeps. The pages know it only through [`SignalHost`]; an
//! assembly implements it per platform (`apps/signal/desktop-assembly`).

use std::rc::Rc;

use launcher_model::editing::Shelf;
use launcher_model::{Launcher, RunningOrder};
use setlist::{EntryId, SetlistAction, SetlistId};
use signal_arrangement_view::SongOnDisk;
use signal_live_view::Live;

use crate::mode::{Link, Mode};
use crate::new_rig::NewRig;
use crate::open_rigs::{OpenRigs, TabId};

/// The rig, as the mode bar says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RigNow {
    /// None loaded (the profile shown unplugged); why the last Load
    /// failed, if it did.
    None { failed: Option<String> },
    /// Asked for on the device, not heard yet.
    Asked,
    /// `profile` loading here (its captures read, its device opened): old
    /// Signal's opening screen is over the window till it plays or fails.
    Loading { profile: String },
    /// Playing `profile` on `device` (this machine's interface, or the
    /// Signal device's).
    Playing { profile: String, device: String },
}

impl RigNow {
    /// Its kind in a word: none, asked, loading, playing.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            RigNow::None { .. } => "none",
            RigNow::Asked => "asked",
            RigNow::Loading { .. } => "loading",
            RigNow::Playing { .. } => "playing",
        }
    }

    /// Whether a rig is loading here.
    #[must_use]
    pub fn loading(&self) -> bool {
        matches!(self, RigNow::Loading { .. })
    }

    /// The loading screen's round once `began` started a load (the rig
    /// now `self`): one more, a fresh screen drawn on from the start, when
    /// the window opened on a rig loading or a rig was chosen in the rig
    /// chooser; the same otherwise. Load pressed, or a song's own rig
    /// followed mid-set, puts no screen over the window (the mode bar says
    /// it loads). The screen up lifts by itself once the rig is in.
    #[must_use]
    pub fn loading_round(&self, began: Began, round: u32) -> u32 {
        match began {
            Began::Opening | Began::Chosen if self.loading() => round + 1,
            _ => round,
        }
    }
}

/// What started a load, as the loading screen sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Began {
    /// The window opened (on the remembered rig).
    Opening,
    /// A rig chosen in the rig chooser.
    Chosen,
    /// Load pressed, or a song's rig followed.
    Other,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loading(profile: &str) -> RigNow {
        RigNow::Loading {
            profile: profile.to_owned(),
        }
    }

    fn playing(profile: &str) -> RigNow {
        RigNow::Playing {
            profile: profile.to_owned(),
            device: "Card".to_owned(),
        }
    }

    #[test]
    fn opening_on_a_rig_or_choosing_one_puts_up_a_fresh_loading_screen() {
        assert_eq!(
            loading("Worship Guitar").loading_round(Began::Opening, 0),
            1,
            "the remembered rig at a start"
        );
        assert_eq!(loading("Rock").loading_round(Began::Chosen, 1), 2, "a rig chosen in the chooser");
    }

    #[test]
    fn no_screen_without_a_load_or_for_a_load_mid_set() {
        let none = RigNow::None { failed: None };
        assert_eq!(
            none.loading_round(Began::Opening, 0),
            0,
            "a first start with no rig: the chooser, no screen"
        );
        assert_eq!(
            loading("Rock").loading_round(Began::Other, 2),
            2,
            "Load pressed or a song's rig: the mode bar says it"
        );
        assert_eq!(
            playing("Rock").loading_round(Began::Chosen, 2),
            2,
            "a rig made at once: nothing to wait for"
        );
        let failed = RigNow::None {
            failed: Some("no card".into()),
        };
        assert_eq!(failed.loading_round(Began::Chosen, 2), 2);
        assert!(!playing("Rock").loading() && !RigNow::Asked.loading() && loading("Rock").loading());
        assert_eq!(loading("Rock").kind(), "loading");
    }
}

/// What the links brought since the last tick.
#[derive(Debug, Clone, PartialEq)]
pub struct Tick {
    /// What Play and Stop act on, and whether it plays: the show followed, or
    /// the song played here; `None`, nothing to play.
    pub transport: Option<bool>,
    /// The rig changed (loaded, unloaded, or another rig): the pages are
    /// made again.
    pub rig_changed: bool,
    /// The set the followed show plays, when it's to be opened here.
    pub set: Option<SetlistId>,
    /// How the mode's link stands.
    pub link: Link,
    /// The song Session plays (its set's entry) and whether it plays,
    /// when following.
    pub following: Option<(EntryId, bool)>,
    /// What's followed, as a person reads it ("Studio @ voyager:47711"),
    /// when following.
    pub source: Option<String>,
    /// Seconds into the followed song now (the chart's cursor), once heard.
    pub seconds: Option<f64>,
    /// The section on and its patch, in words, when the set is stepped
    /// through from the foot.
    pub cue: Option<String>,
    /// Where the set is stepped to: the song (its entry) and its section
    /// (an index into [`SignalHost::sections`]), when the host has cues.
    pub place: Option<(EntryId, usize)>,
    /// The song's tempo there, quarter notes a minute (the followed show's,
    /// or the song's own map at the section on): what the rig's synced
    /// delays play at and its panels follow. None: no song placed yet.
    pub tempo: Option<f64>,
}

/// A press on the progress bar's transport: asked of the show followed, or
/// of the song played here.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Transport {
    /// From where the bar stands, seconds into the song (a show followed
    /// plays from where it is itself).
    Play {
        from: f64,
    },
    Stop,
    /// To this many seconds into the song playing.
    Seek(f64),
}

/// Automated patch changes, as the top bar shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoNow {
    /// Programmed changes fire (else the owner drives every patch).
    pub on: bool,
    /// The patch played by hand that holds until the next change point.
    pub manual: Option<String>,
    /// Back on, waiting for the next change point.
    pub waiting: bool,
}

/// One of a song's sections, as the cue sheet has it: its name and the
/// patch it plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongSection {
    pub name: String,
    pub patch: String,
}

/// A rig as Home lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RigCard {
    pub name: String,
    /// Its stacks, and how many patches each has.
    pub stacks: Vec<(String, usize)>,
    /// When it was last opened, seconds since 1970.
    pub opened: Option<u64>,
}

/// The setlists as they are, once what was asked of them is done.
#[derive(Debug, Clone, PartialEq)]
pub struct SetsKept {
    pub shelf: Shelf,
    /// The set to show: one just made.
    pub then: Option<SetlistId>,
    /// Why a change wasn't kept.
    pub refused: Option<String>,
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
    /// Whether the setlists can be changed here ([`keep_sets`](Self::keep_sets)).
    fn edits_sets(&self) -> bool {
        false
    }
    /// `actions` done on the setlists and kept in their files, soon; then
    /// `then` is shown.
    fn keep_sets(&self, _actions: Vec<SetlistAction>, _then: Option<SetlistId>) {}
    /// The setlists read again, once nothing asked of them is still to come.
    fn sets_kept(&self) -> Option<SetsKept> {
        None
    }
    /// What the pages show now: the rig playing, or the profile unplugged.
    fn live(&self) -> Rc<Live>;
    /// The rig, as it stands.
    fn rig(&self) -> RigNow;
    /// Load (true) or Unload pressed: the user's choice, the only way a
    /// rig starts.
    fn load(&self, load: bool);
    /// Whether the audio interface is chosen here
    /// ([`play_through`](Self::play_through)).
    fn chooses_interface(&self) -> bool {
        false
    }
    /// The interfaces plugged in, each with whether it's the one the rigs
    /// play through. Looked for as it's asked.
    fn interfaces(&self) -> Vec<(String, bool)> {
        Vec::new()
    }
    /// The rigs play through `interface` (one of
    /// [`interfaces`](Self::interfaces)) from now on, and at the next start.
    ///
    /// # Errors
    ///
    /// It isn't chosen here, or the choice couldn't be kept (why, in words).
    fn play_through(&self, interface: &str) -> Result<(), String> {
        let _ = interface;
        Err("not here".to_owned())
    }
    /// The links polled.
    fn tick(&self) -> Tick;
    /// Whether the window opens straight into the rig (a rig is loaded or
    /// remembered), rather than on the rig chooser.
    fn opens_into_rig(&self) -> bool {
        false
    }
    /// The rigs (profiles) there are to choose from.
    fn rigs(&self) -> Vec<String> {
        Vec::new()
    }
    /// The rigs as Home lists them, those opened last first.
    fn library(&self) -> Vec<RigCard> {
        self.rigs()
            .into_iter()
            .map(|name| RigCard {
                name,
                stacks: Vec::new(),
                opened: None,
            })
            .collect()
    }
    /// A copy of rig `name` in the library: its name.
    ///
    /// # Errors
    ///
    /// It couldn't be read or written (why, in words).
    fn duplicate_rig(&self, name: &str) -> Result<String, String> {
        let _ = name;
        Err("not here".to_owned())
    }
    /// Rig `name` called `to` from now on, everywhere it's named.
    ///
    /// # Errors
    ///
    /// The name is taken or is none, or it couldn't be written.
    fn rename_rig(&self, name: &str, to: &str) -> Result<(), String> {
        let _ = (name, to);
        Err("not here".to_owned())
    }
    /// Rig `name` to the trash, its tab closed: what
    /// [`undelete_rig`](Self::undelete_rig) takes.
    ///
    /// # Errors
    ///
    /// It couldn't be moved.
    fn delete_rig(&self, name: &str) -> Result<String, String> {
        let _ = name;
        Err("not here".to_owned())
    }
    /// The rig `deleted` ([`delete_rig`](Self::delete_rig)'s) back where it
    /// was.
    ///
    /// # Errors
    ///
    /// There's another of its name now, or it couldn't be moved.
    fn undelete_rig(&self, deleted: &str) -> Result<(), String> {
        let _ = deleted;
        Err("not here".to_owned())
    }
    /// The rig `name` chosen: loaded (in place of the one playing) and
    /// remembered for the next start.
    fn load_rig(&self, name: &str) {
        let _ = name;
    }
    /// Whether rigs open here, each in a tab, from Home. False: it has the
    /// one rig (a device's, over its link).
    fn opens_rigs(&self) -> bool {
        false
    }
    /// The rigs open, in their tabs, and the one the player is on.
    fn open_rigs(&self) -> OpenRigs {
        OpenRigs::default()
    }
    /// The player to tab `id`: its rig is the one heard, from now.
    fn show_rig(&self, id: TabId) {
        let _ = id;
    }
    /// Tab `id` closed: its rig rings out, its changes are kept.
    fn close_rig(&self, id: TabId) {
        let _ = id;
    }
    /// Tab `id` heard whatever tab is on (`pinned`), or not.
    fn pin_rig(&self, id: TabId, pinned: bool) {
        let _ = (id, pinned);
    }
    /// Panic was pressed on the rig on screen: the rigs heard beside it are
    /// cut off too, and the tempo is set on their delays again.
    fn panic_others(&self) {}
    /// Tab `id`'s changes saved in the library.
    ///
    /// # Errors
    ///
    /// They couldn't be written (why, in words).
    fn save_rig(&self, id: TabId) -> Result<(), String> {
        let _ = id;
        Err("not here".to_owned())
    }
    /// A new rig written in the library (not opened).
    ///
    /// # Errors
    ///
    /// There's one of that name, or it couldn't be written (why, in words).
    fn new_rig(&self, new: &NewRig) -> Result<(), String> {
        let _ = new;
        Err("not here".to_owned())
    }
    /// Song `entry` of the set open chosen on the screen: its first
    /// section's patch played, where the host has cues.
    fn choose(&self, entry: EntryId) {
        let _ = entry;
    }
    /// Song `entry`'s session, as its file has it (its sections, tempo and
    /// length for the song strip); none where there's no session to read.
    fn song_project(&self, entry: EntryId) -> Option<project::ProjectState> {
        let _ = entry;
        None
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
    /// What can be followed, as a person reads each ("Studio @
    /// voyager:47711"), Signal's own last
    /// ([`signal_live_view::status::OWN`]).
    fn sources(&self) -> Vec<String> {
        vec![signal_live_view::status::OWN.to_owned()]
    }
    /// Follow `source` (one of [`sources`](Self::sources)), or nothing:
    /// Signal's own playback.
    fn follow(&self, source: Option<String>) {
        let _ = source;
    }
    /// Song `entry`'s sections changed (a patch, a name, one added,
    /// deleted or moved), kept in the cue sheet. The one way the sheet is
    /// edited.
    ///
    /// # Errors
    ///
    /// The host keeps no cue sheet ("not here"), or refuses the edit (why,
    /// in words).
    fn edit_cues(&self, entry: EntryId, edit: signal_cues::CueEdit) -> Result<(), String> {
        let _ = (entry, edit);
        Err("not here".to_owned())
    }
    /// Program mode: patch `patch` (its id or name) recorded for the
    /// section the followed show is in (that section's cue, or a new one
    /// after the cue it was in), and played now.
    ///
    /// # Errors
    ///
    /// Not following, the show in no section, or the edit refused (why, in
    /// words).
    fn program(&self, patch: &str) -> Result<(), String> {
        let _ = patch;
        Err("not here".to_owned())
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
    /// Automated patch changes, where the host has them.
    fn auto_patches(&self) -> Option<AutoNow> {
        None
    }
    /// Automated patch changes on or off (the top bar's switch). Back on,
    /// nothing plays until the next change point unless `now`: the current
    /// section's patch at once.
    fn set_auto_patches(&self, on: bool, now: bool) {
        let _ = (on, now);
    }
    /// Where set entry `entry` starts its song, on the song's own timeline
    /// (seconds): its part of a show, else the follow table's start for
    /// it, else its session's SONGSTART, else 0
    /// (`signal_arrangement_view::timeline::entry_start`).
    fn entry_start(&self, entry: EntryId) -> f64 {
        let _ = entry;
        0.0
    }
    /// `ask` sent to the show followed (play, stop, a seek): whether it
    /// went. Nothing followed, nothing to ask: false.
    fn transport(&self, ask: Transport) -> bool {
        let _ = ask;
        false
    }
    /// Song `entry`'s title and its overrides of the profile's sounds (none:
    /// it's not in the set open, or the host keeps none).
    fn song_overrides(&self, entry: EntryId) -> Option<(String, signal_cues::SongOverrides)> {
        let _ = entry;
        None
    }
    /// Song `entry`'s overrides edited, kept with the song (the cue sheet),
    /// and heard while it's the song on.
    ///
    /// # Errors
    ///
    /// The song isn't in the set open, the edit's refused, or the sheet
    /// couldn't be written.
    fn edit_overrides(&self, entry: EntryId, edit: signal_cues::OverrideEdit) -> Result<(), String> {
        let _ = (entry, edit);
        Err("song overrides aren't kept here".to_owned())
    }
    /// The rig screen's layout choices as last kept (`ViewPrefs` JSON),
    /// empty when none were.
    fn view_prefs(&self) -> String {
        String::new()
    }
    /// The player's own keys (`keys.json` in Signal's home, a key-bindings
    /// profile), empty when there are none.
    fn own_keys(&self) -> String {
        String::new()
    }
    /// Keep the rig screen's layout choices for the next start.
    fn set_view_prefs(&self, json: &str) {
        let _ = json;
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
