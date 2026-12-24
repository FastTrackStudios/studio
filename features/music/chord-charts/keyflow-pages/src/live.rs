//! The chart's shared document, and who else is on it. A chart open in
//! Keyflow is a copy of a Loro document (`project-document`): a chart
//! alone has one of its own, a song's chart is its song's, joined live
//! when Session (or another Keyflow) has it open. Every edit is the
//! document's action, so undo is the document's, each person's own, and
//! two people on one chart merge as they type.
//!
//! The app's assembly makes a [`Live`] for a chart opened (its copy, its
//! session host on a carrier, the pump between them); the window reads
//! it at the screen's pace: what changed, and who's here.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use session::chart_presence::{ChartPresence, ChartSelection};
use notation_view::gesture::Selected;
use session::SessionHost as _;

/// A chart's copy of its document and its part in the session.
#[derive(Clone)]
pub struct Live {
    /// The copy: every edit an action on it.
    pub project: project::ProjectRef,
    /// Who's here, and saying where we are.
    pub host: session::SessionHostRef,
    /// This person on this device.
    pub me: session::Author,
    /// Counts the copy's changes, ours and arrived: what the window
    /// compares at its pace to know it should read the chart again.
    pub changes: Arc<AtomicU64>,
    /// The session's clock, in milliseconds.
    pub clock: Arc<dyn Fn() -> f64 + Send + Sync>,
    /// Whether this copy writes the chart's file: the copy that hosts it.
    /// A song joined from Session is saved by Session.
    pub saves: bool,
    /// What it's joined to, as the status line says it (`Session`, a
    /// second window), or none: alone.
    pub joined: Option<String>,
    /// Whether this program had the document open already, so that it may be
    /// ahead of what was read from the chart's file.
    pub open_already: bool,
    /// What keeps it going (the pump, the carrier): dropped with the last
    /// clone, it stops.
    pub keep: Arc<dyn std::any::Any + Send + Sync>,
}

impl PartialEq for Live {
    fn eq(&self, other: &Live) -> bool {
        Arc::ptr_eq(&self.changes, &other.changes)
    }
}

impl Live {
    /// How many changes the copy has had.
    #[must_use]
    pub fn changed(&self) -> u64 {
        self.changes.load(Ordering::Acquire)
    }

    /// Where we are in the chart, said to everyone.
    pub fn say(&self, chart: ChartPresence) {
        let presence = session::Presence {
            chart,
            ..session::Presence::default()
        };
        let at_ms = (self.clock)();
        // Not here yet (the carrier's join still under way): said again on
        // the next change, and by the host's heartbeat.
        let _ = self.host.act(self.me, session::SessionAction::SetPresence { presence, at_ms });
    }

    /// Everyone else on the chart, in the order they came.
    #[must_use]
    pub fn others(&self) -> Vec<Other> {
        let session = self.host.session();
        session
            .devices()
            .iter()
            .filter(|device| device.author != self.me)
            .filter_map(|device| {
                let person = session.person(device.author.person)?;
                Some(Other {
                    author: device.author,
                    name: person.name.clone(),
                    hue: clear_of_selection(session.hue_of(person.id)),
                    chart: device.presence.chart,
                })
            })
            .collect()
    }

    /// Our own colour, as everyone else sees it.
    #[must_use]
    pub fn my_hue(&self) -> Option<u16> {
        let session = self.host.session();
        session.person(self.me.person).map(|person| clear_of_selection(session.hue_of(person.id)))
    }
}

/// The hue of our own selection's blue (rgb 0, 120, 215).
const SELECTION_HUE: i32 = 206;
/// How far from it a person's colour is kept.
const SELECTION_CLEARANCE: i32 = 40;

/// `hue` moved out of the band around our own selection's blue, to its
/// nearer edge: someone drawn in it would look like what we've selected
/// (Session's second person is 222°).
#[must_use]
pub fn clear_of_selection(hue: u16) -> u16 {
    let hue = i32::from(hue % 360);
    let off = hue - SELECTION_HUE;
    if off.abs() >= SELECTION_CLEARANCE {
        return hue as u16;
    }
    let moved = if off < 0 { SELECTION_HUE - SELECTION_CLEARANCE } else { SELECTION_HUE + SELECTION_CLEARANCE };
    moved as u16
}

/// Someone else on the chart.
#[derive(Debug, Clone, PartialEq)]
pub struct Other {
    pub author: session::Author,
    pub name: String,
    /// Their colour, 0 to 359.
    pub hue: u16,
    pub chart: ChartPresence,
}

impl Other {
    /// Up to two letters: their name's first and last words' first.
    #[must_use]
    pub fn initials(&self) -> String {
        let words: Vec<&str> = self.name.split_whitespace().collect();
        match words.as_slice() {
            [] => "?".to_owned(),
            [one] => one.chars().take(2).collect::<String>().to_uppercase(),
            [first, .., last] => [first, last]
                .iter()
                .filter_map(|word| word.chars().next())
                .collect::<String>()
                .to_uppercase(),
        }
    }

    /// Their colour, as CSS, at `alpha` (0 to 1).
    #[must_use]
    pub fn colour(&self, alpha: f32) -> String {
        format!("hsla({}, 80%, 62%, {alpha})", self.hue)
    }

    /// What they've selected, as the page selects.
    #[must_use]
    pub fn selected(&self) -> Selected {
        selected_of(self.chart.selected)
    }

    /// Their pointer, as the page places one: the bar and how far across
    /// and down it, 0 to 1.
    #[must_use]
    pub fn pointer(&self) -> Option<(u32, f64, f64)> {
        self.chart.pointer.map(|at| (at.bar, f64::from(at.across) / 1000.0, f64::from(at.down) / 1000.0))
    }
}

/// The page's selection, as presence says it.
#[must_use]
pub fn selection_of(selected: Selected) -> ChartSelection {
    match selected {
        Selected::Nothing => ChartSelection::Nothing,
        Selected::Bar(bar) => ChartSelection::Bar { bar },
        Selected::Beat { bar, beat } => ChartSelection::Beat { bar, beat },
        Selected::Bars { from, to } => ChartSelection::Bars { from, to },
        Selected::Section(section) => ChartSelection::Section { section },
    }
}

/// Presence's selection, as the page selects.
#[must_use]
pub fn selected_of(selection: ChartSelection) -> Selected {
    match selection {
        ChartSelection::Nothing => Selected::Nothing,
        ChartSelection::Bar { bar } => Selected::Bar(bar),
        ChartSelection::Beat { bar, beat } => Selected::Beat { bar, beat },
        ChartSelection::Bars { from, to } => Selected::Bars { from, to },
        ChartSelection::Section { section } => Selected::Section(section),
    }
}

/// What `mine` (typed over `base`) becomes over `theirs` (`base` with
/// someone else's edit that arrived meanwhile): my change made again on
/// their text, moved along by theirs when theirs comes first. Two changes
/// to the same stretch: mine, as typed.
#[must_use]
pub fn rebase(base: &str, mine: &str, theirs: &str) -> String {
    if theirs == base {
        return mine.to_owned();
    }
    if mine == base {
        return theirs.to_owned();
    }
    let (at, end, typed) = splice(base, mine);
    let (their_at, their_end, their_typed) = splice(base, theirs);
    // Theirs wholly before mine (or both typed at one place: mine after).
    let (at, end) = if at >= their_end {
        let moved = their_typed.len() as isize - (their_end - their_at) as isize;
        (at.saturating_add_signed(moved), end.saturating_add_signed(moved))
    } else if end <= their_at {
        (at, end)
    } else {
        return mine.to_owned();
    };
    let mut out = String::with_capacity(theirs.len() + typed.len());
    out.push_str(&theirs[..at]);
    out.push_str(typed);
    out.push_str(&theirs[end..]);
    out
}

/// The one change that takes `from` to `to`: where it starts, where what
/// it replaces ends (in `from`), and what it puts there. On character
/// boundaries.
pub(crate) fn splice<'a>(from: &str, to: &'a str) -> (usize, usize, &'a str) {
    let at = from
        .char_indices()
        .zip(to.chars())
        .find(|((_, a), b)| a != b)
        .map_or(from.len().min(to.len()), |((at, _), _)| at);
    // `to`'s end, but never back past `at` in either.
    let mut same = 0;
    for (a, b) in from[at..].chars().rev().zip(to[at..].chars().rev()) {
        if a != b {
            break;
        }
        same += a.len_utf8();
    }
    (at, from.len() - same, &to[at..to.len() - same])
}
