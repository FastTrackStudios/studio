//! What a macro moves, one by one: its effect's own controls, with the
//! stretch the macro sweeps.

use effect_chains::{EffectsAction, Owner};
use mixer::{MixerAction, StripId};
use parameters::{Holder, Normalized, Parameter, strip};
use project::{ProjectAction, ProjectState};
use signal::{ChainAction, MacroTarget};

use crate::Sets;
use crate::bands::EQ;
use crate::library::effect_of;
use crate::page::Cell;

/// Of an EQ's band, those a hand reaches for, by a band's own names.
const OF_A_BAND: [&str; 5] = [
    eq::id::BAND_GAIN,
    eq::id::BAND_FREQ,
    eq::id::BAND_Q,
    eq::id::BAND_DYN_RANGE,
    eq::id::BAND_DYN_THRESHOLD,
];
const OF_A_CUT: [&str; 2] = [eq::id::BAND_FREQ, eq::id::BAND_SLOPE];

/// One control behind a macro.
#[derive(Debug, Clone, PartialEq)]
pub struct Detail {
    /// Whose: another track's, when the macro reaches there.
    pub owner: Owner,
    /// Its effect's layer and id; empty for a strip's own control.
    pub layer: String,
    pub block: String,
    pub parameter: Parameter,
    /// In the parameter's own unit.
    pub now: f64,
    /// Where the macro takes it, from the knob at 0 to the knob at 1.
    /// `None`: the macro leaves it alone.
    pub swept: Option<[f64; 2]>,
}

impl Detail {
    /// Its name among its effect's.
    #[must_use]
    pub fn id(&self) -> String {
        signal::parameter_key(&self.parameter.id)
    }

    /// Where it is, 0 to 1.
    #[must_use]
    pub fn at(&self) -> f64 {
        self.parameter.normalize(self.now).get()
    }

    /// The sweep, 0 to 1 each.
    #[must_use]
    pub fn swept_at(&self) -> Option<[f64; 2]> {
        self.swept.map(|ends| ends.map(|end| self.parameter.normalize(end).get()))
    }

    #[must_use]
    pub fn text(&self) -> String {
        self.parameter.text(self.now)
    }

    /// Setting it to `at`, 0 to 1. The macro follows by itself: its middle
    /// moves here with its next turn.
    #[must_use]
    pub fn set(&self, at: f64) -> Option<ProjectAction> {
        self.set_to(self.parameter.plain(Normalized::new(at)))
    }

    /// Setting it to `value`, in its own unit.
    #[must_use]
    pub fn set_to(&self, value: f64) -> Option<ProjectAction> {
        if !self.block.is_empty() {
            let action = ChainAction::SetBlockParameter {
                layer: self.layer.clone(),
                block: self.block.clone(),
                parameter: self.id(),
                value,
            };
            let owner = self.owner;
            return Some(EffectsAction { owner, action }.into());
        }
        let id = match self.owner {
            Owner::Track(track) => StripId::Track(track),
            Owner::Master => StripId::MASTER,
            Owner::Input(_) | Owner::Item(_) | Owner::Monitoring | Owner::Mastering => return None,
        };
        let action = match self.id().as_str() {
            strip::VOLUME => MixerAction::SetVolume { id, gain: value },
            strip::PAN => MixerAction::SetPan { id, pan: value },
            strip::WIDTH => MixerAction::SetWidth { id, width: value },
            _ => return None,
        };
        Some(action.into())
    }
}

impl Sets {
    /// What `cell`, a macro of `owner`'s, moves; and after those the other
    /// controls of the effect it shows, the ones reached for first. None
    /// while that isn't there or on.
    #[must_use]
    pub fn details(&self, project: &ProjectState, owner: Owner, cell: &Cell) -> Vec<Detail> {
        if cell.is_waiting() {
            return Vec::new();
        }
        let is_switched = |target: &&MacroTarget| target.apart && target.min.to_bits() == target.max.to_bits();
        let moved = cell.knob.targets.iter().filter(|target| !is_switched(target));
        let mut details: Vec<Detail> = moved.filter_map(|target| self.moved_detail(project, owner, target)).collect();
        let Some(shown) = cell.shown else { return details };
        let Some((of, layer, block)) = project.effects.block(shown.block.0) else {
            return details;
        };
        let effect = effect_of(block).unwrap_or_default();
        let others: Vec<String> = match shown.band {
            Some(band) if effect == EQ => {
                let is_cut = cell.knob.origin == crate::LOW_CUT;
                let names = if is_cut { &OF_A_CUT[..] } else { &OF_A_BAND[..] };
                names.iter().map(|id| eq::band_id(id, band)).collect()
            }
            _ => self.first_of(effect).to_vec(),
        };
        for id in others {
            let is_there = details.iter().any(|detail| detail.block == block.id && detail.id() == id);
            let more = self.parameter(effect, &id).filter(|_| !is_there);
            details.extend(more.and_then(|(_, parameter)| {
                Some(Detail {
                    owner: of,
                    layer: layer.to_owned(),
                    block: block.id.clone(),
                    parameter: parameter.clone(),
                    now: self.value(block, &id)?,
                    swept: None,
                })
            }));
        }
        details
    }

    fn moved_detail(&self, project: &ProjectState, owner: Owner, target: &MacroTarget) -> Option<Detail> {
        let swept = Some([f64::from(target.min), f64::from(target.max)]);
        if target.is_strip() {
            return Some(Detail {
                owner: target.on.map_or(owner, Owner::from),
                layer: String::new(),
                block: String::new(),
                parameter: strip::describe(Holder::Master, &target.param)?,
                now: project.macro_reads(owner, target)?,
                swept,
            });
        }
        let (of, layer, block) = project.effects.block(target.block.parse().ok()?)?;
        let (_, parameter) = self.parameter(effect_of(block)?, &target.param)?;
        Some(Detail {
            owner: of,
            layer: layer.to_owned(),
            block: block.id.clone(),
            parameter: parameter.clone(),
            now: self.value(block, &target.param)?,
            swept,
        })
    }
}
