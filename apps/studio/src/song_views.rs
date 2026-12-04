//! Each song's view of the arrangement in a window, for the run of the app:
//! the first time a song is shown (the song open when the app starts, a
//! tab pressed), the view fits the whole song across the lanes (`z x`'s
//! frame, [`crate::keys::zoom::fit`]; a part of a show, its stretch); a
//! song shown again is as this window left it, zoomed and scrolled by hand
//! or not.
//!
//! Kept here, not in the session: a window's view never leaves the window
//! (`timeline::View`), and each song's session copy is a new one each time
//! it's shown, its view the default. So the views last as long as the app.
//!
//! The window asks, each frame, [`SongViews::remember`] with the view now
//! (before it follows a song switch: the copy it swaps in has a new view),
//! then [`SongViews::follow`] with the song shown, which says where to put
//! the view until it holds there.

use std::collections::HashMap;

use crate::keys::zoom::{Framed, Lanes, fit};

/// Which song a view is of: a setlist's entry, or none (a session opened
/// on its own).
pub type Key = Option<setlist::EntryId>;

/// How many frames in a row the view must hold where it was put before
/// it's left to the hand: a song's copy arriving (its view the default)
/// can move it after it's put.
pub const HOLD_FRAMES: u32 = 30;

/// What a song shown is to have.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Want {
    /// Fit the song: its whole span across the lanes.
    Fit,
    /// As it was left.
    Restore(Framed),
}

/// A view being put: what the song is to have, the view last put, and for
/// how many frames in a row it's held.
#[derive(Debug, Clone, Copy)]
struct Putting {
    want: Want,
    put: Option<Framed>,
    held: u32,
}

/// The song shown, each song's view as it was left, and a view still to
/// put.
#[derive(Debug, Default)]
pub struct SongViews {
    shown: Option<Key>,
    kept: HashMap<Key, Framed>,
    pending: Option<Putting>,
}

impl SongViews {
    /// The view now, of the song shown: kept as it was left (unless a view
    /// is still being put).
    pub fn remember(&mut self, now: Framed) {
        if self.pending.is_none()
            && let Some(shown) = self.shown
        {
            self.kept.insert(shown, now);
        }
    }

    /// The song `key` is shown, its span `span` (seconds: the whole song,
    /// or its part of a show; none while its session hasn't arrived), the
    /// view `now`, the lanes as last drawn (none before they are): the view
    /// to put the window at, if it isn't there yet.
    pub fn follow(&mut self, key: Key, span: Option<(f64, f64)>, now: Framed, lanes: Option<&Lanes>) -> Option<Framed> {
        if self.shown != Some(key) {
            self.shown = Some(key);
            let want = self.kept.get(&key).map_or(Want::Fit, |kept| Want::Restore(*kept));
            self.pending = Some(Putting { want, put: None, held: 0 });
        }
        let putting = self.pending?;
        // Moved since it was put, and not back to a new copy's view: a hand
        // zoomed or scrolled it. The hand's view is the song's.
        let default = Framed::of(&timeline::View::default());
        if putting.put.is_some_and(|put| !put.near(&now)) && !default.near(&now) {
            self.pending = None;
            self.kept.insert(key, now);
            return None;
        }
        let to = match putting.want {
            Want::Restore(kept) => kept,
            // The whole span across: worked out again each frame until it
            // holds (the song's session arrives over a few).
            Want::Fit => fit(now, lanes?, Some(span?), None),
        };
        if to.near(&now) {
            if putting.held + 1 >= HOLD_FRAMES {
                self.pending = None;
                self.kept.insert(key, now);
            } else {
                self.pending = Some(Putting { put: Some(to), held: putting.held + 1, ..putting });
            }
            None
        } else {
            self.pending = Some(Putting { put: Some(to), held: 0, ..putting });
            Some(to)
        }
    }

    /// Whether a view is still being put.
    #[must_use]
    pub fn settling(&self) -> bool {
        self.pending.is_some()
    }
}

/// What the song shown spans: its part of a show, else from 0 to where it
/// ends (`z x`'s span); none while its session is empty (not arrived yet).
#[must_use]
pub fn span_of(part: Option<(f64, f64)>, project: &project::ProjectState) -> Option<(f64, f64)> {
    let arrived = !project.items.all().is_empty() || !project.marks.regions().is_empty() || !project.marks.markers().is_empty();
    arrived.then(|| part.unwrap_or((0.0, crate::keys::zoom::song_end(project))))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Key = Some(setlist::EntryId(1));
    const TWO: Key = Some(setlist::EntryId(2));

    fn lanes() -> Lanes {
        Lanes { width: 1000.0, height: 400.0, rows: Vec::new() }
    }

    fn view(zoom: f64, scroll: f64) -> Framed {
        Framed { zoom, scroll, top: 0.0, rows: 1.0 }
    }

    /// A new copy's view: the timeline's default.
    fn fresh() -> Framed {
        Framed::of(&timeline::View::default())
    }

    /// Follow `key` until it holds, the window doing what it's told: the
    /// view it comes to. `now` is the view after the switch (a new copy's);
    /// the frame that switches remembered the view before it, as the window
    /// does, so this one only remembers on the frames after.
    fn settle(views: &mut SongViews, key: Key, span: (f64, f64), mut now: Framed) -> Framed {
        for frame in 0..HOLD_FRAMES * 3 {
            if frame > 0 {
                views.remember(now);
            }
            if let Some(to) = views.follow(key, Some(span), now, Some(&lanes())) {
                now = to;
            }
            if !views.settling() {
                return now;
            }
        }
        panic!("never held");
    }

    #[test]
    fn a_song_shown_first_fits_across_the_lanes() {
        let mut views = SongViews::default();
        let at = settle(&mut views, ONE, (0.0, 200.0), fresh());
        assert!((at.zoom * 200.0 - 1000.0).abs() < 1.0 && at.scroll == 0.0, "{at:?}");
    }

    #[test]
    fn a_part_of_a_show_fits_its_stretch() {
        let mut views = SongViews::default();
        let at = settle(&mut views, ONE, (3846.0, 4173.0), fresh());
        assert!((at.zoom * 327.0 - 1000.0).abs() < 1.0 && at.scroll == 3846.0, "{at:?}");
    }

    #[test]
    fn a_view_left_by_hand_is_as_it_was_when_its_song_comes_back() {
        let mut views = SongViews::default();
        settle(&mut views, ONE, (0.0, 200.0), fresh());
        // Zoomed and scrolled by hand, then the next song (its copy's view the default).
        let hand = view(240.0, 31.5);
        views.remember(hand);
        assert!(views.follow(ONE, Some((0.0, 200.0)), hand, Some(&lanes())).is_none(), "the hand's view is left alone");
        views.remember(hand);
        settle(&mut views, TWO, (0.0, 120.0), fresh());
        let back = settle(&mut views, ONE, (0.0, 200.0), fresh());
        assert_eq!(back, hand);
    }

    #[test]
    fn a_song_never_shown_fits_though_others_were_zoomed() {
        let mut views = SongViews::default();
        settle(&mut views, ONE, (0.0, 200.0), fresh());
        views.remember(view(500.0, 10.0));
        let two = settle(&mut views, TWO, (0.0, 120.0), view(500.0, 10.0));
        assert!((two.zoom * 120.0 - 1000.0).abs() < 1.0 && two.scroll == 0.0, "{two:?}");
    }

    #[test]
    fn nothing_is_put_before_the_lanes_are_drawn_or_the_song_arrives() {
        let mut views = SongViews::default();
        assert_eq!(views.follow(ONE, Some((0.0, 200.0)), fresh(), None), None);
        assert_eq!(views.follow(ONE, None, fresh(), Some(&lanes())), None);
        assert!(views.settling(), "still to fit");
        assert!(views.follow(ONE, Some((0.0, 200.0)), fresh(), Some(&lanes())).is_some());
    }

    #[test]
    fn a_song_shown_again_while_its_view_is_put_is_fitted_once_its_copy_moves_it() {
        // The copy arriving puts the view back to the default: put again.
        let mut views = SongViews::default();
        let fitted = views.follow(ONE, Some((0.0, 200.0)), fresh(), Some(&lanes())).expect("fit");
        assert!(views.follow(ONE, Some((0.0, 200.0)), fitted, Some(&lanes())).is_none());
        assert_eq!(views.follow(ONE, Some((0.0, 200.0)), fresh(), Some(&lanes())), Some(fitted), "moved: put again");
    }
}

#[cfg(test)]
mod hand {
    use super::*;

    #[test]
    fn a_hand_zooming_while_the_fit_is_held_keeps_its_zoom() {
        let lanes = Lanes { width: 1000.0, height: 400.0, rows: Vec::new() };
        let key = Some(setlist::EntryId(1));
        let mut views = SongViews::default();
        let fresh = Framed::of(&timeline::View::default());
        let fitted = views.follow(key, Some((0.0, 200.0)), fresh, Some(&lanes)).expect("fit");
        assert!(views.follow(key, Some((0.0, 200.0)), fitted, Some(&lanes)).is_none(), "held a frame");
        let hand = Framed { zoom: 240.0, scroll: 3.5, ..fitted };
        views.remember(hand);
        assert!(views.follow(key, Some((0.0, 200.0)), hand, Some(&lanes)).is_none(), "the hand's, left alone");
        assert!(!views.settling());
        assert!(views.follow(key, Some((0.0, 200.0)), hand, Some(&lanes)).is_none());
    }
}
