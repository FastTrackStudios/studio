//! Where a control's edits go.
//!
//! Old Studio's controls each found their track through `daw_control`
//! (is there a DAW, what is the current project, find the track by guid,
//! act on it). Here every edit is an action ([`Edit`]), worked out by a
//! pure function in the view model (`mixer_view_model::gesture`), and the
//! one place it goes is the `execute` the mixer was given, held in context
//! as [`Execute`]. A control says what it wants and nothing else:
//!
//! ```ignore
//! run(execute, "solo", gesture::toggle_solo(&strip));
//! ```

use mixer_view_model::{Edit, Refusal};

use dioxus::prelude::*;

/// The one function every edit goes to: whoever holds the document and
/// the timeline runs it, and says why it was refused.
#[derive(Clone, Copy, PartialEq)]
pub struct Execute(pub Callback<Edit, Result<(), Refusal>>);

impl Execute {
    /// An `execute` that takes every edit and does nothing: what a control
    /// drawn with no mixer around it (a test, a design sheet) is given.
    pub fn nowhere() -> Execute {
        Execute(Callback::new(|_: Edit| Ok(())))
    }
}

/// The mixer's `execute`, from context; one that does nothing when a
/// control is drawn on its own.
pub fn use_execute() -> Execute {
    use_hook(|| try_consume_context::<Execute>().unwrap_or_else(Execute::nowhere))
}

/// Hand `edit` to `execute`, and say so if it was refused. A control has
/// already drawn what it pressed (or waits for the state that confirms
/// it), so there is nothing to do with a refusal but report it.
pub fn run(execute: Execute, what: &'static str, edit: impl Into<Option<Edit>>) {
    let Some(edit) = edit.into() else { return };
    if let Err(why) = execute.0.call(edit) {
        tracing::warn!("{what}: {why}");
    }
}
