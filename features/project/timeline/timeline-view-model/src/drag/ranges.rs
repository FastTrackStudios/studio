//! The marquee moves many times over the same document. Keep just the
//! intervals, reordering the rows an edit moved items into or out of.

use std::collections::{HashMap, HashSet};

use item::{Item, ItemId, Items};
use timeline::Range;
use track::TrackId;

#[derive(Default)]
pub(crate) struct Ranges {
    previous: Option<Items>,
    rows: HashMap<TrackId, Vec<Span>>,
    #[cfg(test)]
    pub(super) updated: usize,
    #[cfg(test)]
    pub(super) visited: usize,
    #[cfg(test)]
    pub(super) reindexed: usize,
}

struct Span {
    id: ItemId,
    start: f64,
    end: f64,
    // A long item can still cross the marquee after shorter ones end.
    through: f64,
}

impl Ranges {
    fn add(&mut self, item: &Item) {
        self.rows.entry(item.track).or_default().push(Span {
            id: item.id,
            start: item.position,
            end: item.end(),
            through: item.end(),
        });
    }

    pub(super) fn update(&mut self, items: &Items) {
        #[cfg(test)]
        {
            self.visited = 0;
            self.updated = 0;
            self.reindexed = 0;
        }
        let mut dirty = HashSet::new();
        if let Some(before) = &self.previous {
            if items.shares(before) {
                return;
            }
            let changed = items.changed_since(before);
            #[cfg(test)]
            {
                self.updated = changed.len();
            }
            for &id in changed.iter() {
                if let Some(old) = before.get(id) {
                    dirty.insert(old.track);
                }
            }
            for track in &dirty {
                if let Some(row) = self.rows.get_mut(track) {
                    row.retain(|span| changed.binary_search(&span.id).is_err());
                }
            }
            for &id in changed.iter() {
                if let Some(item) = items.get(id) {
                    dirty.insert(item.track);
                    self.add(item);
                }
            }
        } else {
            for item in items.all().iter() {
                #[cfg(test)]
                {
                    self.updated += 1;
                }
                self.add(item);
            }
            dirty.extend(self.rows.keys().copied());
        }
        for track in dirty {
            let Some(row) = self.rows.get_mut(&track) else { continue };
            if row.is_empty() {
                self.rows.remove(&track);
                continue;
            }
            #[cfg(test)]
            {
                self.reindexed += row.len();
            }
            row.sort_unstable_by(|a, b| a.start.total_cmp(&b.start));
            let mut through = f64::NEG_INFINITY;
            for span in row {
                through = through.max(span.end);
                span.through = through;
            }
        }
        self.previous = Some(items.clone());
    }

    pub(super) fn crossed(&mut self, track: TrackId, range: Range) -> impl Iterator<Item = ItemId> + '_ {
        let row = self.rows.get(&track).map_or(&[][..], Vec::as_slice);
        let end = row.partition_point(|span| span.start < range.end);
        let first = row[..end].partition_point(|span| span.through <= range.start);
        #[cfg(test)]
        {
            self.visited += end - first;
        }
        row[first..end]
            .iter()
            .filter(move |span| span.end > range.start)
            .map(|span| span.id)
    }
}
