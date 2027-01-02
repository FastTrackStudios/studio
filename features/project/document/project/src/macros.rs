//! Turning a macro that moves more than its own chain: another track's
//! effect, a fader, a pan. A chain can only set what it holds
//! (`signal::Chain::turned`); the project sets the rest, in the same step.

use alloc::string::String;
use alloc::vec::Vec;

use effect_chains::{EffectChains, EffectsAction, EffectsError, Owner};
use mixer::{MixerAction, MixerError, Strip, StripId};
use parameters::{Address, Holder, Normalized, names, strip};
use signal::{ChainAction, MacroTarget};
use track::TrackId;

use crate::{ProjectError, ProjectState};

/// Setting one parameter a macro moves outside its chain.
enum Write {
    Block(EffectsAction),
    Strip(MixerAction),
}

/// The strip a chain's owner is heard through, if it has one.
fn strip_of(owner: Owner) -> Option<StripId> {
    match owner {
        Owner::Track(track) | Owner::Input(track) => Some(track.into()),
        Owner::Master => Some(StripId::MASTER),
        Owner::Item(_) | Owner::Monitoring | Owner::Mastering => None,
    }
}

impl ProjectState {
    /// The envelopes on the macro knobs of `owner`'s chain still on the same
    /// knobs as `before`: a knob's address is its place in the chain, which
    /// another added, moved or taken away changes. One whose knob is gone
    /// goes.
    pub(crate) fn follow_macros(&mut self, before: &EffectChains, owner: Owner) {
        let holder = match owner {
            Owner::Track(track) => Holder::Track(track.0),
            Owner::Master => Holder::Master,
            Owner::Input(_) | Owner::Item(_) | Owner::Monitoring | Owner::Mastering => return,
        };
        let on = |address: &Address| {
            let number = names::macro_number(&address.parameter).filter(|_| address.holder == holder)?;
            Some(usize::from(number) - 1)
        };
        if !self.automation.envelopes().iter().any(|envelope| on(&envelope.target).is_some()) {
            return;
        }
        let knobs = |chains: &EffectChains| -> Vec<String> {
            let chain = chains.chain(owner);
            chain
                .map(|chain| chain.macros.iter().map(|knob| knob.name.clone()).collect())
                .unwrap_or_default()
        };
        let (was, now) = (knobs(before), knobs(&self.effects));
        let renamed = was.len() == now.len() && was.iter().zip(&now).filter(|(was, now)| was != now).count() == 1;
        if was == now || renamed {
            return;
        }
        let to = |address: &Address| {
            // One that was never there waits for its knob.
            let Some(name) = on(address).and_then(|at| was.get(at)) else {
                return Some(address.clone());
            };
            let at = now.iter().position(|knob| knob == name)?;
            let number = u8::try_from(at + 1).ok()?;
            Some(Address::new(holder, names::macro_knob(number)))
        };
        self.automation = self.automation.moved_targets(to);
    }

    /// The strip `target`, of a macro of `owner`'s chain, is a control of.
    fn strip_moved(&self, owner: Owner, target: &MacroTarget) -> Option<(StripId, Strip)> {
        let id = match target.on {
            None => strip_of(owner)?,
            Some(signal::Owner::Track(track)) => TrackId(track).into(),
            Some(signal::Owner::Master) => StripId::MASTER,
            Some(signal::Owner::Input(_) | signal::Owner::Item(_) | signal::Owner::Monitoring | signal::Owner::Mastering) => return None,
        };
        let strip = match id {
            StripId::Track(track) => self.tracks.get(track).map(|_| self.mixer.strip(track))?,
            StripId::Master(_) => self.mixer.master,
        };
        Some((id, strip))
    }

    /// What the parameter a macro of `owner`'s chain moves is on now, in
    /// plain units, wherever it is: `None` when it isn't there, when the
    /// block has no value written (it's on its default), or for a control no
    /// macro moves.
    #[must_use]
    pub fn macro_reads(&self, owner: Owner, target: &MacroTarget) -> Option<f64> {
        if target.is_strip() {
            let (_, now) = self.strip_moved(owner, target)?;
            return match target.param.as_str() {
                strip::VOLUME => Some(now.gain),
                strip::PAN => Some(now.pan),
                strip::WIDTH => Some(now.width),
                _ => None,
            };
        }
        // A block's number is one effect's in the whole project, so where it
        // was when the macro was made doesn't matter.
        let (_, _, block) = self.effects.block(target.block.parse().ok()?)?;
        block.is_on(&target.param)
    }

    /// The edits that set what a macro of `owner`'s chain moves outside it.
    fn macro_writes(&self, owner: Owner, target: &MacroTarget, value: f64) -> Option<Write> {
        if target.is_strip() {
            let (id, _) = self.strip_moved(owner, target)?;
            return Some(Write::Strip(match target.param.as_str() {
                strip::VOLUME => MixerAction::SetVolume { id, gain: value },
                strip::PAN => MixerAction::SetPan { id, pan: value },
                strip::WIDTH => MixerAction::SetWidth { id, width: value },
                _ => return None,
            }));
        }
        let (owner, layer, block) = self.effects.block(target.block.parse().ok()?)?;
        let (layer, block) = (layer.into(), block.id.clone());
        let action = if target.param == signal::BYPASS {
            ChainAction::BypassBlock {
                layer,
                block,
                bypass: value >= 0.5,
            }
        } else {
            ChainAction::SetBlockParameter {
                layer,
                block,
                parameter: target.param.clone(),
                value,
            }
        };
        Some(Write::Block(EffectsAction { owner, action }))
    }

    /// The project with macro `name` of `owner`'s chain turned to `value`,
    /// with everything it moves. A locked fader stays where it is; a macro
    /// that moves nothing else is refused for it.
    pub(crate) fn turn_macro(&self, owner: Owner, name: &str, value: Normalized) -> Result<ProjectState, ProjectError> {
        let chain = self.effects.chain(owner).ok_or(EffectsError::NoSuchChain { owner })?;
        let was = chain.macros.iter().find(|knob| knob.name == name).map(|knob| knob.value);
        let locked = |target: &MacroTarget| {
            target.is_strip()
                && target.param == strip::VOLUME
                && self.strip_moved(owner, target).is_some_and(|(_, strip)| strip.volume_locked)
        };
        let turned = chain
            .turned(name, value, |target| {
                if locked(target) {
                    return None;
                }
                // There, with nothing written: on the default its middle was
                // taken at, or where the knob left it.
                let left = self
                    .macro_writes(owner, target, 0.0)
                    .map(|_| target.value_at(was.unwrap_or_default()));
                self.macro_reads(owner, target).or(left)
            })
            .map_err(EffectsError::from)?;
        let knob = turned.chain.macros.iter().find(|knob| knob.name == name).expect("it was turned");
        if !knob.targets.is_empty() && knob.targets.iter().all(locked) {
            return Err(MixerError::Locked.into());
        }
        let outside: Vec<Write> = turned
            .outside
            .iter()
            .filter_map(|(target, value)| self.macro_writes(owner, target, *value))
            .collect();
        let own = EffectsAction {
            owner,
            action: ChainAction::ReplaceChain { chain: turned.chain },
        };
        let mut next = self.clone();
        next.effects = self.effects.apply(&own, |_| true)?;
        for write in outside {
            match write {
                Write::Block(action) => next.effects = next.effects.apply(&action, |_| true)?,
                Write::Strip(action) => next.mixer = next.mixer.apply(&self.tracks, &action)?,
            }
        }
        Ok(next)
    }
}
