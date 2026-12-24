//! With more than one window on one engine, which one its window actions
//! (zoom, framing, mode, the dock) go to: the old `SESSION_WINDOW_TARGET`.
//! The engine's View of its windows: never saved, gone when it stops.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The windows seen, newest last, and the one named to take window actions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WindowTarget {
    #[serde(default)]
    seen: Vec<String>,
    /// None: whichever takes them first.
    #[serde(default)]
    target: Option<String>,
}

impl WindowTarget {
    pub fn seen(&self) -> &[String] {
        &self.seen
    }

    pub fn target(&self) -> Option<&str> {
        self.target.as_deref()
    }

    /// The window targets after `action`, or why it's refused.
    pub fn apply(&self, action: &WindowsAction) -> Result<WindowTarget, WindowsError> {
        let mut next = self.clone();
        match action {
            WindowsAction::NoteWindow { window } => {
                let window = window.trim();
                if window.is_empty() {
                    return Err(WindowsError::Unnamed);
                }
                next.seen.retain(|each| each != window);
                next.seen.push(window.into());
            }
            // A window not seen yet may be named: it takes them once it comes.
            WindowsAction::TargetWindow { window } => {
                next.target = window
                    .as_deref()
                    .map(str::trim)
                    .filter(|window| !window.is_empty())
                    .map(String::from);
            }
        }
        Ok(next)
    }
}

/// As JSON `{"action": "target_window", "window": "main"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum WindowsAction {
    /// A window (by its name, `main` by default) took a window action.
    NoteWindow { window: String },
    /// Send window actions to this window; empty or left out: whichever takes them first.
    TargetWindow {
        #[serde(default)]
        window: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum WindowsError {
    #[error("a window must be named")]
    Unnamed,
}

/// The JSON Schema of [`WindowsAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(WindowsAction)
}
