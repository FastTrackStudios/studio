//! Where the views' project comes from, and where their edits go: a desk in
//! memory, a running session's copy, a song on another computer.

use project::ProjectState;
use timeline::Timeline;

use crate::{Edit, Refusal, gesture::PointerAt, people::Someone};

/// What the transport bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Shown {
    pub playing: bool,
    pub looping: bool,
}

/// Where a view's project, timeline and transport come from, and where
/// its edits go.
pub trait Source {
    fn project(&self) -> &ProjectState;
    fn timeline(&self) -> &Timeline;
    /// The playhead at `now_ms` on the window's clock, in seconds.
    fn playhead(&self, now_ms: f64) -> f64;
    fn shown(&self) -> Shown;
    /// Apply one edit: the one way the view changes anything.
    fn execute(&mut self, edit: Edit, now_ms: f64) -> Result<(), Refusal>;
    /// What an undo here would take back and a redo make again
    /// ([`project::HistoryAction`], executed like any edit), by name.
    fn steps(&self) -> [Option<String>; 2] {
        [None, None]
    }
    /// A drag begins or ends: what it does is one step.
    fn hold(&mut self, on: bool) {
        let _ = on;
    }
    /// Once a frame: take in whatever arrived from elsewhere.
    fn tick(&mut self, now_ms: f64) {
        let _ = now_ms;
    }
    /// The pointer over the arrangement, or none when it left.
    fn pointer(&mut self, at: Option<PointerAt>) {
        let _ = at;
    }
    /// What this person is in the middle of in the arrangement, and the
    /// tool the pointer would take up: their presence.
    fn gesture(&mut self, tool: timeline::Tool, gesture: Option<timeline::Gesture>) {
        let _ = (tool, gesture);
    }
    /// Everyone else here and what each is doing, at `now_ms`.
    fn people(&mut self, now_ms: f64) -> Vec<Someone> {
        let _ = now_ms;
        Vec::new()
    }
    /// Who this person is.
    fn me(&self) -> Someone {
        Someone {
            name: "You".into(),
            initials: "YO".into(),
            is_me: true,
            ..Someone::default()
        }
    }
}
