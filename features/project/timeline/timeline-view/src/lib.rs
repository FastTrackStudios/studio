// Lint debt, moved with the code: old daw-ui allowed `dead_code` and
// `unused` crate-wide (ArrangePreview computes colours and a row lookup it
// no longer draws). Burn down separately.
#![allow(unused)]

//! The arrangement: the ruler, the marker and region lanes, a lane for
//! every track with its items and its envelope lanes, and the track panel
//! beside them, drawn in REAPER's shape; read from the view model's rows
//! (`timeline-view-model`, built from the project and the timeline) and
//! every click, drag and zoom handed, as a contract action, to the one
//! `execute` it's given.
//!
//! Moved from old Studio's `daw-ui` (`6985ad98f`, `kit/daw-ui/src/components`):
//! the arrangement (`arrangement_view`), the track panel (`tcp`), and the
//! toolbars (`toolbars`). The track panel's strip controls are the mixer's
//! (`mixer-view`), as they were daw-ui's one set. What changed is only
//! where the data comes from and where the edits go.
//!
//! **Not moved yet**: old `daw-view-kit` and `kit/timeline`, the painted
//! (Blitz widget) arrangement's canvas, and `views/arrangement`; see the
//! port's report.


pub mod arrangement_view;
mod bands;
mod canvas;
mod moving;
mod geometry;
mod presence;
mod painted;
mod slots;
pub mod tcp;
pub mod toolbars;

mod prelude {
    pub(crate) use dioxus::prelude::*;
}

pub use arrangement_view::{ArrangePreview, ArrangementView, Renders, Waves};
pub use tcp::{EnvcpRow, TrackPanel, TrackRow};

/// What can be pointed at in the arrangement and its track panel, by name:
/// `(phrase, find)`, for a script (`showcase`'s vocabulary). `find` is
/// attribute selectors over the `data-` attributes this crate draws; a
/// `{hole}` in the phrase fills the same hole in `find`. A phrase starting
/// `… ` is a place along the timeline that ends another phrase.
pub const POINTING: &[(&str, &str)] = &[
    ("the arrangement", "[data-lanes]"),
    ("the track panel", "[data-tcp]"),
    ("the track panel of track {track}", "[data-tcp-track][data-track-name={track}]"),
    ("the envelope button of track {track}", "[data-tcp-track][data-track-name={track}] [data-control=envelopes]"),
    ("the hit analysis button of track {track}", "[data-tcp-track][data-track-name={track}] [data-control=hits]"),
    ("the best comp button of track {track}", "[data-tcp-track][data-track-name={track}] [data-control=best-comp]"),
    ("the number of track {track}", "[data-tcp-track][data-track-name={track}] [data-control=number]"),
    ("the name of track {track}", "[data-tcp-track][data-track-name={track}] [data-control=name]"),
    ("the volume knob of track {track}", "[data-tcp-track][data-track-name={track}] [data-control=volume]"),
    ("the pan knob of track {track}", "[data-tcp-track][data-track-name={track}] [data-control=pan]"),
    ("the mute button of track {track}", "[data-tcp-track][data-track-name={track}] [data-control=mute]"),
    ("the solo button of track {track}", "[data-tcp-track][data-track-name={track}] [data-control=solo]"),
    ("the record arm of track {track}", "[data-tcp-track][data-track-name={track}] [data-control=arm]"),
    ("the fx button of track {track}", "[data-tcp-track][data-track-name={track}] [data-control=fx]"),
    ("the empty track panel", "[data-tcp-empty] @ 0.5,0.02"),
    ("the ruler", "[data-ruler]"),
    ("the lane of track {track}", "[data-track][data-track-name={track}]"),
    ("the item {item}", "[data-item][data-item-name={item}]"),
    ("the left edge of the item {item}", "[data-item][data-item-name={item}] [data-edge=start] @ 0.5,0.6"),
    ("the right edge of the item {item}", "[data-item][data-item-name={item}] [data-edge=end] @ 0.5,0.6"),
    ("the fade-in handle of the item {item}", "[data-item][data-item-name={item}] [data-fade=in] @ 0.5,0.5"),
    ("the fade-out handle of the item {item}", "[data-item][data-item-name={item}] [data-fade=out] @ 0.5,0.5"),
    ("the first item of track {track}", "[data-item][data-item-track-name={track}]"),
    ("the selected item {item}", "[data-item][data-item-name={item}][data-selected=true]"),
    ("the time selection", "[data-time-selection]"),
    ("the file {name} in the media browser", "[data-media-browser] [data-media-file={name}]"),
    ("the {name} template in the template browser", "[data-template-browser] [data-template={name}]"),
    ("the tempo lane", "[data-song-band=tempo]"),
    ("the tempo of tempo point {n}", "[data-tempo-point={n}]"),
    ("the meter of tempo point {n}", "[data-signature={n}]"),
    ("the key lane", "[data-song-band=key]"),
    ("the chord lane", "[data-song-band=chords]"),
    ("the chord {name}", "[data-chord={name}]"),
    ("the song key {name}", "[data-key={name}]"),
    ("the {envelope} lane of track {track}", "[data-envelope-lane={envelope}][data-track-name={track}]"),
    ("point {n} of the {envelope} lane of track {track}", "[data-envelope-lane={envelope}][data-track-name={track}] [data-envelope-point={n}]"),
    ("the foot of the {envelope} lane of track {track}", "[data-lane-foot={envelope}][data-track-name={track}]"),
    ("lane {lane} of track {track}", "[data-track][data-track-name={track}] [data-take-lane={lane}]"),
    ("the comp area on lane {lane} of track {track}", "[data-track][data-track-name={track}] [data-comp-area][data-comp-lane={lane}]"),
    ("the razor area on track {track}", "[data-razor][data-track-name={track}]"),
    ("… at bar {bar}", "[data-ruler] [data-bar={bar}]"),
];

/// Someone else's colour, from their hue (0 to 359): what their selection is
/// outlined in and their pointer drawn in (`hsl(hue 70% 60%)`), as the
/// pages are handed it.
#[must_use]
pub fn person_colour(hue: u16) -> ::theme::Color {
    painted::person(hue)
}
