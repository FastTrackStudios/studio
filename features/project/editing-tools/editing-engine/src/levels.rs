//! Write the leveler's steps on the audio items heard over each interval.
//! Envelope time is relative to the whole item, even for a short comp area.

use std::collections::BTreeMap;

use automation::{Author, AutomationAction, Envelope, EnvelopeId, Target};
use curve::{Point, Shape};
use editing::{LevelChange, RequestError, Song};
use project::{ProjectAction, ProjectState};

/// Plan one edit, with user-drawn automation protected by the same rule
/// as the other authored writes.
///
/// # Errors
/// A gain outside the allowed range or an incompatible item envelope.
pub fn level_actions(project: &ProjectState, song: &Song, levels: &[LevelChange]) -> Result<Vec<ProjectAction>, RequestError> {
    let mut tracks = BTreeMap::new();
    for level in levels.iter().filter(|level| level.length > 0.) {
        tracks.entry(level.track).or_insert_with(Vec::new).push(level);
    }
    let mut changes = BTreeMap::new();
    for (track, steps) in tracks {
        for heard in song.heard_items(track) {
            let Some(item) = song.items.get(heard.id) else { continue };
            if editing::service::source_of(item).is_none() {
                continue;
            }
            for step in &steps {
                let start = step.at.max(heard.position);
                let end = (step.at + step.length).min(heard.end());
                if start < end {
                    let events = changes.entry(item.id).or_insert_with(Vec::new);
                    events.push((start - item.position, 1, step.db));
                    events.push((end - item.position, -1, -step.db));
                }
            }
        }
    }
    let mut next = project.automation.envelopes().iter().map(|line| line.id.0).max().unwrap_or(0);
    let mut actions = Vec::new();
    for (item, mut events) in changes {
        let target = Target::ItemVolume(item);
        let (_, high) = target.range();
        let line = project.automation.on(&target.clone().into());
        let mut envelope = match line {
            Some(line) => {
                if line.time != automation::EnvelopeTime::Seconds
                    || line.bypassed
                    || project.mode_for(&line.target) == automation::Mode::Off
                {
                    return Err(RequestError::Refused {
                        why: "An item volume envelope is bypassed or follows beats".into(),
                    });
                }
                line.clone()
            }
            None => {
                next += 1;
                Envelope::new(EnvelopeId(next), target)
            }
        };
        let mut added = line.is_some();
        // Sum simultaneous class rides in dB. Finish each continuous span
        // separately so the leveler cannot erase a ride in a gap.
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut points = Vec::new();
        let (mut db, mut active) = (0., 0);
        let mut steps = events.into_iter().peekable();
        while let Some((at, count, delta)) = steps.next() {
            active += count;
            db += delta;
            if steps.peek().is_some_and(|(time, _, _)| *time == at) {
                continue;
            }
            if active > 0 {
                let gain = 10_f64.powf(db / 20.);
                if !gain.is_finite() || gain > high {
                    return Err(RequestError::Refused {
                        why: "The ride exceeds the item's volume range".into(),
                    });
                }
                if points.is_empty() && at > 0. && envelope.points.first().is_none_or(|p| p.at >= at) {
                    points.push(held(0., envelope.value_at(0.).unwrap_or(1.)));
                }
                points.push(held(at, gain));
                continue;
            }
            db = 0.;
            if points.iter().all(|point| point.value == 1.) && envelope.points.is_empty() {
                points.clear();
                continue;
            }
            points.push(held(at, envelope.value_at(at).unwrap_or(1.)));
            let write = std::mem::take(&mut points);
            let written = automation::plan_authored(&envelope, &Author::Leveler, &write, true).map_err(|_| RequestError::Refused {
                why: "Cannot write the item volume envelope".into(),
            })?;
            if written.points == envelope.points {
                continue;
            }
            if !added {
                actions.push(ProjectAction::Automation(AutomationAction::AddEnvelope {
                    envelope: envelope.clone(),
                }));
                added = true;
            }
            actions.push(ProjectAction::Automation(AutomationAction::WriteAuthored {
                id: envelope.id,
                author: Author::Leveler,
                points: write,
                keep_user_edits: true,
            }));
            envelope = written;
        }
    }
    Ok(actions)
}

fn held(at: f64, gain: f64) -> Point {
    Point {
        shape: Shape::Square,
        ..Point::new(at, gain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use item::ItemId;
    use track::{Track, TrackId};

    #[test]
    fn levels_only_change_the_time_covered_on_each_item() {
        let track = TrackId(1);
        let audio = audio_item::AudioItem::new("mic.wav");
        let items = [audio.item(ItemId(1), track, 2., 1.), audio.item(ItemId(2), track, 3., 1.)];
        let project = ProjectState::from_parts([Track::new(track, "Mic")], items);
        let song = Song {
            items: project.items.clone(),
            tracks: project.tracks.clone(),
            ..Song::default()
        };
        let levels = [LevelChange {
            track,
            at: 2.5,
            length: 1.,
            db: -6.,
        }];
        let actions = level_actions(&project, &song, &levels).unwrap();
        let leveled = project.apply_all(&actions).unwrap();
        let gain = |n, at| {
            leveled
                .automation
                .on(&Target::ItemVolume(ItemId(n)).into())
                .unwrap()
                .value_at(at)
                .unwrap()
        };
        assert_eq!(gain(1, 0.25), 1.);
        assert_eq!(gain(2, 0.75), 1.);
        for value in [gain(1, 0.75), gain(2, 0.25)] {
            assert!((value - 10_f64.powf(-0.3)).abs() < 1e-10);
        }
        assert_eq!(leveled.items, project.items);
        assert!(level_actions(&leveled, &song, &levels).unwrap().is_empty());
        let earlier = [LevelChange {
            track,
            at: 2.1,
            length: 0.2,
            db: -3.,
        }];
        let both = leveled.apply_all(&level_actions(&leveled, &song, &earlier).unwrap()).unwrap();
        let line = both.automation.on(&Target::ItemVolume(ItemId(1)).into()).unwrap();
        assert_eq!(line.value_at(0.75), Some(gain(1, 0.75)));
        assert_eq!(line.value_at(0.4), Some(1.));
        assert_eq!(line.value_at(0.2), Some(10_f64.powf(-0.15)));
    }

    #[test]
    fn levels_keep_a_hand_drawn_point_and_leave_silent_ranges_alone() {
        let track = TrackId(1);
        let id = ItemId(1);
        let audio = audio_item::AudioItem::new("mic.wav");
        let project = ProjectState::from_parts([Track::new(track, "Mic")], [audio.item(id, track, 0., 1.)]);
        let song = Song {
            items: project.items.clone(),
            tracks: project.tracks.clone(),
            ..Song::default()
        };
        let level = LevelChange {
            track,
            at: 0.,
            length: 1.,
            db: -6.,
        };
        assert!(
            level_actions(&project, &song, &[LevelChange { db: 0., ..level }])
                .unwrap()
                .is_empty()
        );
        let target = Target::ItemVolume(id);
        let line = EnvelopeId(12);
        let project = project
            .apply_all(&[
                ProjectAction::Automation(AutomationAction::AddEnvelope {
                    envelope: Envelope::new(line, target),
                }),
                ProjectAction::Automation(AutomationAction::AddPoint {
                    id: line,
                    point: held(0.5, 0.8),
                }),
            ])
            .unwrap();
        let result = project.apply_all(&level_actions(&project, &song, &[level]).unwrap()).unwrap();
        let after = result.automation.get(line).unwrap();
        assert_eq!(after.value_at(0.5), Some(0.8));
        assert_eq!(after.points, project.automation.get(line).unwrap().points);
    }
}
