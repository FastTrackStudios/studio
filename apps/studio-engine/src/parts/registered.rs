//! The features an app's assembly registers ([`engine_part::Part`]): the
//! registry, the routes to it, and what a part sees of the engine
//! ([`engine_part::Core`]).

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError, RwLockReadGuard};

use engine_part::{Core, Part, PartName};
use project::Project as _;

use crate::Engine;

/// The parts registered, as read.
pub(crate) type Parts<'a> = RwLockReadGuard<'a, BTreeMap<PartName, Arc<dyn Part>>>;

impl Engine {
    /// Give the engine a feature: its actions run there from now on. An
    /// app's assembly registers each it has, before anyone asks.
    pub fn register(&self, part: Arc<dyn Part>) {
        self.parts.write().unwrap_or_else(PoisonError::into_inner).insert(part.name(), part);
    }

    /// Whether the feature `name` is registered.
    #[must_use]
    pub fn has_part(&self, name: PartName) -> bool {
        self.parts().contains_key(name)
    }

    pub(crate) fn parts(&self) -> Parts<'_> {
        self.parts.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// [`run`](Self::run)'s route to a part: `action` run there, or refused
    /// by name when this app hasn't registered it.
    pub(crate) fn run_part(&self, name: PartName, action: &actions::Action) -> Result<Option<serde_json::Value>, actions::Refusal> {
        let part = self.parts().get(name).cloned();
        match part {
            Some(part) => part.run(self, action),
            None => Err(engine_part::not_in_this_app(action, name)),
        }
    }
}

impl Core for Engine {
    fn state(&self) -> project::ProjectState {
        self.project.state()
    }

    fn song_title(&self) -> String {
        Engine::song_title(self)
    }

    fn playhead(&self) -> f64 {
        Engine::playhead(self)
    }
}
