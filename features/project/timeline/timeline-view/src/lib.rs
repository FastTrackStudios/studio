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

mod agent_pointer;
mod arrangement_menu;

/// The window knows which hosted editor was last moved. Read only when
/// the user opens the menu, without subscribing every track to touches.
#[derive(Clone, Copy)]
pub struct LastTouchedMenu(pub dioxus::prelude::Callback<(), Vec<mixer_view_model::list::Row>>);
/// Parameters available to a strip, resolved by the window
/// only while its effect chooser is open.
#[derive(Clone, Copy)]
pub struct StripParameters(pub dioxus::prelude::Callback<mixer::StripId, Vec<(String, automation::AutomationAction)>>);
/// The arrangement and mixer share the same held values and punch action.
#[derive(Clone, Copy)]
pub struct PreviewMenu {
    pub previews: dioxus::prelude::Callback<mixer::StripId, Vec<mixer_view_model::list::Row<mixer_view_model::inserts::Ask>>>,
    pub punch: dioxus::prelude::Callback<mixer_view_model::inserts::Ask>,
}
pub mod arrangement_view;
pub mod builder;
mod canvas;
mod clip_menu;
mod cut_name;
mod drop_preview;
mod fingers;
mod found;
mod geometry;
mod inside;
mod levelled;
mod meter;
mod new_track;
mod presence;
mod reasons;
mod score;
mod slots;
pub mod snap_controls;
mod song_bands;
mod stars;
pub mod tcp;
pub mod toolbars;
pub mod zoom_sliders;

mod prelude {
    pub(crate) use dioxus::prelude::*;
}

pub use agent_pointer::{AgentPointer, Pointed, PointerInput};
pub use arrangement_view::{AddEffect, ArrangementView, ItemPictures, LookProfile, PictureMaker, ProjectProp, Renders, Waves};
pub use arrangement_view::{Driver, lanes_for};
pub use clip_menu::Inspector as ItemProperties;
pub use found::Found;
pub use inside::{InItem, Inside};
pub use meter::{ArrangementMeter, ArrangementReport};
pub use new_track::NewTrackBelow;
pub use reasons::Reasons;
pub use tcp::{EnvcpRow, TrackPanel, TrackRow};

/// What can be pointed at in the arrangement and its track panel, by name:
/// `(phrase, find)`, for a script (`showcase`'s vocabulary). `find` is
/// attribute selectors over the `data-` attributes this crate draws; what
/// the arrangement's canvas paints has no element, and is found by the
/// anchors it publishes (`tool::Geometry`), each an element `data-anchor`
/// its kind and `data-<field>` each field, inside its parent anchor
/// (`headless_window::with_anchors`). A `{hole}` in the phrase fills the same
/// hole in `find`. A phrase starting `… ` is a place along the timeline
/// that ends another phrase.
pub const POINTING: &[(&str, &str)] = &[
    ("the arrangement", "[data-lanes]"),
    ("the track panel", "[data-anchor=tcp]"),
    ("the track panel of track {track}", "[data-anchor=tcp-row][data-name={track}]"),
    (
        "the envelope button of track {track}",
        "[data-anchor=tcp-row][data-name={track}] [data-area=envelopes]",
    ),
    (
        "the hit analysis button of track {track}",
        "[data-anchor=tcp-row][data-name={track}] [data-area=hits]",
    ),
    (
        "the best comp button of track {track}",
        "[data-anchor=tcp-row][data-name={track}] [data-area=best-comp]",
    ),
    (
        "the number of track {track}",
        "[data-anchor=tcp-row][data-name={track}] [data-area=number]",
    ),
    (
        "the name of track {track}",
        "[data-anchor=tcp-row][data-name={track}] [data-area=name]",
    ),
    (
        "the volume knob of track {track}",
        "[data-anchor=tcp-row][data-name={track}] [data-area=volume]",
    ),
    (
        "the pan knob of track {track}",
        "[data-anchor=tcp-row][data-name={track}] [data-area=pan]",
    ),
    (
        "the mute button of track {track}",
        "[data-anchor=tcp-row][data-name={track}] [data-area=mute]",
    ),
    (
        "the solo button of track {track}",
        "[data-anchor=tcp-row][data-name={track}] [data-area=solo]",
    ),
    (
        "the record arm of track {track}",
        "[data-anchor=tcp-row][data-name={track}] [data-area=arm]",
    ),
    (
        "the fx button of track {track}",
        "[data-anchor=tcp-row][data-name={track}] [data-area=fx]",
    ),
    ("the empty track panel", "[data-anchor=tcp-empty] @ 0.5,0.02"),
    ("the ruler", "[data-anchor=ruler]"),
    ("the lane of track {track}", "[data-anchor=lane][data-name={track}]"),
    ("the item {item}", "[data-anchor=item][data-name={item}]"),
    // By what kind it is (`lighting`): an item named by what it plays (a
    // lighting item, `Chorus · Wash +2`) found whatever it plays.
    ("the {kind} item", "[data-anchor=item][data-kind={kind}]"),
    (
        "the left edge of the {kind} item",
        "[data-anchor=item][data-kind={kind}] [data-area=start] @ 0.5,0.6",
    ),
    (
        "the left edge of the item {item}",
        "[data-anchor=item][data-name={item}] [data-area=start] @ 0.5,0.6",
    ),
    (
        "the right edge of the item {item}",
        "[data-anchor=item][data-name={item}] [data-area=end] @ 0.5,0.6",
    ),
    (
        "the fade-in handle of the item {item}",
        "[data-anchor=item][data-name={item}] [data-area=fade-in] @ 0.5,0.5",
    ),
    (
        "the fade-out handle of the item {item}",
        "[data-anchor=item][data-name={item}] [data-area=fade-out] @ 0.5,0.5",
    ),
    ("the first item of track {track}", "[data-anchor=item][data-track-name={track}]"),
    (
        "the selected item {item}",
        "[data-anchor=item][data-name={item}][data-selected=true]",
    ),
    ("the time selection", "[data-anchor=time-selection]"),
    (
        "the file {name} in the media browser",
        "[data-media-browser] [data-media-file={name}]",
    ),
    (
        "the {name} template in the template browser",
        "[data-template-browser] [data-template={name}]",
    ),
    ("the tempo lane", "[data-anchor=band][data-band=tempo]"),
    ("the tempo of tempo point {n}", "[data-area=tempo][data-number={n}]"),
    ("the meter of tempo point {n}", "[data-area=signature][data-number={n}]"),
    ("the region {name}", "[data-anchor=region][data-name={name}]"),
    ("the marker {name}", "[data-anchor=marker][data-name={name}]"),
    ("the key lane", "[data-anchor=band][data-band=key]"),
    ("the chord lane", "[data-anchor=band][data-band=chords]"),
    (
        "the {envelope} lane of track {track}",
        "[data-anchor=envelope-lane][data-name={envelope}][data-track-name={track}]",
    ),
    (
        "point {n} of the {envelope} lane of track {track}",
        "[data-anchor=envelope-lane][data-name={envelope}][data-track-name={track}] [data-area=point][data-index={n}]",
    ),
    (
        "the foot of the {envelope} lane of track {track}",
        "[data-anchor=envelope-lane][data-name={envelope}][data-track-name={track}] [data-area=foot]",
    ),
    (
        "lane {lane} of track {track}",
        "[data-anchor=lane][data-name={track}] [data-anchor=take-lane][data-number={lane}]",
    ),
    (
        "the comp area on lane {lane} of track {track}",
        "[data-anchor=lane][data-name={track}] [data-anchor=comp-area][data-number={lane}]",
    ),
    (
        "the razor area on track {track}",
        "[data-anchor=lane][data-name={track}] [data-anchor=razor]",
    ),
    ("… at bar {bar}", "[data-anchor=ruler] [data-anchor=bar][data-bar={bar}]"),
];

/// Someone else's colour, from their hue (0 to 359): what their selection is
/// outlined in and their pointer drawn in (`hsl(hue 70% 60%)`), as the
/// pages are handed it.
#[must_use]
pub fn person_colour(hue: u16) -> ::theme::Color {
    timeline_lanes::painted::person(hue)
}

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub struct PrintPath(pub dioxus::prelude::Callback<track::TrackId>);

/// Opens the window that takes the song's tempo from its recording.
#[derive(Clone, Copy)]
pub struct RecordedTempo(pub dioxus::prelude::Callback<()>);

/// The window's commands, for the arrangement's menus: run as their keys run
/// them, or where the menu was asked for.
#[derive(Clone, Copy)]
pub struct MenuCommands {
    pub run: dioxus::prelude::Callback<(key_bindings::Command, Option<timeline_view_model::clip_menu::Here>)>,
    /// The keys a command is bound to, as a person says them.
    pub keys: dioxus::prelude::Callback<key_bindings::Command, Option<String>>,
    /// How many tracks what's been copied or cut is from.
    pub holds: dioxus::prelude::Callback<(), usize>,
}

/// Makes a new track as the window does: a context the app provides; none:
/// it's an edit as any other.
#[derive(Clone, Copy)]
pub struct MakeTrack(pub dioxus::prelude::Callback<timeline_view_model::gesture::NewTrack>);

/// A new track waiting for its first laid-out row, to be scrolled to and
/// named.
#[derive(Clone, Copy)]
pub struct NewTrack(pub dioxus::prelude::Signal<Option<track::TrackId>>);
