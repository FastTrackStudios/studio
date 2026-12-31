//! An effect's envelopes, as the lanes its slot plays (a strip's own are
//! [`strip_fader::strips`]'); where its track's patch change items resolve to
//! one of its parameters (a live rig's Signal fx: the `patch-change` mapping
//! to the track's own fx), their stepped points are that parameter's lane
//! instead: the same lanes, played the same way (#1145).

use automation::Target;
use parameters::{Holder, Normalized, Parameter, ParameterId, names};
use project::ProjectState;
use strip_fader::strips;

/// Where the parameter `id` sits in an effect whose parameters are `ids`
/// (in its own order): by its id (a hosted plug-in's stable id, a
/// built-in's name). A number no parameter has is read as a place, as
/// REAPER's files and the saves before stable ids number them (and as it
/// is for every plug-in whose ids are its places). `None`: unresolved, not
/// played (the envelope is kept).
pub(crate) fn place_of(id: &ParameterId, ids: &[ParameterId]) -> Option<u32> {
    // A modulation route's depth is the slot's too.
    if let ParameterId::Name(name) = id
        && let Some(lane) = effect_slot::depth_lane(name)
    {
        return Some(lane);
    }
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
/// (`Holder::Slot(block)`), and what the macro knobs that move them play
/// ([`macro_lanes`]) where they have none of their own, each at its
/// parameter's place among `parameters`' ids ([`place_of`]), in place order.
pub(crate) fn effect_lanes(
    project: &ProjectState,
    block: u64,
    ids: &[ParameterId],
    parameters: &[Parameter],
) -> Vec<(u32, Vec<curve::Point>)> {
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
    for (place, points) in macro_lanes(project, block, parameters) {
        if !lanes.iter().any(|(each, _)| *each == place) {
            lanes.push((place, points));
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
        let parameters: Vec<Parameter> = block.iter().map(|one| one.parameter.clone()).collect();
        // The block's bypass isn't the chain's.
        let own = effect_lanes(project, first.block.parse().ok()?, &ids_of(&parameters), &parameters)
            .into_iter()
            .filter(|(place, _)| block.get(*place as usize).is_some_and(|one| one.parameter.automatable));
        Some(own.map(|(place, points)| (first.number + place, points)))
    });
    lanes.flatten().collect()
}

/// How many straight pieces a moving part of a macro's envelope is played
/// in on what it moves: a parameter's taper bends it.
const PIECES: u32 = 64;
/// How near those are to the bend, of the parameter's range.
const NEAR: f64 = 1e-5;

/// What the envelopes on macro knobs play on block `block`'s own
/// `parameters`: each target where the knob's envelope has it, as turning
/// the knob there would set it. The knob itself, and what it was set to, stay.
fn macro_lanes(project: &ProjectState, block: u64, parameters: &[Parameter]) -> Vec<(u32, Vec<curve::Point>)> {
    let mut lanes = Vec::new();
    // What the block's track's patch changes set, by the knob's name: they
    // say it instead of the knob's own envelope.
    let mut set = std::collections::BTreeSet::new();
    if let Some((effect_chains::Owner::Track(track), _, _)) = project.effects.block(block)
        && let Some(chain) = project.effects.chain(effect_chains::Owner::Track(track))
    {
        for (at, knob) in chain.macros.iter().enumerate() {
            let turned = patch_change_local::knob_points(project.items.on(track), &knob.name, knob.value.get());
            if !turned.is_empty() {
                set.insert((track, at));
                lanes.extend(knob_lanes(project, block, parameters, knob, &turned));
            }
        }
    }
    for envelope in project.automation.envelopes() {
        let Some(number) = names::macro_number(&envelope.target.parameter) else {
            continue;
        };
        let owner = match envelope.target.holder {
            Holder::Track(track) => effect_chains::Owner::Track(track::TrackId(track)),
            Holder::Master => effect_chains::Owner::Master,
            _ => continue,
        };
        let chain = project.effects.chain(owner);
        let Some(knob) = chain.and_then(|chain| chain.macros.get(usize::from(number) - 1)) else {
            continue;
        };
        let said = matches!(owner, effect_chains::Owner::Track(track) if set.contains(&(track, usize::from(number) - 1)));
        let moves = |target: &signal::MacroTarget| target.block.parse() == Ok(block);
        if said || !knob.targets.iter().any(moves) || !project.plays(envelope) {
            continue;
        }
        lanes.extend(knob_lanes(project, block, parameters, knob, &strips::played(project, envelope)));
    }
    lanes
}

/// What `knob` `turned` so plays on block `block`'s own `parameters`.
fn knob_lanes(
    project: &ProjectState,
    block: u64,
    parameters: &[Parameter],
    knob: &signal::Macro,
    turned: &[curve::Point],
) -> Vec<(u32, Vec<curve::Point>)> {
    let Some((_, _, held)) = project.effects.block(block) else {
        return Vec::new();
    };
    let here = |target: &&signal::MacroTarget| target.mode == signal::MacroMode::Set && target.block.parse() == Ok(block);
    let lane = |target: &signal::MacroTarget| {
        let place = place_of(&signal::parameter_id(&target.param), &ids_of(parameters))?;
        let parameter = parameters.get(place as usize)?;
        // One that adds its way from its middle to what is there.
        let shared = target.offset.then(|| {
            let now = held.held(parameters, place as usize).unwrap_or(parameter.default);
            now - target.value_at(knob.value)
        });
        let value = |turn: f64| {
            let plain = target.value_at(Normalized::new(turn)) + shared.unwrap_or(0.0);
            parameter.normalize(plain).get()
        };
        Some((place, through(turned, value)))
    };
    knob.targets.iter().filter(here).filter_map(lane).collect()
}

fn ids_of(parameters: &[Parameter]) -> Vec<ParameterId> {
    parameters.iter().map(|parameter| parameter.id.clone()).collect()
}

/// The curve `points` draw with every value put through `value`: in
/// straight pieces where it moves, near enough to the bend `value` puts in it.
fn through(points: &[curve::Point], value: impl Fn(f64) -> f64) -> Vec<curve::Point> {
    let mut drawn = Vec::with_capacity(points.len());
    for (n, point) in points.iter().enumerate() {
        let next = points.get(n + 1).filter(|next| next.value != point.value && next.at > point.at);
        let here = curve::Point {
            value: value(point.value),
            ..*point
        };
        match next {
            Some(next) if point.shape != curve::Shape::Square => {
                let piece = |k: u32| {
                    let at = point.at + (next.at - point.at) * f64::from(k) / f64::from(PIECES);
                    let value = value(curve::value_at(&points[n..=n + 1], at).unwrap_or(point.value));
                    curve::Point::new(at, value)
                };
                let pieces: Vec<_> = (0..PIECES)
                    .map(piece)
                    .chain([curve::Point::new(next.at, value(next.value))])
                    .collect();
                let keep = curve::thin(&pieces, NEAR);
                let last = pieces.len() - 1;
                drawn.extend(
                    pieces
                        .into_iter()
                        .zip(keep)
                        .take(last)
                        .filter(|(_, keep)| *keep)
                        .map(|(point, _)| point),
                );
            }
            _ => drawn.push(here),
        }
    }
    drawn
}

/// The routes that swing block `block`, each to its lane among `ids`; those
/// whose parameter the effect hasn't are left out (and kept in the song).
pub(crate) fn routes(project: &ProjectState, block: u64, ids: &[ParameterId]) -> Vec<effect_slot::Routed> {
    let Some((_, _, block)) = project.effects.block(block) else {
        return Vec::new();
    };
    let routed = |route: &parameter_modulation::Route| {
        Some(effect_slot::Routed {
            lane: place_of(&signal::parameter_id(&route.parameter), ids)?,
            route: route.clone(),
        })
    };
    block.modulation.iter().filter(|route| route.enabled).filter_map(routed).collect()
}

/// `lanes` with one for each parameter `routes` swing that has none: held
/// at `base`, what it is set to (0 to 1), which it then swings around. One
/// with none is left alone.
pub(crate) fn with_bases(
    mut lanes: Vec<(u32, Vec<curve::Point>)>,
    routes: &[effect_slot::Routed],
    base: impl Fn(u32) -> Option<f64>,
) -> Vec<(u32, Vec<curve::Point>)> {
    for place in routes
        .iter()
        .map(|routed| routed.lane)
        .filter(|lane| *lane < effect_slot::DEPTH_LANES)
    {
        if !lanes.iter().any(|(each, _)| *each == place)
            && let Some(value) = base(place)
        {
            lanes.push((place, vec![curve::Point::new(0.0, value)]));
        }
    }
    lanes.sort_by_key(|(place, _)| *place);
    lanes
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
