//! Where the notes are, for finding the few on screen among many (#899):
//! notes sorted by start, in blocks that each know the latest end in them.
//! "Which notes cross ticks `from` to `to`" starts by binary search at the
//! first note that could reach `from` (the longest note's length before
//! it), skips every block ending before `from`, and stops at the first
//! note starting after `to`: O(log n) plus what's found. Built
//! once a content (the view keeps it while the item's fields are shared),
//! never per frame.

use midi_item::{MidiItem, NoteId};

/// Notes a block.
const BLOCK: usize = 64;

/// The notes of one content by start.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NoteIndex {
    /// `(start, end, pitch, id)`, by start then id.
    order: Vec<(i64, i64, u8, NoteId)>,
    /// Each block's latest end.
    ends: Vec<i64>,
    /// The longest note, ticks.
    longest: i64,
}

/// What a query looked at: what makes "work bounded by what's visible"
/// a number a test can assert.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Visited {
    pub blocks: usize,
    pub notes: usize,
}

impl NoteIndex {
    #[must_use]
    pub fn of(content: &MidiItem) -> NoteIndex {
        let mut order: Vec<(i64, i64, u8, NoteId)> = content
            .notes
            .iter()
            .map(|(id, note)| (note.start, note.end(), note.pitch, *id))
            .collect();
        order.sort_unstable_by_key(|(start, _, _, id)| (*start, *id));
        let ends = order
            .chunks(BLOCK)
            .map(|block| block.iter().map(|(_, end, _, _)| *end).max().unwrap_or(i64::MIN))
            .collect();
        let longest = order.iter().map(|(start, end, _, _)| end - start).max().unwrap_or(0);
        NoteIndex { order, ends, longest }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.order.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// The notes crossing ticks `from` to `to` on pitches `low` to `high`,
    /// in id order (a later note is drawn over an earlier one), and what
    /// was looked at to find them.
    #[must_use]
    pub fn within(&self, (from, to): (i64, i64), (low, high): (u8, u8)) -> (Vec<NoteId>, Visited) {
        let mut visited = Visited::default();
        // Notes starting after `to` can't cross: stop at the first.
        let last = self.order.partition_point(|(start, ..)| *start <= to);
        // Notes starting a longest note before `from` can't reach it.
        let earliest = self.order.partition_point(|(start, ..)| *start < from.saturating_sub(self.longest));
        let mut found = Vec::new();
        for (b, end) in self.ends.iter().enumerate().skip(earliest / BLOCK) {
            let first = b * BLOCK;
            if first >= last {
                break;
            }
            visited.blocks += 1;
            if *end < from {
                continue;
            }
            for (_, end, pitch, id) in &self.order[first..(first + BLOCK).min(last)] {
                visited.notes += 1;
                if *end >= from && (low..=high).contains(pitch) {
                    found.push(*id);
                }
            }
        }
        found.sort_unstable();
        (found, visited)
    }
}

#[cfg(test)]
mod tests {
    use midi_item::Note;

    use super::*;

    /// `n` notes, a sixteenth apart, each a sixteenth long, over five octaves.
    fn many(n: u64) -> MidiItem {
        let mut content = MidiItem::new();
        for k in 0..n {
            content
                .notes
                .insert(NoteId(k), Note::new(k as i64 * 240, 240, 36 + (k % 60) as u8, 100));
        }
        content
    }

    #[test]
    fn it_finds_exactly_the_notes_a_brute_force_scan_finds() {
        let mut content = many(1000);
        // A long note from the start, crossing everything.
        content.notes.insert(NoteId(5000), Note::new(0, 1_000_000, 60, 100));
        let index = NoteIndex::of(&content);
        for (from, to, low, high) in [
            (0, 0, 0, 127),
            (24_000, 30_000, 40, 80),
            (239_000, 300_000, 0, 127),
            (-10, -1, 0, 127),
        ] {
            let (found, _) = index.within((from, to), (low, high));
            let brute: Vec<NoteId> = content
                .notes
                .iter()
                .filter(|(_, n)| n.end() >= from && n.start <= to && (low..=high).contains(&n.pitch))
                .map(|(id, _)| *id)
                .collect();
            assert_eq!(found, brute, "{from}..{to} on {low}..{high}");
        }
    }

    #[test]
    fn a_frame_at_100k_notes_touches_only_the_visible_ones() {
        let index = NoteIndex::of(&many(100_000));
        // Four bars on screen, near the end.
        let from = 90_000 * 240;
        let (found, visited) = index.within((from, from + 4 * 3840), (0, 127));
        assert_eq!(
            found.len(),
            66,
            "64 sixteenths over four bars, the one starting at its end and the one ending at its start (both edges count)"
        );
        assert!(
            visited.notes <= found.len() + 2 * BLOCK,
            "only the blocks the view crosses are read: {visited:?}"
        );
        assert!(
            visited.blocks <= found.len() / BLOCK + 3,
            "the blocks found by binary search, not every one before: {visited:?}"
        );
    }
}
