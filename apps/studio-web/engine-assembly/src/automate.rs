//! What each strip's fader plays: its settings and the envelopes that move
//! them. Ported as is from `apps/studio/engine-assembly/src/automate.rs` (the
//! desktop engine's), less what the web engine doesn't make yet (effects'
//! lanes, patch changes). The two must stay alike: the null test
//! (`tests/null.rs`) hears it when they don't.

use automation::{Mode, Target};
use project::ProjectState;
use routing::SendId;
use strip_fader::{Lane, Lanes, Settings, StripFaderController};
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

/// Its points in seconds, valued as its scaling joins them.
pub(crate) fn played(project: &ProjectState, envelope: &automation::Envelope) -> Vec<curve::Point> {
    let mut points = automation::flatten_in_seconds(envelope, &project.automation_items, &project.tempo);
    for point in &mut points {
        point.value = envelope.scaling.to_curve(point.value);
    }
    points
}

fn lane(project: &ProjectState, target: Target) -> Option<(Lane, bool)> {
    let envelope = project.automation.on(&target.address())?;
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

fn lanes(project: &ProjectState, volume: Option<Target>, pan: Option<Target>, mute: Option<Target>, width: Option<Target>) -> Lanes {
    let get = |target: Option<Target>| target.and_then(|target| lane(project, target));
    let (volume, pan, width) = (get(volume), get(pan), get(width));
    Lanes {
        // REAPER 7 plays a track's fader times its volume envelope in every
        // mode, read included: the envelope never replaces the fader.
        volume_replaces: false,
        pan_replaces: pan.as_ref().is_some_and(|(_, replaces)| *replaces),
        width_replaces: width.as_ref().is_some_and(|(_, replaces)| *replaces),
        volume: volume.map(|(lane, _)| lane),
        pan: pan.map(|(lane, _)| lane),
        width: width.map(|(lane, _)| lane),
        trim: None,
        vca: None,
        pan_pre_fx: None,
        mute: get(mute).map(|(lane, _)| lane),
    }
}

/// A track's fader: its strip, silent while muted or left out of a solo.
/// It pans by its strip's pan mode, law, width and dual pan
/// (`mixer::Mixer::panning`, REAPER's matrix).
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

/// A track's trim: its gain at the centre, never silent.
pub(crate) fn trim_settings(project: &ProjectState, track: TrackId) -> Settings {
    Settings {
        gain: 10f64.powf(project.mixer.strip(track).trim / 20.0),
        ..Settings::UNITY
    }
}

pub(crate) fn track_lanes(project: &ProjectState, track: TrackId) -> Lanes {
    lanes(
        project,
        Some(Target::Volume(track)),
        Some(Target::Pan(track)),
        Some(Target::Mute(track)),
        Some(Target::Width(track)),
    )
}

/// A track's pre-FX node: unity, its envelopes the only thing it plays.
pub(crate) const PRE_FX: Settings = Settings::UNITY;

pub(crate) fn pre_fx_lanes(project: &ProjectState, track: TrackId) -> Lanes {
    let get = |target: Target| lane(project, target).map(|(lane, _)| lane);
    Lanes {
        volume: get(Target::VolumePreFx(track)),
        pan: get(Target::PanPreFx(track)),
        ..Lanes::default()
    }
}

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
    lanes(project, Some(Target::MasterVolume), Some(Target::MasterPan), None, None)
}

/// A send's level and pan (the old engine's rule): silent while muted or
/// while its track plays nothing under a solo.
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
        Some(Target::SendPan(id)),
        Some(Target::SendMute(id)),
        None,
    )
}

/// Every item's envelopes as its player applies them.
pub(crate) fn item_envelopes(project: &ProjectState) -> item::ItemEnvelopes {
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
