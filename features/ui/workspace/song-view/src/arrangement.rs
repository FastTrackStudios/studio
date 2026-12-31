//! The arrangement as it was left.

use serde::{Deserialize, Serialize};
use timeline::{MAX_ROWS, MAX_ZOOM, MIN_ROWS, MIN_ZOOM, Range, Timeline};
use track::TrackId;

/// Where a hand left the view across the song.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Across {
    /// Pixels a second.
    pub zoom: f64,
    /// The time at the left edge, seconds.
    pub scroll: f64,
}

/// What of a [`Timeline`] is put back when its song is opened again. The
/// items, marks and razor areas selected aren't: a Delete after opening
/// would take what nobody sees selected.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Arrangement {
    /// None when no hand moved it: the whole song is fitted again, however
    /// wide the window is then.
    #[serde(default)]
    pub across: Option<Across>,
    /// How far the tracks are scrolled down, pixels.
    pub top: f64,
    /// The rows' zoom.
    pub rows: f64,
    /// The folders shut.
    folded: Vec<TrackId>,
    /// The folders that open shut, those seen here so far: one that isn't
    /// `folded` was opened by hand. One not seen yet opens shut.
    met: Vec<TrackId>,
    heights: Vec<(TrackId, u32)>,
    /// The tracks whose lanes (their takes) are shown.
    lanes: Vec<TrackId>,
    /// The tracks with a lane for each kind of item, or told not to.
    #[serde(default)]
    kinds: Vec<(TrackId, bool)>,
    automation: bool,
    #[serde(default)]
    master: Option<bool>,
    /// The tracks selected.
    tracks: Vec<TrackId>,
    edit_cursor: f64,
    #[serde(default)]
    time_selection: Option<Range>,
    #[serde(default)]
    loop_range: Option<Range>,
}

impl Arrangement {
    /// `timeline` as it is, moved across by a hand or not, the folders that
    /// open shut and were seen `met`.
    #[must_use]
    pub fn of(timeline: &Timeline, by_hand: bool, met: impl IntoIterator<Item = TrackId>) -> Arrangement {
        let (view, presence) = (&timeline.view, &timeline.presence);
        let mut met: Vec<TrackId> = met.into_iter().collect();
        met.sort_unstable();
        Arrangement {
            across: by_hand.then_some(Across {
                zoom: view.zoom,
                scroll: view.scroll,
            }),
            top: view.top,
            rows: view.rows,
            folded: view.folded.clone(),
            met,
            heights: view.heights.clone(),
            lanes: view.lanes_shown.clone(),
            kinds: view.kinds_split.clone(),
            automation: view.automation,
            master: view.master,
            tracks: presence.tracks.clone(),
            edit_cursor: presence.edit_cursor,
            time_selection: presence.time_selection,
            loop_range: presence.loop_range,
        }
    }

    /// Whether `timeline` still looks as this says: asked every frame, so
    /// nothing is made to answer it.
    #[must_use]
    pub fn is_of(&self, timeline: &Timeline, by_hand: bool, met: usize) -> bool {
        let (view, presence) = (&timeline.view, &timeline.presence);
        let across = match self.across {
            Some(across) => by_hand && across.zoom == view.zoom && across.scroll == view.scroll,
            None => !by_hand,
        };
        across
            && self.top == view.top
            && self.rows == view.rows
            && self.met.len() == met
            && self.folded == view.folded
            && self.heights == view.heights
            && self.lanes == view.lanes_shown
            && self.kinds == view.kinds_split
            && self.automation == view.automation
            && self.master == view.master
            && self.tracks == presence.tracks
            && self.edit_cursor == presence.edit_cursor
            && self.time_selection == presence.time_selection
            && self.loop_range == presence.loop_range
    }

    /// `timeline`, just opened (its folders that open shut are), as this
    /// was. What it names that the song no longer has is the caller's to
    /// drop ([`Timeline::prune`]).
    pub fn put_on(&self, timeline: &mut Timeline) {
        let (view, presence) = (&mut timeline.view, &mut timeline.presence);
        if let Some(across) = self.across {
            (view.zoom, view.scroll) = (across.zoom, across.scroll);
        }
        (view.top, view.rows) = (self.top, self.rows);
        // A folder that came since (another computer's) stays as it opens.
        view.folded.retain(|track| !self.met.contains(track));
        for track in &self.folded {
            if !view.folded.contains(track) {
                view.folded.push(*track);
            }
        }
        view.heights.clone_from(&self.heights);
        view.lanes_shown.clone_from(&self.lanes);
        view.kinds_split.clone_from(&self.kinds);
        (view.automation, view.master) = (self.automation, self.master);
        presence.tracks.clone_from(&self.tracks);
        presence.edit_cursor = self.edit_cursor;
        presence.time_selection = self.time_selection;
        presence.loop_range = self.loop_range;
    }

    /// Whether a window could show it: every number in its range.
    pub(crate) fn can_be_shown(&self) -> bool {
        let across = self.across.is_none_or(|across| {
            // Zooming out near the start can put the left edge before zero.
            (MIN_ZOOM..=MAX_ZOOM).contains(&across.zoom) && across.scroll.is_finite()
        });
        let stretch =
            |range: Option<Range>| range.is_none_or(|range| range.start.is_finite() && range.end.is_finite() && range.start < range.end);
        across
            && (MIN_ROWS..=MAX_ROWS).contains(&self.rows)
            && self.top.is_finite()
            && self.top >= 0.0
            && self.edit_cursor.is_finite()
            && stretch(self.time_selection)
            && stretch(self.loop_range)
    }
}
