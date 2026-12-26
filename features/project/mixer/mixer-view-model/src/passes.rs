//! Edit a strip's written automation without changing the static fader.
use crate::{
    Edit,
    list::{MOST, Row, folded},
};
use automation::{AutomationAction as Action, Convert, Envelope, EnvelopeId, EnvelopeTime, PointSet, Span};
use parameters::{Address, Holder, strip};
use project::ProjectState;
use timeline::Presence;
use track::TrackId;

const LANES: [(&str, &str); 3] = [("Volume  V", strip::VOLUME), ("Pan  P", strip::PAN), ("Mute  Shift+M", strip::MUTE)];

fn address(track: TrackId, name: &str) -> Address {
    Address::new(Holder::Track(track.0), name)
}

fn toggle(song: &ProjectState, target: Address) -> Edit {
    let action = if let Some(lane) = song.automation.on(&target) {
        Action::ShowEnvelope {
            id: lane.id,
            visible: !lane.visible,
        }
    } else {
        let mut id = EnvelopeId(1);
        while song.automation.get(id).is_some() {
            id.0 += 1;
        }
        Action::AddEnvelope {
            envelope: Envelope {
                visible: true,
                ..Envelope::new(id, target)
            },
        }
    };
    Edit::Project(action.into())
}

/// Only while the strip surface has focus, never in a value field.
pub fn shortcut(song: &ProjectState, track: TrackId, key: &str, shift: bool) -> Option<Edit> {
    let name = match (key, shift) {
        ("v", false) => strip::VOLUME,
        ("p", false) => strip::PAN,
        ("M" | "m", true) => strip::MUTE,
        _ => return None,
    };
    Some(toggle(song, address(track, name)))
}

/// A lane stored as visible can still be hidden by the window's automation switch.
/// In that case the first toggle reveals it rather than clearing its saved flag.
pub fn reveal(edit: &Edit) -> Option<bool> {
    match edit {
        Edit::Project(project::ProjectAction::Automation(Action::ShowEnvelope { visible, .. })) => Some(*visible),
        Edit::Project(project::ProjectAction::Automation(Action::AddEnvelope { envelope })) if envelope.visible => Some(true),
        _ => None,
    }
}

fn pick(label: String, action: Action) -> Row {
    Row::Pick {
        label,
        checked: false,
        edit: Edit::Project(action.into()),
    }
}

/// The clicked track's lanes. The mode above these rows can concern several tracks.
pub fn menu(song: &ProjectState, here: &Presence, track: TrackId) -> Vec<Row> {
    let lanes = LANES.map(|(label, name)| {
        let target = address(track, name);
        Row::Pick {
            label: label.into(),
            checked: song.automation.on(&target).is_some_and(|e| e.visible),
            edit: toggle(song, target),
        }
    });
    let mut rows = vec![Row::Sub("Show lanes".into(), lanes.into())];
    let Some(volume) = song.automation.on(&address(track, strip::VOLUME)).filter(|e| !e.points.is_empty()) else {
        return rows;
    };
    let mut edits = Vec::new();
    let range = here.time_selection;
    let seconds = volume.points_in_seconds(&song.tempo);
    for (label, selection) in std::iter::once(("Trim all points", None)).chain(range.map(|r| ("Trim selected time", Some(r)))) {
        let ids: Vec<_> = volume
            .identified()
            .zip(&seconds)
            .filter(|(_, p)| selection.is_none_or(|r| r.start <= p.at && p.at < r.end))
            .map(|((id, _), _)| id)
            .collect();
        if ids.is_empty() {
            continue;
        }
        edits.push(Row::Sub(
            label.into(),
            [-6., -3., -2., -1., -0.5, 0.5, 1., 2., 3., 6.]
                .into_iter()
                .map(|by| {
                    pick(
                        format!("{by:+} dB"),
                        Action::OffsetPoints {
                            set: PointSet {
                                envelope: volume.id,
                                ids: ids.clone(),
                            },
                            by,
                        },
                    )
                })
                .collect(),
        ));
    }
    if volume.time == EnvelopeTime::Seconds {
        let mut markers: Vec<_> = song.marks.markers().iter().collect();
        markers.sort_by(|a, b| a.at.total_cmp(&b.at));
        let mut spans = Vec::new();
        if let Some(r) = range {
            spans.push(("Time selection".to_string(), Span { from: r.start, to: r.end }));
        }
        for pair in markers
            .windows(2)
            .filter(|p| p[0].at <= here.edit_cursor && here.edit_cursor < p[1].at)
        {
            spans.push((
                format!("{} · {:.2}s", pair[0].name, pair[0].at),
                Span {
                    from: pair[0].at,
                    to: pair[1].at,
                },
            ));
        }
        let destinations = std::iter::once((format!("Cursor · {:.2}s", here.edit_cursor), here.edit_cursor))
            .chain(markers.iter().map(|m| (format!("{} · {:.2}s", m.name, m.at), m.at)))
            .collect::<Vec<_>>();
        let sources = spans
            .into_iter()
            .filter(|(_, s)| s.to > s.from)
            .filter_map(|(label, span)| {
                let choices = destinations
                    .iter()
                    .filter(|(_, at)| *at >= span.to || *at + span.to - span.from <= span.from)
                    .map(|(name, at)| {
                        pick(
                            name.clone(),
                            Action::CopySpan {
                                from: volume.id,
                                span,
                                to: volume.target.clone(),
                                at: *at,
                                convert: Convert::Plain,
                                new_id: volume.id,
                            },
                        )
                    })
                    .collect::<Vec<_>>();
                (!choices.is_empty()).then(|| Row::Sub(format!("Copy {label} → replace at"), folded(choices, MOST)))
            })
            .collect::<Vec<_>>();
        edits.extend(sources);
    }
    rows.push(Row::Sub("Volume ride".into(), edits));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    const VOX: TrackId = TrackId(1);
    fn apply(song: &ProjectState, edit: Edit) -> ProjectState {
        let Edit::Project(action) = edit else { panic!("one document edit") };
        song.apply_all(&[action]).unwrap()
    }
    fn choose(song: &ProjectState, labels: &[&str]) -> ProjectState {
        let here = Presence {
            edit_cursor: 8.,
            time_selection: Some(timeline::Range { start: 1., end: 3. }),
            ..Default::default()
        };
        let mut rows = menu(song, &here, VOX);
        for label in labels {
            match rows.into_iter().find(|r| r.label().starts_with(label)).unwrap() {
                Row::Sub(_, children) => rows = children,
                Row::Pick { edit, .. } => return apply(song, edit),
                _ => panic!("expected a choice"),
            }
        }
        panic!("missing edit")
    }
    #[test]
    fn lane_keys_show_and_hide_without_changing_the_mix() {
        let mut song = ProjectState::from_parts([track::Track::new(VOX, "Vox")], []);
        for (key, shift, name) in [("v", false, strip::VOLUME), ("p", false, strip::PAN), ("M", true, strip::MUTE)] {
            for visible in [true, false] {
                let edit = shortcut(&song, VOX, key, shift).unwrap();
                assert_eq!(reveal(&edit), Some(visible));
                song = apply(&song, edit);
                let lane = song.automation.on(&address(VOX, name)).unwrap();
                assert_eq!(lane.visible, visible);
                assert!(lane.points.is_empty());
            }
        }
        assert!(shortcut(&song, VOX, "m", false).is_none());
    }
    #[test]
    fn trim_in_db_and_repeat_a_section_leave_the_other_points_alone() {
        let song = ProjectState::from_parts([track::Track::new(VOX, "Vox")], []);
        let envelope = Envelope {
            points: vec![curve::Point::new(0., 1.), curve::Point::new(2., 0.5), curve::Point::new(4., 1.)],
            ..Envelope::new(EnvelopeId(1), address(VOX, strip::VOLUME))
        };
        let song = song.apply_all(&[Action::AddEnvelope { envelope }.into()]).unwrap();
        let value = |s: &ProjectState, t| s.automation.get(EnvelopeId(1)).unwrap().value_at(t).unwrap();
        let trimmed = choose(&song, &["Volume ride", "Trim selected", "-6"]);
        assert_eq!(value(&trimmed, 0.), 1.);
        assert!((value(&trimmed, 2.) - 0.250594).abs() < 0.00001);
        let all = choose(&trimmed, &["Volume ride", "Trim all", "+1 "]);
        assert!((value(&all, 0.) - 1.122018).abs() < 0.00001);
        let copy = choose(&all, &["Volume ride", "Copy Time", "Cursor"]);
        assert_eq!(value(&copy, 9.), value(&all, 2.));
        assert_eq!(value(&copy, 11.), value(&all, 11.));
    }
}
