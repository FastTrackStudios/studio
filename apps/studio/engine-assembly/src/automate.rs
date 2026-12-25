//! What each strip's fader plays (`strip-fader`): its settings, and the
//! envelopes that move them (the project's automation, by target: a
//! track's volume, pre-FX volume, trim, pan, pre-FX pan and mute; a send's
//! volume, pan and mute; the master's volume, trim and pan). An envelope that's off, or
//! has no points, plays nothing. The mode decides whether the envelope
//! trims the fader (trim-read) or replaces it (read, and the writing modes,
//! which play what was written as read does).
//!
//! An effect's envelopes are its lanes; where its track's patch change
//! items resolve to one of its parameters (a live rig's Signal fx: the
//! `patch-change` mapping to the track's own fx), their stepped points are
//! that parameter's lane instead: the same lanes, played the same way
//! (#1145).
//!
//! Automation items play into their envelope's curve (`automation::flatten`,
//! on the control side): what a lane draws is what a fader plays. A track's
//! fader plays its strip's pan mode, law, width and dual pan
//! (`mixer::Mixer::panning`, REAPER's matrix) and its width envelope; sends,
//! trims and the pre-FX node pan by the balance law at 0 dB.

use automation::{Mode, Target};
use parameters::{Holder, ParameterId};
use project::ProjectState;
use routing::SendId;
use strip_fader::{Lane, Lanes, Settings, StripFaderController, Vca};
use track::TrackId;

/// A fader and the envelopes last sent to it.
pub(crate) struct Fader {
    pub controller: StripFaderController,
    pub lanes: Lanes,
}

impl Fader {
    pub fn new(controller: StripFaderController) -> Fader {
        Fader {
            controller,
            lanes: Lanes::default(),
        }
    }

    /// Follow `settings` and `lanes`; the lanes are sent only when they
    /// changed (a busy queue leaves them for the next follow).
    pub fn follow(&mut self, settings: Settings, lanes: Lanes) {
        self.controller.follow(settings);
        self.controller.collect();
        if lanes != self.lanes && self.controller.play(lanes.clone()).is_ok() {
            self.lanes = lanes;
        }
    }
}

/// Whether `envelope` plays: it has points, isn't bypassed, and its
/// track's mode isn't off.
fn plays(project: &ProjectState, envelope: &automation::Envelope) -> bool {
    project.plays(envelope)
}

/// What `envelope` plays, in seconds: its points with its automation items
/// played into them (`automation::flatten`), through the tempo map, each
/// valued as its scaling joins them (a fader-scaled volume's in fader
/// positions: the player turns them back into gains).
fn played(project: &ProjectState, envelope: &automation::Envelope) -> Vec<curve::Point> {
    let mut points = automation::flatten_in_seconds(envelope, &project.automation_items, &project.tempo);
    if envelope.scaling != curve::Scaling::Amplitude {
        for point in &mut points {
            point.value = envelope.scaling.to_curve(point.value);
        }
    }
    points
}

/// The envelope on `target`, if it plays: its lane (its points in seconds,
/// a beats envelope through the tempo map), and whether it replaces the
/// fader's value (its track's mode is anything but trim-read).
fn lane(project: &ProjectState, target: Target) -> Option<(Lane, bool)> {
    lane_on(project, &target.address())
}

/// [`lane`] by the parameter's address: what a [`Target`] doesn't name,
/// as the trim volume.
fn lane_on(project: &ProjectState, address: &parameters::Address) -> Option<(Lane, bool)> {
    let envelope = project.automation.on(address)?;
    if !plays(project, envelope) {
        return None;
    }
    Some((
        Lane {
            points: played(project, envelope),
            scaling: envelope.scaling,
        },
        project.mode_for(&envelope.target) != Mode::TrimRead,
    ))
}

/// A strip's trim volume envelope (REAPER's `VOLENV3`): it multiplies the
/// fader whatever the mode.
fn trim(project: &ProjectState, holder: Holder) -> Option<Lane> {
    lane_on(project, &parameters::Address::new(holder, parameters::strip::TRIM_VOLUME)).map(|(lane, _)| lane)
}

fn lanes(
    project: &ProjectState,
    volume: Option<Target>,
    trim: Option<Lane>,
    pan: Option<Target>,
    pan_pre_fx: Option<Target>,
    mute: Option<Target>,
    width: Option<Target>,
) -> Lanes {
    let get = |target: Option<Target>| target.and_then(|target| lane(project, target));
    let (volume, pan, width) = (get(volume).map(|(lane, _)| (lane, false)), get(pan), get(width));
    Lanes {
        // REAPER 7 plays a track's fader times its volume envelope in every
        // mode, read included (a render of a track at 0.7 under a read-mode
        // envelope is 0.7 times it): the envelope never replaces the fader.
        volume_replaces: false,
        pan_replaces: pan.as_ref().is_some_and(|(_, replaces)| *replaces),
        width_replaces: width.as_ref().is_some_and(|(_, replaces)| *replaces),
        volume: volume.map(|(lane, _)| lane),
        pan: pan.map(|(lane, _)| lane),
        width: width.map(|(lane, _)| lane),
        trim,
        vca: None,
        pan_pre_fx: get(pan_pre_fx).map(|(lane, _)| lane),
        mute: get(mute).map(|(lane, _)| lane),
    }
}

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
        .filter(|envelope| envelope.target.holder == Holder::Slot(block) && plays(project, envelope))
        .filter_map(|envelope| Some((place_of(&envelope.target.parameter, ids)?, played(project, envelope))))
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

/// A track's fader's settings: its strip, silent while it's muted or left
/// out of what's soloed (`mixer::Mixer::mix`'s rule). Its VCA leads reach
/// it through its lanes ([`track_lanes`]): their pans and mute buttons
/// don't (`group::Groups::vca`).
pub(crate) fn track_settings(project: &ProjectState, track: TrackId) -> Settings {
    let strip = project.mixer.strip(track);
    let panning = project.mixer.panning(&strip);
    Settings {
        gain: strip.gain,
        pan: strip.pan,
        inverted: strip.inverted,
        silent: project.tracks.get(track).is_none()
            || strip.muted
            || project.mixer.pass(&project.tracks, &project.routing, track) == mixer::Pass::Off,
        mode: panning.mode,
        law: panning.law,
        width: panning.width,
        dual: panning.dual,
    }
}

/// A track's trim as a fader's settings: its gain, at the centre (the
/// balance law leaves both sides at that gain), never silent.
pub(crate) fn trim_settings(project: &ProjectState, track: TrackId) -> Settings {
    Settings {
        gain: 10f64.powf(project.mixer.strip(track).trim / 20.0),
        ..Settings::UNITY
    }
}

/// A track's fader's envelopes: its volume, trim, pan and mute, and what
/// its VCA leads do there ([`vca`]). Its pre-FX volume and pan play on a
/// node of their own, before its effects ([`pre_fx_lanes`]).
pub(crate) fn track_lanes(project: &ProjectState, track: TrackId) -> Lanes {
    Lanes {
        vca: vca(project, track, Stage::Fader),
        ..lanes(
            project,
            Some(Target::Volume(track)),
            trim(project, Holder::Track(track.0)),
            Some(Target::Pan(track)),
            None,
            Some(Target::Mute(track)),
            Some(Target::Width(track)),
        )
    }
}

/// Where on a track a VCA's volume is played: its fader, or its pre-FX
/// node (a follower with the pre-FX modifier).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Fader,
    PreFx,
}

/// What `track`'s VCA leads do at `stage`, as REAPER 7 plays it
/// (measured): their faders' gains and the volume envelopes that play, at
/// the fader, or before the effects for a pre-FX follower; and their mute
/// envelopes, at the fader. `None` where they do nothing there.
fn vca(project: &ProjectState, track: TrackId, stage: Stage) -> Option<Vca> {
    let leads = project.groups.vca_leads(track);
    if leads.is_empty() {
        return None;
    }
    let rule = project.groups.vca(&project.mixer, track);
    let envelopes = |target: fn(TrackId) -> Target| -> Vec<Lane> {
        leads
            .iter()
            .filter_map(|lead| lane(project, target(*lead)))
            .map(|(lane, _)| lane)
            .collect()
    };
    let volume_here = rule.pre_fx == (stage == Stage::PreFx);
    let vca = Vca {
        gain: if volume_here { rule.gain } else { 1.0 },
        lane: if volume_here { multiplied(envelopes(Target::Volume)) } else { None },
        mute: if stage == Stage::Fader {
            any_muting(envelopes(Target::Mute))
        } else {
            None
        },
    };
    (vca.gain != 1.0 || vca.lane.is_some() || vca.mute.is_some()).then_some(vca)
}

/// One mute lane muting wherever any of `lanes` does: one lane as it is;
/// several as steps at each of their points.
pub(crate) fn any_muting(mut lanes: Vec<Lane>) -> Option<Lane> {
    if lanes.len() < 2 {
        return lanes.pop();
    }
    let mut times: Vec<f64> = lanes.iter().flat_map(|lane| lane.points.iter().map(|point| point.at)).collect();
    times.sort_by(f64::total_cmp);
    times.dedup();
    let mutes = |lane: &Lane, at: f64| curve::value_at(&lane.points, at).is_some_and(|value| lane.scaling.gain(value) > 0.5);
    let points = times
        .into_iter()
        .map(|at| curve::Point {
            at,
            value: if lanes.iter().any(|lane| mutes(lane, at)) { 1.0 } else { 0.0 },
            shape: curve::Shape::Square,
            tension: 0.0,
        })
        .collect();
    Some(Lane {
        points,
        scaling: curve::Scaling::Amplitude,
    })
}

/// How far apart [`multiplied`] samples several envelopes' product
/// between their points.
const PRODUCT_STEP_SECONDS: f64 = 0.005;

/// One lane playing `lanes`' gains multiplied: one lane as it is; several
/// as their product in gains, at each of their points and every
/// [`PRODUCT_STEP_SECONDS`] between.
pub(crate) fn multiplied(mut lanes: Vec<Lane>) -> Option<Lane> {
    if lanes.len() < 2 {
        return lanes.pop();
    }
    let mut times: Vec<f64> = lanes.iter().flat_map(|lane| lane.points.iter().map(|point| point.at)).collect();
    times.sort_by(f64::total_cmp);
    times.dedup();
    let gain_at = |at: f64| -> f64 {
        lanes
            .iter()
            .map(|lane| curve::value_at(&lane.points, at).map_or(1.0, |value| lane.scaling.gain(value)))
            .product()
    };
    let point = |at: f64| curve::Point {
        at,
        value: gain_at(at),
        shape: curve::Shape::Linear,
        tension: 0.0,
    };
    let between = |(from, to): (f64, f64)| {
        let steps = ((to - from) / PRODUCT_STEP_SECONDS).ceil().max(1.0) as usize;
        (0..steps).map(move |step| from + (to - from) * step as f64 / steps as f64)
    };
    let mut points: Vec<curve::Point> = times.windows(2).flat_map(|pair| between((pair[0], pair[1]))).map(point).collect();
    points.extend(times.last().copied().map(point));
    Some(Lane {
        points,
        scaling: curve::Scaling::Amplitude,
    })
}

/// What a track's pre-FX node is set to: unity, centred, its envelopes the
/// only thing it plays.
pub(crate) const PRE_FX: Settings = Settings::UNITY;

/// A track's pre-FX volume and pan envelopes (and its VCA leads' volume, for
/// a pre-FX follower: [`vca`]), as its pre-FX node plays
/// them: each multiplies (volume) or adds (pan) whatever the mode, as they
/// did at the fader.
pub(crate) fn pre_fx_lanes(project: &ProjectState, track: TrackId) -> Lanes {
    let get = |target: Target| lane(project, target).map(|(lane, _)| lane);
    Lanes {
        volume: get(Target::VolumePreFx(track)),
        pan: get(Target::PanPreFx(track)),
        vca: vca(project, track, Stage::PreFx),
        ..Lanes::default()
    }
}

/// The master's fader's settings.
pub(crate) fn master_settings(project: &ProjectState) -> Settings {
    let strip = &project.mixer.master;
    let panning = project.mixer.panning(strip);
    Settings {
        gain: strip.gain,
        pan: strip.pan,
        inverted: strip.inverted,
        silent: strip.muted,
        mode: panning.mode,
        law: panning.law,
        width: panning.width,
        dual: panning.dual,
    }
}

pub(crate) fn master_lanes(project: &ProjectState) -> Lanes {
    lanes(
        project,
        Some(Target::MasterVolume),
        trim(project, Holder::Master),
        Some(Target::MasterPan),
        None,
        None,
        None,
    )
}

/// A send's level and pan as a fader applies them, by the old engine's
/// rule (`render/node.rs`, `sends`): its gain panned by the balance law,
/// turned over if its polarity is; silent while it's muted or its track
/// plays nothing under a solo (the old engine ran no sends of a track it
/// skipped).
pub(crate) fn send_settings(project: &ProjectState, id: SendId) -> Settings {
    let Some(send) = project.routing.send(id) else {
        return Settings::SILENT;
    };
    Settings {
        gain: send.gain,
        pan: send.pan,
        inverted: send.inverted,
        silent: send.muted || project.mixer.pass(&project.tracks, &project.routing, send.from) == mixer::Pass::Off,
        ..Settings::UNITY
    }
}

pub(crate) fn send_lanes(project: &ProjectState, id: SendId) -> Lanes {
    lanes(
        project,
        Some(Target::SendVolume(id)),
        None,
        Some(Target::SendPan(id)),
        None,
        Some(Target::SendMute(id)),
        None,
    )
}

/// Every item's envelopes as its player applies them ([`item::ItemCurves`]):
/// its volume, pan, mute and pitch envelopes, and each of its takes' volume
/// envelope over the timeline that take plays (the take's segments of the
/// item's comping, crossfades included, as `audio_item::comp` cuts them).
/// One pass over the automation: an envelope that's off or has no points
/// plays nothing.
pub(crate) fn item_envelopes(project: &ProjectState) -> item::ItemEnvelopes {
    let mut out = item::ItemEnvelopes::new();
    for envelope in project.automation.envelopes() {
        if !plays(project, envelope) {
            continue;
        }
        let Some(target) = Target::from_address(&envelope.target) else {
            continue;
        };
        let id = match &target {
            Target::ItemVolume(id)
            | Target::ItemPan(id)
            | Target::ItemMute(id)
            | Target::ItemPitch(id)
            | Target::TakeVolume { item: id, .. } => *id,
            _ => continue,
        };
        let Some(item) = project.items.get(id) else { continue };
        let curves = out.entry(id).or_insert_with(|| item::ItemCurves {
            origin: item.position,
            ..item::ItemCurves::default()
        });
        let points = played(project, envelope);
        match target {
            Target::ItemVolume(_) => (curves.volume, curves.volume_scaling) = (points, envelope.scaling),
            Target::ItemPan(_) => curves.pan = points,
            Target::ItemMute(_) => curves.mute = points,
            Target::ItemPitch(_) => curves.pitch = points,
            Target::TakeVolume { lane, .. } => {
                let Some(comping) = project.compings.get(project::lanes::Owner::Item(id)) else {
                    continue;
                };
                for segment in comping.segments().iter().filter(|segment| segment.lane == lane) {
                    let (start, end) = (segment.start - segment.fade_in / 2.0, segment.end + segment.fade_out / 2.0);
                    let (from, to) = item.timeline_span(start, end);
                    curves.takes.push(item::TakeCurve {
                        from,
                        to,
                        volume: points.clone(),
                        scaling: envelope.scaling,
                    });
                }
            }
            _ => {}
        }
    }
    out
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
