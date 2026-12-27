//! Sorted leaves for an immutable song snapshot. Copying the directory
//! shares every leaf. An edit copies only the leaves it writes.

use crate::{Item, ItemId};
use alloc::{sync::Arc, vec::Vec};
use core::{iter::FlatMap, ops::Index, slice};
use serde::{Serialize, Serializer};

const PAGE: usize = 256;
type Page = Arc<Vec<Item>>;

/// Items in id order. Read the pages directly, including on playback.
#[derive(Clone, Debug, Default)]
pub struct ItemList {
    pages: Vec<Page>,
    len: usize,
}

fn entries(page: &Page) -> slice::Iter<'_, Item> {
    page.iter()
}

impl<'a> IntoIterator for &'a ItemList {
    type Item = &'a Item;
    type IntoIter = FlatMap<slice::Iter<'a, Page>, slice::Iter<'a, Item>, fn(&'a Page) -> slice::Iter<'a, Item>>;
    fn into_iter(self) -> Self::IntoIter {
        self.pages.iter().flat_map(entries)
    }
}

impl Serialize for ItemList {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self)
    }
}

impl PartialEq for ItemList {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len
            && if self.pages.len() == other.pages.len() && self.pages.iter().zip(&other.pages).all(|(a, b)| a.len() == b.len()) {
                self.pages.iter().zip(&other.pages).all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
            } else {
                self.iter().eq(other)
            }
    }
}

impl<const N: usize> PartialEq<[Item; N]> for &ItemList {
    fn eq(&self, other: &[Item; N]) -> bool {
        self.iter().eq(other)
    }
}

impl Index<usize> for ItemList {
    type Output = Item;
    fn index(&self, index: usize) -> &Item {
        self.iter().nth(index).expect("item index out of bounds")
    }
}

impl ItemList {
    pub(super) fn sorted(items: Vec<Item>) -> Self {
        let len = items.len();
        if len <= PAGE {
            return if len == 0 {
                Self::default()
            } else {
                Self {
                    pages: alloc::vec![Arc::new(items)],
                    len,
                }
            };
        }
        let mut pages = Vec::with_capacity(len.div_ceil(PAGE));
        let mut items = items.into_iter();
        while items.len() > 0 {
            pages.push(Arc::new(items.by_ref().take(PAGE).collect()));
        }
        Self { pages, len }
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn iter(&self) -> <&Self as IntoIterator>::IntoIter {
        self.into_iter()
    }
    pub fn first(&self) -> Option<&Item> {
        self.pages.first()?.first()
    }
    pub fn last(&self) -> Option<&Item> {
        self.pages.last()?.last()
    }
    pub fn to_vec(&self) -> Vec<Item> {
        let mut items = Vec::with_capacity(self.len);
        for page in &self.pages {
            items.extend_from_slice(page);
        }
        items
    }

    /// Skip the shared prefix and suffix before comparing items. Page
    /// boundaries in the remaining range need not agree after a split.
    fn different<'a>(&'a self, other: &'a Self) -> (&'a [Page], &'a [Page]) {
        let start = self.pages.iter().zip(&other.pages).take_while(|(a, b)| Arc::ptr_eq(a, b)).count();
        let (a, b) = (&self.pages[start..], &other.pages[start..]);
        let end = a.iter().rev().zip(b.iter().rev()).take_while(|(a, b)| Arc::ptr_eq(a, b)).count();
        (&a[..a.len() - end], &b[..b.len() - end])
    }

    /// Changed, inserted and removed ids in order, regardless of how the
    /// two snapshots divide their contents into pages.
    pub fn changed_ids(&self, after: &Self) -> Vec<ItemId> {
        let (before, after) = self.different(after);
        let mut ids = Vec::new();
        let mut old = before.iter().flat_map(entries).peekable();
        for item in after.iter().flat_map(entries) {
            while let Some(gone) = old.next_if(|was| was.id < item.id) {
                ids.push(gone.id);
            }
            if old.next_if(|was| was.id == item.id) != Some(item) {
                ids.push(item.id);
            }
        }
        ids.extend(old.map(|gone| gone.id));
        ids
    }

    /// No empty leaves. A new greatest id goes on the last page.
    pub(super) fn find(&self, id: ItemId) -> Result<(usize, usize), (usize, usize)> {
        let p = self.pages.partition_point(|page| page[page.len() - 1].id < id);
        if p == self.pages.len() {
            return Err(self.pages.last().map_or((0, 0), |last| (p - 1, last.len())));
        }
        self.pages[p]
            .binary_search_by_key(&id, |item| item.id)
            .map(|i| (p, i))
            .map_err(|i| (p, i))
    }
    pub(super) fn at(&self, (p, i): (usize, usize)) -> &Item {
        &self.pages[p][i]
    }
    pub(super) fn at_mut(&mut self, (p, i): (usize, usize)) -> &mut Item {
        &mut Arc::make_mut(&mut self.pages[p])[i]
    }
    pub(super) fn insert(&mut self, (p, i): (usize, usize), item: Item) {
        self.len += 1;
        if self.pages.is_empty() || (p + 1 == self.pages.len() && i == PAGE) {
            self.pages.push(Arc::new(alloc::vec![item]));
            return;
        }
        let page = Arc::make_mut(&mut self.pages[p]);
        if page.len() < PAGE {
            page.insert(i, item);
            return;
        }
        let mut right = page.split_off(PAGE / 2);
        if i < PAGE / 2 {
            page.insert(i, item);
        } else {
            right.insert(i - PAGE / 2, item);
        }
        self.pages.insert(p + 1, Arc::new(right));
    }
    pub(super) fn remove(&mut self, (p, i): (usize, usize)) {
        self.len -= 1;
        if self.pages[p].len() == 1 {
            self.pages.remove(p);
        } else {
            Arc::make_mut(&mut self.pages[p]).remove(i);
        }
    }
    pub(super) fn remove_all(&mut self, gone: &alloc::collections::BTreeSet<ItemId>) {
        self.pages.retain_mut(|page| {
            if gone.range(page[0].id..=page[page.len() - 1].id).next().is_some() {
                Arc::make_mut(page).retain(|item| !gone.contains(&item.id));
            }
            !page.is_empty()
        });
        self.len -= gone.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ItemAction, Items};
    use track::TrackId;

    fn song(count: usize) -> Items {
        Items::from_items((0..count).map(|n| Item::new(ItemId(2 * n as u64), TrackId(1), "audio", n as f64, 1.0)))
    }

    #[test]
    fn moving_one_of_25736_items_copies_at_most_one_page() {
        let before = song(25736);
        let id = ItemId(1234);
        let mut moved = before
            .apply(&ItemAction::MoveItem {
                id,
                track: TrackId(1),
                position: 0.25,
            })
            .unwrap();
        let copied = before
            .list
            .pages
            .iter()
            .zip(&moved.list.pages)
            .filter(|(a, b)| !Arc::ptr_eq(a, b))
            .map(|(a, _)| a.len())
            .sum::<usize>();
        assert!(copied <= 256);
        let (old, new) = before.list.different(&moved.list);
        assert_eq!((old.len(), new.len()), (1, 1));
        assert_eq!(before.list.changed_ids(&moved.list), [id]);
        assert_eq!(before.get(id).unwrap().position, 617.0);
        assert_eq!(moved.get(id).unwrap().position, 0.25);
        moved.restore(id, before.get(id).cloned());
        assert_eq!(moved, before);
    }

    #[test]
    fn splitting_removing_and_restoring_keep_sorted_reads_and_the_wire_format() {
        let before = song(PAGE * 3);
        let mut after = before.clone();
        for n in [0, PAGE - 1, PAGE, PAGE * 3 - 1] {
            let id = ItemId(2 * n as u64);
            let next = ItemId(id.0 + 1);
            after
                .apply_in_place(&ItemAction::SplitItem {
                    id,
                    new_id: next,
                    at: n as f64 + 0.5,
                })
                .unwrap();
            assert_eq!(after.get(next).unwrap().position, n as f64 + 0.5);
        }
        let gone: Vec<_> = after.all().iter().skip(1).take(PAGE * 2).map(|item| item.id).collect();
        after.remove_all(gone.iter().copied()).unwrap();
        assert_eq!(after.all().len(), PAGE + 4);
        assert!(gone.iter().all(|id| after.get(*id).is_none()));
        let flat = after.all().to_vec();
        assert!(flat.windows(2).all(|a| a[0].id < a[1].id));
        assert_eq!(serde_json::to_vec(after.all()).unwrap(), serde_json::to_vec(&flat).unwrap());
        for item in before.all() {
            after.restore(item.id, Some(item.clone()));
        }
        for n in [0, PAGE - 1, PAGE, PAGE * 3 - 1] {
            after.restore(ItemId(2 * n as u64 + 1), None);
        }
        assert_eq!(after, before);
        assert!(after.list.pages.iter().all(|p| !p.is_empty() && p.len() <= PAGE));
    }
}
