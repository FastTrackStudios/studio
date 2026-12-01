//! Folder visibility shared by track panels, the arrange canvas, and mixer.
//! Which folders are shut is the timeline's View state (`timeline::View`'s
//! `folded`); which strips that leaves is the view model's
//! (`mixer_view_model::visible`).

use dioxus::prelude::*;
use track::TrackId;

/// The folders a panel draws shut when it has no timeline to read them
/// from: a window may provide this signal to synchronize its panels, and a
/// standalone panel owns its own.
pub fn use_folder_state() -> Signal<Vec<TrackId>> {
    let local = use_signal(Vec::new);
    try_consume_context::<Signal<Vec<TrackId>>>().unwrap_or(local)
}
