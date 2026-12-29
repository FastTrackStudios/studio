//! What a delay tells a panel of its repeats while it plays: feed
//! `repeats`, [`REPEATS`] rows of [`ROW`] numbers. The first is the sound
//! itself, then its repeats, the earliest first.

/// How many rows there are.
pub const REPEATS: usize = 64;
/// How many numbers a row has.
pub const ROW: usize = 8;
/// What stands for silence, dB.
pub const SILENT_DB: f64 = -120.0;

/// One row, read back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    /// After the sound, ms, left and right.
    pub time_ms: [f64; 2],
    /// Of the sound it repeats, dB, left and right.
    pub level_db: [f64; 2],
    /// How loud what it repeats was, dB (0 is full scale): what is heard of
    /// it now.
    pub lit_db: [f64; 2],
    /// How many times it has been round the loop; 0 the sound itself.
    pub trip: f64,
    /// A placed tap's number (from 1), or 0.
    pub tap: f64,
}

/// The rows of feed `repeats` that are there.
pub fn rows(feed: &[f64]) -> impl Iterator<Item = Shown> + '_ {
    feed.chunks_exact(ROW).filter_map(|row| {
        let &[left, right, level_left, level_right, lit_left, lit_right, trip, tap] = row else {
            return None;
        };
        (left >= 0.0 && right >= 0.0).then_some(Shown {
            time_ms: [left, right],
            level_db: [level_left, level_right],
            lit_db: [lit_left, lit_right],
            trip,
            tap,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_rows_that_are_there_are_read() {
        let feed = [
            0.0, 0.0, 0.0, 0.0, -6.0, -7.0, 0.0, 0.0, 250.0, 258.0, -9.0, SILENT_DB, -12.0, -13.0, 1.0, 2.0, -1.0, -1.0, SILENT_DB,
            SILENT_DB, SILENT_DB, SILENT_DB, 0.0, 0.0,
        ];
        let shown: alloc::vec::Vec<Shown> = rows(&feed).collect();
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[1].time_ms, [250.0, 258.0]);
        assert_eq!((shown[1].trip, shown[1].tap), (1.0, 2.0));
        assert_eq!(rows(&feed[..7]).count(), 0, "a row cut short is none");
    }
}
