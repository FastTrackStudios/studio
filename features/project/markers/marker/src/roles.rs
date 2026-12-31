//! What a mark is to the song: its count-in, its start and its end are
//! markers called so, the song itself and its sections are regions on two
//! ruler lanes. A chart lays them and people place them by hand, by the
//! same names and lanes.
//!
//! [`Marks::kept_by`] is what an edit by anyone, from anywhere, may not
//! break: a song has one of each role, and its sections don't overlap.
//! Only what an edit *newly* breaks is refused, so a song that came in
//! with two starts can still be edited, and mended.

use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{MarkId, MarkerAction, MarkerError, Marks, Region};

/// The ruler lane the song's region is on.
pub const SONG_LANE: u32 = 0;
/// The ruler lane its sections are on.
pub const SECTIONS_LANE: u32 = 1;
/// The ruler lane its song markers are on.
pub const MARKS_LANE: u32 = 2;
/// The three lanes' names, by lane number.
pub const LANE_NAMES: [&str; 3] = ["SONG", "SECTIONS", "MARKS"];

/// A marker a song has one of, by the name it goes by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    CountIn,
    SongStart,
    SongEnd,
}

impl Role {
    pub const ALL: [Role; 3] = [Role::CountIn, Role::SongStart, Role::SongEnd];

    /// The name a marker with this role has.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Role::CountIn => "COUNT-IN",
            Role::SongStart => "SONGSTART",
            Role::SongEnd => "SONGEND",
        }
    }

    /// What a person calls it.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Role::CountIn => "Count-in",
            Role::SongStart => "Song start",
            Role::SongEnd => "Song end",
        }
    }

    /// The role a marker called `name` has: none for a label of one's own.
    #[must_use]
    pub fn of(name: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|role| name.trim().eq_ignore_ascii_case(role.name()))
    }
}

/// Two marks that can't both be: a second one of a role, or two sections
/// over each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Clash {
    Role(Role, MarkId, MarkId),
    Sections(MarkId, MarkId),
}

impl Marks {
    /// Whether `lane` is the one a chart lays (named so, or not named yet):
    /// an imported song may keep something of its own there.
    fn is_laid(&self, lane: u32) -> bool {
        let named = self.lanes().get(lane as usize).map_or("", |name| name.trim());
        named.is_empty() || LANE_NAMES.get(lane as usize).is_some_and(|name| named.eq_ignore_ascii_case(name))
    }

    fn on(&self, lane: u32) -> impl Iterator<Item = &Region> {
        let laid = self.is_laid(lane);
        self.regions().iter().filter(move |region| laid && region.lane == Some(lane))
    }

    /// The song's sections, by start.
    pub fn sections(&self) -> impl Iterator<Item = &Region> {
        self.on(SECTIONS_LANE)
    }

    /// Which song a marker at `at` is in, where a project holds several
    /// (a set, each with its own start): none for one outside them all.
    fn song_of(&self, role: Role, at: f64) -> Option<MarkId> {
        let mut songs = self.on(SONG_LANE).peekable();
        let first = songs.peek()?.id;
        if self.on(SONG_LANE).nth(1).is_none() {
            return Some(first);
        }
        songs
            .find(|song| match role {
                // Its count-in may be before it.
                Role::CountIn => at < song.end,
                Role::SongStart => song.contains(at),
                Role::SongEnd => song.start < at && at <= song.end,
            })
            .map(|song| song.id)
    }

    fn clashes(&self) -> Vec<Clash> {
        let mut clashes = Vec::new();
        for role in Role::ALL {
            let several = self.on(SONG_LANE).nth(1).is_some();
            let held: Vec<_> = self
                .markers()
                .iter()
                .filter(|marker| Role::of(&marker.name) == Some(role))
                .map(|marker| (marker.id, self.song_of(role, marker.at)))
                .filter(|(_, song)| !several || song.is_some())
                .collect();
            for (n, (id, song)) in held.iter().enumerate() {
                clashes.extend(
                    held[..n]
                        .iter()
                        .filter(|(_, other)| other == song)
                        .map(|(other, _)| Clash::Role(role, *other, *id)),
                );
            }
        }
        // By start, so one only overlaps those that start before it ends.
        let sections: Vec<&Region> = self.sections().collect();
        for (n, section) in sections.iter().enumerate() {
            clashes.extend(
                sections[n + 1..]
                    .iter()
                    .take_while(|next| next.start < section.end - CLOSE)
                    .map(|next| Clash::Sections(section.id, next.id)),
            );
        }
        clashes
    }

    /// Whether `actions`, made together, leave one marker of each role in a
    /// song and its sections apart. Judged once they're all made: a shared
    /// edge dragged moves one section over the other before the other gives
    /// way.
    ///
    /// # Errors
    /// The first clash they make that wasn't there.
    pub fn kept_by<'a>(&self, actions: impl IntoIterator<Item = &'a MarkerAction>) -> Result<(), MarkerError> {
        let mut after: Option<Marks> = None;
        for action in actions {
            match after.as_ref().unwrap_or(self).apply(action) {
                Ok(next) => after = Some(next),
                // Refused where it's made, in its own words.
                Err(_) => return Ok(()),
            }
        }
        let Some(after) = after else { return Ok(()) };
        let made = after.clashes();
        if made.is_empty() {
            return Ok(());
        }
        let had = self.clashes();
        match made.into_iter().find(|clash| !had.contains(clash)) {
            None => Ok(()),
            Some(Clash::Role(role, id, _)) => Err(MarkerError::RoleTaken { role, id }),
            Some(Clash::Sections(first, second)) => Err(MarkerError::SectionsOverlap { first, second }),
        }
    }
}

/// Sections this close touch, seconds: their edges come from bars.
const CLOSE: f64 = 1e-6;

#[cfg(test)]
mod tests {
    use alloc::{string::String, vec, vec::Vec};

    use super::*;
    use crate::Marker;

    fn region(id: u64, start: f64, end: f64, lane: u32) -> Region {
        Region {
            lane: Some(lane),
            ..Region::new(MarkId(id), start, end, "")
        }
    }

    fn marks(markers: &[(u64, f64, &str)], regions: Vec<Region>) -> Marks {
        let markers = markers.iter().map(|(id, at, name)| Marker::new(MarkId(*id), *at, *name));
        Marks::from_parts(markers, regions, [])
    }

    fn rename(id: u64, name: &str) -> MarkerAction {
        MarkerAction::RenameMarker {
            id: MarkId(id),
            name: name.into(),
        }
    }

    fn bounds(id: u64, start: f64, end: f64) -> MarkerAction {
        MarkerAction::SetRegionBounds {
            id: MarkId(id),
            start,
            end,
        }
    }

    #[test]
    fn a_song_has_one_start() {
        let song = marks(&[(1, 0.0, "SONGSTART"), (2, 4.0, "Lead in")], vec![]);
        assert_eq!(
            song.kept_by([&rename(2, " songstart ")]),
            Err(MarkerError::RoleTaken {
                role: Role::SongStart,
                id: MarkId(1)
            })
        );
        assert_eq!(
            song.kept_by([&rename(2, "Song starts here")]),
            Ok(()),
            "a label of one's own is no role"
        );
        let handed_over = [rename(2, "SONGSTART"), rename(1, "Old start")];
        assert_eq!(song.kept_by(&handed_over), Ok(()), "judged once they're all made");
    }

    #[test]
    fn a_song_that_came_with_two_starts_can_still_be_edited() {
        let song = marks(&[(1, 0.0, "SONGSTART"), (2, 4.0, "SONGSTART"), (3, 5.0, "")], vec![]);
        assert_eq!(song.kept_by([&MarkerAction::MoveMarker { id: MarkId(2), at: 6.0 }]), Ok(()));
        assert!(song.kept_by([&rename(3, "SONGSTART")]).is_err(), "but not given a third");
    }

    #[test]
    fn each_song_of_a_set_has_its_own_start_and_end() {
        let songs = vec![region(10, 0.0, 100.0, SONG_LANE), region(11, 100.0, 200.0, SONG_LANE)];
        let set = marks(
            &[
                (1, 2.0, "SONGSTART"),
                (2, 100.0, "SONGEND"),
                (3, 102.0, "songs"),
                (4, 200.0, "end"),
                (5, 50.0, ""),
            ],
            songs,
        );
        assert_eq!(set.kept_by([&rename(3, "SONGSTART")]), Ok(()));
        assert_eq!(set.kept_by([&rename(4, "SONGEND")]), Ok(()));
        assert!(set.kept_by([&rename(5, "SONGSTART")]).is_err());
    }

    #[test]
    fn sections_touch_but_dont_overlap() {
        let song = marks(&[], vec![region(1, 0.0, 8.0, SECTIONS_LANE), region(2, 8.0, 16.0, SECTIONS_LANE)]);
        assert_eq!(
            song.kept_by([&bounds(1, 0.0, 10.0)]),
            Err(MarkerError::SectionsOverlap {
                first: MarkId(1),
                second: MarkId(2)
            })
        );
        let shared = [bounds(1, 0.0, 10.0), bounds(2, 10.0, 16.0)];
        assert_eq!(song.kept_by(&shared), Ok(()), "a shared edge moves");
        let plain = MarkerAction::AddRegion {
            region: Region::new(MarkId(3), 4.0, 12.0, "Solo take"),
        };
        assert_eq!(song.kept_by([&plain]), Ok(()), "a plain region goes over them");
    }

    #[test]
    fn a_lane_named_something_else_isnt_the_sections() {
        let lanes = ["".into(), String::from("Ideas")];
        let song = Marks::from_parts([], [region(1, 0.0, 8.0, SECTIONS_LANE)], lanes);
        let over = MarkerAction::AddRegion {
            region: region(2, 4.0, 12.0, SECTIONS_LANE),
        };
        assert_eq!(song.kept_by([&over]), Ok(()));
        assert_eq!(song.sections().count(), 0);
    }

    #[test]
    fn what_cant_be_made_is_refused_where_its_made() {
        assert_eq!(Marks::default().kept_by([&rename(9, "SONGSTART")]), Ok(()));
    }
}
