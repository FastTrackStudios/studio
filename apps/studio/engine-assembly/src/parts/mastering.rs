//! The song through its mastering section (`mastering.*`): playback beside
//! the mix at one loudness, a copy for an export at its own level.

#[allow(unused_imports)]
use crate::*;

use effect_slot::mastering::Controller;
use mastering_section::Heard;

/// How a mix goes through the song's mastering section.
#[derive(Default)]
pub(crate) enum Mastered {
    /// Not at all: none of its effects is made.
    #[default]
    Out,
    /// Beside the mix, one or the other heard (`on`) without the graph
    /// changing: from the first time it's asked for until another song is
    /// open. Its node's controller, while there's something in the section.
    Played { on: bool, node: Option<Controller> },
    /// The whole mix, at its own level: a copy made for an export.
    Printed,
}

impl Mastered {
    pub(crate) fn placed(&self) -> Option<project_graph::Mastering> {
        match self {
            Mastered::Out => None,
            Mastered::Played { .. } => Some(project_graph::Mastering::Compared),
            Mastered::Printed => Some(project_graph::Mastering::Printed),
        }
    }

    pub(crate) fn put_in(&mut self, controller: Controller) {
        if let Mastered::Played { on, node } = self {
            controller.hear(*on);
            *node = Some(controller);
        }
    }

    pub(crate) fn taken_out(&mut self) {
        if let Mastered::Played { node, .. } = self {
            *node = None;
        }
    }

    /// Hear it or not. Whether the graph has to follow: it's put in the
    /// first time it's wanted.
    fn hear(&mut self, wanted: bool) -> bool {
        match self {
            Mastered::Played { on, node } => {
                *on = wanted;
                if let Some(controller) = node {
                    controller.hear(wanted);
                }
                false
            }
            Mastered::Out if wanted => {
                *self = Mastered::Played { on: true, node: None };
                true
            }
            Mastered::Out | Mastered::Printed => false,
        }
    }

    fn heard(&self) -> Heard {
        match self {
            Mastered::Played { on, node } => Heard {
                on: *on,
                louder_db: node.as_ref().and_then(Controller::louder_db),
            },
            Mastered::Out | Mastered::Printed => Heard::default(),
        }
    }
}

impl Engine {
    /// Whether playback goes through the mastering section, and how much
    /// louder that makes it. None while the mix is being changed.
    pub fn mastering_heard(&self) -> Option<Heard> {
        match self.mix.try_lock() {
            Ok(mix) => Some(mix.mastering.heard()),
            Err(std::sync::TryLockError::Poisoned(mix)) => Some(mix.into_inner().mastering.heard()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }

    /// [`run`](Self::run)'s mastering actions: each answers with how the
    /// song is played now.
    pub(crate) fn run_mastering(&self, action: &actions::Action, _request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        let actions::Action::Mastering(action) = action else {
            unreachable!("routed here by `run`")
        };
        let project = self.project.state();
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let on = mix.mastering.heard().on;
        let wanted = mastering_section::after(on, &project.effects, *action).map_err(actions::Refusal::Mastering)?;
        if mix.mastering.hear(wanted) {
            mix.follow(&project);
        }
        Ok(Some(serde_json::to_value(mix.mastering.heard()).expect("our own values serialize")))
    }
}
