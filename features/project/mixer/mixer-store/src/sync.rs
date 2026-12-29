//! The one place UI intent becomes engine state: a released drag's value,
//! written once as the gesture's one edit.

use mixer_view_model::{Edit, gesture, id_of};

use crate::{Drafts, Execute, Held};

/// The drag on `guid`'s `what` let go: its value (if it moved) written as
/// one edit. A refusal drops the draft, so the control shows the engine's
/// value again.
pub fn commit(execute: Execute, mut drafts: Drafts, guid: &str, what: Held) {
    let Some(value) = drafts.release(guid, what) else { return };
    let Some(edit) = written(guid, what, value) else { return };
    commit_group(execute, drafts, edit, what, &[guid.to_owned()]);
}

/// The edit that writes `value` to `guid`'s `what`.
#[must_use]
pub fn written(guid: &str, what: Held, value: f64) -> Option<Edit> {
    use mixer_view_model::hit::Drag;
    let drag = match what {
        Held::Volume => Drag::Volume,
        Held::Pan => Drag::Pan,
        Held::Width => Drag::Width,
        Held::Trim => Drag::Trim,
        Held::Send(id) => Drag::Send(id),
    };
    gesture::set(drag, id_of(guid)?, value)
}

/// `edit` run as the end of one drag of `what`, drawn on every strip of
/// `guids` (the one held and its group): their drafts let go together, all
/// dropped if it's refused.
pub fn commit_group(execute: Execute, mut drafts: Drafts, edit: Edit, what: Held, guids: &[String]) {
    for guid in guids {
        drafts.release(guid, what);
    }
    if let Err(why) = execute.0.call(edit) {
        tracing::warn!("{what:?}: {why}");
        for guid in guids {
            drafts.forget(guid, what);
        }
    }
}
