//! Edit a strip's written automation without changing the static fader.
use crate::{
    Edit,
    list::{MOST, Row, folded},
};
use automation::{AutomationAction as Action, Convert, Envelope, EnvelopeId, EnvelopeTime, Mode, ModeOwner, PointSet, Span};
use parameters::{Address, Holder, Parameter, strip};
use project::{ProjectAction, ProjectState, Unwritten};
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
    envelope_rows(song, Address::new(holder, name), None)
}

/// What a menu says where an effect's parameters can't be automated.
pub const PLAYS_AS_ONE: &str = "Can't be automated: its chain plays as one (layers, macros, a group)";

/// The rows of one parameter's envelope (`parameter`: what an effect says of
/// it). One that has none is automated in one press: its lane made, shown
/// and armed, its track in a mode that writes, as one step, so the next move
/// of the control while the song plays is written. One whose moves aren't
/// written ([`ProjectState::unwritten`]) gets its lane to draw on.
pub fn envelope_rows(song: &ProjectState, address: Address, parameter: Option<&Parameter>) -> Vec<Row> {
    let unwritten = song.unwritten(&address, parameter);
    let Some(lane) = song.automation.on(&address) else {
        return match unwritten {
            None => vec![automate(song, address)],
            Some(Unwritten::SetOnly) => vec![Row::Pick {
                label: "Show envelope".into(),
                checked: false,
                edit: toggle(song, address),
            }],
            Some(Unwritten::Locked) => vec![Row::Dim("Unlock the fader to automate it".into())],
            Some(Unwritten::InChain) => vec![Row::Dim(PLAYS_AS_ONE.into())],
        };
    };
    let id = lane.id;
    let mut rows = vec![Row::Heading("Automation".into())];
    if unwritten == Some(Unwritten::InChain) {
        rows.push(Row::Dim(PLAYS_AS_ONE.into()));
    } else if song.mode_for(&address) == Mode::Read && song.plays(lane) {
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
        // Nothing to arm where no move is written.
        if label == "Arm" && unwritten.is_some() && !lane.armed {
            continue;
        }
        rows.push(Row::Pick {
            label: label.into(),
            checked,
            edit: Edit::Project(action.into()),
        });
    }
    rows
}

/// "Automate" on `address`, and Touch for its track (or the master) with it
/// where its mode writes nothing: said so in the row.
fn automate(song: &ProjectState, address: Address) -> Row {
    let writes = crate::modes::writes(song.mode_for(&address));
    let owner = song.mode_owner(&address).filter(|_| !writes);
    let new_id = free(song);
    let lane = Action::Automate { address, new_id };
    let Some(owner) = owner else {
        return pick("Automate".into(), lane);
    };
    let whose = match owner {
        ModeOwner::Track(_) => "track",
        ModeOwner::Master => "master",
    };
    let mode = Mode::Touch;
    let step = Edit::Together(vec![lane.into(), Action::SetTrackMode { owner, mode }.into()]);
    Row::Pick {
        label: format!("Automate ({whose} to Touch)"),
        checked: false,
        edit: crate::modes::armed(song, step),
    }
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

/// What `edit` does to one lane: on its own, or with the mode it's written in.
fn on_a_lane(edit: &Edit) -> Option<&Action> {
    match edit {
        Edit::Project(ProjectAction::Automation(action)) => Some(action),
        Edit::Together(actions) => actions.iter().find_map(|action| match action {
            ProjectAction::Automation(action @ Action::Automate { .. }) => Some(action),
            _ => None,
        }),
        _ => None,
    }
}

/// A strip or plug-in menu can expose a master lane while the track is hidden.
pub fn on_master(song: &ProjectState, edit: &Edit) -> bool {
    let Some(action) = on_a_lane(edit) else {
        return false;
    };
    let target = match action {
        Action::ShowEnvelope { id, .. } => song.automation.get(*id).map(|lane| &lane.target),
        Action::AddEnvelope { envelope } => Some(&envelope.target),
        Action::Automate { address, .. } => Some(address),
        _ => None,
    };
    target.and_then(|address| song.mode_owner(address)) == Some(ModeOwner::Master)
}

/// A lane stored as visible can still be hidden by the window's automation switch.
/// In that case the first toggle reveals it rather than clearing its saved flag.
pub fn reveal(edit: &Edit) -> Option<bool> {
    match on_a_lane(edit)? {
        Action::ShowEnvelope { visible, .. } => Some(*visible),
        Action::AddEnvelope { envelope } if envelope.visible => Some(true),
        Action::Automate { .. } => Some(true),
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
        let step = match edit {
            Edit::Project(action) => vec![action],
            Edit::Together(actions) => actions,
            other => panic!("one step of the document: {other:?}"),
        };
        song.apply_all(&step).unwrap()
    }
    fn labels(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(Row::label).collect()
    }
    fn in_mode(song: &ProjectState, owner: ModeOwner, mode: Mode) -> ProjectState {
        song.apply(&Action::SetTrackMode { owner, mode }.into()).unwrap()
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
        for name in ["Automate (track to Touch)", "Arm", "Bypass", "Remove envelope"] {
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

    /// The next move while the song plays is written: a track that only reads
    /// is put in Touch in the same step, and one that writes stays as it is.
    #[test]
    fn a_control_is_automated_in_one_press_and_its_next_move_is_written() {
        let new = ProjectState::from_parts([track::Track::new(VOX, "Vox")], []);
        for (id, owner, label) in [
            (VOX.into(), ModeOwner::Track(VOX), "Automate (track to Touch)"),
            (mixer::StripId::MASTER, ModeOwner::Master, "Automate (master to Touch)"),
        ] {
            for (mode, label, then) in [
                (Mode::TrimRead, label, Mode::Touch),
                (Mode::Read, label, Mode::Touch),
                (Mode::Off, label, Mode::Touch),
                (Mode::Touch, "Automate", Mode::Touch),
                (Mode::Latch, "Automate", Mode::Latch),
                (Mode::Write, "Automate", Mode::Write),
            ] {
                let song = in_mode(&new, owner, mode);
                let rows = control_rows(&song, id, crate::hit::Control::Fader, None);
                let [Row::Pick { label: said, edit, .. }] = &rows[..] else {
                    panic!("one row: {rows:?}")
                };
                assert_eq!(said, label, "{mode:?}");
                assert_eq!((reveal(edit), on_master(&song, edit)), (Some(true), owner == ModeOwner::Master));
                let after = apply(&song, edit.clone());
                let lane = &after.automation.envelopes()[0];
                assert!(lane.visible && lane.armed && lane.points.is_empty());
                assert_eq!(after.automation.mode_of(owner), then, "{mode:?}");
                assert!(crate::modes::is_written(&after, &lane.target), "{mode:?}");
            }
        }
    }

    /// The track's other faders are written with it, as when its mode is
    /// picked; asked twice (the mixer does) they're armed once.
    #[test]
    fn a_track_put_in_touch_by_automate_has_its_other_faders_armed_once() {
        let song = ProjectState::from_parts([track::Track::new(VOX, "Vox")], []);
        let envelope = Envelope {
            points: vec![curve::Point::new(0., 1.)],
            ..Envelope::new(EnvelopeId(1), address(VOX, strip::VOLUME))
        };
        let song = song.apply(&Action::AddEnvelope { envelope }.into()).unwrap();
        let rows = control_rows(&song, VOX.into(), crate::hit::Control::Pan, None);
        let [Row::Pick { edit, .. }] = &rows[..] else {
            panic!("one row: {rows:?}")
        };
        assert_eq!(crate::modes::armed(&song, edit.clone()), *edit);
        let after = apply(&song, edit.clone());
        assert!(after.automation.envelopes().iter().all(|lane| lane.armed));
        assert_eq!(after.automation.envelopes().len(), 2);
    }

    /// A width, a trim and a mute are only set by a hand:
    /// their lane is shown to draw on, not armed, and the track's mode stays.
    #[test]
    fn a_control_whose_moves_are_not_written_only_gets_its_lane() {
        use crate::hit::Control;
        let song = ProjectState::from_parts([track::Track::new(VOX, "Vox")], []);
        let lock = mixer::MixerAction::SetVolumeLocked {
            id: VOX.into(),
            locked: true,
            level: None,
        };
        let locked = song.apply(&lock.into()).unwrap();
        assert!(matches!(&control_rows(&locked, VOX.into(), Control::Fader, None)[..], [Row::Dim(why)] if why.contains("Unlock")));
        for (song, control) in [(&song, Control::Width), (&song, Control::Trim), (&song, Control::Mute)] {
            let rows = control_rows(song, VOX.into(), control, None);
            let [Row::Pick { label, edit, .. }] = &rows[..] else {
                panic!("one row: {rows:?}")
            };
            assert_eq!((label.as_str(), reveal(edit)), ("Show envelope", Some(true)), "{control:?}");
            let after = apply(song, edit.clone());
            let lane = &after.automation.envelopes()[0];
            assert!(lane.visible && !lane.armed, "{control:?}");
            assert_eq!(after.automation.mode_of(ModeOwner::Track(VOX)), Mode::TrimRead);
            let rows = control_rows(&after, VOX.into(), control, None);
            assert_eq!(
                labels(&rows),
                ["Automation", "Show envelope", "Bypass", "Remove envelope"],
                "{control:?}"
            );
        }
    }

    /// In an effect's window: a knob is automated, a switch and a lookahead
    /// get a lane to draw on, and in a chain with two layers, where no curve is
    /// played, the menu says why there's nothing to pick.
    #[test]
    fn an_effects_control_is_automated_where_its_moves_are_written() {
        use parameters::Unit;
        let add = |action| -> ProjectAction {
            effect_chains::EffectsAction {
                owner: effect_chains::Owner::Track(VOX),
                action,
            }
            .into()
        };
        let block = signal::ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block: signal::Block::signal("7", "comp"),
            at: None,
        };
        let song = ProjectState::from_parts([track::Track::new(VOX, "Vox")], [])
            .apply(&add(block))
            .unwrap();
        let knob = Parameter::new("threshold", "Threshold", Unit::Decibels, -60., 0., 0.);
        let lookahead = Parameter::new("lookahead", "Lookahead", Unit::Milliseconds, 0., 20., 0.);
        let switch = Parameter::toggle("listen", "Listen", false);
        let rows = |song: &ProjectState, parameter: &Parameter| {
            envelope_rows(song, Address::new(Holder::Slot(7), parameter.id.clone()), Some(parameter))
        };
        assert_eq!(labels(&rows(&song, &knob)), ["Automate (track to Touch)"]);
        assert_eq!(labels(&rows(&song, &lookahead)), ["Show envelope"]);
        assert_eq!(labels(&rows(&song, &switch)), ["Show envelope"]);
        let with_another_layer = add(signal::ChainAction::AddLayer {
            layer: signal::Layer {
                name: "Parallel".into(),
                ..Default::default()
            },
            at: None,
        });
        let as_one = song.apply(&with_another_layer).unwrap();
        for parameter in [&knob, &lookahead, &switch] {
            assert_eq!(rows(&as_one, parameter), [Row::Dim(PLAYS_AS_ONE.into())]);
        }
        // One automated before: said there too, with nothing to arm.
        let Row::Pick { edit, .. } = rows(&song, &switch).remove(0) else {
            panic!("a lane to show")
        };
        let as_one = apply(&song, edit).apply(&with_another_layer).unwrap();
        assert_eq!(
            labels(&rows(&as_one, &switch)),
            ["Automation", PLAYS_AS_ONE, "Show envelope", "Bypass", "Remove envelope"]
        );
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
