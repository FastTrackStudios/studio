//! A window's paired venue, read once and kept: the stage is drawn from it
//! every frame, and reading it (`show_import::pairing::venue`) stats the
//! venue's folder each time (a tenth of an idle window's thread). It's
//! read again when the session's link or profile changes (another song,
//! another venue), and a second on, for an edit to its files.

use std::sync::Arc;

/// How often a kept venue is read again for an edit on disk, by the
/// window's clock.
pub const VENUE_EVERY_MS: f64 = 1_000.0;

/// The venue as last read, what it was read for (the show's link and
/// profile), and when.
#[derive(Debug)]
pub struct VenueRead<T = show_import::pairing::Venue> {
    read_for: Option<(String, String)>,
    at: f64,
    venue: Option<Arc<T>>,
}

impl<T> Default for VenueRead<T> {
    fn default() -> Self {
        VenueRead {
            read_for: None,
            at: f64::NEG_INFINITY,
            venue: None,
        }
    }
}

impl<T> VenueRead<T> {
    /// The venue for a show linked to `link` (none: unpaired) with
    /// `profile`, at `now`: the one kept, unless it was read for another
    /// link or profile or [`VENUE_EVERY_MS`] ago, then `read`.
    pub fn of(&mut self, link: Option<&str>, profile: &str, now: f64, read: impl FnOnce() -> Option<Arc<T>>) -> Option<Arc<T>> {
        let read_for = link.map(|link| (link.to_owned(), profile.to_owned()));
        if read_for != self.read_for || now - self.at >= VENUE_EVERY_MS {
            self.venue = if read_for.is_some() { read() } else { None };
            self.read_for = read_for;
            self.at = now;
        }
        self.venue.clone()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// `kept.of` for `link` at `now`, counting the reads in `reads`.
    fn read(kept: &mut VenueRead<&'static str>, link: Option<&str>, now: f64, reads: &Cell<u32>) -> Option<&'static str> {
        kept.of(link, "", now, || {
            reads.set(reads.get() + 1);
            link.map(|_| Arc::new("rig"))
        })
        .map(|venue| *venue)
    }

    /// Frame after frame of one song: one read, the venue kept.
    #[test]
    fn a_song_drawn_frame_after_frame_reads_its_venue_once() {
        let (mut kept, reads) = (VenueRead::default(), Cell::new(0));
        for frame in 0..60 {
            assert_eq!(read(&mut kept, Some("Hall"), f64::from(frame) * 16.0, &reads), Some("rig"));
        }
        assert_eq!(reads.get(), 1);
    }

    /// Another venue (the next song's), and a second on: read again.
    /// Unpaired: nothing, and nothing read.
    #[test]
    fn another_venue_or_a_second_on_reads_it_again() {
        let (mut kept, reads) = (VenueRead::default(), Cell::new(0));
        read(&mut kept, Some("Hall"), 0.0, &reads);
        read(&mut kept, Some("Club"), 16.0, &reads);
        assert_eq!(reads.get(), 2, "another venue");
        read(&mut kept, Some("Club"), 16.0 + VENUE_EVERY_MS, &reads);
        assert_eq!(reads.get(), 3, "a second on");
        assert_eq!(
            kept.of(Some("Club"), "other.ig-profile", 1_100.0, || None),
            None,
            "another profile is read again"
        );
        assert_eq!(read(&mut kept, None, 1_116.0, &reads), None);
        assert_eq!(reads.get(), 3, "unpaired reads nothing");
    }
}
