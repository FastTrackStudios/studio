//! Places a window found in the recordings (breaths, silences, notes that
//! would move), drawn on their tracks before anything is changed.

use arrangement_canvas::{Over, Overlay};
use dioxus::prelude::*;
use theme::current::use_look;
use theme::look::Color;
use theme::pages::Values;
use track::TrackId;

use crate::presence::{Lanes, Place, over};

/// One place found.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub track: TrackId,
    pub start: f64,
    pub end: f64,
    /// Left alone: drawn faint.
    pub left: bool,
    /// A drum marker with no hit under it, at `start`: dragged, it moves by
    /// itself, there being nothing heard to take with it.
    pub marker: Option<timeline_view_model::hits::Marker>,
}

/// The markers among `found` with no hit under them, where they play.
pub(crate) fn lone_markers(found: &[Found]) -> Vec<timeline_view_model::hits::Marker> {
    found.iter().filter_map(|place| place.marker.clone()).collect()
}

/// The most drawn at once: past it they're one another's neighbours.
const DRAWN: usize = 2_000;

fn places(lanes: &Lanes, found: &[Found], (doing, left): (Color, Color)) -> Vec<Over> {
    found
        .iter()
        .take(DRAWN)
        .filter_map(|place| {
            let row = lanes.row(place.track)?;
            let colour = if place.left { left } else { doing };
            let values = Values::new().color("person.color", colour).flag("gesture.drawing", false);
            // At least a hairline, however far out the view is.
            let span = Place::Span {
                start: place.start,
                end: place.end,
                min: 2.0,
            };
            Some(over("razor", values, span, row, 5))
        })
        .collect()
}

/// The places, handed to the canvas as its overlay's third part.
#[component]
pub(crate) fn FoundPlaces(found: ReadSignal<Vec<Found>>, lanes: Lanes, overlay: Overlay) -> Element {
    let look = use_look();
    let colours = (look.chrome.accent, look.chrome.text_dim);
    overlay.set(2, places(&lanes, &found.read(), colours));
    let gone = overlay.clone();
    use_drop(move || gone.set(2, Vec::new()));
    rsx! {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_drawn_along_its_tracks_row_and_one_on_no_row_isnt() {
        let (vocal, gone) = (TrackId(1), TrackId(2));
        let lanes = Lanes {
            rows: vec![(None, 0.0, 20.0), (Some(vocal), 20.0, 60.0)],
            pixels_per_second: 100.0,
            ..Lanes::default()
        };
        let at = |track, left| Found {
            track,
            start: 1.0,
            end: 1.5,
            left,
            marker: None,
        };
        let colours = (Color::rgb(1, 2, 3), Color::rgb(9, 9, 9));
        let drawn = places(&lanes, &[at(vocal, false), at(vocal, true), at(gone, false)], colours);
        assert_eq!(drawn.len(), 2);
        assert_eq!(
            (drawn[0].start, drawn[0].end, drawn[0].top, drawn[0].height),
            (1.0, Some(1.5), 20.0, 60.0)
        );
        assert_ne!(drawn[0].key, drawn[1].key, "one left alone looks it");
    }
}
