//! A song read in parts: its tracks in a line each, and the items of a
//! stretch. The whole of an edited song is millions of characters.

use alloc::string::String;
use alloc::vec::Vec;

use item::Item;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::ProjectState;

/// The most items [`ProjectState::items_between`] answers when it isn't said.
pub const MOST_ITEMS: u32 = 100;

/// A track in a line: what it's called, whose folder it's in, what's on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrackLine {
    pub id: TrackId,
    pub name: String,
    pub parent: Option<TrackId>,
    /// Its items, on every lane.
    pub items: u32,
    /// Where the first starts and the last ends, s.
    pub from: Option<f64>,
    pub to: Option<f64>,
}

/// The items of a stretch, the earliest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemsBetween {
    /// How many there are; `items` may hold fewer.
    pub count: u32,
    pub items: Vec<Item>,
}

impl ProjectState {
    /// Every track in a line, in the song's order.
    #[must_use]
    pub fn track_lines(&self) -> Vec<TrackLine> {
        let mut lines: Vec<TrackLine> = self
            .tracks
            .all()
            .iter()
            .map(|track| TrackLine {
                id: track.id,
                name: track.name.clone(),
                parent: track.parent,
                items: 0,
                from: None,
                to: None,
            })
            .collect();
        let at: alloc::collections::BTreeMap<TrackId, usize> = lines.iter().enumerate().map(|(n, line)| (line.id, n)).collect();
        for item in self.items.all() {
            let Some(line) = at.get(&item.track).and_then(|n| lines.get_mut(*n)) else {
                continue;
            };
            line.items += 1;
            line.from = Some(line.from.map_or(item.position, |from| from.min(item.position)));
            line.to = Some(line.to.map_or(item.end(), |to| to.max(item.end())));
        }
        lines
    }

    /// The items sounding from `from` to `to` on `tracks` (every one, when
    /// none are named), at most `limit` of them.
    #[must_use]
    pub fn items_between(&self, tracks: &[TrackId], from: Option<f64>, to: Option<f64>, limit: Option<u32>) -> ItemsBetween {
        let (from, to) = (from.unwrap_or(f64::NEG_INFINITY), to.unwrap_or(f64::INFINITY));
        let mut found: Vec<&Item> = self
            .items
            .all()
            .iter()
            .filter(|item| (tracks.is_empty() || tracks.contains(&item.track)) && item.end() > from && item.position < to)
            .collect();
        found.sort_by(|a, b| a.position.total_cmp(&b.position).then(a.id.cmp(&b.id)));
        ItemsBetween {
            count: found.len() as u32,
            items: found.into_iter().take(limit.unwrap_or(MOST_ITEMS) as usize).cloned().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use item::ItemId;
    use track::Track;

    use super::*;

    #[test]
    fn a_song_is_read_a_track_a_line_and_a_stretch_at_a_time() {
        let item = |id: u64, track: u64, at: f64| Item::new(ItemId(id), TrackId(track), "audio", at, 2.0);
        let song = ProjectState::from_parts(
            [
                Track::new(TrackId(1), "Drums"),
                Track {
                    parent: Some(TrackId(1)),
                    ..Track::new(TrackId(2), "Kick")
                },
            ],
            [item(10, 2, 4.0), item(11, 2, 0.0), item(12, 2, 2.0)],
        );
        let lines = song.track_lines();
        assert_eq!((lines[0].items, lines[0].from), (0, None), "a folder with nothing on it");
        assert_eq!(
            (lines[1].parent, lines[1].items, lines[1].from, lines[1].to),
            (Some(TrackId(1)), 3, Some(0.0), Some(6.0))
        );

        let ids = |read: ItemsBetween| (read.count, read.items.iter().map(|item| item.id.0).collect::<Vec<_>>());
        assert_eq!(
            ids(song.items_between(&[], None, None, None)),
            (3, vec![11, 12, 10]),
            "the earliest first"
        );
        assert_eq!(
            ids(song.items_between(&[TrackId(2)], Some(2.0), Some(4.0), None)),
            (1, vec![12]),
            "what only touches isn't in it"
        );
        assert_eq!(
            ids(song.items_between(&[TrackId(2)], None, None, Some(1))),
            (3, vec![11]),
            "counted, told or not"
        );
        assert_eq!(song.items_between(&[TrackId(1)], None, None, None).count, 0);
    }
}
