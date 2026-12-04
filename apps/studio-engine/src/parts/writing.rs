//! Writing automation by hand (automation 07): every touch, from the
//! pointer, a surface, MIDI learn or an agent, goes through the writer
//! (`automation-writer`), which runs the modes' state machine. What it says
//! for the engine is done here (a fader holds the hand's value, trims, glides
//! back, or the strip's own value is set); a finished pass is one project
//! action, so one undo step.
//!
//! Held here: a track's, a send's and the master's volume and pan (their
//! faders). An effect's parameter is written the same way and heard once
//! its slot holds values (#1098); until then its touch writes, unheard
//! while held.

#[allow(unused_imports)]
use crate::*;

use automation_writing::{Effect, Transport as Moved, Writer as _, WritingAction};
use automation_writer::{AutomationWriter, Written};
use parameters::{Address, Holder, ParameterId, strip};
use strip_fader::{Held, Hold};

/// The writer, and what each fader is holding.
pub(crate) struct Writing {
    pub(crate) writer: AutomationWriter,
    holds: Mutex<BTreeMap<FaderOf, Hold>>,
    settings: automation_writing::Writing,
}

impl Default for Writing {
    fn default() -> Writing {
        let settings = automation_writing::Writing::default();
        Writing { writer: AutomationWriter::new(settings), holds: Mutex::default(), settings }
    }
}

/// Whose fader a held parameter is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum FaderOf {
    Track(TrackId),
    Master,
    Send(routing::SendId),
}

/// The fader and which of its two holds (volume 0, pan 1) `address` is.
fn fader_of(address: &Address) -> Option<(FaderOf, usize)> {
    let ParameterId::Name(name) = &address.parameter else { return None };
    let which = match name.as_str() {
        strip::VOLUME => 0,
        strip::PAN => 1,
        _ => return None,
    };
    let fader = match address.holder {
        Holder::Track(track) => FaderOf::Track(TrackId(track)),
        Holder::Master => FaderOf::Master,
        Holder::Send(send) => FaderOf::Send(routing::SendId(send)),
        Holder::Item(_) | Holder::Take { .. } | Holder::Slot(_) | Holder::Project | Holder::Lighting | Holder::Video => return None,
    };
    Some((fader, which))
}

impl Engine {
    /// [`run`](Self::run)'s automation-writing actions.
    pub(crate) fn run_writing(&self, action: &actions::Action, _request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        let actions::Action::AutomationWriting(action) = action else { unreachable!("routed here by `run`") };
        let now = |at: Option<f64>| at.unwrap_or_else(|| self.playhead());
        let writer = &self.writing.writer;
        let answer = match action {
            WritingAction::BeginTouch { address, at } => {
                self.follow_writer();
                let touch = writer.begin(address.clone(), now(*at))?;
                Some(serde_json::to_value(touch).expect("our own values serialize"))
            }
            WritingAction::TouchValue { touch, value, at } => {
                writer.value(*touch, *value, now(*at))?;
                None
            }
            WritingAction::EndTouch { touch, at } => {
                writer.end(*touch, now(*at))?;
                None
            }
            WritingAction::PunchPreview { address, at } => {
                self.follow_writer();
                writer.punch(address.clone(), now(*at))?;
                None
            }
            WritingAction::SetModeOverride { mode } => {
                writer.set_override(*mode);
                None
            }
        };
        self.deliver_writing()?;
        Ok(answer)
    }

    /// The transport moved: the writer hears it (a pass ends at a stop or
    /// a locate; write mode starts on play).
    pub(crate) fn writer_heard(&self, moved: Moved) {
        if moved == Moved::Play {
            self.follow_writer();
        }
        self.writing.writer.transport(moved, self.playhead());
        // A refused write is the project's own refusal, already reported there.
        let _ = self.deliver_writing();
    }

    /// The writer follows the project: its envelopes (armed, as they are
    /// before a pass) and each one's mode in force.
    fn follow_writer(&self) {
        let state = self.project.state();
        let modes: Vec<(Address, automation::Mode)> =
            state.automation.envelopes().iter().map(|envelope| (envelope.target.clone(), state.mode_for(&envelope.target))).collect();
        self.writing.writer.follow(state.automation.clone(), modes);
    }

    /// What the writer has for the engine and the document, done.
    fn deliver_writing(&self) -> Result<(), actions::Refusal> {
        for written in self.writing.writer.take() {
            match written {
                Written::Action(action) => self.project.execute(project::ProjectAction::Automation(action))?,
                Written::Engine { address, effect } => self.held(&address, effect)?,
            }
        }
        Ok(())
    }

    /// One engine effect on the parameter at `address`.
    fn held(&self, address: &Address, effect: Effect) -> Result<(), actions::Refusal> {
        let Some((fader, which)) = fader_of(address) else { return Ok(()) };
        if let Effect::SetControl(value) = effect {
            // Not playing an envelope: the strip's own value is set.
            let strip = match fader {
                FaderOf::Track(track) => mixer::StripId::Track(track),
                FaderOf::Master => mixer::StripId::MASTER,
                FaderOf::Send(_) => return Ok(()),
            };
            let action = if which == 0 { mixer::MixerAction::SetVolume { id: strip, gain: value } } else { mixer::MixerAction::SetPan { id: strip, pan: value } };
            return Ok(self.project.execute(project::ProjectAction::Mixer(action))?);
        }
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let mut holds = self.writing.holds.lock().unwrap_or_else(PoisonError::into_inner);
        let hold = holds.entry(fader).or_default();
        hold.return_frames = (self.writing.settings.return_seconds * f64::from(mix.rate.hz())).round() as u32;
        let slot = if which == 0 { &mut hold.volume } else { &mut hold.pan };
        *slot = match effect {
            Effect::Hold(value) => Held::Value(value),
            Effect::Trim(by) => Held::Trim(by),
            Effect::Release => Held::Free,
            Effect::SetControl(_) | Effect::StartPass | Effect::Record(_) | Effect::RecordHeld | Effect::RecordReturn | Effect::EndPass { .. } | Effect::Punch(_) => {
                return Ok(());
            }
        };
        let hold = *hold;
        let controller = match fader {
            FaderOf::Track(track) => mix.faders.get(&track).map(|fader| &fader.controller),
            FaderOf::Master => Some(&mix.master.controller),
            FaderOf::Send(send) => mix.sends.get(&send).map(|fader| &fader.controller),
        };
        if let Some(controller) = controller {
            controller.hold(hold);
        }
        Ok(())
    }
}
