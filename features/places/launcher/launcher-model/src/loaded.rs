//! The loaded set and what Home is browsing, kept apart
//! (`docs/devices-and-modes.md`, section 3, "Loaded" and "Browsing").
//!
//! What a device has open to play ([`Loaded`]) changes only on a press that
//! says play or open: the set played ([`play`]), or a project opened.
//! Looking at another setlist's chart, another song's lyrics or a project's
//! page is browsing ([`browse`]): read from the files, the loaded set left
//! as it is. A song pressed into the app's own view is opened ([`open`]). With nothing loaded, the first set looked at is opened, as
//! opening a setlist puts you straight in.

use setlist::{EntryId, SetlistId};

/// What this device has open to play.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Loaded {
    /// Nothing: Home on its own.
    #[default]
    Nothing,
    /// A project of its own, no set over it.
    Project,
    /// A setlist, on its song `current`, `playing` or not.
    Set {
        setlist: SetlistId,
        current: Option<EntryId>,
        playing: bool,
    },
}

impl Loaded {
    /// The setlist loaded, when one is.
    #[must_use]
    pub fn setlist(&self) -> Option<&SetlistId> {
        match self {
            Loaded::Set { setlist, .. } => Some(setlist),
            Loaded::Nothing | Loaded::Project => None,
        }
    }
}

/// What looking at song `entry` of `setlist` does to the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browse {
    /// Nothing: the song is read from its file, the loaded set untouched.
    Read,
    /// Nothing: it's the song loaded, shown live.
    Live,
    /// The loaded set, stopped, goes to this song of it.
    GoTo(EntryId),
    /// Nothing was loaded: the set is opened on this song.
    Open(EntryId),
}

/// What looking at song `entry` of `setlist` does, with `loaded` loaded.
/// Never replaces a loaded set, a project, or the song playing.
#[must_use]
pub fn browse(loaded: &Loaded, setlist: &SetlistId, entry: EntryId) -> Browse {
    match loaded {
        Loaded::Nothing => Browse::Open(entry),
        Loaded::Project => Browse::Read,
        Loaded::Set { setlist: open, .. } if open != setlist => Browse::Read,
        Loaded::Set { current, .. } if *current == Some(entry) => Browse::Live,
        Loaded::Set { playing: true, .. } => Browse::Read,
        Loaded::Set { .. } => Browse::GoTo(entry),
    }
}

/// What a press that plays song `entry` of `setlist` does first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Play {
    /// It's loaded on that song already.
    Here,
    /// The loaded set goes to that song.
    GoTo(EntryId),
    /// The set is opened on that song, replacing what was loaded.
    Open(EntryId),
}

/// What a play press on song `entry` of `setlist` does first, with
/// `loaded` loaded: the one way a different set replaces the loaded one.
#[must_use]
pub fn play(loaded: &Loaded, setlist: &SetlistId, entry: EntryId) -> Play {
    match loaded {
        Loaded::Set {
            setlist: open, current, ..
        } if open == setlist => {
            if *current == Some(entry) {
                Play::Here
            } else {
                Play::GoTo(entry)
            }
        }
        Loaded::Set { .. } | Loaded::Nothing | Loaded::Project => Play::Open(entry),
    }
}

/// What pressing song `entry` of `setlist` into an app's own view (its
/// arrangement, its rig, its lights) does, with `loaded` loaded and the
/// transport running or not. The view shows what the engine has, so the
/// song is opened, in place of a project or another set. While anything
/// plays it's only looked at ([`browse`]): what's heard is never cut off.
#[must_use]
pub fn open(loaded: &Loaded, playing: bool, setlist: &SetlistId, entry: EntryId) -> Browse {
    if playing {
        return browse(loaded, setlist, entry);
    }
    match play(loaded, setlist, entry) {
        Play::Here => Browse::Live,
        Play::GoTo(entry) => Browse::GoTo(entry),
        Play::Open(entry) => Browse::Open(entry),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sunday() -> SetlistId {
        SetlistId("sunday".into())
    }

    fn friday() -> SetlistId {
        SetlistId("friday".into())
    }

    fn on(setlist: SetlistId, current: u64, playing: bool) -> Loaded {
        Loaded::Set {
            setlist,
            current: Some(EntryId(current)),
            playing,
        }
    }

    #[test]
    fn with_nothing_loaded_the_first_set_looked_at_opens() {
        assert_eq!(browse(&Loaded::Nothing, &sunday(), EntryId(2)), Browse::Open(EntryId(2)));
    }

    #[test]
    fn another_setlist_is_only_read() {
        for playing in [false, true] {
            assert_eq!(browse(&on(sunday(), 1, playing), &friday(), EntryId(1)), Browse::Read);
        }
    }

    #[test]
    fn a_project_open_is_never_replaced_by_looking() {
        assert_eq!(browse(&Loaded::Project, &sunday(), EntryId(1)), Browse::Read);
    }

    #[test]
    fn the_song_loaded_shows_live() {
        assert_eq!(browse(&on(sunday(), 3, true), &sunday(), EntryId(3)), Browse::Live);
    }

    #[test]
    fn another_song_of_the_loaded_set_is_gone_to_only_while_stopped() {
        assert_eq!(browse(&on(sunday(), 1, false), &sunday(), EntryId(4)), Browse::GoTo(EntryId(4)));
        assert_eq!(
            browse(&on(sunday(), 1, true), &sunday(), EntryId(4)),
            Browse::Read,
            "the song playing isn't moved"
        );
    }

    #[test]
    fn only_a_play_press_replaces_the_loaded_set() {
        assert_eq!(play(&on(sunday(), 1, true), &friday(), EntryId(7)), Play::Open(EntryId(7)));
        assert_eq!(play(&on(sunday(), 1, true), &sunday(), EntryId(1)), Play::Here);
        assert_eq!(play(&on(sunday(), 1, false), &sunday(), EntryId(2)), Play::GoTo(EntryId(2)));
        assert_eq!(play(&Loaded::Project, &sunday(), EntryId(2)), Play::Open(EntryId(2)));
        assert_eq!(play(&Loaded::Nothing, &sunday(), EntryId(2)), Play::Open(EntryId(2)));
    }

    #[test]
    fn the_setlist_loaded() {
        assert_eq!(on(sunday(), 1, false).setlist(), Some(&sunday()));
        assert_eq!(Loaded::Project.setlist(), None);
    }

    /// The one press with one meaning in every app: its own view has the
    /// song pressed, whatever stood open, stopped.
    #[test]
    fn a_song_pressed_into_the_app_s_view_is_opened_in_place_of_what_stood_there() {
        let two = EntryId(2);
        assert_eq!(open(&Loaded::Nothing, false, &sunday(), two), Browse::Open(two));
        assert_eq!(open(&Loaded::Project, false, &sunday(), two), Browse::Open(two));
        assert_eq!(open(&on(friday(), 1, false), false, &sunday(), two), Browse::Open(two));
        assert_eq!(open(&on(sunday(), 1, false), false, &sunday(), two), Browse::GoTo(two));
        assert_eq!(open(&on(sunday(), 2, false), false, &sunday(), two), Browse::Live);
    }

    #[test]
    fn what_plays_is_never_cut_off_by_a_song_pressed() {
        let two = EntryId(2);
        assert_eq!(open(&Loaded::Project, true, &sunday(), two), Browse::Read);
        assert_eq!(open(&on(friday(), 1, true), true, &sunday(), two), Browse::Read);
        assert_eq!(open(&on(sunday(), 1, true), true, &sunday(), two), Browse::Read);
        // Busking, only the clock runs: the set opens, waiting for Play.
        assert_eq!(open(&Loaded::Nothing, true, &sunday(), two), Browse::Open(two));
    }
}
