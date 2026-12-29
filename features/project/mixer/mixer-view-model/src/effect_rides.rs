//! An effect's knobs under automation: what the envelopes on its parameters
//! say now ([`Moving`]), and a window's edits as the rides they are while
//! the song plays and its track writes ([`ridden`]). An envelope holds a parameter normalized.

use std::collections::BTreeMap;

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

    /// Whether no envelope plays on it.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Where each is at `seconds`.
    #[must_use]
    pub fn at(&self, seconds: f64) -> Played {
        let at = |(id, points): &(ParameterId, Vec<curve::Point>)| Some((id.clone(), curve::value_at(points, seconds)?));
        self.0.iter().filter_map(at).collect()
    }
}

/// `played` with the parameters of block `block` a hand holds now where it
/// holds them.
pub fn held(played: &mut Played, block: u64, under_way: &[automation_writing::UnderWay]) {
    for one in under_way.iter().filter(|one| one.address.holder == Holder::Slot(block)) {
        let Some(value) = one.held else { continue };
        played.retain(|(id, _)| *id != one.address.parameter);
        played.push((one.address.parameter.clone(), value));
    }
}

/// The one of `known`, an effect's parameters in their order, that `id`
/// names: by its own id, or its place, as an older song has it.
#[must_use]
pub fn place_of(known: &[Parameter], id: &ParameterId) -> Option<usize> {
    known.iter().position(|each| each.id == *id).or(match id {
        ParameterId::Number(place) => usize::try_from(*place).ok().filter(|place| *place < known.len()),
        ParameterId::Name(_) => None,
    })
}

/// `values` (plain, one a parameter of `parameters`) with those `played`
/// where their envelopes put them.
pub fn show(parameters: &[Parameter], values: &mut [f64], played: &Played) {
    for (id, at) in played {
        let known = place_of(parameters, id).and_then(|place| Some((parameters.get(place)?, values.get_mut(place)?)));
        if let Some((parameter, value)) = known {
            *value = parameter.plain(Normalized::new(*at));
        }
    }
}

/// A face and a ride must name the same parameter, including an older
/// session saved with positional ids.
pub fn panel_parameter<'a>(project: &ProjectState, block: u64, key: &str, known: &'a [Parameter]) -> Option<(Address, &'a Parameter)> {
    let place = known.iter().position(|each| signal::parameter_key(&each.id) == key)?;
    let parameter = &known[place];
    // One whose envelope is under its place, as an older song has it.
    let placed = u32::try_from(place).map(|place| Address::new(Holder::Slot(block), ParameterId::Number(place)));
    let address = placed
        .ok()
        .filter(|placed| project.automation.on(placed).is_some())
        .unwrap_or_else(|| Address::new(Holder::Slot(block), parameter.id.clone()));
    Some((address, parameter))
}

/// `edits`, made while the song plays, less each value `ride` takes: told
/// the parameter it's of and the value, normalized, it answers whether that
/// was written on its envelope. `parameters` are those of a block, by its
/// number.
#[must_use]
pub fn ridden(
    project: &ProjectState,
    edits: Vec<EffectsAction>,
    parameters: &dyn Fn(u64) -> Vec<Parameter>,
    ride: &mut dyn FnMut(Address, f64) -> bool,
) -> Vec<EffectsAction> {
    let mut taken = |block: &str, key: &str, value: f64| {
        let Ok(block) = block.parse::<u64>() else { return false };
        let known = parameters(block);
        let Some((address, parameter)) = panel_parameter(project, block, key, &known) else {
            return false;
        };
        ride(address, parameter.normalize(value).get())
    };
    less(edits, &mut taken)
}

/// `edits` less each value its block has already in `project`, the song as it
/// is now: a hand that only took hold of a control and let go changed
/// nothing, and there is no step to undo. Of several values for one control
/// the last is where the hand left it: that one is compared, the others go.
/// Values that come with something else (another algorithm) stay: that may
/// move them first.
#[must_use]
pub fn moving(project: &ProjectState, edits: Vec<EffectsAction>, parameters: &dyn Fn(u64) -> Vec<Parameter>) -> Vec<EffectsAction> {
    let is_value = |edit: &EffectsAction| matches!(edit.action, ChainAction::SetBlockParameter { .. } | ChainAction::EditBlock { .. });
    if !edits.iter().all(is_value) {
        return edits;
    }
    // How many values are still to come for each control.
    let mut to_come: BTreeMap<(String, String), usize> = BTreeMap::new();
    for edit in &edits {
        let (block, keys): (&String, Vec<&String>) = match &edit.action {
            ChainAction::SetBlockParameter { block, parameter, .. } => (block, vec![parameter]),
            ChainAction::EditBlock { block, changes, .. } => (block, changes.iter().map(|(key, _)| key).collect()),
            _ => continue,
        };
        for key in keys {
            *to_come.entry((block.clone(), key.clone())).or_default() += 1;
        }
    }
    less(edits, &mut |block, key, value| {
        if let Some(to_come) = to_come.get_mut(&(block.to_owned(), key.to_owned())) {
            *to_come -= 1;
            if *to_come > 0 {
                return true;
            }
        }
        let Ok(id) = block.parse::<u64>() else { return false };
        let Some((_, _, block)) = project.effects.block(id) else {
            return false;
        };
        // Where a loaded state or an algorithm has it isn't known here.
        let own = || {
            let known = (block.state.is_none() && block.algorithm.is_none()).then(|| parameters(id))?;
            Some(panel_parameter(project, id, key, &known)?.1.default)
        };
        let held = block.params.get(key).copied().or_else(own);
        // But for what a face loses in making it a place on its control.
        held.is_some_and(|held| (held - value).abs() <= 1e-6 * held.abs().max(1e-3))
    })
}

/// `edits` less each value (its block, its key, itself) that is `taken`.
fn less(edits: Vec<EffectsAction>, taken: &mut dyn FnMut(&str, &str, f64) -> bool) -> Vec<EffectsAction> {
    let mut left = Vec::new();
    for EffectsAction { owner, action } in edits {
        let action = match action {
            ChainAction::SetBlockParameter {
                block, parameter, value, ..
            } if taken(&block, &parameter, value) => continue,
            ChainAction::EditBlock {
                layer,
                block,
                mut changes,
                editor,
            } => {
                let any = !changes.is_empty();
                changes.retain(|(key, value)| !taken(&block, key, *value));
                if any && changes.is_empty() && editor.is_none() {
                    continue;
                }
                ChainAction::EditBlock {
                    layer,
                    block,
                    changes,
                    editor,
                }
            }
            other => other,
        };
        left.push(EffectsAction { owner, action });
    }
    left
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
        vec![ranged("mix"), ranged(DRIVE), ranged("quality")]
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

    /// What a ride takes leaves the edit, normalized; what it doesn't stays
    /// as it was.
    #[test]
    fn a_knob_ridden_leaves_the_edit() {
        let song = song(Mode::Touch);
        let mut rides = Vec::new();
        let mut only_drive = |address: Address, value: f64| {
            let drive = address.parameter == ParameterId::name(DRIVE);
            rides.extend(drive.then_some((address, value)));
            drive
        };
        let left = ridden(
            &song,
            turned(&[(DRIVE, 10.0), ("quality", 1.0)]),
            &|_| parameters(),
            &mut only_drive,
        );
        assert_eq!(left, turned(&[("quality", 1.0)]));
        let left = ridden(&song, turned(&[(DRIVE, 20.0)]), &|_| parameters(), &mut only_drive);
        assert_eq!(left, [], "nothing left to edit");
        let drive = || Address::new(Holder::Slot(7), ParameterId::name(DRIVE));
        assert_eq!(rides, [(drive(), 0.5), (drive(), 1.0)]);

        let edits = || turned(&[(DRIVE, 10.0), ("unknown", 1.0)]);
        assert_eq!(ridden(&song, edits(), &|_| parameters(), &mut |_, _| false), edits(), "none taken");
    }

    /// A band of the EQ clicked to select it was told where it was already,
    /// a hair off, and that was a step to undo.
    #[test]
    fn a_control_held_and_let_go_makes_no_edit() {
        let song = song(Mode::Read);
        let left = |song: &ProjectState, edits| moving(song, edits, &|_| parameters());
        assert_eq!(left(&song, turned(&[(DRIVE, 5.0)])), [], "where a new one starts");
        let moved = song.apply(&turned(&[(DRIVE, 12.0)]).remove(0).into()).expect("allowed");
        assert_eq!(left(&moved, turned(&[(DRIVE, 12.000_000_1), ("mix", 5.0)])), []);
        assert_eq!(
            left(&moved, turned(&[(DRIVE, 12.01), ("mix", 5.0)])),
            turned(&[(DRIVE, 12.01)]),
            "a small move is one"
        );
        let bypass = ChainAction::BypassBlock {
            layer: "Main".into(),
            block: "7".into(),
            bypass: true,
        };
        let with = |mut edits: Vec<EffectsAction>| {
            edits.push(EffectsAction {
                owner: Owner::Track(TrackId(1)),
                action: bypass.clone(),
            });
            edits
        };
        assert_eq!(left(&moved, with(turned(&[(DRIVE, 12.0)]))), with(turned(&[(DRIVE, 12.0)])));
        let unknown = || turned(&[("unknown", 1.0)]);
        assert_eq!(left(&moved, unknown()), unknown());
    }

    /// A switch thrown twice before the window is drawn again is where it
    /// was, and a knob turned on is where it was turned to last.
    #[test]
    fn of_several_values_for_one_control_the_last_is_kept() {
        let song = song(Mode::Read);
        let left = |edits| moving(&song, edits, &|_| parameters());
        let there_and_back = [(DRIVE, 12.0), (DRIVE, 5.0)];
        assert_eq!(left(turned(&there_and_back)), [], "in one edit");
        assert_eq!(left(there_and_back.iter().flat_map(|one| turned(&[*one])).collect()), [], "in two");
        assert_eq!(
            left(turned(&[(DRIVE, 5.0), (DRIVE, 12.0), ("mix", 1.0), (DRIVE, 8.0)])),
            turned(&[("mix", 1.0), (DRIVE, 8.0)])
        );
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
            let mut on = None;
            let _ = ridden(&song, turned(&[(DRIVE, 20.0)]), &|_| parameters(), &mut |address, _| {
                on = Some(address);
                true
            });
            assert_eq!(on, Some(Address::new(Holder::Slot(7), id)), "on the envelope there is");
        }
    }
}
