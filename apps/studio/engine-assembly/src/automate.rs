//! An effect's envelopes, as the lanes its slot plays (a strip's own are
//! [`strip_fader::strips`]'); where its track's patch change items resolve to
//! one of its parameters (a live rig's Signal fx: the `patch-change` mapping
//! to the track's own fx), their stepped points are that parameter's lane
//! instead: the same lanes, played the same way (#1145).

use automation::Target;
use parameters::{Holder, ParameterId};
use project::ProjectState;
use strip_fader::strips;

/// Where the parameter `id` sits in an effect whose parameters are `ids`
/// (in its own order): by its id (a hosted plug-in's stable id, a
/// built-in's name). A number no parameter has is read as a place, as
/// REAPER's files and the saves before stable ids number them (and as it
/// is for every plug-in whose ids are its places). `None`: unresolved, not
/// played (the envelope is kept).
pub(crate) fn place_of(id: &ParameterId, ids: &[ParameterId]) -> Option<u32> {
    // The slot's own bypass is the slot's lane, whatever its effect has.
    if *id == ParameterId::Number(automation::SLOT_BYPASS) {
        return Some(effect_slot::BYPASS_LANE);
    }
    if let Some(place) = ids.iter().position(|each| each == id) {
        return u32::try_from(place).ok();
    }
    match id {
        ParameterId::Number(place) if ids.is_empty() || (*place as usize) < ids.len() => Some(*place),
        ParameterId::Number(_) | ParameterId::Name(_) => None,
    }
}

/// The envelopes on block `block`'s parameters that play
/// (`Holder::Slot(block)`), each at its parameter's place among `ids`
/// ([`place_of`]), in place order.
pub(crate) fn effect_lanes(project: &ProjectState, block: u64, ids: &[ParameterId]) -> Vec<(u32, Vec<curve::Point>)> {
    let mut lanes: Vec<(u32, Vec<curve::Point>)> = project
        .automation
        .envelopes()
        .iter()
        .filter(|envelope| envelope.target.holder == Holder::Slot(block) && project.plays(envelope))
        .filter_map(|envelope| Some((place_of(&envelope.target.parameter, ids)?, strips::played(project, envelope))))
        .collect();
    // Patch changes on the block's track, mapped to its own Signal fx.
    if let Some((effect_chains::Owner::Track(track), _, _)) = project.effects.block(block)
        && let Some(rig) = patch_change_local::LocalRig::on_track(project, track).filter(|rig| rig.block == block)
    {
        for (address, points) in patch_change::points(project.items.on(track), &rig) {
            let Some(Target::Parameter { index, .. }) = Target::from_address(&address) else {
                continue;
            };
            lanes.retain(|(each, _)| *each != index);
            lanes.push((index, points));
        }
    }
    lanes.sort_by_key(|(index, _)| *index);
    lanes
}

/// The envelopes on the blocks of a chain that is one effect, whose
/// parameters are `listed`: each at the number the chain has it by, as it
/// would be its own block's ([`effect_lanes`]).
pub(crate) fn chain_lanes(project: &ProjectState, listed: &[effect_making::ChainParameter]) -> Vec<(u32, Vec<curve::Point>)> {
    let blocks = listed.chunk_by(|one, next| one.block == next.block);
    let lanes = blocks.filter_map(|block| {
        let first = block.first()?;
        let ids: Vec<ParameterId> = block.iter().map(|one| one.parameter.id.clone()).collect();
        // The block's bypass isn't the chain's.
        let own = effect_lanes(project, first.block.parse().ok()?, &ids)
            .into_iter()
            .filter(|(place, _)| block.get(*place as usize).is_some_and(|one| one.parameter.automatable));
        Some(own.map(|(place, points)| (first.number + place, points)))
    });
    lanes.flatten().collect()
}

/// What a hand holds of an effect's parameters, by block and place: the
/// value it's held at (normalized), or none where the plug-in's own window
/// moved it, whose value stands with no envelope over it.
pub(crate) type Hands = std::collections::BTreeMap<u64, std::collections::BTreeMap<u32, Option<f64>>>;

/// `lanes` as they play under the `held` parameters of their effect: each
/// held at its value, or left alone.
pub(crate) fn under_hands(
    mut lanes: Vec<(u32, Vec<curve::Point>)>,
    held: Option<&std::collections::BTreeMap<u32, Option<f64>>>,
) -> Vec<(u32, Vec<curve::Point>)> {
    let Some(held) = held else { return lanes };
    lanes.retain(|(place, _)| !held.contains_key(place));
    let values = held
        .iter()
        .filter_map(|(place, value)| Some((*place, vec![curve::Point::new(0.0, (*value)?)])));
    lanes.extend(values);
    lanes.sort_by_key(|(place, _)| *place);
    lanes
}

#[cfg(test)]
mod tests {
    use parameters::ParameterId;

    use super::place_of;

    #[test]
    fn a_parameter_is_found_by_its_stable_id_or_name_and_a_number_no_parameter_has_is_a_place() {
        // A plug-in whose ids aren't its places (CLAP ids 1000, 7, 42).
        let hosted = [ParameterId::Number(1000), ParameterId::Number(7), ParameterId::Number(42)];
        assert_eq!(place_of(&ParameterId::Number(42), &hosted), Some(2), "by its stable id");
        assert_eq!(place_of(&ParameterId::Number(7), &hosted), Some(1));
        // REAPER's files number parameters by place: one no parameter has as an id.
        assert_eq!(place_of(&ParameterId::Number(0), &hosted), Some(0), "a place, as REAPER saves it");
        assert_eq!(
            place_of(&ParameterId::Number(5), &hosted),
            None,
            "past the end: unresolved, kept, not played"
        );
        let built_in = [ParameterId::name("threshold"), ParameterId::name("ratio")];
        assert_eq!(place_of(&ParameterId::name("ratio"), &built_in), Some(1), "a built-in by name");
        assert_eq!(place_of(&ParameterId::name("cutoff"), &built_in), None);
        // Nothing listed (an effect the engine has no list for): numbers are places.
        assert_eq!(place_of(&ParameterId::Number(3), &[]), Some(3));
        assert_eq!(place_of(&ParameterId::name("gain"), &[]), None);
    }
}
