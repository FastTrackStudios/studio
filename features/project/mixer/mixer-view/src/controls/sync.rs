//! The one place UI intent becomes engine state.
//!
//! Every control writes its in-flight value to [`Drafts`] and renders from
//! there; nothing else talks to the engine about volume. That is deliberate.
//! If each fader pushed its own writes, each would need its own throttle,
//! its own trailing-edge handling and its own idea of when the echo window
//! closes — and a strip of twelve would have twelve timers disagreeing.
//!
//! Here there is one timer, and the whole policy is three lines long.

use std::time::Duration;

use mixer_view_model::{gesture, id_of};

use crate::controls::{Execute, Held, run, use_execute, use_track_store};
use crate::prelude::*;

/// How often drafts are flushed to the engine.
///
/// 30Hz. A drag generates values as fast as the pointer reports, which is
/// invisible in-process and wasteful over a WebSocket; the user cannot see
/// the difference between 30 and 60 writes a second because the *rendering*
/// is not waiting on either — it is already showing the draft.
const FLUSH: Duration = Duration::from_millis(33);

/// Drain every held value to the DAW for as long as this is mounted.
///
/// Mount once, high up — beside
/// [`use_strips`][crate::controls::use_strips].
#[component]
pub fn ControlSync() -> Element {
    let store = use_track_store();
    let execute = use_execute();

    use_future(move || async move {
        let mut drafts = store.drafts();
        loop {
            futures_timer::Delay::new(FLUSH).await;

            let dirty = drafts.take_dirty();
            if dirty.is_empty() {
                // A quiet pass, which is the only safe moment to retire:
                // every released draft has had its final value written, and
                // the echo of that write has had a tick to arrive and be
                // ignored. Retiring at release instead would open the
                // suppression window right when the echo is in flight.
                drafts.retire();
                continue;
            }
            for (guid, what, value) in dirty {
                // Warn rather than retry: the next flush carries the
                // newest value anyway, and a retry queue would replay
                // stale positions after the user has moved on.
                write(execute, &guid, what, value);
            }
        }
    });

    rsx! {}
}

/// The action a held value comes to, handed to `execute`.
fn write(execute: Execute, guid: &str, what: Held, value: f64) {
    let Some(id) = id_of(guid) else { return };
    match what {
        Held::Volume => run(execute, "volume", gesture::set_volume(id, value)),
        Held::Pan => run(execute, "pan", gesture::set_pan(id, value)),
    }
}
