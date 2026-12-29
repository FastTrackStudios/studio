//! Each song's view of the arrangement in a window, for the run of the app:
//! the first time a song is shown (the song open when the app starts, a
//! tab pressed), the view fits the whole song across the lanes (`z x`'s
//! frame, [`crate::keys::zoom::fit`]; a part of a show, its stretch); a
//! song shown again is as this window left it, zoomed and scrolled by hand
//! or not.
//!
//! Kept here, not in the session: a window's view never leaves the window
//! (`timeline::View`), and each song's session copy is a new one each time
//! it's shown, its view the default. So a set's views last as long as the
//! app; a song opened on its own has its last one put back
//! ([`SongViews::put_back`], `crate::kept_view`).
//!
//! A song's view that is still its fit is fitted again when the lanes
//! change width (a window made fullscreen after it opened: the stage desk's
//! are); one a hand moved is left as the hand left it. The song growing
//! (an item dragged past its end) zooms it out only when the window's Zoom
//! preferences ask a drag to zoom the time axis ([`Growing::Followed`]),
//! and it never zooms back in (the owner, 2026-12-17).
//!
//! The window asks, each frame, [`SongViews::remember`] with the view now
//! (before it follows a song switch: the copy it swaps in has a new view),
//! then [`SongViews::follow`] with the song shown, which says where to put
//! the view.

use std::collections::HashMap;

use crate::keys::zoom::{Framed, Lanes, fit};

/// Which song a view is of: a setlist's entry, or none (a session opened
/// on its own).
pub type Key = Option<setlist::EntryId>;

/// How many frames in a row a view put after a switch must hold: a song's
/// copy arriving (its view the default) can move it after it's put.
pub const HOLD_FRAMES: u32 = 30;

/// What a song's view is: its fit (the span across the lanes as they are
/// now, fitted again when they widen: the span the fit settled on, none
/// while it settles), or where a hand left it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kept {
    Fit(Option<(f64, f64)>),
    Hand(Framed),
}

/// What a fitted view does when the song grows past the span it was
/// fitted to: stays as it is (by default), or zooms out to take it in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Growing {
    #[default]
    Held,
    Followed,
}

/// The span a fit shows: the one it settled on (`held`), taking in what
/// the song spans `now` only when `growing` follows it, and never less.
fn fitted_span(held: Option<(f64, f64)>, now: (f64, f64), growing: Growing) -> (f64, f64) {
    match (held, growing) {
        (None, _) => now,
        (Some(held), Growing::Held) => held,
        (Some((start, end)), Growing::Followed) => (start.min(now.0), end.max(now.1)),
    }
}

/// The song shown, each song's view, the view last put (a view moved from
/// it, not by a new copy, was moved by a hand), and how many frames in a
/// row a view put after a switch has held.
#[derive(Debug, Default)]
pub struct SongViews {
    shown: Option<Key>,
    kept: HashMap<Key, Kept>,
    put: Option<Framed>,
    /// Frames held since the switch; none once it's held [`HOLD_FRAMES`].
    settling: Option<u32>,
    growing: Growing,
    /// The items last looked through, and where the last of them ends.
    ends: Option<(item::Items, f64)>,
}

impl SongViews {
    /// The view now, of the song shown (before a switch swaps its copy):
    /// moved from the view put, a hand moved it, and it's the song's.
    pub fn remember(&mut self, now: Framed) {
        if self.settling.is_none()
            && let Some(shown) = self.shown
            && self.put.is_none_or(|put| !put.near(&now))
        {
            self.kept.insert(shown, Kept::Hand(now));
            self.put = None;
        }
    }

    /// Another song came into the window. One opened on its own has no key
    /// but none, as the one before it: that one's view isn't this one's.
    pub fn another_song(&mut self) {
        self.kept.remove(&None);
        if self.shown == Some(None) {
            self.put = None;
            self.settling = Some(0);
        }
    }

    /// The song opened on its own is as it was left the last time it was
    /// open here (`crate::kept_view`): where a hand left it, or fitted.
    pub fn put_back(&mut self, left: Option<Framed>) {
        self.kept.insert(None, left.map_or(Kept::Fit(None), Kept::Hand));
        if self.shown == Some(None) {
            self.put = None;
            self.settling = Some(0);
        }
    }

    /// Whether a hand moved the view of the song opened on its own.
    #[must_use]
    pub fn by_hand(&self) -> bool {
        matches!(self.kept.get(&None), Some(Kept::Hand(_)))
    }

    /// What a fitted view does as the song grows, from now on.
    pub fn grow(&mut self, growing: Growing) {
        self.growing = growing;
    }

    /// The song `key` is shown, its span `span` (seconds: the whole song,
    /// or its part of a show; none while its session hasn't arrived), the
    /// view `now`, the lanes as last drawn (none before they are): the view
    /// to put the window at, if it isn't there.
    pub fn follow(&mut self, key: Key, span: Option<(f64, f64)>, now: Framed, lanes: Option<&Lanes>) -> Option<Framed> {
        if self.shown != Some(key) {
            self.shown = Some(key);
            self.put = None;
            self.settling = Some(0);
        }
        // While a switch settles: moved from what was put, and not back to a
        // new copy's view, a hand moved it.
        let default = Framed::of(&timeline::View::default());
        if self.settling.is_some() && self.put.is_some_and(|put| !put.near(&now)) && !default.near(&now) {
            self.kept.insert(key, Kept::Hand(now));
            (self.put, self.settling) = (None, None);
            return None;
        }
        let to = match self.kept.get(&key).copied().unwrap_or(Kept::Fit(None)) {
            Kept::Hand(left) if self.settling.is_some() => left,
            // Left by a hand, and there: nothing to put.
            Kept::Hand(_) => return None,
            // The whole span across, worked out again each frame: the
            // song's session arrives over a few, the window is resized.
            Kept::Fit(held) => {
                let span = fitted_span(held, span?, self.growing);
                if held.is_some() {
                    self.kept.insert(key, Kept::Fit(Some(span)));
                }
                fit(now, lanes?, Some(span), None)
            }
        };
        if to.near(&now) {
            self.put = Some(to);
            if let Some(held) = self.settling {
                self.settling = (held + 1 < HOLD_FRAMES).then_some(held + 1);
                if self.settling.is_none() && !matches!(self.kept.get(&key), Some(Kept::Hand(_))) {
                    self.kept.insert(key, Kept::Fit(span));
                }
            }
            None
        } else {
            if let Some(held) = self.settling.as_mut() {
                *held = 0;
            }
            self.put = Some(to);
            Some(to)
        }
    }

    /// What the song shown spans: its part of a show, else from 0 to where it
    /// ends (`z x`'s span); none while its session is empty (not arrived yet).
    /// Asked every frame: its items are looked through only when they changed.
    pub fn span_of(&mut self, part: Option<(f64, f64)>, project: &project::ProjectState) -> Option<(f64, f64)> {
        use timeline_view_model::commands::{items_end, marks_end};
        let arrived = !project.items.all().is_empty() || !project.marks.regions().is_empty() || !project.marks.markers().is_empty();
        if !arrived || part.is_some() {
            return part.filter(|_| arrived);
        }
        let end = match &self.ends {
            Some((items, end)) if items.shares(&project.items) => *end,
            _ => {
                let end = items_end(&project.items);
                self.ends = Some((project.items.clone(), end));
                end
            }
        };
        Some((0.0, marks_end(&project.marks).max(end)))
    }

    /// Whether a view is still being put after a switch.
    #[must_use]
    pub fn settling(&self) -> bool {
        self.settling.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Key = Some(setlist::EntryId(1));
    const TWO: Key = Some(setlist::EntryId(2));

    fn lanes() -> Lanes {
        Lanes {
            width: 1000.0,
            height: 400.0,
            rows: Vec::new(),
        }
    }

    fn view(zoom: f64, scroll: f64) -> Framed {
        Framed {
            zoom,
            scroll,
            top: 0.0,
            rows: 1.0,
        }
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

    /// A song opened again: as it was left the last time, before its first
    /// frame or once it arrived; one never moved fits, a set's never asks.
    #[test]
    fn a_song_opened_on_its_own_is_where_it_was_left() {
        let mut views = SongViews::default();
        views.put_back(Some(view(120.0, 31.0)));
        assert_eq!(
            settle(&mut views, None, (0.0, 100.0), fresh()),
            view(120.0, 31.0),
            "before it's shown"
        );
        assert!(views.by_hand());
        views.another_song();
        assert_eq!(
            settle(&mut views, None, (0.0, 50.0), fresh()),
            view(20.0, 0.0),
            "one never opened here fits"
        );
        assert!(!views.by_hand());
        views.put_back(Some(view(300.0, 7.0)));
        assert_eq!(
            settle(&mut views, None, (0.0, 50.0), view(20.0, 0.0)),
            view(300.0, 7.0),
            "after it arrived"
        );
        views.put_back(None);
        assert_eq!(
            settle(&mut views, None, (0.0, 50.0), view(300.0, 7.0)),
            view(20.0, 0.0),
            "left as fitted: fitted again"
        );
        assert!(!views.by_hand());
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
        assert!(
            views.follow(ONE, Some((0.0, 200.0)), hand, Some(&lanes())).is_none(),
            "the hand's view is left alone"
        );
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
    fn a_song_opened_after_another_fits_though_that_one_was_zoomed() {
        let mut views = SongViews::default();
        settle(&mut views, None, (0.0, 200.0), fresh());
        let hand = view(240.0, 31.5);
        views.remember(hand);
        // Ctrl+O: the window's view stays as it was when the song is swapped.
        views.another_song();
        let two = settle(&mut views, None, (0.0, 120.0), hand);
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
        assert_eq!(
            views.follow(ONE, Some((0.0, 200.0)), fresh(), Some(&lanes())),
            Some(fitted),
            "moved: put again"
        );
    }
}

#[cfg(test)]
mod widened {
    use super::*;

    fn lanes(width: f64) -> Lanes {
        Lanes {
            width,
            height: 400.0,
            rows: Vec::new(),
        }
    }

    /// Frames of the window doing as it's told, the lanes `width` wide: the view.
    fn run(views: &mut SongViews, key: Key, width: f64, mut now: Framed, frames: u32) -> Framed {
        for _ in 0..frames {
            views.remember(now);
            if let Some(to) = views.follow(key, Some((0.0, 200.0)), now, Some(&lanes(width))) {
                now = to;
            }
        }
        now
    }

    #[test]
    fn a_fitted_song_fits_again_when_its_lanes_widen_and_a_hands_view_doesnt() {
        let key = Some(setlist::EntryId(1));
        let mut views = SongViews::default();
        let fresh = Framed::of(&timeline::View::default());
        let narrow = run(&mut views, key, 1000.0, fresh, HOLD_FRAMES * 2);
        assert!((narrow.zoom * 200.0 - 1000.0).abs() < 1.0);
        // Made fullscreen: twice as wide.
        let wide = run(&mut views, key, 2000.0, narrow, 3);
        assert!((wide.zoom * 200.0 - 2000.0).abs() < 1.0, "fitted again: {wide:?}");
        // Zoomed by hand, then narrower again: the hand's.
        let hand = Framed { zoom: 33.0, ..wide };
        let after = run(&mut views, key, 1000.0, hand, 3);
        assert_eq!(after, hand);
    }
}

#[cfg(test)]
mod hand {
    use super::*;

    #[test]
    fn a_hand_zooming_while_the_fit_is_held_keeps_its_zoom() {
        let lanes = Lanes {
            width: 1000.0,
            height: 400.0,
            rows: Vec::new(),
        };
        let key = Some(setlist::EntryId(1));
        let mut views = SongViews::default();
        let fresh = Framed::of(&timeline::View::default());
        let fitted = views.follow(key, Some((0.0, 200.0)), fresh, Some(&lanes)).expect("fit");
        assert!(
            views.follow(key, Some((0.0, 200.0)), fitted, Some(&lanes)).is_none(),
            "held a frame"
        );
        let hand = Framed {
            zoom: 240.0,
            scroll: 3.5,
            ..fitted
        };
        views.remember(hand);
        assert!(
            views.follow(key, Some((0.0, 200.0)), hand, Some(&lanes)).is_none(),
            "the hand's, left alone"
        );
        assert!(!views.settling());
        assert!(views.follow(key, Some((0.0, 200.0)), hand, Some(&lanes)).is_none());
    }
}

#[cfg(test)]
mod grown {
    use super::*;

    const KEY: Key = Some(setlist::EntryId(1));

    /// Frames of the window doing as it's told, the song spanning `end`
    /// seconds: the view.
    fn run(views: &mut SongViews, end: f64, mut now: Framed, frames: u32) -> Framed {
        let lanes = Lanes {
            width: 1000.0,
            height: 400.0,
            rows: Vec::new(),
        };
        for _ in 0..frames {
            views.remember(now);
            if let Some(to) = views.follow(KEY, Some((0.0, end)), now, Some(&lanes)) {
                now = to;
            }
        }
        now
    }

    fn fitted(growing: Growing) -> (SongViews, Framed) {
        let mut views = SongViews::default();
        views.grow(growing);
        let now = run(&mut views, 200.0, Framed::of(&timeline::View::default()), HOLD_FRAMES * 2);
        (views, now)
    }

    #[test]
    fn a_fitted_song_grown_by_a_drag_keeps_its_zoom_by_default() {
        let (mut views, now) = fitted(Growing::Held);
        assert_eq!(run(&mut views, 400.0, now, 3), now);
    }

    #[test]
    fn followed_a_fitted_song_zooms_out_as_it_grows_and_never_back_in() {
        let (mut views, now) = fitted(Growing::Followed);
        let out = run(&mut views, 400.0, now, 3);
        assert!((out.zoom * 400.0 - 1000.0).abs() < 1.0, "out to take it in: {out:?}");
        assert_eq!(run(&mut views, 200.0, out, 3), out, "dragged back: no zoom in");
    }
}
