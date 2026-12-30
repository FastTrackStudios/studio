//! A ride repaired where it lies: the time selection over a lane, raised by
//! dragging the curve in it, or by its menu's choices, and copied to where
//! the song does the same again.

use automation::edits::{is_gain, to_space};
use automation::stretch::{self, Repair};
use automation::{Envelope, EnvelopeId, PointSet, Span};
use curve::Point;
use project::ProjectState;
use time::{Beats, Seconds};
use timeline::{Pick, Presence, Range, TimelineAction};

use crate::envelope::{seconds_of, time_of};
use crate::{Edit, lane_value, value_at_lane};

/// The most places a copy is offered.
const MOST_PLACES: usize = 8;

/// The time selection, when `seconds` is in it.
#[must_use]
pub fn over(presence: &Presence, seconds: f64) -> Option<Span> {
    presence
        .time_selection
        .filter(|range| range.end > range.start && (range.start..=range.end).contains(&seconds))
        .map(span)
}

fn span(range: Range) -> Span {
    Span {
        from: range.start,
        to: range.end,
    }
}

/// `repair` over `span` of envelope `id`: one step of undo.
#[must_use]
pub fn repaired(project: &ProjectState, id: EnvelopeId, span: Span, repair: Repair) -> Option<Edit> {
    let envelope = project.automation.get(id)?;
    let action = stretch::repair(envelope, &project.tempo, span, repair)?;
    Some(Edit::Project(action.into()))
}

/// How much further a hand puts the curve that took hold of it at lane
/// height `from` and is at `to`: in dB on a gain, else in its own value.
/// None where it's silent: nothing is above silence by some decibels.
#[must_use]
pub fn raised(envelope: &Envelope, from: f64, to: f64) -> Option<f64> {
    let [was, now] = [from, to].map(|lane| value_at_lane(&envelope.target, lane));
    if is_gain(&envelope.target) && was <= 0.0 {
        return None;
    }
    Some(to_space(&envelope.target, now) - to_space(&envelope.target, was))
}

/// `by`, as a lane says a change: `+1.5 dB`, or a share of its range.
#[must_use]
pub fn said(envelope: &Envelope, by: f64) -> String {
    if is_gain(&envelope.target) {
        return format!("{by:+.1} dB");
    }
    let share = lane_value(&envelope.target, by) - lane_value(&envelope.target, 0.0);
    format!("{:+.0} %", share * 100.0)
}

/// What the lane's menu does to the time selection: a name and its edit.
#[must_use]
pub fn choices(project: &ProjectState, presence: &Presence, id: EnvelopeId) -> Vec<(String, Edit)> {
    let Some((envelope, range)) = project.automation.get(id).zip(presence.time_selection) else {
        return Vec::new();
    };
    let continuous = stretch::is_continuous(envelope);
    let (low, high) = (value_at_lane(&envelope.target, 0.0), value_at_lane(&envelope.target, 1.0));
    let steps = if is_gain(&envelope.target) {
        [-1.0, 1.0, -0.5, 0.5]
    } else {
        [-0.1, 0.1, -0.02, 0.02].map(|share| share * (high - low))
    };
    let thin = if is_gain(&envelope.target) { 0.5 } else { (high - low) * 0.02 };
    let mut repairs: Vec<(String, Repair)> = Vec::new();
    if continuous {
        repairs.extend(steps.map(|by| (said(envelope, by), Repair::Raise(by))));
        repairs.extend([
            ("Smaller moves".into(), Repair::Scale(0.75)),
            ("Bigger moves".into(), Repair::Scale(4.0 / 3.0)),
            ("Smooth".into(), Repair::Smooth),
            ("Fewer points".into(), Repair::Thin(thin)),
        ]);
    }
    repairs.push(("Straight line".into(), Repair::Clear));
    let mut choices: Vec<_> = repairs
        .into_iter()
        .filter_map(|(label, repair)| Some((label, repaired(project, id, span(range), repair)?)))
        .collect();
    let ids: Vec<_> = envelope
        .identified()
        .filter(|(_, point)| (range.start..=range.end).contains(&seconds_of(project, envelope, point.at)))
        .map(|(id, _)| id)
        .collect();
    if !ids.is_empty() {
        let set = PointSet { envelope: id, ids };
        let how = Pick::Only;
        choices.push((
            "Select its points".into(),
            Edit::Timeline(TimelineAction::SelectEnvelopePoints { set, how }),
        ));
    }
    choices
}

/// Where the time selection's curve can be copied to: the edit cursor, and
/// as far into every other section of the same name (`Chorus 1` and
/// `Chorus 2` are) as it is into its own. A name with its place, and the edit.
#[must_use]
pub fn copies(project: &ProjectState, presence: &Presence, id: EnvelopeId) -> Vec<(String, Edit)> {
    let Some((envelope, range)) = project.automation.get(id).zip(presence.time_selection) else {
        return Vec::new();
    };
    let place = |seconds: f64| project.tempo.bar_at(Seconds(seconds)).to_string();
    let mut places = Vec::new();
    let cursor = presence.edit_cursor;
    if !(range.start - 0.001..range.end).contains(&cursor) {
        places.push((format!("Cursor, {}", place(cursor)), cursor));
    }
    let shared = |start: f64, end: f64| end.min(range.end) - start.max(range.start);
    let regions = project.marks.regions();
    let own = regions
        .iter()
        .filter(|region| shared(region.start, region.end) > 0.0)
        // Of two that have all of it, the shorter: a region over the whole song is no section.
        .max_by(|a, b| {
            let more = shared(a.start, a.end).total_cmp(&shared(b.start, b.end));
            more.then_with(|| b.length().total_cmp(&a.length()))
        });
    if let Some(own) = own.filter(|own| !stem(&own.name).is_empty()) {
        let into = beats(project, range.start) - beats(project, own.start);
        let same = regions
            .iter()
            .filter(|region| region.id != own.id && stem(&region.name) == stem(&own.name));
        places.extend(same.filter_map(|region| {
            let at = seconds(project, beats(project, region.start) + into);
            (at >= 0.0).then(|| (format!("{}, {}", region.name, place(at)), at))
        }));
    }
    places.truncate(MOST_PLACES);
    places
        .into_iter()
        .filter_map(|(label, at)| Some((label, copied(project, envelope, range, at)?)))
        .collect()
}

fn beats(project: &ProjectState, seconds: f64) -> f64 {
    project.tempo.beats_at(Seconds(seconds)).0
}

fn seconds(project: &ProjectState, beats: f64) -> f64 {
    project.tempo.seconds_at(Beats(beats)).0
}

/// A section's name without what counts it: `Chorus 2` is a chorus.
fn stem(name: &str) -> String {
    name.chars().filter(|c| c.is_alphabetic()).collect::<String>().to_lowercase()
}

/// `range` of `envelope` laid in again from `to` seconds, in the song's
/// beats: at another tempo it still follows the bars.
fn copied(project: &ProjectState, envelope: &Envelope, range: Range, to: f64) -> Option<Edit> {
    let by = beats(project, to) - beats(project, range.start);
    let points: Vec<Point> = stretch::take(envelope, &project.tempo, span(range))
        .into_iter()
        .map(|point| {
            let there = seconds(project, beats(project, seconds_of(project, envelope, point.at)) + by);
            Point {
                at: time_of(project, envelope, there),
                ..point
            }
        })
        .collect();
    Some(Edit::Project(stretch::lay(envelope, &points)?.into()))
}

/// One edge or upper corner of a selection shared by several lanes.
#[derive(Clone, Copy)]
pub enum ShapeArea {
    Stretch { left: bool, seconds: f64 },
    Tilt { left: bool, by: f64 },
    Clear,
}

/// Work in seconds across lanes. Only the points a lane stores use its
/// clock. Keep the outside value at a jump at either boundary.
pub fn shape_area(song: &ProjectState, ids: &[EnvelopeId], range: Range, shape: ShapeArea) -> Option<Edit> {
    let length = range.end - range.start;
    if length <= 0. {
        return None;
    }
    let mut actions = Vec::new();
    for &id in ids {
        let env = song.automation.get(id)?;
        let mut points = stretch::take(env, &song.tempo, span(range));
        if points.is_empty() {
            continue;
        }
        match shape {
            ShapeArea::Clear => {
                if let Some(edit) = stretch::repair(env, &song.tempo, span(range), Repair::Clear) {
                    actions.push(edit.into());
                }
                continue;
            }
            ShapeArea::Tilt { left, by } => {
                if !stretch::is_continuous(env) || by == 0. {
                    continue;
                }
                let amount = raised(env, 0.5, (0.5 + by).clamp(0., 1.))?;
                for p in &mut points {
                    let t = (seconds_of(song, env, p.at) - range.start) / length;
                    let offset = amount * if left { 1. - t } else { t };
                    if offset != 0. && !(is_gain(&env.target) && p.value == 0.) {
                        p.value = automation::edits::from_space(&env.target, to_space(&env.target, p.value) + offset);
                    }
                }
            }
            ShapeArea::Stretch { left, seconds } => {
                let start = if left { (range.start + seconds).max(0.) } else { range.start };
                let end = if left { range.end } else { range.end + seconds };
                if end <= start || seconds == 0. {
                    return None;
                }
                let old_start = points[0];
                let old_end = *points.last()?;
                for p in &mut points {
                    let t = (seconds_of(song, env, p.at) - range.start) / length;
                    p.at = time_of(song, env, start + (end - start) * t);
                }
                // A shorter area leaves a flat tail, never stale points.
                if start > range.start {
                    points.insert(0, Point::new(old_start.at, old_start.value));
                }
                if end < range.end {
                    points.push(Point::new(old_end.at, old_end.value));
                }
            }
        }
        actions.push(stretch::lay(env, &points)?.into());
    }
    (!actions.is_empty()).then_some(Edit::Together(actions))
}

#[cfg(test)]
mod tests {
    use super::*;
    use automation::Target;
    use marker::{MarkId, MarkerAction, Region};
    use project::ProjectAction;
    use track::TrackId;

    const ID: EnvelopeId = EnvelopeId(7);

    fn song() -> ProjectState {
        let mut envelope = Envelope::new(ID, Target::Volume(TrackId(1)));
        envelope.points = vec![
            Point::new(0.0, 0.5),
            Point::new(4.0, 0.5),
            Point::new(5.0, 1.0),
            Point::new(6.0, 0.5),
        ];
        let mut song = ProjectState::default();
        song.automation = automation::Automation::from_envelopes([envelope]);
        let sections = [
            ("Chorus 1", 4.0, 8.0),
            ("Verse 2", 8.0, 12.0),
            ("Chorus 2", 12.0, 16.0),
            ("The song", 0.0, 30.0),
        ];
        for (n, (name, start, end)) in sections.into_iter().enumerate() {
            let region = Region::new(MarkId(n as u64 + 1), start, end, name);
            song = song
                .apply(&ProjectAction::Marker(MarkerAction::AddRegion { region }))
                .expect("a region");
        }
        song
    }

    fn selected(start: f64, end: f64) -> Presence {
        Presence {
            time_selection: Some(Range { start, end }),
            ..Presence::default()
        }
    }

    fn after(song: &ProjectState, edit: &Edit) -> Envelope {
        let Edit::Project(action) = edit else { panic!("{edit:?}") };
        song.apply(action).expect("applies").automation.get(ID).expect("the lane").clone()
    }

    #[test]
    fn a_chorus_is_copied_to_the_other_one_and_the_cursor() {
        let song = song();
        let mut presence = selected(4.5, 6.0);
        presence.edit_cursor = 20.0;
        let copies = copies(&song, &presence, ID);
        let labels: Vec<_> = copies
            .iter()
            .map(|(label, _)| label.split(',').next().unwrap_or_default())
            .collect();
        assert_eq!(labels, ["Cursor", "Chorus 2"]);
        let now = after(&song, &copies[1].1);
        for (at, value) in [(5.0, 1.0), (12.0, 0.5), (13.0, 1.0), (12.75, 0.875), (15.0, 0.5)] {
            assert!((now.value_at(at).expect("a value") - value).abs() < 1e-9, "{at}: {:?}", now.points);
        }
        // The cursor in the selection is no other place.
        presence.edit_cursor = 5.0;
        assert_eq!(super::copies(&song, &presence, ID).len(), 1);
    }

    #[test]
    fn every_choice_changes_the_stretch_and_none_the_rest() {
        let song = song();
        let choices = choices(&song, &selected(4.5, 5.75), ID);
        assert!(choices.len() >= 8, "{choices:?}");
        let was = song.automation.get(ID).expect("the lane");
        for (label, edit) in &choices {
            if matches!(edit, Edit::Timeline(_)) {
                continue;
            }
            let now = after(&song, edit);
            for at in [1.0, 4.25, 5.9, 7.0] {
                let (a, b) = (was.value_at(at).expect("before"), now.value_at(at).expect("after"));
                assert!((a - b).abs() < 1e-9, "{label} at {at}");
            }
        }
        assert!(super::choices(&song, &Presence::default(), ID).is_empty(), "no time selected");
    }

    #[test]
    fn a_curve_raised_is_said_in_its_own_unit() {
        let volume = Envelope::new(ID, Target::Volume(TrackId(1)));
        assert_eq!(said(&volume, 1.5), "+1.5 dB");
        let pan = Envelope::new(ID, Target::Pan(TrackId(1)));
        assert_eq!(said(&pan, -0.5), "-25 %");
        assert_eq!(raised(&volume, 0.0, 0.5), None, "silence");
        assert!(raised(&volume, 0.5, 0.6).is_some_and(|by| by > 0.0));
    }
}
