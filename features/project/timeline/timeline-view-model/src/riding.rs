//! Rides being written: what the lanes show of them before they're in the
//! song. A control never automated has its lane from the first move, and the
//! hand's own line is drawn over the curve it replaces.

use std::rc::Rc;

use automation::{Automation, AutomationAction, Envelope, EnvelopeId};
use automation_writing::UnderWay;
use parameters::Address;
use project::ProjectState;

/// What hands ride now, as the engine's writer has it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Riding {
    pub under_way: Vec<UnderWay>,
    /// The envelopes the song doesn't have yet: each written with its first
    /// pass.
    pub made: Vec<Envelope>,
    /// What was ridden while the lanes are hidden: only these are shown,
    /// till all of them are.
    pub alone: Vec<Address>,
}

/// The lanes rides are written on ([`Riding::lanes`]): the same while the
/// hands only move.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ridden {
    made: Vec<Envelope>,
    /// Those of the song's own that are ridden.
    there: Vec<Address>,
    /// [`Riding::alone`].
    pub alone: Vec<Address>,
}

impl Riding {
    /// The controls a pass has something of.
    fn written(&self) -> impl Iterator<Item = &UnderWay> {
        self.under_way.iter().filter(|one| one.pass.is_some() && !one.values.is_empty())
    }

    /// What's written has its lane at once: with the lanes hidden (not
    /// `all`) its own alone, which stays when it's let go.
    pub fn keep_alone(&mut self, all: bool) {
        if all {
            self.alone.clear();
            return;
        }
        let new = self
            .written()
            .map(|one| &one.address)
            .filter(|address| !self.alone.contains(address));
        let new: Vec<Address> = new.cloned().collect();
        self.alone.extend(new);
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
            alone: self.alone.clone(),
            made,
        }
    }

    /// Whether anything is being written.
    #[must_use]
    pub fn is_written(&self) -> bool {
        self.written().next().is_some()
    }

    /// The line of the ride on `address`, brought up to now, and where it's
    /// held. Only what's new is worked out: a pass can be as long as the song.
    pub fn line(&self, address: &Address, line: &mut Line) -> Option<f64> {
        let one = self.written().find(|one| one.address == *address)?;
        if line.pass != one.pass || line.points.len() > one.values.len() {
            *line = Line {
                pass: one.pass,
                ..Line::default()
            };
        }
        let lane = |value: f64| crate::lane_value(address, value);
        let new = &one.values[line.points.len()..];
        if !new.is_empty() {
            Rc::make_mut(&mut line.points).extend(new.iter().map(|&(at, value)| (at, lane(value))));
        }
        Some(one.held.map_or_else(|| line.points.last().map_or(0.0, |last| last.1), lane))
    }
}

/// A ride's line as its lane has it: (seconds, 0 to 1 up the lane).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line {
    pass: Option<u64>,
    pub points: Rc<Vec<(f64, f64)>>,
}

impl Ridden {
    /// What's ridden now.
    pub fn addresses(&self) -> impl Iterator<Item = &Address> {
        self.made.iter().map(|envelope| &envelope.target).chain(&self.there)
    }

    /// Whether `strip` is of a track ridden now: in the arrangement then,
    /// also where it's left out of it (a bus).
    #[must_use]
    pub fn is_on(&self, project: &ProjectState, strip: mixer::StripId) -> bool {
        self.made
            .iter()
            .chain(self.there.iter().filter_map(|address| project.automation.on(address)))
            .any(|envelope| crate::envelope::lane_track(project, envelope) == Some(strip))
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.made.is_empty() && self.there.is_empty() && self.alone.is_empty()
    }

    /// `project`'s automation with every ridden lane shown, and no other
    /// where they're [`alone`](Self::alone).
    #[must_use]
    pub fn shown(&self, project: &ProjectState) -> Automation {
        let mut automation = project.automation.clone();
        let run = |automation: &mut Automation, action| {
            if let Ok(with) = automation.apply(&action) {
                *automation = with;
            }
        };
        for envelope in &self.made {
            let mut envelope = envelope.clone();
            // One shown with nothing on it yet: this in its place.
            if let Some(id) = automation.on(&envelope.target).map(|there| there.id) {
                run(&mut automation, AutomationAction::RemoveEnvelope { id });
                envelope.id = id;
            }
            // Its number may be another control's by now, added meanwhile.
            if automation.get(envelope.id).is_some() {
                let last = automation.envelopes().iter().map(|envelope| envelope.id.0).max().unwrap_or(0);
                envelope.id = EnvelopeId(last + 1);
            }
            run(&mut automation, AutomationAction::AddEnvelope { envelope });
        }
        let turned: Vec<(EnvelopeId, bool)> = automation
            .envelopes()
            .iter()
            .filter_map(|envelope| {
                let ridden = self.there.contains(&envelope.target);
                let alone = self.alone.is_empty() || self.alone.contains(&envelope.target);
                let visible = ridden || (alone && envelope.visible);
                (visible != envelope.visible).then_some((envelope.id, visible))
            })
            .collect();
        for (id, visible) in turned {
            run(&mut automation, AutomationAction::ShowEnvelope { id, visible });
        }
        automation
    }
}

/// A finished pass's `step`, with its lane shown where that's hidden, and its
/// track where the arrangement leaves it out: what was ridden is seen, and
/// one undo takes it all back.
#[must_use]
pub fn seen(project: &ProjectState, mut step: Vec<project::ProjectAction>) -> Vec<project::ProjectAction> {
    use project::ProjectAction;
    let written = |action: &ProjectAction| match action {
        ProjectAction::Automation(AutomationAction::WritePoints { id, .. }) => project.automation.get(*id).cloned(),
        ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }) => Some(envelope.clone()),
        _ => None,
    };
    let ridden: Vec<Envelope> = step.iter().filter_map(written).collect();
    let lanes = ridden.iter().filter(|envelope| !envelope.visible).map(|envelope| {
        AutomationAction::ShowEnvelope {
            id: envelope.id,
            visible: true,
        }
        .into()
    });
    let left_out: std::collections::BTreeSet<track::TrackId> = ridden
        .iter()
        .filter_map(|envelope| match crate::envelope::lane_track(project, envelope)? {
            mixer::StripId::Track(track) => Some(track),
            mixer::StripId::Master(_) => None,
        })
        .filter(|track| project.mixer.look(*track).hidden_in_arrangement)
        .collect();
    let tracks = left_out
        .into_iter()
        .map(|id| mixer::MixerAction::SetShownInArrangement { id, shown: true }.into());
    let shown: Vec<ProjectAction> = lanes.chain(tracks).collect();
    step.extend(shown);
    step
}

#[cfg(test)]
mod tests {
    use super::*;
    use automation::Target;
    use curve::Point;
    use track::{Track, TrackId};

    const VOX: TrackId = TrackId(1);

    fn ridden(address: Address) -> UnderWay {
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
            alone: Vec::new(),
        };
        assert!(riding.lanes().is_empty(), "held, nothing said yet");
        riding.under_way = vec![ridden(envelope.target.clone())];
        let lanes = riding.lanes();
        assert!(lanes.shown(&song).get(EnvelopeId(1)).is_some_and(|lane| lane.visible));
        let mut line = Line::default();
        assert_eq!(riding.line(&envelope.target, &mut line), Some(0.4));
        assert_eq!(*line.points, [(2.0, 0.8), (3.0, 0.4)]);
        riding.under_way[0].values.push((3.5, 1.0));
        riding.line(&envelope.target, &mut line);
        assert_eq!(*line.points, [(2.0, 0.8), (3.0, 0.4), (3.5, 0.8)], "what's new of it");
        (riding.under_way[0].pass, riding.under_way[0].values) = (Some(2), vec![(9.0, 1.0)]);
        riding.line(&envelope.target, &mut line);
        assert_eq!(*line.points, [(9.0, 0.8)], "the next ride is another line");
        assert_eq!(riding.lanes(), lanes, "the same lanes as it goes on");
    }

    /// Another control automated while the first ride goes on may be given
    /// the number the ridden one was to have: both lanes are there.
    #[test]
    fn a_lane_added_under_a_first_ride_does_not_take_its_place() {
        let lane = |target| Envelope {
            visible: true,
            armed: true,
            ..Envelope::new(EnvelopeId(1), target)
        };
        let song = ProjectState::from_parts([Track::new(VOX, "Vox")], [])
            .apply(
                &AutomationAction::AddEnvelope {
                    envelope: lane(Target::Pan(VOX)),
                }
                .into(),
            )
            .expect("added");
        let made = Envelope {
            points: vec![Point::new(0.0, 1.0)],
            ..lane(Target::Volume(VOX))
        };
        let volume = made.target.clone();
        let riding = Riding {
            under_way: vec![ridden(volume.clone())],
            made: vec![made],
            alone: Vec::new(),
        };
        let shown = riding.lanes().shown(&song);
        assert!(shown.on(&Target::Pan(VOX).into()).is_some_and(|lane| lane.visible));
        assert!(shown.on(&volume).is_some_and(|lane| lane.visible && !lane.points.is_empty()));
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
            ..Riding::default()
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

    /// With every lane put away, a ride brings out its own only: it stays
    /// when it's let go, till all are shown.
    #[test]
    fn with_the_lanes_hidden_only_the_ridden_one_comes_out() {
        const GTR: TrackId = TrackId(2);
        let lane = |id, target| Envelope {
            points: vec![Point::new(0.0, 1.0)],
            visible: true,
            ..Envelope::new(EnvelopeId(id), target)
        };
        let lanes = [
            lane(1, Target::Volume(VOX)),
            lane(2, Target::Pan(VOX)),
            lane(3, Target::Volume(GTR)),
        ];
        let ridden_one = lanes[2].target.clone();
        let steps: [project::ProjectAction; 3] = lanes.map(|envelope| AutomationAction::AddEnvelope { envelope }.into());
        let song = ProjectState::from_parts([Track::new(VOX, "Vox"), Track::new(GTR, "Gtr")], [])
            .apply_all(&steps)
            .expect("added");
        let seen = |riding: &Riding| -> Vec<u64> {
            let shown = riding.lanes().shown(&song);
            shown.envelopes().iter().filter(|one| one.visible).map(|one| one.id.0).collect()
        };
        let mut riding = Riding {
            under_way: vec![ridden(ridden_one)],
            ..Riding::default()
        };
        riding.keep_alone(false);
        assert_eq!(seen(&riding), [3]);
        riding.under_way.clear();
        riding.keep_alone(false);
        assert_eq!(seen(&riding), [3], "let go of");
        riding.keep_alone(true);
        assert!(riding.lanes().is_empty(), "all of them are shown");
        assert_eq!(seen(&riding), [1, 2, 3]);
    }

    /// A bus left out of the arrangement is in it from its ride's first
    /// move, and stays with it: one undo takes both back.
    #[test]
    fn a_bus_out_of_sight_comes_out_with_its_ride() {
        const BUS: TrackId = TrackId(3);
        let out = |shown| mixer::MixerAction::SetShownInArrangement { id: BUS, shown };
        let song = ProjectState::from_parts([Track::new(VOX, "Vox"), Track::new(BUS, "Vox Bus")], [])
            .apply(&out(false).into())
            .expect("left out");
        let envelope = Envelope {
            points: vec![Point::new(0.0, 1.0)],
            visible: true,
            ..Envelope::new(EnvelopeId(1), Target::Volume(BUS))
        };
        let riding = Riding {
            under_way: vec![ridden(envelope.target.clone())],
            made: vec![envelope.clone()],
            ..Riding::default()
        };
        assert!(riding.lanes().is_on(&song, BUS.into()));
        assert!(!riding.lanes().is_on(&song, VOX.into()));
        assert_eq!(riding.lanes().addresses().collect::<Vec<_>>(), [&envelope.target]);
        let step = seen(&song, vec![AutomationAction::AddEnvelope { envelope }.into()]);
        assert_eq!(step[1..], [project::ProjectAction::Mixer(out(true))]);
        let after = song.apply_all(&step).expect("written");
        assert!(!after.mixer.look(BUS).hidden_in_arrangement);
    }
}
