//! What each phone tab's page is: the one table every app with the phone
//! layout (desktop Studio's Home, Studio for iPhone, the web app) routes
//! its pages by. [`LauncherPage`](../launcher_view) draws Overview, Teams
//! and Notes itself; every other page is the app's, and [`PhonePage::of`]
//! says which. An app matches on it exhaustively, so a tab added here is a
//! compile error in each app until that app draws it: the pages can't drift
//! apart between the desktop and the phone again.

use crate::navigation::Tab;

/// Which of Signal's pages a Signal tab shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RigPage {
    /// The profile loaded, its stacks and patches (Perform's sidebar), with
    /// Load and Unload.
    Profile,
    Switches,
    /// The macros, the switches cut down under them.
    Macros,
    /// Patches, profiles and captures to pick from.
    Browser,
}

/// Which of the session's views a Session tab shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionPage {
    /// The song's arrangement.
    Arrangement,
    Mixer,
    /// The selected track's effect chain (the first track's when none is).
    Fx,
    /// The MIDI item open, edited.
    Editor,
}

/// The page a tab shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhonePage {
    /// Drawn by the Launcher itself (Overview, Teams, Notes, a session's
    /// Album and Review): the app draws nothing.
    Launcher,
    /// The song's chart, under the song's head and progress bar.
    Chart,
    /// The song's lyrics, the same.
    Lyrics,
    /// A Session tab: the song's session, in the engine.
    Session(SessionPage),
    /// A Signal tab: the rig.
    Rig(RigPage),
    /// An Ignition tab: the stage and that tab's controls.
    Lights(Tab),
    /// Not a page (More opens a sheet).
    None,
}

impl PhonePage {
    /// The page `tab` shows; none (no tab): the Launcher's own.
    #[must_use]
    pub fn of(tab: Option<Tab>) -> PhonePage {
        let Some(tab) = tab else { return PhonePage::Launcher };
        match tab {
            Tab::Overview | Tab::Teams | Tab::Notes | Tab::Album | Tab::Review => PhonePage::Launcher,
            Tab::Chart => PhonePage::Chart,
            Tab::Lyrics => PhonePage::Lyrics,
            Tab::Session => PhonePage::Session(SessionPage::Arrangement),
            Tab::Mixer => PhonePage::Session(SessionPage::Mixer),
            Tab::SessionFx => PhonePage::Session(SessionPage::Fx),
            Tab::Editor => PhonePage::Session(SessionPage::Editor),
            Tab::Signal => PhonePage::Rig(RigPage::Profile),
            Tab::Switches => PhonePage::Rig(RigPage::Switches),
            Tab::Macros => PhonePage::Rig(RigPage::Macros),
            Tab::Browser => PhonePage::Rig(RigPage::Browser),
            Tab::Ignition | Tab::LightMacros | Tab::Looks | Tab::LightFx | Tab::LightColours | Tab::Rig | Tab::Cues => {
                PhonePage::Lights(tab)
            }
            Tab::More => PhonePage::None,
        }
    }

    /// Whether it needs the song's session open in an engine.
    #[must_use]
    pub fn needs_session(self) -> bool {
        matches!(self, PhonePage::Session(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::navigation::{Opened, TabSet};
    use setlist::SetlistId;

    #[test]
    fn every_tab_of_every_set_but_ignitions_has_a_page_the_app_draws_or_the_launchers() {
        for set in [TabSet::Overview, TabSet::Session, TabSet::Signal] {
            for tab in set.tabs(false) {
                let page = PhonePage::of(Some(*tab));
                assert_ne!(page, PhonePage::None, "{tab:?}");
                assert!(!matches!(page, PhonePage::Lights(_)), "{tab:?}");
            }
        }
        for tab in TabSet::Ignition.tabs(false) {
            assert!(matches!(PhonePage::of(Some(*tab)), PhonePage::Lights(_)), "{tab:?}");
        }
        for tab in Opened::Setlist(SetlistId(String::new())).tabs() {
            let _ = PhonePage::of(Some(*tab));
        }
    }

    #[test]
    fn the_session_set_is_the_engine_s_and_the_signal_set_the_rig_s() {
        assert_eq!(PhonePage::of(Some(Tab::Session)), PhonePage::Session(SessionPage::Arrangement));
        assert_eq!(PhonePage::of(Some(Tab::SessionFx)), PhonePage::Session(SessionPage::Fx));
        assert_eq!(PhonePage::of(Some(Tab::Browser)), PhonePage::Rig(RigPage::Browser));
        assert!(PhonePage::of(Some(Tab::Mixer)).needs_session());
        assert!(!PhonePage::of(Some(Tab::Chart)).needs_session());
    }
}
