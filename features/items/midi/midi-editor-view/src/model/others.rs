//! Two people in one item: what this editor says of its own person (the tool
//! in their hand, the notes in it, what the roll shows), and a roll put
//! where someone else's is.

use midi_editor::MidiTool;
use midi_item::MidiItem;

use super::{
    TPQ,
    camera::{Camera, ROW, ZOOM},
};

/// What this person is doing in the editor: the host says it to the others.
#[derive(Debug, Clone, PartialEq)]
pub struct Doing {
    pub tool: MidiTool,
    /// What the roll shows; none where the item is edited in the arrangement.
    pub shows: Option<Shows>,
    /// The notes as letting go now would leave them.
    pub drafts: Vec<Draft>,
}

/// The part of a roll that's seen, in the item's ticks and rows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shows {
    pub from: f64,
    pub to: f64,
    /// The line at the top edge, and how many rows are under it.
    pub top: f64,
    pub rows: f64,
}

/// A note in someone's hand, in the item's ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Draft {
    pub start: i64,
    pub length: i64,
    pub pitch: u8,
}

impl Shows {
    /// What `cam` shows on a roll of `size`, the item starting `ahead`
    /// ticks into the editor's.
    #[must_use]
    pub fn of(cam: &Camera, (width, height): (f64, f64), ahead: f64) -> Shows {
        Shows {
            from: cam.ticks_at(0.0) - ahead,
            to: cam.ticks_at(width) - ahead,
            top: cam.top,
            rows: height / cam.row,
        }
    }

    /// `cam` put where this is, on a roll of `size`: the same bars and the
    /// same rows, whatever the size, as near as the zooms go.
    #[must_use]
    pub fn on(&self, cam: Camera, (width, height): (f64, f64), ahead: f64) -> Camera {
        let quarters = (self.to - self.from) / TPQ;
        if !(quarters > 0.0 && self.rows > 0.0 && width > 0.0 && height > 0.0) {
            return cam;
        }
        Camera {
            zoom: (width / quarters).clamp(ZOOM.0, ZOOM.1),
            row: (height / self.rows).clamp(ROW.0, ROW.1),
            left: (self.from + ahead).max(cam.first),
            top: self.top,
            ..cam
        }
        .held(height)
    }
}

/// The notes `preview` has that aren't in `content` as they are there: what
/// a gesture under way holds, `most` at most.
#[must_use]
pub fn drafts(preview: &MidiItem, content: &MidiItem, ahead: i64, most: usize) -> Vec<Draft> {
    let changed = preview.notes.iter().filter(|(id, note)| {
        content
            .notes
            .get(id)
            .is_none_or(|was| (was.start, was.length, was.pitch) != (note.start, note.length, note.pitch))
    });
    changed
        .take(most)
        .map(|(_, note)| Draft {
            start: note.start - ahead,
            length: note.length,
            pitch: note.pitch,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use midi_item::{Note, NoteId};

    use super::*;

    #[test]
    fn a_roll_of_another_size_shows_the_same_bars_and_rows() {
        let theirs = Camera {
            zoom: 100.0,
            row: 12.0,
            left: 960.0,
            top: 80.0,
            ..Camera::default()
        };
        // Their item starts a quarter into their editor; ours has none before it.
        let shows = Shows::of(&theirs, (800.0, 240.0), 960.0);
        assert_eq!((shows.from, shows.to, shows.rows), (0.0, 7680.0, 20.0));
        let ours = shows.on(Camera::default(), (400.0, 480.0), 0.0);
        assert_eq!((ours.zoom, ours.row, ours.left, ours.top), (50.0, 24.0, 0.0, 80.0));
        let again = Shows::of(&ours, (400.0, 480.0), 0.0);
        assert_eq!(again, shows);
    }

    #[test]
    fn a_roll_that_shows_nothing_moves_nobody() {
        let nothing = Shows {
            from: 5.0,
            to: 5.0,
            top: 80.0,
            rows: 0.0,
        };
        assert_eq!(nothing.on(Camera::default(), (400.0, 200.0), 0.0), Camera::default());
    }

    #[test]
    fn whats_in_a_hand_is_the_notes_that_would_change() {
        let mut content = MidiItem::new();
        content.notes.insert(NoteId(1), Note::new(960, 480, 60, 90));
        content.notes.insert(NoteId(2), Note::new(1920, 480, 62, 90));
        let mut preview = content.clone();
        preview.notes.insert(NoteId(2), Note::new(2400, 480, 65, 90));
        preview.notes.insert(NoteId(9), Note::new(2880, 240, 67, 90));
        let held = drafts(&preview, &content, 960, 64);
        let one = |start, length, pitch| Draft { start, length, pitch };
        assert_eq!(held, [one(1440, 480, 65), one(1920, 240, 67)], "in the item's own ticks");
        assert_eq!(drafts(&preview, &content, 0, 1).len(), 1, "no more than asked for");
        assert_eq!(drafts(&content, &content, 0, 64), []);
    }
}
