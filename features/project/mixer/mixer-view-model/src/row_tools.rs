//! Which rows "Hits" and "Best comp" are of use on, and where they're asked
//! for in the row's menu instead.

use std::collections::{BTreeMap, BTreeSet};

use edit_classes_dsp::kit::hit_folders;
use project::{ProjectState, lanes::Owner};
use track::TrackId;

/// The rows of a song with something to press.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowTools {
    /// The drum folders, whose hits are found and cut as one.
    kits: BTreeSet<TrackId>,
    /// More than one take of one part to choose from.
    takes: BTreeSet<TrackId>,
    /// Folders of several parts with takes: not a whole band's.
    parts: BTreeSet<TrackId>,
    /// The folders around a drum folder: a whole band's.
    bands: BTreeSet<TrackId>,
}

/// Tracks count as recorded at once when half their recordings begin and end
/// together, to this many seconds.
const AT_ONCE: f64 = 0.05;

impl RowTools {
    #[must_use]
    pub fn of(project: &ProjectState) -> RowTools {
        let tracks = &project.tracks;
        let parent = |id: TrackId| tracks.get(id)?.parent;
        let above = |track: TrackId| std::iter::successors(parent(track), move |id| parent(*id)).take(tracks.all().len());
        // The lane a kit is cut on is no take.
        let groups = project.editing.groups();
        let cut: BTreeSet<TrackId> = groups
            .iter()
            .flat_map(|group| &group.tracks)
            .filter_map(|track| track.lanes.is_some().then_some(track.track))
            .collect();
        let takes = |track: TrackId| {
            let lanes = project.comping(Owner::Track(track)).lanes().len();
            lanes.saturating_sub(usize::from(cut.contains(&track)))
        };

        let kits: BTreeSet<TrackId> = hit_folders(tracks).into_iter().collect();
        let bands: BTreeSet<TrackId> = kits.iter().flat_map(|kit| above(*kit)).collect();
        let (mut own, mut right_in, mut deeper) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        for track in tracks.all().iter().filter(|track| takes(track.id) > 1) {
            own.insert(track.id);
            right_in.extend(track.parent);
            deeper.extend(above(track.id).skip(1));
        }
        let folders: BTreeSet<TrackId> = right_in.union(&deeper).copied().collect();
        // Microphones on one player are recorded at once; a guitar and a
        // voice side by side in a folder, each in its own time.
        let mut spans: BTreeMap<TrackId, BTreeSet<(i64, i64)>> = own.iter().map(|track| (*track, BTreeSet::new())).collect();
        let slot = |at: f64| (at / AT_ONCE).round() as i64;
        for item in project.items.all() {
            if let Some(spans) = spans.get_mut(&item.track) {
                spans.insert((slot(item.position), slot(item.end())));
            }
        }
        let at_once = |folder: &TrackId| {
            let mut inside = own
                .iter()
                .filter(|track| parent(**track) == Some(*folder))
                .map(|track| &spans[track]);
            let Some(first) = inside.next() else { return true };
            inside.all(|other| 2 * first.intersection(other).count() >= first.len().min(other.len()))
        };
        let of_one_part = |folder: &TrackId| kits.contains(folder) || !deeper.contains(folder) && at_once(folder);
        let (one, several): (BTreeSet<_>, BTreeSet<_>) = folders.into_iter().partition(of_one_part);
        RowTools {
            takes: own
                .into_iter()
                .chain(one)
                .filter(|id| !bands.contains(id) || kits.contains(id))
                .collect(),
            parts: several.difference(&bands).copied().collect(),
            bands,
            kits,
        }
    }

    /// Whether `track` is a drum folder.
    #[must_use]
    pub fn finds_hits(&self, track: TrackId) -> bool {
        self.kits.contains(&track)
    }

    /// Whether `track` is the folder around a whole band, with its drums in
    /// it: its hits would be the band's.
    #[must_use]
    pub fn is_a_band(&self, track: TrackId) -> bool {
        self.bands.contains(&track)
    }

    /// Whether there's more than one take of `track` to choose from: its own,
    /// or for a folder of one part those of the tracks right in it (of all in
    /// it, for a drum folder).
    #[must_use]
    pub fn has_takes(&self, track: TrackId) -> bool {
        self.takes.contains(&track)
    }

    /// Whether a best comp of `track` can be asked for at all: of the folder
    /// around a whole band it would compare the bass with the drums.
    #[must_use]
    pub fn can_comp(&self, track: TrackId) -> bool {
        self.takes.contains(&track) || self.parts.contains(&track)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use comping::{CompingAction, Lane, LaneId};
    use project::{ProjectAction, lanes::LaneAction};
    use track::{Track, TrackAction};

    /// A band's folder with a kit, a bass of two microphones, vocals of two
    /// singers, and a guitar right in it.
    const TRACKS: [(u64, &str, Option<u64>); 11] = [
        (1, "Band", None),
        (2, "Drums", Some(1)),
        (3, "Snare", Some(2)),
        (4, "Bass", Some(1)),
        (5, "DI", Some(4)),
        (6, "Amp", Some(4)),
        (7, "Vocals", Some(1)),
        (8, "Anna", Some(7)),
        (9, "Mic", Some(8)),
        (10, "Guitar", Some(1)),
        (11, "Empty", Some(1)),
    ];

    fn band() -> ProjectState {
        let track = |(id, name, parent): (u64, &str, Option<u64>)| {
            let track = Track {
                parent: parent.map(TrackId),
                ..Track::new(TrackId(id), name)
            };
            ProjectAction::from(TrackAction::AddTrack { track })
        };
        let tracks: Vec<_> = TRACKS.into_iter().map(track).collect();
        ProjectState::default().apply_all(&tracks).unwrap()
    }

    fn take(track: u64, lane: u64) -> ProjectAction {
        let owner = Owner::Track(TrackId(track));
        let lane = Lane::new(LaneId(lane), format!("Take {lane}"));
        let action = CompingAction::AddLane { lane, at: None };
        LaneAction { owner, action }.into()
    }

    fn rows(which: impl Fn(TrackId) -> bool) -> Vec<&'static str> {
        let on = |(id, name, _): (u64, &'static str, _)| which(TrackId(id)).then_some(name);
        TRACKS.into_iter().filter_map(on).collect()
    }

    #[test]
    fn each_part_has_its_own_and_the_band_around_them_has_none() {
        let song = band();
        let tools = RowTools::of(&song);
        assert_eq!(rows(|track| tools.finds_hits(track)), ["Drums"]);
        assert!(rows(|track| tools.can_comp(track)).is_empty());

        let guitar = song.apply_all(&[take(10, 1), take(10, 2)]).unwrap();
        assert!(!RowTools::of(&guitar).can_comp(TrackId(1)), "the band still contains other parts");
        let one = song.apply_all(&[3, 5, 6, 9, 10].map(|track| take(track, 1))).unwrap();
        assert_eq!(RowTools::of(&one), tools, "one take is no choice");

        let two = one.apply_all(&[3, 5, 6, 9, 10].map(|track| take(track, 2))).unwrap();
        let tools = RowTools::of(&two);
        let on_the_row = ["Drums", "Snare", "Bass", "DI", "Amp", "Anna", "Mic", "Guitar"];
        assert_eq!(rows(|track| tools.has_takes(track)), on_the_row);
        // In the menu besides: several singers' folder, never the band's.
        assert_eq!(rows(|track| tools.can_comp(track) && !tools.has_takes(track)), ["Vocals"]);
        assert_eq!(rows(|track| tools.is_a_band(track)), ["Band"]);
    }

    /// Two tracks right in a folder: microphones on one player, or two
    /// players recorded one after the other.
    #[test]
    fn a_folder_of_players_recorded_apart_is_not_one_part() {
        let item = |id: u64, track: u64, at: f64| {
            let item = item::Item::new(item::ItemId(id), TrackId(track), "audio", at, 4.);
            ProjectAction::from(item::ItemAction::AddItem { item })
        };
        let takes = [take(5, 1), take(5, 2), take(6, 1), take(6, 2)];
        let bass = |other: [f64; 2]| {
            let items = [item(1, 5, 0.), item(2, 5, 8.), item(3, 6, other[0]), item(4, 6, other[1])];
            let song = band().apply_all(&takes).unwrap().apply_all(&items).unwrap();
            let tools = RowTools::of(&song);
            (tools.has_takes(TrackId(4)), tools.can_comp(TrackId(4)))
        };
        assert_eq!(bass([0.01, 8.01]), (true, true), "at once");
        assert_eq!(bass([2., 11.]), (false, true), "in the menu");
    }
}
