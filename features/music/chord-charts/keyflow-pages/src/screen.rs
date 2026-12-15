//! Where a person is in Keyflow, and each gesture as a pure step: a tab
//! pressed, a set or song opened, a step through the set, a show heard.

use crate::model::{Library, Open, Show, followed};

/// Keyflow's three places: Home (join, then the setlists), the setlists,
/// the chart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Home,
    Setlists,
    Chart,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Home, Tab::Setlists, Tab::Chart];

    /// Its name, as the tab bar writes it.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Tab::Home => "Home",
            Tab::Setlists => "Setlists",
            Tab::Chart => "Chart",
        }
    }

    /// Its glyph on a phone's tab bar.
    #[must_use]
    pub fn glyph(self) -> &'static str {
        match self {
            Tab::Home => "⌂",
            Tab::Setlists => "☰",
            Tab::Chart => "♪",
        }
    }
}

/// What is on screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Screen {
    pub tab: Tab,
    /// The set whose songs the setlists page lists.
    pub set: Option<usize>,
    /// The song the chart shows.
    pub open: Option<Open>,
    /// The chart follows the Session joined (a song picked by hand stops
    /// it until Follow is pressed again).
    pub following: bool,
}

impl Screen {
    /// A tab pressed.
    #[must_use]
    pub fn to(self, tab: Tab) -> Screen {
        Screen { tab, ..self }
    }

    /// A set's songs shown.
    #[must_use]
    pub fn set_shown(self, set: usize) -> Screen {
        Screen {
            tab: Tab::Setlists,
            set: Some(set),
            ..self
        }
    }

    /// A song opened by hand: its chart, no longer following.
    #[must_use]
    pub fn opened(self, open: Open) -> Screen {
        Screen {
            tab: Tab::Chart,
            set: Some(open.set),
            open: Some(open),
            following: false,
        }
    }

    /// The next (`ahead`) or previous song of the open set, by hand.
    #[must_use]
    pub fn stepped(self, library: &Library, ahead: bool) -> Screen {
        match self.open {
            Some(open) => self.opened(if ahead { open.next(library) } else { open.previous() }),
            None => self,
        }
    }

    /// Joined a Session: the chart follows it from now.
    #[must_use]
    pub fn joined(self) -> Screen {
        Screen {
            tab: Tab::Chart,
            following: true,
            ..self
        }
    }

    /// Follow pressed again: back on the song the show plays.
    #[must_use]
    pub fn follow(self, library: &Library, show: Option<&Show>) -> Screen {
        Screen { following: true, ..self }.heard(library, show)
    }

    /// A show heard: while following, the chart goes to its song.
    #[must_use]
    pub fn heard(self, library: &Library, show: Option<&Show>) -> Screen {
        let Some(open) = self.following.then(|| show.and_then(|show| followed(library, show))).flatten() else {
            return self;
        };
        Screen {
            set: Some(open.set),
            open: Some(open),
            ..self
        }
    }
}
