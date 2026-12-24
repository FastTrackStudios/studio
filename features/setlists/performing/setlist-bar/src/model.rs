//! What the setlist bar shows, worked out from plain values: the setlist
//! as the store resolved it, the performance (which song is loaded), each
//! song's outline (its span and sections), the playhead, and where each
//! song was left. And what a press does: the setlist contract's own
//! actions (`perform.go_to_song`, `perform.next_song`,
//! `perform.previous_song`), so a press, a key and a script do one thing.
//!
//! Old Studio's rules (`kit/panels/src/shell.rs` `SongTabs`,
//! `engine-runtime/src/client/setlist.rs` `progress_of`, `progress.rs`
//! `Song::of` at `6985ad98f`): a tab a song in the set's order, the current
//! one raised; how far through each song the set is (the playhead in the
//! current, where it was left in the others); a set longer than the room
//! shows the tabs around the current song; a hairline between two tabs
//! neither of which is raised.

use std::collections::BTreeMap;

use marker::{MarkId, Marker, Marks, Region};
use project::ProjectState;
use setlist::{Availability, EntryId, PerformAction, Performance, Piece, Resolved};
use song::Library;

/// The ruler lane a song's own region is on (`chart_apply::SONG_LANE`).
pub const SONG_LANE: u32 = 0;
/// The ruler lane its sections are on (`chart_apply::SECTIONS_LANE`).
pub const SECTIONS_LANE: u32 = 1;

/// A section's colour when its region has none: old Studio's `#4b5563`.
pub const NO_COLOUR: u32 = 0x4b_5563;

/// One section of a song, in seconds of its session.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub name: String,
    pub start: f64,
    pub end: f64,
    /// `0xRRGGBB`.
    pub colour: u32,
}

/// A song's span and its sections, from its session's regions.
#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    pub start: f64,
    pub end: f64,
    pub sections: Vec<Span>,
}

impl Outline {
    /// The stretch from `start` to `end` of it: a part of a show, its
    /// sections those that start inside it.
    pub fn within(&self, start: f64, end: f64) -> Outline {
        Outline {
            start,
            end,
            sections: self
                .sections
                .iter()
                .filter(|span| span.start >= start - 1e-6 && span.start < end - 1e-6)
                .map(|span| Span {
                    end: span.end.min(end),
                    ..span.clone()
                })
                .collect(),
        }
    }

    /// How far through it `at` is, 0 to 1.
    pub fn progress(&self, at: f64) -> f64 {
        ((at - self.start) / (self.end - self.start).max(f64::EPSILON)).clamp(0.0, 1.0)
    }

    /// The section `at` is in, if any (the last that starts by then).
    pub fn current(&self, at: f64) -> Option<usize> {
        self.sections.iter().rposition(|span| span.start <= at + 1e-6)
    }
}

/// A song's outline from its session: its region on the song lane (else
/// from the first region's start to the last one's end), and its sections
/// (the regions on the sections lane; a session with none there, its
/// regions on no lane, as a REAPER project's are), by start. None when the
/// session has no regions.
pub fn outline(project: &ProjectState) -> Option<Outline> {
    let regions = project.marks.regions();
    let song = regions.iter().find(|r| r.lane == Some(SONG_LANE) && !r.name.is_empty());
    let on_lane: Vec<&Region> = regions.iter().filter(|r| r.lane == Some(SECTIONS_LANE)).collect();
    let mut sections: Vec<&Region> = if on_lane.is_empty() {
        regions.iter().filter(|r| r.lane.is_none()).collect()
    } else {
        on_lane
    };
    sections.sort_by(|a, b| a.start.total_cmp(&b.start));
    let (start, end) = match song {
        Some(song) => (song.start, song.end),
        None => {
            let start = regions.iter().map(|r| r.start).reduce(f64::min)?;
            let end = regions.iter().map(|r| r.end).reduce(f64::max)?;
            (start, end)
        }
    };
    (end > start).then(|| Outline {
        start,
        end,
        sections: sections
            .into_iter()
            .map(|r| Span {
                name: r.name.clone(),
                start: r.start,
                end: r.end,
                colour: r.color.unwrap_or(NO_COLOUR),
            })
            .collect(),
    })
}

/// A setlist of the library, as the switcher lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub id: setlist::SetlistId,
    pub name: String,
    /// Open here: its songs a switch away, its song and places remembered.
    pub open: bool,
    /// The one the bar shows, whose song is loaded.
    pub shown: bool,
}

/// What a press on a setlist in the switcher does: shows it (opening it
/// when it isn't open), its remembered song loaded. The one shown already:
/// nothing.
pub fn pick_setlist(listed: &Listed) -> Option<PerformAction> {
    (!listed.shown).then(|| PerformAction::OpenSetlist {
        setlist: listed.id.clone(),
        from: None,
    })
}

/// Closing the setlist shown (the switcher's ×): the one opened before it is shown.
pub fn close_setlist() -> PerformAction {
    PerformAction::CloseSetlist
}

/// One song of the set, as the bar knows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    pub entry: EntryId,
    pub title: String,
    /// `0xRRGGBB`: the entry's, else the song's, else its title's.
    pub colour: u32,
    /// Its session is on this machine: it can be played.
    pub here: bool,
    /// The stretch of its session it is (a part of a show), seconds.
    pub part: Option<(f64, f64)>,
}

/// The set as the bar shows it: its songs in order (sections and items
/// aren't tabs), and the one loaded.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Set {
    pub songs: Vec<Song>,
    pub current: Option<EntryId>,
}

impl Set {
    /// The set `resolved` is, its colours from `library`, the one loaded as
    /// `performance` says.
    pub fn of(resolved: &Resolved, library: &Library, performance: Option<&Performance>) -> Set {
        let songs = resolved
            .setlist
            .entries
            .iter()
            .zip(&resolved.availability)
            .filter_map(|(entry, available)| {
                let Piece::Song { song, title, part, .. } = &entry.piece else {
                    return None;
                };
                let placed = library.get(song);
                let title = if title.trim().is_empty() {
                    placed.map_or_else(|| song.0.clone(), |p| p.song.title.clone())
                } else {
                    title.clone()
                };
                // A part of a show is its own song to look at: its title's colour, not the show's.
                let own = if part.is_some() { None } else { placed.and_then(|p| p.song.colour) };
                let colour = entry.colour.or(own).unwrap_or_else(|| song::title_colour(&title));
                Some(Song {
                    entry: entry.id,
                    title,
                    colour,
                    here: matches!(available, Availability::Here { .. }),
                    part: part.map(|part| (part.start, part.end)),
                })
            })
            .collect();
        Set {
            songs,
            current: performance.filter(|p| p.setlist == resolved.setlist.id).map(|p| p.current),
        }
    }

    fn at(&self) -> Option<usize> {
        self.current
            .and_then(|entry| self.songs.iter().position(|song| song.entry == entry))
    }

    /// The playable song after the current one, else before: what the
    /// arrows step to.
    fn neighbour(&self, forward: bool) -> Option<EntryId> {
        let at = self.at()?;
        if forward {
            self.songs[at + 1..].iter().find(|song| song.here).map(|song| song.entry)
        } else {
            self.songs[..at].iter().rev().find(|song| song.here).map(|song| song.entry)
        }
    }
}

/// One tab, as drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub entry: EntryId,
    pub title: String,
    pub colour: u32,
    pub current: bool,
    pub here: bool,
    /// A hairline on its left: neither it nor the tab before is raised.
    pub divider: bool,
    /// How far through the song the set is, 0 to 1.
    pub progress: f64,
    /// Its sections across the tab, as fractions of its width: where each
    /// starts and ends, its colour.
    pub sections: Vec<(f64, f64, u32)>,
    /// The section playing now (the current song's only).
    pub playing: Option<usize>,
}

/// What the bar draws: the tabs shown (all, or those around the current
/// song when there are more than `max_shown`; 0 shows all), each song's
/// outline from `outlines`, the current one's from `current` (the project
/// loaded now), its progress from `playhead`, the others' from where they
/// were left.
pub fn tabs(
    set: &Set,
    outlines: &BTreeMap<EntryId, Outline>,
    current: Option<&Outline>,
    playhead: f64,
    left_at: &BTreeMap<EntryId, f64>,
    max_shown: usize,
) -> Vec<Tab> {
    let at = set.at();
    let shown = shown(set.songs.len(), at.unwrap_or(0), max_shown);
    let mut tabs: Vec<Tab> = Vec::with_capacity(shown.len());
    for index in shown {
        let song = &set.songs[index];
        let is_current = at == Some(index);
        let whole = if is_current {
            current.or_else(|| outlines.get(&song.entry))
        } else {
            outlines.get(&song.entry)
        };
        let cut = whole
            .map(|outline| song.part.map_or_else(|| outline.clone(), |(start, end)| outline.within(start, end)))
            // A part of a session with no regions: its stretch, no sections.
            .or_else(|| {
                song.part.map(|(start, end)| Outline {
                    start,
                    end,
                    sections: Vec::new(),
                })
            });
        let outline = cut.as_ref();
        let there = if is_current {
            Some(playhead)
        } else {
            left_at.get(&song.entry).copied()
        };
        let progress = match (outline, there) {
            (Some(outline), Some(there)) => outline.progress(there),
            _ => 0.0,
        };
        let sections = outline.map_or_else(Vec::new, |outline| {
            let span = (outline.end - outline.start).max(f64::EPSILON);
            let fraction = |t: f64| ((t - outline.start) / span).clamp(0.0, 1.0);
            outline
                .sections
                .iter()
                .map(|s| (fraction(s.start), fraction(s.end), s.colour))
                .collect()
        });
        let divider = !is_current && tabs.last().is_some_and(|before| !before.current);
        tabs.push(Tab {
            entry: song.entry,
            title: song.title.clone(),
            colour: song.colour,
            current: is_current,
            here: song.here,
            divider,
            progress,
            sections,
            playing: if is_current {
                outline.and_then(|outline| outline.current(playhead))
            } else {
                None
            },
        });
    }
    tabs
}

/// Which of `count` tabs are shown at most `max` at once (0: all): a
/// window round `at`, the one before it, it, and those after, as old
/// Studio's.
pub fn shown(count: usize, at: usize, max: usize) -> std::ops::Range<usize> {
    let cap = if max == 0 { count } else { max.min(count) };
    let start = if cap < count {
        let before = if cap <= 2 { 0 } else { (cap - 1) / 2 };
        at.saturating_sub(before).min(count - cap)
    } else {
        0
    };
    start..start + cap
}

/// How many tabs fit across `width` logical pixels, with a mouse: as many
/// as are readable (old Studio's `tabs_shown`: 110 px a tab at least, the
/// arrows' room taken off), never fewer than three; a phone's width, two.
pub fn max_shown(width: f64) -> usize {
    const TAB_MIN: f64 = 110.0;
    const ARROWS: f64 = 80.0;
    if width < 700.0 {
        2
    } else {
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a tab count")]
        let fit = ((width - ARROWS) / TAB_MIN).floor().max(3.0) as usize;
        fit
    }
}

/// A press on a tab: that song loaded, unless it's the one loaded or isn't here.
pub fn press(set: &Set, entry: EntryId) -> Option<PerformAction> {
    let song = set.songs.iter().find(|song| song.entry == entry)?;
    (song.here && set.current != Some(entry)).then_some(PerformAction::GoToSong { entry })
}

/// The arrow after (`forward`) or before the tabs: the next or previous
/// song, when there's one to go to.
pub fn step(set: &Set, forward: bool) -> Option<PerformAction> {
    set.neighbour(forward).map(|_| {
        if forward {
            PerformAction::NextSong
        } else {
            PerformAction::PreviousSong
        }
    })
}

/// Whether there's a song to step to that way.
pub fn can_step(set: &Set, forward: bool) -> bool {
    set.neighbour(forward).is_some()
}

/// One song in the navigator (old Studio's `navigator.rs`): a bar filled as
/// far as the set has got through it; the one loaded opened into its
/// sections.
#[derive(Debug, Clone, PartialEq)]
pub struct NavSong {
    pub entry: EntryId,
    pub title: String,
    pub colour: u32,
    pub here: bool,
    /// 0 to 1.
    pub progress: f64,
    /// The song loaded: its sections under it.
    pub open: bool,
    pub sections: Vec<NavSection>,
}

/// A section of the song loaded, in the navigator.
#[derive(Debug, Clone, PartialEq)]
pub struct NavSection {
    pub name: String,
    pub colour: u32,
    /// How far through the section the playhead is, 0 to 1.
    pub progress: f64,
    /// Where it starts: a press plays from here.
    pub start: f64,
    /// The section playing.
    pub lit: bool,
}

/// The navigator's rows: every song of the set, each filled as far as the
/// set has got through it (the playhead in the song loaded, where each
/// other was left), the one loaded opened into its sections.
pub fn navigator(
    set: &Set,
    outlines: &BTreeMap<EntryId, Outline>,
    current: Option<&Outline>,
    playhead: f64,
    left_at: &BTreeMap<EntryId, f64>,
) -> Vec<NavSong> {
    tabs(set, outlines, current, playhead, left_at, 0)
        .into_iter()
        .map(|tab| {
            let part = set.songs.iter().find(|song| song.entry == tab.entry).and_then(|song| song.part);
            let whole = if tab.current {
                current.or_else(|| outlines.get(&tab.entry))
            } else {
                None
            };
            let cut = whole
                .map(|outline| part.map_or_else(|| outline.clone(), |(start, end)| outline.within(start, end)))
                .or_else(|| {
                    part.filter(|_| tab.current).map(|(start, end)| Outline {
                        start,
                        end,
                        sections: Vec::new(),
                    })
                });
            let sections = cut.as_ref().map_or_else(Vec::new, |outline| {
                outline
                    .sections
                    .iter()
                    .enumerate()
                    .map(|(n, span)| NavSection {
                        name: span.name.clone(),
                        colour: span.colour,
                        progress: ((playhead - span.start) / (span.end - span.start).max(f64::EPSILON)).clamp(0.0, 1.0),
                        start: span.start,
                        lit: tab.playing == Some(n),
                    })
                    .collect()
            });
            NavSong {
                entry: tab.entry,
                title: tab.title,
                colour: tab.colour,
                here: tab.here,
                progress: tab.progress,
                open: tab.current,
                sections,
            }
        })
        .collect()
}

/// How many tabs the title bar shows (old Studio's `tabs_shown`): with a
/// mouse, as many as fit at 110 px beside the bar's other controls (560 px
/// of them), never fewer than three; a phone's width, two.
pub fn tabs_shown(width: f64) -> usize {
    const TAB_MIN: f64 = 110.0;
    const CONTROLS: f64 = 560.0;
    if width < 700.0 {
        2
    } else {
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a tab count")]
        let fit = ((width - CONTROLS) / TAB_MIN).floor().max(3.0) as usize;
        fit
    }
}

/// The bar's own controls beside its tabs, px: the navigator's switch, the
/// two steps and the three hairlines (the switcher apart).
const BAR_CONTROLS: f64 = 48.0 + 40.0 * 2.0 + 3.0;
/// The least a tab is drawn at, px, to say its song.
const TAB_LEAST: f64 = 80.0;
/// The setlist switcher's width, px, and the narrower one it takes when no
/// tab would fit beside it (a phone held sideways).
pub const SWITCHER: f64 = 200.0;
pub const SWITCHER_NARROW: f64 = 140.0;

/// A bar `width` px wide (the room the title bar gives it): its switcher's
/// width and how many tabs it shows. As [`tabs_shown`] asks, but never more
/// than fit beside its controls at [`TAB_LEAST`] (a tab squeezed under that
/// is a dot, and the bar ran over what's beside it); the switcher narrows
/// first when not even one would.
#[must_use]
pub fn fit(width: f64) -> (f64, usize) {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a tab count, floored at zero")]
    let beside = |switcher: f64| ((width - BAR_CONTROLS - switcher) / TAB_LEAST).floor().max(0.0) as usize;
    let switcher = if beside(SWITCHER) == 0 { SWITCHER_NARROW } else { SWITCHER };
    (switcher, tabs_shown(width).min(beside(switcher)))
}

/// Where a song starts and ends, as the song progress bar reads them
/// (`render::song_start` and `render::song_end`).
const START_MARKER: &str = "=START";
const END_MARKER: &str = "=END";

/// What the song progress bar draws for the song shown, from its session
/// `project`: only the tempo and the marks (an edit to an item redraws
/// nothing). A part of a show (`part`: its stretch, and its title) spans
/// that stretch, from `=START` to `=END`, with only the sections that start
/// inside it (cut at its end), or the song as one plain section when none
/// do: the fill is how far through the part the playhead is. A song with
/// a session of its own: its marks, its end where the session ends.
#[must_use]
pub fn on_the_bar(project: &ProjectState, part: Option<((f64, f64), &str)>) -> ProjectState {
    let marks = match part {
        Some(((start, end), title)) => {
            let mut regions: Vec<Region> = project
                .marks
                .regions()
                .iter()
                .filter(|region| region.start >= start - 1e-6 && region.start < end - 1e-6)
                .map(|region| Region {
                    end: region.end.min(end),
                    ..region.clone()
                })
                .collect();
            if regions.is_empty() {
                regions.push(Region::new(MarkId(1), start, end, title));
            }
            let next = regions.iter().map(|region| region.id.0).max().unwrap_or(0);
            let markers = [
                Marker::new(MarkId(next + 1), start, START_MARKER),
                Marker::new(MarkId(next + 2), end, END_MARKER),
            ];
            Marks::from_parts(markers, regions, project.marks.lanes().to_vec())
        }
        None => {
            let mut markers = project.marks.markers().to_vec();
            if !markers.iter().any(|marker| marker.name == END_MARKER) {
                let next = markers
                    .iter()
                    .map(|m| m.id.0)
                    .chain(project.marks.regions().iter().map(|r| r.id.0))
                    .max()
                    .unwrap_or(0);
                markers.push(Marker::new(MarkId(next + 1), project.end(), END_MARKER));
            }
            Marks::from_parts(markers, project.marks.regions().to_vec(), project.marks.lanes().to_vec())
        }
    };
    ProjectState::from(project::Parts {
        tempo: project.tempo.clone(),
        marks,
        ..project::Parts::default()
    })
}
