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

/// Parameter under a strip or track-panel control.
pub fn parameter(control: crate::hit::Control) -> Option<&'static str> {
    use crate::hit::Control;
    Some(match control {
        Control::Fader => strip::VOLUME,
        Control::Pan => strip::PAN,
        Control::Width => strip::WIDTH,
        Control::Mute => strip::MUTE,
        Control::Trim => strip::TRIM_VOLUME,
        _ => return None,
    })
}

/// Only the control under the pointer. A send on a fader has its own
/// address even when the sending track also has a volume envelope.
pub fn control_rows(song: &ProjectState, id: mixer::StripId, control: crate::hit::Control, to: Option<TrackId>) -> Vec<Row> {
    let Some(name) = parameter(control) else { return Vec::new() };
    let holder = match (id, to) {
        (mixer::StripId::Track(track), Some(to)) if track != to => {
            let Some(send) = crate::faders::send(song, to, track) else {
                return vec![Row::Dim("No send".into())];
            };
            Holder::Send(send.id.0)
        }
        (mixer::StripId::Track(track), _) => Holder::Track(track.0),
        _ => Holder::Master,
    };
    envelope_rows(song, Address::new(holder, name))
}

/// The rows of one parameter's envelope. One that has none is automated in
/// one press: its lane made, shown and armed as one step, so the next move
/// of the control while the song plays is written.
pub fn envelope_rows(song: &ProjectState, address: Address) -> Vec<Row> {
    let Some(lane) = song.automation.on(&address) else {
        let new_id = free(song);
        return vec![pick("Automate".into(), Action::Automate { address, new_id })];
    };
    let id = lane.id;
    let mut rows = vec![Row::Heading("Automation".into())];
    if song.mode_for(&address) == automation::Mode::Read && song.plays(lane) {
        rows.push(Row::Dim("Read · returns to the curve".into()));
    }
    for (label, checked, action) in [
        (
            "Show envelope",
            lane.visible,
            Action::ShowEnvelope {
                id,
                visible: !lane.visible,
            },
        ),
        ("Arm", lane.armed, Action::SetEnvelopeArmed { id, armed: !lane.armed }),
        (
            "Bypass",
            lane.bypassed,
            Action::SetEnvelopeBypassed {
                id,
                bypassed: !lane.bypassed,
            },
        ),
        ("Remove envelope", false, Action::RemoveEnvelope { id }),
    ] {
        rows.push(Row::Pick {
            label: label.into(),
            checked,
            edit: Edit::Project(action.into()),
        });
    }
    rows
}

/// The first number no envelope has.
fn free(song: &ProjectState) -> EnvelopeId {
    let mut id = EnvelopeId(1);
    while song.automation.get(id).is_some() {
        id.0 += 1;
    }
    id
}

fn toggle(song: &ProjectState, target: Address) -> Edit {
    let action = if let Some(lane) = song.automation.on(&target) {
        Action::ShowEnvelope {
            id: lane.id,
            visible: !lane.visible,
        }
    } else {
        Action::AddEnvelope {
            envelope: Envelope {
                visible: true,
                ..Envelope::new(free(song), target)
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

/// A strip or plug-in menu can expose a master lane while the track is hidden.
pub fn on_master(song: &ProjectState, edit: &Edit) -> bool {
    let Edit::Project(project::ProjectAction::Automation(action)) = edit else {
        return false;
    };
    let target = match action {
        Action::ShowEnvelope { id, .. } => song.automation.get(*id).map(|lane| &lane.target),
        Action::AddEnvelope { envelope } => Some(&envelope.target),
        Action::Automate { address, .. } => Some(address),
        _ => None,
    };
    target.and_then(|address| song.mode_owner(address)) == Some(automation::ModeOwner::Master)
}

/// A lane stored as visible can still be hidden by the window's automation switch.
/// In that case the first toggle reveals it rather than clearing its saved flag.
pub fn reveal(edit: &Edit) -> Option<bool> {
    match edit {
        Edit::Project(project::ProjectAction::Automation(Action::ShowEnvelope { visible, .. })) => Some(*visible),
        Edit::Project(project::ProjectAction::Automation(Action::AddEnvelope { envelope })) if envelope.visible => Some(true),
        Edit::Project(project::ProjectAction::Automation(Action::Automate { .. })) => Some(true),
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
    for (label, selection) in std::iter::once(("Trim all points", None)).chain(range.map(|r| ("Trim selected time", Some(r)))) {
        edits.push(Row::Sub(
            label.into(),
            [-6., -3., -2., -1., -0.5, 0.5, 1., 2., 3., 6.]
                .into_iter()
                .filter_map(|by| {
                    let action = match selection {
                        Some(r) => automation::edits::trim_seconds(volume, &song.tempo, Span { from: r.start, to: r.end }, by)?,
                        None => Action::OffsetPoints {
                            set: PointSet {
                                envelope: volume.id,
                                ids: volume.point_ids.clone(),
                            },
                            by,
                        },
                    };
                    Some(pick(format!("{by:+} dB"), action))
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
    fn a_control_menu_only_changes_its_own_envelope() {
        use crate::hit::Control;
        let mut song = ProjectState::from_parts([track::Track::new(VOX, "Vox")], []);
        let pan = address(VOX, strip::PAN);
        for name in ["Automate", "Arm", "Bypass", "Remove envelope"] {
            let edit = control_rows(&song, VOX.into(), Control::Pan, None)
                .into_iter()
                .find_map(|row| match row {
                    Row::Pick { label, edit, .. } if label == name => Some(edit),
                    _ => None,
                })
                .expect("offered on the pan knob");
            song = apply(&song, edit);
            assert_eq!(song.automation.on(&pan).is_some(), name != "Remove envelope");
            assert!(song.automation.on(&address(VOX, strip::VOLUME)).is_none());
        }
    }

    #[test]
    fn a_control_is_automated_in_one_press_and_its_lane_comes_up() {
        let song = ProjectState::from_parts([track::Track::new(VOX, "Vox")], []);
        for (id, master) in [(VOX.into(), false), (mixer::StripId::MASTER, true)] {
            let rows = control_rows(&song, id, crate::hit::Control::Fader, None);
            let [Row::Pick { label, edit, .. }] = &rows[..] else {
                panic!("one row: {rows:?}")
            };
            assert_eq!(label, "Automate");
            assert_eq!((reveal(edit), on_master(&song, edit)), (Some(true), master));
            let after = apply(&song, edit.clone());
            let lane = &after.automation.envelopes()[0];
            assert!(lane.visible && lane.armed && lane.points.is_empty());
        }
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
        for t in [0.999, 3.001] {
            assert!((value(&trimmed, t) - value(&song, t)).abs() < 1e-12);
        }
        assert!((value(&trimmed, 2.) - 0.250594).abs() < 0.00001);
        let all = choose(&trimmed, &["Volume ride", "Trim all", "+1 "]);
        assert!((value(&all, 0.) - 1.122018).abs() < 0.00001);
        let copy = choose(&all, &["Volume ride", "Copy Time", "Cursor"]);
        assert_eq!(value(&copy, 9.), value(&all, 2.));
        assert_eq!(value(&copy, 11.), value(&all, 11.));
    }
}
