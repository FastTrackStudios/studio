//! What each strip of a project plays (its fader's [`Settings`] and
//! [`Lanes`]): the one place, for every engine. The project's automation, by
//! target: a track's volume, pre-FX volume, trim, pan, pre-FX pan and mute; a
//! send's volume, pan and mute; the master's volume, trim and pan. An envelope
//! that's off, or has no points, plays nothing. The mode decides whether the
//! envelope trims the fader (trim-read) or replaces it (read, and the writing
//! modes, which play what was written as read does).
//!
//! Automation items play into their envelope's curve (`automation::flatten`,
//! on the control side): what a lane draws is what a fader plays. A track's
//! fader plays its strip's pan mode, law, width and dual pan
//! (`mixer::Mixer::panning`, REAPER's matrix) and its width envelope; sends,
//! trims and the pre-FX node pan by the balance law at 0 dB.

use automation::{Mode, Target};
use parameters::Holder;
use project::ProjectState;
use routing::SendId;
use track::TrackId;

use crate::{Lane, Lanes, Settings, StripFaderController, Vca};

/// A fader and the latest envelopes requested, including an unsent edit.
pub struct Fader {
    pub controller: StripFaderController,
    pub lanes: Lanes,
    revisions: TrackRevisions,
    pending: bool,
}

impl Fader {
    pub fn new(controller: StripFaderController) -> Fader {
        Fader {
            controller,
            lanes: Lanes::default(),
            revisions: TrackRevisions::default(),
            pending: false,
        }
    }

    /// Follow `settings` and `lanes`; the lanes are sent only when they
    /// changed (a busy queue leaves them for the next follow).
    pub fn follow(&mut self, settings: Settings, lanes: Lanes) {
        if lanes != self.lanes {
            self.lanes = lanes;
            self.revisions = TrackRevisions::default();
            self.pending = true;
        }
        self.send(settings);
    }

    /// Reuse each unchanged envelope even if a neighbour on the same strip moved.
    pub fn follow_track(&mut self, settings: Settings, project: &ProjectState, track: TrackId) {
        self.pending |= self.revisions.refresh(&mut self.lanes, project, track);
        self.send(settings);
    }

    fn send(&mut self, settings: Settings) {
        self.controller.follow(settings);
        self.controller.collect();
        if self.pending && self.controller.play(self.lanes.clone()).is_ok() {
            self.pending = false;
        }
    }
}

/// What `envelope` plays, in seconds: its points with its automation items
/// played into them (`automation::flatten`), through the tempo map, each
/// valued as its scaling joins them (a fader-scaled volume's in fader
/// positions: the player turns them back into gains).
pub fn played(project: &ProjectState, envelope: &automation::Envelope) -> Vec<curve::Point> {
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
    if !project.plays(envelope) {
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

/// What the mix snapshots placed in the song play on the control at
/// `address`: its value itself, in place of the strip's own.
fn placed(project: &ProjectState, address: &parameters::Address) -> Option<Lane> {
    let points = project.placed_ride(address)?;
    Some(Lane {
        points,
        scaling: curve::Scaling::Amplitude,
    })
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
    let or_placed = |target: Option<Target>| {
        let address = target?.address();
        lane_on(project, &address).or_else(|| Some((placed(project, &address)?, true)))
    };
    let placed_volume = volume.as_ref().and_then(|target| placed(project, &target.address()));
    let volume_replaces = placed_volume.is_some();
    let volume = placed_volume.map(|lane| (lane, true)).or_else(|| get(volume));
    let (pan, width) = (or_placed(pan), or_placed(width));
    Lanes {
        // REAPER 7 plays a track's fader times its volume envelope in every
        // mode, read included (a render of a track at 0.7 under a read-mode
        // envelope is 0.7 times it): the envelope never replaces the fader.
        // A placed snapshot does.
        volume_replaces,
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

/// A track's fader's settings: its strip, silent while it's muted or left
/// out of what's soloed (`mixer::Mixer::mix`'s rule). Its VCA leads reach
/// it through its lanes. Dedicated VCA mutes use the normal mute ramp.
pub fn track_settings(project: &ProjectState, track: TrackId) -> Settings {
    let strip = project.mixer.strip(track);
    let panning = project.mixer.panning(&strip);
    Settings {
        gain: strip.gain,
        pan: strip.pan,
        inverted: strip.inverted,
        silent: project.tracks.get(track).is_none()
            || strip.muted
            || project.vca_control(track)
            || project.vca_muted(track)
            || project.solo_mix().pass(&project.tracks, &project.routing, track) == mixer::Pass::Off,
        mode: panning.mode,
        law: panning.law,
        width: panning.width,
        dual: panning.dual,
        live: 1.0,
    }
}

/// A track's trim as a fader's settings: its gain, at the centre (the
/// balance law leaves both sides at that gain), never silent.
pub fn trim_settings(project: &ProjectState, track: TrackId) -> Settings {
    Settings {
        gain: 10f64.powf(project.mixer.strip(track).trim / 20.0),
        ..Settings::UNITY
    }
}

/// A track's fader's envelopes: its volume, trim, pan and mute, and what
/// its VCA leads do there ([`vca`]). Its pre-FX volume and pan play on a
/// node of their own, before its effects ([`pre_fx_lanes`]).
pub fn track_lanes(project: &ProjectState, track: TrackId) -> Lanes {
    let mut lanes = Lanes::default();
    TrackRevisions::default().refresh(&mut lanes, project, track);
    lanes
}

/// The last source of each lane. Use the played points themselves as the
/// revision for ordinary seconds-based envelopes. An undo or a remote edit
/// can change a curve without changing its id or number of points.
#[derive(Default)]
struct TrackRevisions {
    volume: Option<automation::EnvelopeId>,
    trim: Option<automation::EnvelopeId>,
    pan: Option<automation::EnvelopeId>,
    mute: Option<automation::EnvelopeId>,
    width: Option<automation::EnvelopeId>,
}

impl TrackRevisions {
    fn refresh(&mut self, lanes: &mut Lanes, project: &ProjectState, track: TrackId) -> bool {
        let mut changed = lanes.pan_pre_fx.take().is_some();
        let mut update = |id: &mut Option<automation::EnvelopeId>, lane: &mut Option<Lane>, key: &str| {
            let address = parameters::Address::new(Holder::Track(track.0), key);
            let Some(env) = project.automation.on(&address).filter(|env| project.plays(env)) else {
                *id = None;
                let next = placed(project, &address);
                changed |= *lane != next;
                *lane = next;
                return lane.is_some();
            };
            let replaces = project.mode_for(&address) != Mode::TrimRead;
            if *id == Some(env.id)
                && env.time == automation::EnvelopeTime::Seconds
                && env.scaling == curve::Scaling::Amplitude
                && project.automation_items.on(env.id).next().is_none()
                && lane
                    .as_ref()
                    .is_some_and(|old| old.scaling == env.scaling && old.points == env.points)
            {
                return replaces;
            }
            // A tempo edit, fader scaling or shared pool can change what
            // plays without any edit to this envelope's own points.
            *id = Some(env.id);
            let next = Lane {
                points: played(project, env),
                scaling: env.scaling,
            };
            if lane.as_ref() != Some(&next) {
                *lane = Some(next);
                changed = true;
            }
            replaces
        };
        use parameters::strip;
        // Only a placed snapshot replaces the fader: an envelope multiplies it.
        let plays = update(&mut self.volume, &mut lanes.volume, strip::VOLUME);
        let volume = plays && self.volume.is_none();
        update(&mut self.trim, &mut lanes.trim, strip::TRIM_VOLUME);
        update(&mut self.mute, &mut lanes.mute, strip::MUTE);
        let pan = update(&mut self.pan, &mut lanes.pan, strip::PAN);
        let width = update(&mut self.width, &mut lanes.width, strip::WIDTH);
        changed |= lanes.volume_replaces != volume || lanes.pan_replaces != pan || lanes.width_replaces != width;
        lanes.volume_replaces = volume;
        lanes.pan_replaces = pan;
        lanes.width_replaces = width;
        let leads = vca(project, track, Stage::Fader);
        if lanes.vca != leads {
            lanes.vca = leads;
            changed = true;
        }
        changed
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
            .filter_map(|lead| {
                let target = target(*lead);
                lane(project, target.clone())
                    .map(|(lane, _)| lane)
                    .or_else(|| placed_lead(project, *lead, &target))
            })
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

/// What a placed snapshot does to a lead's fader, over the fader's own
/// gain: the rule multiplies that in already.
fn placed_lead(project: &ProjectState, lead: TrackId, target: &Target) -> Option<Lane> {
    let own = project.mixer.strip(lead).gain;
    let mut lane = placed(project, &target.address()).filter(|_| own > 0.0)?;
    for point in &mut lane.points {
        point.value /= own;
    }
    Some(lane)
}

/// One mute lane muting wherever any of `lanes` does: one lane as it is;
/// several as steps at each of their points.
pub fn any_muting(mut lanes: Vec<Lane>) -> Option<Lane> {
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
pub fn multiplied(mut lanes: Vec<Lane>) -> Option<Lane> {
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
pub const PRE_FX: Settings = Settings::UNITY;

/// A track's pre-FX volume and pan envelopes (and its VCA leads' volume, for
/// a pre-FX follower: [`vca`]), as its pre-FX node plays
/// them: each multiplies (volume) or adds (pan) whatever the mode, as they
/// did at the fader.
pub fn pre_fx_lanes(project: &ProjectState, track: TrackId) -> Lanes {
    let get = |target: Target| lane(project, target).map(|(lane, _)| lane);
    Lanes {
        volume: get(Target::VolumePreFx(track)),
        pan: get(Target::PanPreFx(track)),
        vca: vca(project, track, Stage::PreFx),
        ..Lanes::default()
    }
}

/// The master's fader's settings.
pub fn master_settings(project: &ProjectState) -> Settings {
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
        live: 1.0,
    }
}

pub fn master_lanes(project: &ProjectState) -> Lanes {
    let mut result = lanes(
        project,
        Some(Target::MasterVolume),
        trim(project, Holder::Master),
        Some(Target::MasterPan),
        None,
        None,
        None,
    );
    result.mute = lane_on(project, &parameters::Address::new(Holder::Master, parameters::strip::MUTE)).map(|(lane, _)| lane);
    if let Some((lane, replaces)) = lane_on(project, &parameters::Address::new(Holder::Master, parameters::strip::WIDTH)) {
        (result.width, result.width_replaces) = (Some(lane), replaces);
    }
    result
}

/// A send's level and pan as a fader applies them, by the old engine's
/// rule (`render/node.rs`, `sends`): its gain panned by the balance law,
/// turned over if its polarity is; silent while it's muted or its track
/// plays nothing under a solo (the old engine ran no sends of a track it
/// skipped).
pub fn send_settings(project: &ProjectState, id: SendId) -> Settings {
    let Some(send) = project.routing.send(id) else {
        return Settings::SILENT;
    };
    Settings {
        gain: send.gain,
        pan: send.pan,
        inverted: send.inverted,
        silent: send.muted || project.solo_mix().pass(&project.tracks, &project.routing, send.from) == mixer::Pass::Off,
        ..Settings::UNITY
    }
}

pub fn send_lanes(project: &ProjectState, id: SendId) -> Lanes {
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
pub fn item_envelopes(project: &ProjectState) -> item::ItemEnvelopes {
    let mut out = item::ItemEnvelopes::new();
    for envelope in project.automation.envelopes() {
        if !project.plays(envelope) {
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

/// A direct recording can be metered without an offline engine when the
/// trim and fader are static and no other track contributes to this one.
/// The point listener bypasses the master and the downstream strips.
#[must_use]
pub fn direct_gains(project: &ProjectState, track: TrackId, after: bool) -> Option<(f32, [f32; 4])> {
    if !project.routing.parent_send(track)
        || project.routing.receives(track).next().is_some()
        || project.tracks.all().iter().any(|one| one.parent == Some(track))
        || !project.groups.vca_leads(track).is_empty()
        || pre_fx_lanes(project, track) != Lanes::default()
        || (after && track_lanes(project, track) != Lanes::default())
    {
        return None;
    }
    let trim = trim_settings(project, track).gain as f32;
    let mut settings = if after { track_settings(project, track) } else { Settings::UNITY };
    if after {
        settings.silent = project.mixer.strip(track).muted || project.mixer.in_a_muted_folder(&project.tracks, track);
    }
    let g = super::Gains::of(settings.matrix());
    Some((trim, [g.ll, g.lr, g.rl, g.rr]))
}

#[cfg(test)]
mod placed_snapshots {
    use super::*;
    use automation::{AutomationAction, Envelope, EnvelopeId};
    use curve::Point;
    use mix_snapshot::{SnapshotAction, SnapshotId};
    use mixer::MixerAction;

    const TRACK: TrackId = TrackId(1);

    /// A track at 0.5 with a snapshot of it at 1, placed at 2 s over 1 s.
    fn song() -> ProjectState {
        let project = ProjectState::from_parts([track::Track::new(TRACK, "Vocal")], []);
        let id = SnapshotId(1);
        let take = SnapshotAction::TakeSnapshot {
            id,
            name: "Up".into(),
            scope: None,
            only: None,
            parent: None,
        };
        let down = MixerAction::SetVolume {
            id: TRACK.into(),
            gain: 0.5,
        };
        let place = SnapshotAction::PlaceSnapshot { id, at: 2.0, glide: 1.0 };
        [take.into(), down.into(), place.into()]
            .iter()
            .fold(project, |project, action| project.apply(action).expect("allowed"))
    }

    fn gain_at(project: &ProjectState, seconds: f64) -> f64 {
        let left = f64::from(track_lanes(project, TRACK).gains(&track_settings(project, TRACK), seconds, 0.0).ll);
        (left * 1e6).round() / 1e6
    }

    #[test]
    fn a_placed_snapshot_glides_the_fader_there() {
        let project = song();
        let still = {
            let mut still = project.clone();
            still.snapshots = Default::default();
            gain_at(&still, 0.0)
        };
        assert_eq!([gain_at(&project, 0.0), gain_at(&project, 2.0)], [still, still]);
        assert!((gain_at(&project, 2.5) / still - 1.5).abs() < 1e-3);
        assert!((gain_at(&project, 9.0) / still - 2.0).abs() < 1e-3);
        // A fader followed track by track hears the place go, too.
        let (controller, _processor) = crate::StripFader::new(Settings::UNITY, time::SampleRate::constant(48_000));
        let mut fader = Fader::new(controller);
        fader.follow_track(Settings::UNITY, &project, TRACK);
        assert!(fader.lanes.volume_replaces);
        let gone = project.apply(&SnapshotAction::RemovePlacedSnapshot { at: 2.0 }.into()).unwrap();
        fader.follow_track(Settings::UNITY, &gone, TRACK);
        assert_eq!(fader.lanes, Lanes::default());
    }

    #[test]
    fn an_envelope_somebody_wrote_is_played_as_it_was() {
        let ride = Envelope {
            points: vec![Point::new(0.0, 0.25)],
            ..Envelope::new(EnvelopeId(1), Target::Volume(TRACK))
        };
        let add = AutomationAction::AddEnvelope { envelope: ride };
        let project = song().apply(&add.into()).unwrap();
        let mut without = project.clone();
        without.snapshots = Default::default();
        for seconds in [0.0, 2.5, 9.0] {
            assert_eq!(gain_at(&project, seconds), gain_at(&without, seconds));
        }
    }
}

#[cfg(test)]
mod revisions {
    use super::*;
    use automation::{Automation, Envelope, EnvelopeId};
    use curve::Point;

    #[test]
    fn editing_pan_does_not_rebuild_the_volume_curve() {
        let track = TrackId(1);
        let mut project = ProjectState::default();
        let volume = Envelope {
            points: vec![Point::new(0., 0.5), Point::new(1., 0.75)],
            ..Envelope::new(EnvelopeId(1), Target::Volume(track))
        };
        let pan = |value| Envelope {
            points: vec![Point::new(0., value)],
            ..Envelope::new(EnvelopeId(2), Target::Pan(track))
        };
        project.automation = Automation::from_envelopes([volume, pan(0.)]);
        let (controller, _processor) = crate::StripFader::new(Settings::UNITY, time::SampleRate::constant(48_000));
        let mut fader = Fader::new(controller);
        fader.follow_track(Settings::UNITY, &project, track);
        let buffer = fader.lanes.volume.as_ref().unwrap().points.as_ptr();
        project.automation.put(pan(0.25));
        fader.follow_track(Settings::UNITY, &project, track);
        assert_eq!(fader.lanes.pan.as_ref().unwrap().points[0].value, 0.25);
        assert_eq!(fader.lanes.volume.as_ref().unwrap().points.as_ptr(), buffer);
        assert_eq!(fader.lanes, track_lanes(&project, track));
        let mut next = pan(-0.5);
        project.automation.put(next.clone());
        fader.follow_track(Settings::UNITY, &project, track);
        assert_eq!(fader.lanes.pan.as_ref().unwrap().points[0].value, -0.5);
        next.bypassed = true;
        project.automation.put(next);
        fader.follow_track(Settings::UNITY, &project, track);
        assert!(fader.lanes.pan.is_none());
        assert_eq!(fader.lanes.volume.as_ref().unwrap().points.as_ptr(), buffer);
    }
}
