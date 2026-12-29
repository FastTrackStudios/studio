//! The arrangement turns its page while a song plays, as REAPER does: the
//! playhead leaving the picture brings the next stretch in, from its left.
//!
//! Only a playhead that was in the picture is followed: scroll away from it
//! to look at something else, and the view is yours until it's in the
//! picture again. Nothing moves under a hand: a drag going on is left alone.

/// Where the playhead comes to, of the picture's width, once turned: what
/// was just played is still seen.
const LEAD: f64 = 0.04;

/// The stretch of the song in the picture, seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Page {
    pub from: f64,
    pub across: f64,
}

impl Page {
    fn shows(&self, at: f64) -> bool {
        (self.from..self.from + self.across).contains(&at)
    }
}

/// The playhead as it was on the last frame it played in.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PageTurn {
    was: Option<f64>,
}

impl PageTurn {
    /// A frame: the playhead `at` (none: stopped), the picture `page` now,
    /// the song shown, `song` from and to. Where to scroll to, if the page
    /// turns. A song just started is looked at where it plays.
    pub fn turn(&mut self, at: Option<f64>, page: Page, song: (f64, f64)) -> Option<f64> {
        let was = std::mem::replace(&mut self.was, at);
        let at = at?;
        let followed = was.is_none_or(|was| page.shows(was));
        let turns = followed && !page.shows(at) && (song.0..song.1).contains(&at);
        turns.then(|| (at - page.across * LEAD).max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SONG: (f64, f64) = (0.0, 200.0);

    fn page(from: f64) -> Page {
        Page { from, across: 10.0 }
    }

    /// Played from `at` a frame at a time, the window doing as it's told:
    /// where its picture starts after `seconds`.
    fn played(turning: &mut PageTurn, mut from: f64, at: f64, seconds: f64) -> f64 {
        for frame in 0..(seconds * 60.0) as u32 {
            let now = at + f64::from(frame) / 60.0;
            from = turning.turn(Some(now), page(from), SONG).unwrap_or(from);
        }
        from
    }

    #[test]
    fn the_page_turns_as_the_playhead_leaves_it_and_not_before() {
        let mut turning = PageTurn::default();
        assert_eq!(played(&mut turning, 20.0, 22.0, 7.9), 20.0);
        let next = played(&mut turning, 20.0, 29.9, 0.5);
        assert!((29.0..30.0).contains(&next), "the next page: {next}");
        let last = played(&mut turning, next, 30.4, 25.0);
        assert!(page(last).shows(55.0), "page after page: {last}");
    }

    #[test]
    fn a_view_scrolled_away_is_left_until_the_playhead_is_in_it_again() {
        let mut turning = PageTurn::default();
        played(&mut turning, 20.0, 22.0, 1.0);
        assert_eq!(played(&mut turning, 80.0, 23.0, 30.0), 80.0, "looking at something else");
        assert_eq!(played(&mut turning, 50.0, 53.0, 6.0), 50.0, "back in the picture");
        assert!(played(&mut turning, 50.0, 59.0, 2.0) > 59.0, "and followed");
    }

    #[test]
    fn play_shows_where_it_plays_and_a_jump_is_followed() {
        let mut turning = PageTurn::default();
        assert!(
            page(played(&mut turning, 20.0, 120.0, 0.1)).shows(120.0),
            "started out of the picture"
        );
        // A loop going round, a marker pressed.
        assert!(page(played(&mut turning, 119.6, 40.0, 0.1)).shows(40.0));
    }

    #[test]
    fn stopped_or_past_the_song_nothing_moves() {
        let mut turning = PageTurn::default();
        assert_eq!(turning.turn(None, page(20.0), SONG), None);
        turning.turn(Some(199.9), page(195.0), SONG);
        assert_eq!(turning.turn(Some(205.1), page(195.0), SONG), None, "the song rings out");
        // Near the start there's nothing left of it to show.
        assert_eq!(PageTurn::default().turn(Some(0.1), page(20.0), SONG), Some(0.0));
    }
}
