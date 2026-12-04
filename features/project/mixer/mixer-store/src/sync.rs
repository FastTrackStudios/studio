//! The one place UI intent becomes engine state: a released drag's value,
//! written once as the gesture's one edit.

use mixer_view_model::{gesture, id_of};

use crate::{Drafts, Execute, Held};

/// The drag on `guid`'s `what` let go: its value (if it moved) written as
/// one edit. A refusal drops the draft, so the control shows the engine's
/// value again.
pub fn commit(execute: Execute, mut drafts: Drafts, guid: &str, what: Held) {
    let Some(value) = drafts.release(guid, what) else { return };
    let Some(id) = id_of(guid) else { return };
    let edit = match what {
        Held::Volume => gesture::set_volume(id, value),
        Held::Pan => gesture::set_pan(id, value),
        Held::Width => gesture::set_width(id, value),
        Held::Trim => match gesture::trim_of(id, value) {
            Some(edit) => edit,
            None => return,
        },
    };
    if let Err(why) = execute.0.call(edit) {
        tracing::warn!("{what:?}: {why}");
        drafts.forget(guid, what);
    }
}
