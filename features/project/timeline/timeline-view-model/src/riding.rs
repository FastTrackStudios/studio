//! Rides being written: what the lanes show of them before they're in the
//! song. A control never automated has its lane from the first move, and the
//! hand's own line is drawn over the curve it replaces.

use automation::{Automation, AutomationAction, Envelope, EnvelopeId};
use automation_writing::UnderWay;
use project::ProjectState;

/// What hands ride now, as the engine's writer has it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Riding {
    pub under_way: Vec<UnderWay>,
    /// The envelopes the song doesn't have yet: each written with its first
    /// pass.
    pub made: Vec<Envelope>,
}

/// The lanes rides are written on ([`Riding::lanes`]): the same while the
/// hands only move.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ridden {
    made: Vec<Envelope>,
    /// Those of the song's own that are ridden.
    there: Vec<parameters::Address>,
}

impl Riding {
    /// The controls a pass has something of.
    fn written(&self) -> impl Iterator<Item = &UnderWay> {
        self.under_way.iter().filter(|one| one.pass.is_some() && !one.values.is_empty())
    }

    #[must_use]
    pub fn lanes(&self) -> Ridden {
        let made: Vec<Envelope> = self
            .made
            .iter()
            .filter(|envelope| self.written().any(|one| one.address == envelope.target))
            .cloned()
            .collect();
        let there = self.written().map(|one| one.address.clone());
        Ridden {
            there: there.filter(|address| made.iter().all(|one| one.target != *address)).collect(),
            made,
        }
    }

    /// The line of the ride on `address`, as its lane has it: (seconds, 0 to
    /// 1 up the lane), and where it's held now.
    #[must_use]
    pub fn line(&self, address: &parameters::Address) -> Option<(Vec<(f64, f64)>, f64)> {
        let one = self.written().find(|one| one.address == *address)?;
        let lane = |value: f64| crate::lane_value(address, value);
        let points: Vec<_> = one.values.iter().map(|&(at, value)| (at, lane(value))).collect();
        let held = one.held.map_or_else(|| points.last().map_or(0.0, |last| last.1), lane);
        Some((points, held))
    }
}

impl Ridden {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.made.is_empty() && self.there.is_empty()
    }

    /// `project`'s automation with every ridden lane shown.
    #[must_use]
    pub fn shown(&self, project: &ProjectState) -> Automation {
        let mut automation = project.automation.clone();
        let mut run = |automation: &mut Automation, action| {
            if let Ok(with) = automation.apply(&action) {
                *automation = with;
            }
        };
        for envelope in &self.made {
            // One shown with nothing on it yet: this in its place.
            run(&mut automation, AutomationAction::RemoveEnvelope { id: envelope.id });
            run(
                &mut automation,
                AutomationAction::AddEnvelope {
                    envelope: envelope.clone(),
                },
            );
        }
        let hidden: Vec<EnvelopeId> = self
            .there
            .iter()
            .filter_map(|address| automation.on(address))
            .filter(|envelope| !envelope.visible)
            .map(|envelope| envelope.id)
            .collect();
        for id in hidden {
            run(&mut automation, AutomationAction::ShowEnvelope { id, visible: true });
        }
        automation
    }
}

/// A finished pass's `step`, and its lane shown with it where that's hidden:
/// what was ridden is seen, and one undo takes both back.
#[must_use]
pub fn seen(project: &ProjectState, mut step: Vec<project::ProjectAction>) -> Vec<project::ProjectAction> {
    let hidden: Vec<EnvelopeId> = step
        .iter()
        .filter_map(|action| match action {
            project::ProjectAction::Automation(AutomationAction::WritePoints { id, .. }) => project.automation.get(*id),
            _ => None,
        })
        .filter(|envelope| !envelope.visible)
        .map(|envelope| envelope.id)
        .collect();
    step.extend(
        hidden
            .into_iter()
            .map(|id| AutomationAction::ShowEnvelope { id, visible: true }.into()),
    );
    step
}

#[cfg(test)]
mod tests {
    use super::*;
    use automation::Target;
    use curve::Point;
    use track::{Track, TrackId};

    const VOX: TrackId = TrackId(1);

    fn ridden(address: parameters::Address) -> UnderWay {
        UnderWay {
            address,
            pass: Some(1),
            held: Some(0.5),
            values: vec![(2.0, 1.0), (3.0, 0.5)],
        }
    }

    /// The first ride of a fader has its lane while it's written, and the
    /// hand's moves alone ask for no new lanes.
    #[test]
    fn a_first_ride_has_its_lane_at_once() {
        let song = ProjectState::from_parts([Track::new(VOX, "Vox")], []);
        let envelope = Envelope {
            points: vec![Point::new(0.0, 1.0)],
            visible: true,
            ..Envelope::new(EnvelopeId(1), Target::Volume(VOX))
        };
        let mut riding = Riding {
            under_way: vec![UnderWay {
                values: Vec::new(),
                ..ridden(envelope.target.clone())
            }],
            made: vec![envelope.clone()],
        };
        assert!(riding.lanes().is_empty(), "held, nothing said yet");
        riding.under_way = vec![ridden(envelope.target.clone())];
        let lanes = riding.lanes();
        assert!(lanes.shown(&song).get(EnvelopeId(1)).is_some_and(|lane| lane.visible));
        assert_eq!(riding.line(&envelope.target), Some((vec![(2.0, 0.8), (3.0, 0.4)], 0.4)));
        riding.under_way[0].values.push((3.5, 0.6));
        assert_eq!(riding.lanes(), lanes, "the same lanes as it goes on");
    }

    /// A hidden lane is shown while it's ridden, and stays so in the same step.
    #[test]
    fn a_hidden_lane_shows_when_its_ridden_and_goes_back_with_undo() {
        let envelope = Envelope {
            points: vec![Point::new(0.0, 1.0)],
            ..Envelope::new(EnvelopeId(7), Target::Volume(VOX))
        };
        let song = ProjectState::from_parts([Track::new(VOX, "Vox")], [])
            .apply(
                &AutomationAction::AddEnvelope {
                    envelope: envelope.clone(),
                }
                .into(),
            )
            .expect("added");
        let riding = Riding {
            under_way: vec![ridden(envelope.target)],
            made: Vec::new(),
        };
        assert!(riding.lanes().shown(&song).get(EnvelopeId(7)).is_some_and(|lane| lane.visible));
        let write = AutomationAction::WritePoints {
            id: EnvelopeId(7),
            points: vec![Point::new(2.0, 0.5)],
        };
        let step = seen(&song, vec![write.into()]);
        let after = song.apply_all(&step).expect("written");
        assert!(after.automation.get(EnvelopeId(7)).is_some_and(|lane| lane.visible));
        assert_eq!(seen(&after, step[..1].to_vec()).len(), 1, "shown already");
    }
}
