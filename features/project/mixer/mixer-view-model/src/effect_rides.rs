//! An effect's knobs under automation: what the envelopes on its parameters
//! say now ([`Moving`]), and which of a window's edits are a ride to be
//! written while the song plays rather than the block's own values
//! ([`ridden`]). An envelope holds a parameter normalized.

use effect_chains::EffectsAction;
use parameters::{Address, Holder, Normalized, Parameter, ParameterId};
use project::ProjectState;
use signal::ChainAction;

/// Where an envelope puts a parameter, by the id it's under.
pub type Played = Vec<(ParameterId, f64)>;

/// The envelopes on one effect's parameters, in seconds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Moving(Vec<(ParameterId, Vec<curve::Point>)>);

impl Moving {
    /// Those that play on block `block`.
    #[must_use]
    pub fn on(project: &ProjectState, block: u64) -> Moving {
        let its = project.automation.envelopes().iter().filter(|envelope| {
            envelope.target.holder == Holder::Slot(block)
                && envelope.target.parameter != ParameterId::Number(automation::SLOT_BYPASS)
                && project.plays(envelope)
        });
        Moving(
            its.map(|envelope| {
                let points = automation::flatten_in_seconds(envelope, &project.automation_items, &project.tempo);
                (envelope.target.parameter.clone(), points)
            })
            .collect(),
        )
    }

    /// Whether none plays: it shows its own values wherever the song is.
    #[must_use]
    pub fn none(&self) -> bool {
        self.0.is_empty()
    }

    /// Where each is at `seconds`.
    #[must_use]
    pub fn at(&self, seconds: f64) -> Played {
        let at = |(id, points): &(ParameterId, Vec<curve::Point>)| Some((id.clone(), curve::value_at(points, seconds)?));
        self.0.iter().filter_map(at).collect()
    }
}

/// `values` (plain, one a parameter of `parameters`) with those `played`
/// where their envelopes put them.
pub fn show(parameters: &[Parameter], values: &mut [f64], played: &Played) {
    for (id, at) in played {
        let place = parameters.iter().position(|each| each.id == *id).or(match id {
            ParameterId::Number(place) => usize::try_from(*place).ok(),
            ParameterId::Name(_) => None,
        });
        let known = place.and_then(|place| Some((parameters.get(place)?, values.get_mut(place)?)));
        if let Some((parameter, value)) = known {
            *value = parameter.plain(Normalized::new(*at));
        }
    }
}

/// `edits`, made while the song plays, as what a hand rides (each parameter
/// whose track writes it, and its value, normalized) and what's left for
/// the document. `parameters` are those of a block, by its number.
#[must_use]
pub fn ridden(
    project: &ProjectState,
    edits: Vec<EffectsAction>,
    parameters: &dyn Fn(u64) -> Vec<Parameter>,
) -> (Vec<(Address, f64)>, Vec<EffectsAction>) {
    let mut rides = Vec::new();
    // Whether `value` of `key` on `block` is written, and its ride taken.
    let mut ride = |block: &str, key: &str, value: f64| {
        let Ok(block) = block.parse::<u64>() else { return false };
        let known = parameters(block);
        let Some(parameter) = known.iter().find(|each| signal::parameter_key(&each.id) == key) else {
            return false;
        };
        // One whose envelope is under its place, as an older song has it.
        let place = known
            .iter()
            .position(|each| each.id == parameter.id)
            .and_then(|at| u32::try_from(at).ok());
        let named = Address::new(Holder::Slot(block), parameter.id.clone());
        let placed = place.map(|place| Address::new(Holder::Slot(block), ParameterId::Number(place)));
        let address = placed.filter(|placed| project.automation.on(placed).is_some()).unwrap_or(named);
        let written = parameter.automatable && crate::modes::is_written(project, &address);
        if written {
            rides.push((address, parameter.normalize(value).get()));
        }
        written
    };
    let left = edits
        .into_iter()
        .filter_map(|EffectsAction { owner, action }| {
            let action = match action {
                ChainAction::SetBlockParameter {
                    layer,
                    block,
                    parameter,
                    value,
                } => (!ride(&block, &parameter, value)).then_some(ChainAction::SetBlockParameter {
                    layer,
                    block,
                    parameter,
                    value,
                }),
                ChainAction::EditBlock {
                    layer,
                    block,
                    mut changes,
                    editor,
                } => {
                    let any = !changes.is_empty();
                    changes.retain(|(key, value)| !ride(&block, key, *value));
                    (!any || !changes.is_empty() || editor.is_some()).then_some(ChainAction::EditBlock {
                        layer,
                        block,
                        changes,
                        editor,
                    })
                }
                other => Some(other),
            };
            Some(EffectsAction { owner, action: action? })
        })
        .collect();
    (rides, left)
}

#[cfg(test)]
mod tests {
    use automation::{AutomationAction, Envelope, EnvelopeId, Mode, ModeOwner};
    use effect_chains::Owner;
    use signal::{Block, BlockKind};
    use track::{Track, TrackId};

    use super::*;

    const DRIVE: &str = "drive";

    fn parameters() -> Vec<Parameter> {
        let ranged = |id: &str| Parameter::new(id, id, parameters::Unit::Number { decimals: 1 }, 0.0, 20.0, 5.0);
        vec![
            ranged("mix"),
            ranged(DRIVE),
            Parameter {
                automatable: false,
                ..ranged("quality")
            },
        ]
    }

    fn song(mode: Mode) -> ProjectState {
        let song = ProjectState::from_parts([Track::new(TrackId(1), "Bass")], []);
        let block = Block::new(
            "7",
            BlockKind::from_processor(&plugin_host::PluginId::parse("fts:test").expect("an id"), "Test"),
        );
        let chain = signal::Chain::serial("Bass", vec![block]);
        let set = EffectsAction {
            owner: Owner::Track(TrackId(1)),
            action: ChainAction::ReplaceChain { chain },
        };
        let mode = AutomationAction::SetTrackMode {
            owner: ModeOwner::Track(TrackId(1)),
            mode,
        };
        song.apply_all(&[set.into(), mode.into()]).expect("allowed")
    }

    fn turned(changes: &[(&str, f64)]) -> Vec<EffectsAction> {
        let changes = changes.iter().map(|(key, value)| ((*key).to_owned(), *value)).collect();
        let action = ChainAction::EditBlock {
            layer: "Main".into(),
            block: "7".into(),
            changes,
            editor: None,
        };
        vec![EffectsAction {
            owner: Owner::Track(TrackId(1)),
            action,
        }]
    }

    /// A knob turned while its track writes is a ride, with what can't be
    /// automated left as the edit it was; where the track doesn't write, all
    /// of it is.
    #[test]
    fn a_knob_turned_is_ridden_where_its_track_writes() {
        let edits = || turned(&[(DRIVE, 10.0), ("quality", 1.0)]);
        let (rides, left) = ridden(&song(Mode::Touch), edits(), &|_| parameters());
        let drive = Address::new(Holder::Slot(7), ParameterId::name(DRIVE));
        assert_eq!(rides, [(drive, 0.5)]);
        assert_eq!(left, turned(&[("quality", 1.0)]));

        let (rides, left) = ridden(&song(Mode::Touch), turned(&[(DRIVE, 10.0)]), &|_| parameters());
        assert_eq!((rides.len(), left), (1, vec![]), "nothing left to edit");

        for mode in [Mode::TrimRead, Mode::Read, Mode::Off] {
            assert_eq!(ridden(&song(mode), edits(), &|_| parameters()), (vec![], edits()), "{mode:?}");
        }
    }

    /// A knob shows where its envelope has it, by its name or its place;
    /// the others their own values. One ridden goes on the envelope there is.
    #[test]
    fn a_knob_shows_where_its_envelope_has_it() {
        let envelope = |id, parameter| Envelope {
            points: vec![curve::Point::new(0.0, 0.0), curve::Point::new(4.0, 1.0)],
            armed: true,
            ..Envelope::new(EnvelopeId(id), Address::new(Holder::Slot(7), parameter))
        };
        for id in [ParameterId::name(DRIVE), ParameterId::Number(1)] {
            let add = AutomationAction::AddEnvelope {
                envelope: envelope(1, id.clone()),
            };
            let song = song(Mode::Touch).apply(&add.into()).expect("allowed");
            let mut values = [5.0, 5.0, 5.0];
            show(&parameters(), &mut values, &Moving::on(&song, 7).at(2.0));
            assert_eq!(values, [5.0, 10.0, 5.0], "half way along");
            assert_eq!(Moving::on(&song, 8), Moving::default());
            let (rides, _) = ridden(&song, turned(&[(DRIVE, 20.0)]), &|_| parameters());
            assert_eq!(rides, [(Address::new(Holder::Slot(7), id), 1.0)]);
        }
    }
}
