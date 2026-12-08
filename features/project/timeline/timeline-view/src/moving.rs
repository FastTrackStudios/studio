//! Scroll and zoom (time's and the rows') moved here first, as old Studio's widget did: a wheel
//! notch, a pan or a zoom changes the view this window draws at once (the
//! canvas paints it on its next frame), and the document, which is shared
//! and slower, is told the latest view at most once per round trip. A
//! notch never waits for the document, and the document never falls behind
//! by more than one send.

use timeline::{TimelineAction, View};

/// What of a view a move changes: where it's scrolled, and how far time and
/// the rows are zoomed.
fn place(view: &View) -> (f64, f64, f64, f64) {
    (view.scroll, view.zoom, view.top, view.rows)
}

/// A view move under way.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Moving {
    /// The view as moved here, ahead of the document's.
    local: Option<View>,
    /// What was last sent, until the document has it.
    sent: Option<(f64, f64, f64, f64)>,
}

/// Whether `action` only moves the view (where it's scrolled and zoomed).
pub(crate) fn moves_view(action: &TimelineAction) -> bool {
    matches!(
        action,
        TimelineAction::ScrollTo { .. }
            | TimelineAction::ScrollTracks { .. }
            | TimelineAction::SetZoom { .. }
            | TimelineAction::ZoomAround { .. }
            | TimelineAction::SetRows { .. }
    )
}

impl Moving {
    /// The view to draw, the document's being `document`: where it's
    /// scrolled and zoomed as moved here while a move is ahead of it,
    /// everything else (folds, heights) the document's.
    pub(crate) fn settle(&mut self, document: &View) -> View {
        if self.sent == Some(place(document)) {
            self.sent = None;
        }
        if self.local.as_ref().is_some_and(|local| place(local) == place(document)) {
            self.local = None;
        }
        match &self.local {
            Some(local) => View {
                scroll: local.scroll,
                zoom: local.zoom,
                top: local.top,
                rows: local.rows,
                ..document.clone()
            },
            None => document.clone(),
        }
    }

    /// Move the view, now `current`, by `action`: the view after it, or
    /// none when the timeline refuses it (a zoom out of range).
    pub(crate) fn apply(&mut self, current: &View, action: &TimelineAction) -> Option<View> {
        let timeline = timeline::Timeline {
            view: current.clone(),
            ..timeline::Timeline::default()
        };
        let next = timeline.apply(action).ok()?.view;
        self.local = Some(next.clone());
        Some(next)
    }

    /// What to tell the document now, `document` being what it has: the
    /// view as moved here, when nothing sent is still on its way.
    pub(crate) fn sends(&mut self, document: &View) -> Vec<TimelineAction> {
        let Some(local) = &self.local else { return Vec::new() };
        if self.sent.is_some() || place(local) == place(document) {
            return Vec::new();
        }
        self.sent = Some(place(local));
        let mut actions = Vec::new();
        if local.zoom != document.zoom {
            actions.push(TimelineAction::SetZoom { zoom: local.zoom });
        }
        if local.scroll != document.scroll {
            actions.push(TimelineAction::ScrollTo { at: local.scroll });
        }
        if local.rows != document.rows {
            actions.push(TimelineAction::SetRows { rows: local.rows });
        }
        if local.top != document.top {
            actions.push(TimelineAction::ScrollTracks { top: local.top });
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(scroll: f64, top: f64) -> View {
        View {
            scroll,
            top,
            zoom: 100.0,
            ..View::default()
        }
    }

    #[test]
    fn notches_move_the_view_at_once_and_the_document_hears_one_send_at_a_time() {
        let mut moving = Moving::default();
        let document = view(0.0, 0.0);
        let mut drawn = moving.settle(&document);
        // Three notches before the document hears anything.
        for top in [48.0, 96.0, 144.0] {
            drawn = moving.apply(&drawn, &TimelineAction::ScrollTracks { top }).expect("a scroll");
        }
        assert_eq!(drawn.top, 144.0, "drawn where the notches put it");
        assert_eq!(
            moving.sends(&document),
            [TimelineAction::ScrollTracks { top: 144.0 }],
            "the latest, once"
        );
        assert!(moving.sends(&document).is_empty(), "nothing more while that's on its way");
        // Another notch; the document then catches up with the first send.
        drawn = moving
            .apply(&drawn, &TimelineAction::ScrollTracks { top: 192.0 })
            .expect("a scroll");
        let caught_up = view(0.0, 144.0);
        assert_eq!(moving.settle(&caught_up).top, 192.0, "still drawn where it was moved to");
        assert_eq!(moving.sends(&caught_up), [TimelineAction::ScrollTracks { top: 192.0 }]);
        // Once the document has it all, it's the document's view again.
        let done = view(0.0, 192.0);
        assert_eq!(moving.settle(&done), done);
        assert_eq!(moving, Moving::default());
    }

    #[test]
    fn a_fold_the_document_makes_while_moving_is_kept() {
        let mut moving = Moving::default();
        let document = view(0.0, 0.0);
        moving.apply(&document, &TimelineAction::ScrollTo { at: 5.0 }).expect("a scroll");
        let folded = View {
            folded: vec![track::TrackId(3)],
            ..document
        };
        let drawn = moving.settle(&folded);
        assert_eq!((drawn.scroll, drawn.folded.clone()), (5.0, vec![track::TrackId(3)]));
    }

    #[test]
    fn the_rows_zoom_moves_here_and_is_sent_with_the_rest() {
        let mut moving = Moving::default();
        let document = view(0.0, 0.0);
        let drawn = moving.apply(&document, &TimelineAction::SetRows { rows: 1.5 }).expect("taller");
        let drawn = moving.apply(&drawn, &TimelineAction::ScrollTracks { top: 30.0 }).expect("and down");
        assert_eq!((moving.settle(&document).rows, drawn.rows), (1.5, 1.5), "drawn taller at once");
        assert_eq!(
            moving.sends(&document),
            [TimelineAction::SetRows { rows: 1.5 }, TimelineAction::ScrollTracks { top: 30.0 }],
            "the rows before the scroll they're scrolled at"
        );
        assert!(
            moving.apply(&drawn, &TimelineAction::SetRows { rows: 9.0 }).is_none(),
            "out of range: refused"
        );
    }

    #[test]
    fn only_scrolls_and_zooms_move_the_view_here() {
        assert!(moves_view(&TimelineAction::ZoomAround { factor: 1.25, at: 3.0 }));
        assert!(moves_view(&TimelineAction::SetRows { rows: 2.0 }));
        assert!(!moves_view(&TimelineAction::SetEditCursor { at: 3.0 }));
    }
}
