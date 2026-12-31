//! What a strip's fader and pan show where an envelope plays them: they
//! move with the song, as a console's do. A fader is played times its
//! envelope, so it shows both together, what's heard; a pan's envelope is
//! the pan. In trim/read the fader is its own (it trims what the envelope
//! plays), so it stays where it's put.
//!
//! A hand moves what's shown: [`own`] is the strip's own value that shows
//! there ([`crate::gang::held_riding`] moves a group so).

use automation::Mode;
use automation_writing::UnderWay;
use curve::{Point, Scaling};
use mixer::StripId;
use parameters::{Address, Holder, strip};
use project::ProjectState;

use crate::hit::Drag;

/// One control an envelope moves, its points in seconds as they're joined.
#[derive(Debug, Clone, PartialEq)]
struct Lane {
    on: (StripId, Drag),
    points: Vec<Point>,
    scaling: Scaling,
    /// The strip's own level, under a fader's envelope.
    level: f64,
}

/// Every strip's fader and pan an envelope moves.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rides(Vec<Lane>);

/// One control where it's played to now: a gain, or a pan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ride {
    pub on: (StripId, Drag),
    /// What's heard, and shown.
    pub value: f64,
    /// What the envelope says there.
    pub envelope: f64,
    /// Held by a hand on a control the song has no envelope of yet: the
    /// value is all of it, none of it the strip's own level.
    pub first: bool,
}

/// Whether an envelope of what `drag` holds is played times its own level (a
/// fader's, a send's), not in its place (a pan's).
pub(crate) fn times(drag: Drag) -> bool {
    matches!(drag, Drag::Volume | Drag::Send(_))
}

pub(crate) fn riding(rides: &[Ride], id: StripId, drag: Drag) -> Option<f64> {
    rides
        .iter()
        .find(|ride| ride.on == (id, drag) && !ride.first)
        .map(|ride| ride.envelope)
}

/// The strip's own value that shows `seen` where `rides` play now: a fader's
/// is what its envelope leaves of it. None where none does: an envelope at
/// silence, or a pan its envelope places.
#[must_use]
pub fn own(rides: &[Ride], id: StripId, drag: Drag, seen: f64) -> Option<f64> {
    match (riding(rides, id, drag), drag) {
        (None, _) => Some(seen),
        (Some(envelope), drag) if times(drag) => (envelope > 0.0).then(|| seen / envelope),
        (Some(_), _) => None,
    }
}

/// `project` with its sends at the levels `rides` play them to: what a list
/// of them and the matrix show.
#[must_use]
pub fn sends_heard(project: &ProjectState, rides: &[Ride]) -> ProjectState {
    let mut heard = project.clone();
    for ride in rides {
        let (_, Drag::Send(id)) = ride.on else { continue };
        let gain = ride.value.clamp(0.0, routing::MAX_GAIN);
        let set = routing::RoutingAction::SetSendLevel { id, gain };
        if let Ok(routing) = heard.routing.apply(&heard.tracks, &set) {
            heard.routing = routing;
        }
    }
    heard
}

/// A level typed on a fader or picked for a send, as its own that shows it.
#[must_use]
pub fn typed(rides: &[Ride], edit: crate::Edit) -> crate::Edit {
    use mixer::MixerAction;
    use project::ProjectAction;
    match edit {
        crate::Edit::Project(ProjectAction::Mixer(MixerAction::SetVolume { id, gain })) => {
            let gain = own(rides, id, Drag::Volume, gain).unwrap_or(gain).min(mixer::MAX_GAIN);
            MixerAction::SetVolume { id, gain }.into()
        }
        crate::Edit::Project(ProjectAction::Routing(routing::RoutingAction::SetSendLevel { id, gain })) => {
            let on = rides.iter().find(|ride| ride.on.1 == Drag::Send(id)).map(|ride| ride.on);
            let own = on.and_then(|(strip, drag)| own(rides, strip, drag, gain));
            crate::sends::set_level(id, own.unwrap_or(gain).min(routing::MAX_GAIN))
        }
        other => other,
    }
}

/// What a strip's `own` value shows where `rides` play now.
#[must_use]
pub fn shown(rides: &[Ride], id: StripId, drag: Drag, own: f64) -> f64 {
    if let Some(ride) = rides.iter().find(|ride| ride.on == (id, drag) && ride.first) {
        return ride.value;
    }
    match (riding(rides, id, drag), drag) {
        (Some(envelope), drag) if times(drag) => own * envelope,
        (Some(envelope), _) => envelope,
        (None, _) => own,
    }
}

/// The controls that show `address`, each with its own level: the one on the
/// faders `to` says ([`crate::faders`]), and for a send's level the send's,
/// which its strip, its list and the matrix show.
fn shown_on(project: &ProjectState, to: Option<track::TrackId>, address: &Address) -> Vec<((StripId, Drag), f64)> {
    let beside = match address.holder {
        Holder::Send(send) if address.parameter == strip::VOLUME.into() => project.routing.send(routing::SendId(send)),
        _ => None,
    };
    let beside = beside.map(|send| ((send.from.into(), Drag::Send(send.id)), send.gain));
    on_faders(project, to, address).into_iter().chain(beside).collect()
}

/// The control `address` is on the faders `to` says ([`crate::faders`]).
fn on_faders(project: &ProjectState, to: Option<track::TrackId>, address: &Address) -> Option<((StripId, Drag), f64)> {
    let own = |(id, drag): (StripId, Drag)| {
        let level = match id {
            StripId::Track(track) => project.mixer.strip(track).gain,
            StripId::Master(_) => project.mixer.master.gain,
        };
        ((id, drag), level)
    };
    let Some(to) = to else { return control(address).map(own) };
    if let Holder::Send(send) = address.holder {
        let send = project.routing.send(routing::SendId(send))?;
        if crate::faders::send(project, to, send.from)?.id != send.id || send.from == to {
            return None;
        }
        let drag = [(strip::VOLUME, Drag::Volume), (strip::PAN, Drag::Pan)];
        let (_, drag) = drag.into_iter().find(|(name, _)| address.parameter == (*name).into())?;
        return Some(((send.from.into(), drag), send.gain));
    }
    let on = control(address)?;
    (matches!(on.0, StripId::Master(_)) || on.0 == to.into()).then(|| own(on))
}

fn control(address: &Address) -> Option<(StripId, Drag)> {
    let id = match address.holder {
        Holder::Track(track) => StripId::Track(track::TrackId(track)),
        Holder::Master => StripId::MASTER,
        _ => return None,
    };
    let is = |name: &str| address.parameter == name.into();
    if is(strip::VOLUME) {
        Some((id, Drag::Volume))
    } else if is(crate::faders::INPUT_TRIM) {
        Some((id, Drag::Trim))
    } else if is(strip::WIDTH) {
        Some((id, Drag::Width))
    } else if is(strip::PAN) {
        Some((id, Drag::Pan))
    } else {
        None
    }
}

impl Rides {
    /// The controls `project`'s envelopes move.
    #[must_use]
    pub fn of(project: &ProjectState) -> Rides {
        Rides::on(project, None)
    }

    /// Those of the faders `to` says: the sends to it, or the tracks' own.
    #[must_use]
    pub fn on(project: &ProjectState, to: Option<track::TrackId>) -> Rides {
        let moves = project
            .automation
            .envelopes()
            .iter()
            .filter(|envelope| project.plays(envelope) && project.mode_for(&envelope.target) != Mode::TrimRead);
        let lanes = moves.flat_map(|envelope| {
            let on = shown_on(project, to, &envelope.target);
            if on.is_empty() {
                return Vec::new();
            }
            let mut points = automation::flatten_in_seconds(envelope, &project.automation_items, &project.tempo);
            for point in &mut points {
                point.value = envelope.scaling.to_curve(point.value);
            }
            let lane = |(on, level)| Lane {
                on,
                points: points.clone(),
                scaling: envelope.scaling,
                level,
            };
            on.into_iter().map(lane).collect()
        });
        Rides(lanes.collect())
    }

    /// Where each is at `seconds`.
    #[must_use]
    pub fn at(&self, seconds: f64) -> Vec<Ride> {
        self.0
            .iter()
            .filter_map(|lane| {
                let envelope = lane.scaling.gain(curve::value_at(&lane.points, seconds)?);
                Some(Ride {
                    on: lane.on,
                    value: if times(lane.on.1) { envelope * lane.level } else { envelope },
                    envelope,
                    first: false,
                })
            })
            .collect()
    }
}

/// `rides` with what hands hold now in place of what their envelopes say: a
/// latched fader stays where it was let go of, as it's heard. `to` as in
/// [`Rides::on`].
#[must_use]
pub fn held(mut rides: Vec<Ride>, project: &ProjectState, to: Option<track::TrackId>, under_way: &[UnderWay]) -> Vec<Ride> {
    for one in under_way {
        let Some(value) = one.held else { continue };
        let first = !project.automation.on(&one.address).is_some_and(|envelope| project.plays(envelope));
        for (on, level) in shown_on(project, to, &one.address) {
            rides.retain(|ride| ride.on != on);
            rides.push(Ride {
                on,
                value: if first || !times(on.1) { value } else { value * level },
                envelope: value,
                first,
            });
        }
    }
    rides
}

#[cfg(test)]
mod tests {
    use super::*;
    use automation::{AutomationAction, Envelope, EnvelopeId, ModeOwner};
    use track::{Track, TrackId};

    const KICK: TrackId = TrackId(1);

    /// A fader at half under an envelope is a quarter where that's at half:
    /// shown so, moved from there, and its own level is what the envelope
    /// leaves of it. A click on it changed its level to the envelope's.
    #[test]
    fn a_fader_under_an_envelope_is_moved_from_where_it_shows() {
        let kick = StripId::Track(KICK);
        let half = mixer::MixerAction::SetVolume { id: kick, gain: 0.5 }.into();
        let song = song(Mode::Read).apply(&half).expect("allowed");
        let rides = Rides::of(&song).at(2.0);
        assert_eq!((rides[0].value, rides[0].envelope), (0.25, 0.5));
        assert_eq!(own(&rides, kick, Drag::Volume, 0.25), Some(0.5), "held where it was: as it was");
        assert_eq!(own(&rides, kick, Drag::Volume, 0.125), Some(0.25), "half as loud");
        assert_eq!(shown(&rides, kick, Drag::Volume, 0.25), 0.125);

        let silent = [Ride {
            envelope: 0.0,
            value: 0.0,
            ..rides[0]
        }];
        assert_eq!(own(&silent, kick, Drag::Volume, 0.5), None, "no level is heard through silence");
        // With none on it, as it is.
        assert_eq!(own(&[], kick, Drag::Volume, 0.3), Some(0.3));
        let panned = [Ride {
            on: (kick, Drag::Pan),
            value: -0.5,
            envelope: -0.5,
            first: false,
        }];
        assert_eq!(own(&panned, kick, Drag::Pan, 0.2), None, "the envelope is the pan");
    }

    fn song(mode: Mode) -> ProjectState {
        let song = ProjectState::from_parts([Track::new(KICK, "Kick")], []);
        let points = vec![Point::new(0.0, 1.0), Point::new(2.0, 0.5)];
        let envelope = Envelope {
            points,
            scaling: Scaling::Amplitude,
            ..Envelope::new(EnvelopeId(1), Address::new(Holder::Track(1), strip::VOLUME))
        };
        let add = AutomationAction::AddEnvelope { envelope }.into();
        song.apply_all(&[
            add,
            AutomationAction::SetTrackMode {
                owner: ModeOwner::Track(KICK),
                mode,
            }
            .into(),
        ])
        .expect("allowed")
    }

    /// With the sends to the reverb on the faders, a send's envelope moves
    /// them and the track's own doesn't; the send on the strip moves always.
    #[test]
    fn a_send_on_a_fader_is_where_its_envelope_plays_it() {
        let verb = TrackId(2);
        let send = routing::Send {
            gain: 0.5,
            ..routing::Send::to_track(routing::SendId(9), KICK, verb)
        };
        let rides = Envelope {
            points: vec![Point::new(0.0, 1.0), Point::new(2.0, 0.5)],
            scaling: Scaling::Amplitude,
            ..Envelope::new(EnvelopeId(2), Address::new(Holder::Send(9), strip::VOLUME))
        };
        let song = song(Mode::Read)
            .apply_all(&[
                track::TrackAction::AddTrack {
                    track: Track::new(verb, "Verb"),
                }
                .into(),
                routing::RoutingAction::AddSend { send }.into(),
                AutomationAction::AddEnvelope { envelope: rides }.into(),
            ])
            .expect("allowed");
        let at = Rides::on(&song, Some(verb)).at(2.0);
        let half = Ride {
            on: (KICK.into(), Drag::Volume),
            value: 0.25,
            envelope: 0.5,
            first: false,
        };
        // Its strip has it too, whatever the faders are.
        let its_own = Ride {
            on: (KICK.into(), Drag::Send(routing::SendId(9))),
            ..half
        };
        assert_eq!(at, [half, its_own]);
        let own = Rides::of(&song).at(2.0);
        assert_eq!(own.len(), 2, "the track's own, and the send's on its strip");
        assert!(own.contains(&its_own), "{own:?}");
    }

    #[test]
    fn a_fader_is_where_its_envelope_plays_it() {
        for mode in [Mode::Read, Mode::Touch, Mode::Latch] {
            let rides = Rides::of(&song(mode));
            assert_eq!(
                rides.at(1.0),
                [Ride {
                    on: (StripId::Track(KICK), Drag::Volume),
                    value: 0.75,
                    envelope: 0.75,
                    first: false,
                }],
                "{mode:?}"
            );
        }
    }

    /// A fader latched and let go of shows what's held, not the old curve:
    /// times its own level over an envelope, all of it where there's none.
    #[test]
    fn a_latched_fader_stays_where_it_was_let_go_of() {
        let kick = StripId::Track(KICK);
        let half = mixer::MixerAction::SetVolume { id: kick, gain: 0.5 }.into();
        let song = song(Mode::Latch).apply(&half).expect("allowed");
        let latched = |parameter: &str| UnderWay {
            address: Address::new(Holder::Track(1), parameter),
            pass: Some(1),
            held: Some(0.5),
            values: vec![(1.0, 0.5)],
        };
        let now = held(
            Rides::of(&song).at(2.0),
            &song,
            None,
            &[latched(strip::VOLUME), latched(strip::PAN)],
        );
        assert_eq!(shown(&now, kick, Drag::Volume, 0.5), 0.25);
        assert_eq!((now[0].value, now[0].first), (0.25, false));
        assert_eq!((now[1].value, now[1].first), (0.5, true), "no pan envelope yet");
        assert_eq!(own(&now, kick, Drag::Pan, 0.3), Some(0.3), "told as it's shown");
        assert_eq!(shown(&now, kick, Drag::Pan, 0.0), 0.5);
        let let_go = UnderWay {
            held: None,
            ..latched(strip::VOLUME)
        };
        assert_eq!(held(Rides::of(&song).at(2.0), &song, None, &[let_go]), Rides::of(&song).at(2.0));
    }

    #[test]
    fn trimming_or_off_the_fader_is_its_own() {
        for mode in [Mode::TrimRead, Mode::Off] {
            assert_eq!(Rides::of(&song(mode)), Rides::default(), "{mode:?}");
        }
    }
}
