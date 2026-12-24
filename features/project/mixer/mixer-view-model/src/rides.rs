//! What a strip's fader and pan show where an envelope plays them: they
//! move with the song, as a console's do. In trim/read the fader is its
//! own (it trims what the envelope plays), so it stays where it's put.

use automation::Mode;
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
}

/// Every strip's fader and pan an envelope moves.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rides(Vec<Lane>);

/// One control where it's played to now: a gain, or a pan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ride {
    pub on: (StripId, Drag),
    pub value: f64,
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
        let moves = project
            .automation
            .envelopes()
            .iter()
            .filter(|envelope| project.plays(envelope) && project.mode_for(&envelope.target) != Mode::TrimRead);
        let lanes = moves.filter_map(|envelope| {
            let on = control(&envelope.target)?;
            let mut points = automation::flatten_in_seconds(envelope, &project.automation_items, &project.tempo);
            for point in &mut points {
                point.value = envelope.scaling.to_curve(point.value);
            }
            Some(Lane {
                on,
                points,
                scaling: envelope.scaling,
            })
        });
        Rides(lanes.collect())
    }

    /// Where each is at `seconds`.
    #[must_use]
    pub fn at(&self, seconds: f64) -> Vec<Ride> {
        self.0
            .iter()
            .filter_map(|lane| {
                Some(Ride {
                    on: lane.on,
                    value: lane.scaling.gain(curve::value_at(&lane.points, seconds)?),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use automation::{AutomationAction, Envelope, EnvelopeId, ModeOwner};
    use track::{Track, TrackId};

    const KICK: TrackId = TrackId(1);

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

    #[test]
    fn a_fader_is_where_its_envelope_plays_it() {
        for mode in [Mode::Read, Mode::Touch, Mode::Latch] {
            let rides = Rides::of(&song(mode));
            assert_eq!(
                rides.at(1.0),
                [Ride {
                    on: (StripId::Track(KICK), Drag::Volume),
                    value: 0.75
                }],
                "{mode:?}"
            );
        }
    }

    #[test]
    fn trimming_or_off_the_fader_is_its_own() {
        for mode in [Mode::TrimRead, Mode::Off] {
            assert_eq!(Rides::of(&song(mode)), Rides::default(), "{mode:?}");
        }
    }
}
