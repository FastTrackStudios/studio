//! Where a set entry's song is, on the song's own timeline (its session's
//! seconds, where its sections, markers and patch changes are).
//!
//! A set plays a song from the entry's start, which needn't be the song's
//! 0: a set that skips a count-in starts the song at its SONGSTART. Where
//! it starts ([`entry_start`]) is found the way the follow table finds it
//! (`arrangement-table`, which Ignition's engine follows Live by): the
//! entry's part of a show kept as one session; else the table's
//! `session_start` for the entry; else the session's SONGSTART marker;
//! else 0.
//!
//! A position comes in one of two frames ([`Frame`]); [`song_seconds`]
//! puts it on the song's timeline:
//! - the song's own: what the show link carries (the leader's engine
//!   playhead in the song's session; `follower`'s `Followed::seconds`),
//!   already through the entry's start: taken as it is (adding the start
//!   again would put She's American 4.1 s late);
//! - the entry's: seconds since the entry began (Signal's own clock
//!   started from the top, an outside player's place in the song): the
//!   entry's start added.

/// Where song positions are counted from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    /// The song's own timeline (its session's seconds).
    Song,
    /// Seconds since the set's entry began the song.
    Entry,
}

/// Where the entry starts its song, on the song's timeline: its `part`'s
/// start (a show kept as one session), else the follow table's
/// `session_start` for it, else the session's SONGSTART marker, else 0.
#[must_use]
pub fn entry_start(part: Option<f64>, table: Option<f64>, song_start: Option<f64>) -> f64 {
    part.or(table).or(song_start).filter(|at| at.is_finite()).unwrap_or(0.0)
}

/// `seconds` in `frame` on the song's timeline, the entry starting the
/// song at `start`.
#[must_use]
pub fn song_seconds(frame: Frame, start: f64, seconds: f64) -> f64 {
    match frame {
        Frame::Song => seconds,
        Frame::Entry => start + seconds,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The recital's two kinds of song (its `recital.arrangement.json` and
    /// sessions): Drive To LA's set entry begins at its session's 0
    /// (`session_start` 0, SONGSTART at 0); She's American's set skips the
    /// count-in, its entry beginning at 4.138 s (the table's
    /// `session_start`, its SONGSTART).
    const DRIVE_TO_LA: f64 = 0.0;
    const SHES_AMERICAN: f64 = 4.137_928_038_052_109_5;

    #[test]
    fn the_entry_starts_at_its_part_else_the_tables_start_else_songstart() {
        assert_eq!(entry_start(None, Some(DRIVE_TO_LA), Some(0.0)), DRIVE_TO_LA);
        assert_eq!(entry_start(None, Some(SHES_AMERICAN), Some(SHES_AMERICAN)), SHES_AMERICAN);
        assert_eq!(entry_start(None, None, Some(SHES_AMERICAN)), SHES_AMERICAN, "no table: SONGSTART");
        assert_eq!(entry_start(Some(90.0), Some(1.0), Some(2.0)), 90.0, "a show's part first");
        assert_eq!(entry_start(None, None, None), 0.0);
    }

    #[test]
    fn the_show_links_seconds_are_the_songs_and_an_entrys_get_its_start() {
        // Followed 40 s into the song: 40 s on its timeline, whatever the entry skipped.
        assert_eq!(song_seconds(Frame::Song, DRIVE_TO_LA, 40.0), 40.0);
        assert_eq!(song_seconds(Frame::Song, SHES_AMERICAN, 40.0), 40.0);
        // 40 s since the entry began: She's American's count-in skipped.
        assert_eq!(song_seconds(Frame::Entry, DRIVE_TO_LA, 40.0), 40.0);
        assert_eq!(song_seconds(Frame::Entry, SHES_AMERICAN, 40.0), SHES_AMERICAN + 40.0);
        assert_eq!(
            song_seconds(Frame::Entry, SHES_AMERICAN, 0.0),
            SHES_AMERICAN,
            "the top of the entry is its SONGSTART"
        );
    }
}
