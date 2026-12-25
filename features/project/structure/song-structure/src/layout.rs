//! Where each stretch of the old song lands after a structure edit: the
//! song cut at the changed boundaries into blocks, each moved whole, with
//! perhaps a span inserted or one gone.

use tempo_map::{SAME_TIME, Stretch, TempoMap};

/// A stretch of the old song, `[from, to)` in seconds, put at `at`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Block {
    pub(crate) from: f64,
    /// Infinite for the last.
    pub(crate) to: f64,
    pub(crate) at: f64,
    /// Why an item that starts in it and runs past its end needs a look.
    pub(crate) crossing: String,
}

impl Block {
    fn new(from: f64, to: f64, at: f64, crossing: impl Into<String>) -> Block {
        Block {
            from,
            to,
            at,
            crossing: crossing.into(),
        }
    }

    /// Where `t`, in this block, lands.
    pub(crate) fn place(&self, t: f64) -> f64 {
        self.at + (t - self.from)
    }
}

/// A span of the old song that goes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Removed {
    pub(crate) from: f64,
    pub(crate) to: f64,
    /// Why an item that starts in it needs a look.
    pub(crate) why: String,
}

/// A new span: where it starts in the new song, how long it is, and the
/// old time whose tempo and meter it takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Inserted {
    pub(crate) at: f64,
    pub(crate) length: f64,
    pub(crate) like: f64,
    /// Whether it's part of each region `like` is in (a section grown), or
    /// of none but its own (a section inserted).
    pub(crate) grows: bool,
}

/// The old song's blocks, in old order, and what is inserted or removed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Layout {
    pub(crate) blocks: Vec<Block>,
    pub(crate) removed: Option<Removed>,
    pub(crate) inserted: Option<Inserted>,
}

impl Layout {
    /// `inserted` opened, what follows it moved on.
    pub(crate) fn inserting(inserted: Inserted, crossing: String) -> Layout {
        let Inserted { at, length, .. } = inserted;
        Layout::of(
            [Block::new(0.0, at, 0.0, crossing), Block::new(at, f64::INFINITY, at + length, "")],
            None,
            Some(inserted),
        )
    }

    /// `[from, to)` gone and what follows closed up.
    pub(crate) fn removing(from: f64, to: f64, crossing: String, why: String) -> Layout {
        Layout::of(
            [Block::new(0.0, from, 0.0, crossing), Block::new(to, f64::INFINITY, from, "")],
            Some(Removed { from, to, why }),
            None,
        )
    }

    /// `[from, to)` moved to start at `before` (outside it), what lay
    /// between closed up or opened: `crossings` name its start, its end and
    /// `before`.
    pub(crate) fn moving(from: f64, to: f64, before: f64, [at_start, at_end, at_before]: [String; 3]) -> Layout {
        let length = to - from;
        let blocks = if before > to {
            [
                Block::new(0.0, from, 0.0, at_start),
                Block::new(from, to, before - length, at_end),
                Block::new(to, before, from, at_before),
                Block::new(before, f64::INFINITY, before, ""),
            ]
        } else {
            [
                Block::new(0.0, before, 0.0, at_before),
                Block::new(before, from, before + length, at_start),
                Block::new(from, to, before, at_end),
                Block::new(to, f64::INFINITY, to, ""),
            ]
        };
        Layout::of(blocks, None, None)
    }

    fn of(blocks: impl IntoIterator<Item = Block>, removed: Option<Removed>, inserted: Option<Inserted>) -> Layout {
        Layout {
            blocks: blocks.into_iter().filter(|block| block.to - block.from > SAME_TIME).collect(),
            removed,
            inserted,
        }
    }

    /// `map` laid out as the song is.
    pub(crate) fn tempo(&self, map: &TempoMap) -> TempoMap {
        let blocks = self.blocks.iter().map(|block| {
            let (from, to) = (block.from, block.to);
            (block.at, Stretch::Old { from, to })
        });
        let inserted = self.inserted.map(|inserted| (inserted.at, Stretch::New { like: inserted.like }));
        map.laid_out(blocks.chain(inserted))
    }

    /// The block something starting at `t` is in: none in a removed span.
    pub(crate) fn block_of(&self, t: f64) -> Option<&Block> {
        self.blocks
            .iter()
            .find(|block| t >= block.from - SAME_TIME && t < block.to - SAME_TIME)
    }

    /// Where something starting at `t` lands; none in a removed span. A
    /// time before the song (a pre-roll) stays.
    pub(crate) fn start(&self, t: f64) -> Option<f64> {
        if t < 0.0 {
            return Some(t);
        }
        self.block_of(t).map(|block| block.place(t))
    }

    /// Where the span `[start, end)` lands: from the first to the last of
    /// where its parts go (and a grown section's new bars, for a region
    /// they're in); none when all of it goes.
    pub(crate) fn span(&self, start: f64, end: f64) -> Option<(f64, f64)> {
        let before_the_song = (start < 0.0).then(|| (start, end.min(0.0)));
        let blocks = self.blocks.iter().filter_map(|block| {
            let (from, to) = (start.max(block.from), end.min(block.to));
            (to - from > SAME_TIME).then(|| (block.place(from), block.place(to)))
        });
        let grown = self
            .inserted
            .filter(|inserted| inserted.grows && start <= inserted.like && inserted.like < end)
            .map(|inserted| (inserted.at, inserted.at + inserted.length));
        before_the_song
            .into_iter()
            .chain(blocks)
            .chain(grown)
            .reduce(|(a_start, a_end), (b_start, b_end)| (a_start.min(b_start), a_end.max(b_end)))
    }

    /// The earliest old time anything moves from.
    pub(crate) fn changes_from(&self) -> f64 {
        let moved = self
            .blocks
            .iter()
            .filter(|block| (block.at - block.from).abs() > SAME_TIME)
            .map(|block| block.from);
        let removed = self.removed.iter().map(|removed| removed.from);
        let inserted = self.inserted.iter().map(|inserted| inserted.at);
        moved.chain(removed).chain(inserted).fold(f64::INFINITY, f64::min)
    }
}
