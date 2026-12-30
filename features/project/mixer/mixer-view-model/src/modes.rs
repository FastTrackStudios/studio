//! Two choices a strip has one of: how its automation plays and writes, and
//! how its pan places the sound. What each button says, and the list it
//! opens, for the strip and the tracks picked with it.

use automation::{AutomationAction, Mode, ModeOwner};
use mixer::{MixerAction, PanMode, StripId};
use parameters::Holder;
use project::{ProjectAction, ProjectState};
use track::TrackId;

use crate::Edit;
use crate::list::Row;
use crate::output::chosen;

/// Every automation mode, in the list's order, the one a mix is played back
/// in first.
pub const MODES: [Mode; 7] = [
    Mode::TrimRead,
    Mode::Read,
    Mode::Touch,
    Mode::Latch,
    Mode::LatchPreview,
    Mode::Write,
    Mode::Off,
];

/// What a list calls an automation mode.
#[must_use]
pub fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::TrimRead => "Trim/Read",
        Mode::Read => "Read",
        Mode::Touch => "Touch",
        Mode::Latch => "Latch",
        Mode::LatchPreview => "Latch preview",
        Mode::Write => "Write",
        Mode::Off => "Off",
    }
}

/// What the strip's button says of it: nothing in the mode every track
/// starts in.
#[must_use]
pub fn mode_label(mode: Mode) -> Option<&'static str> {
    match mode {
        Mode::TrimRead => None,
        Mode::Read => Some("Read"),
        Mode::Touch => Some("Touch"),
        Mode::Latch => Some("Latch"),
        Mode::LatchPreview => Some("Prev"),
        Mode::Write => Some("Write"),
        Mode::Off => Some("Off"),
    }
}

/// The colour a mode is shown in, as the strips' pages have it: read green,
/// touch yellow, latch violet, preview blue, write red; the two that leave
/// a fader alone, grey.
#[must_use]
pub fn mode_colour(mode: Mode) -> &'static str {
    match mode {
        Mode::Read => "#41ce7c",
        Mode::Touch => "#ffcb40",
        Mode::Latch => "#c98be0",
        Mode::LatchPreview => "#4fbcff",
        Mode::Write => "#ff6b7d",
        Mode::TrimRead | Mode::Off => "#d4d4d8",
    }
}

/// `mode` for strip `id` and the tracks picked with it, its faders'
/// envelopes armed where it writes: one step.
#[must_use]
pub fn set_mode(project: &ProjectState, id: StripId, picked: &[TrackId], mode: Mode) -> Edit {
    let set = together(&whose(id, picked), |id| AutomationAction::SetTrackMode { owner: owner(id), mode });
    armed(project, set)
}

/// Whether moving a control in `mode` writes its automation.
#[must_use]
pub fn writes(mode: Mode) -> bool {
    matches!(mode, Mode::Touch | Mode::Latch | Mode::LatchPreview | Mode::Write)
}

/// Whether a hand on the control at `address` is written as it plays: a
/// writing mode, its envelope armed. One with nothing on it yet, or none,
/// is made ready by the hand.
#[must_use]
pub fn is_written(project: &ProjectState, address: &parameters::Address) -> bool {
    let ready = |envelope: &automation::Envelope| envelope.armed || envelope.points.is_empty();
    writes(project.mode_for(address)) && project.automation.on(address).is_none_or(ready)
}

/// The mode an owner's strip shows.
#[must_use]
pub fn mode_of(project: &ProjectState, id: StripId) -> Mode {
    project.automation.mode_of(owner(id))
}

pub(crate) fn owner(id: StripId) -> ModeOwner {
    match id {
        StripId::Track(track) => ModeOwner::Track(track),
        StripId::Master(_) => ModeOwner::Master,
    }
}

/// Every one of `ids` changed by `action`, as one step.
fn together<A: Into<ProjectAction>>(ids: &[StripId], action: impl Fn(StripId) -> A) -> Edit {
    Edit::Together(ids.iter().map(|id| action(*id).into()).collect())
}

/// The strips a choice on `id` is for.
fn whose(id: StripId, picked: &[TrackId]) -> Vec<StripId> {
    match id {
        StripId::Track(track) => chosen(track, picked).into_iter().map(StripId::Track).collect(),
        StripId::Master(_) => vec![id],
    }
}

/// `edit` with the envelopes a mode it sets is to write armed: the volume
/// and pan of its strip and of the strip's sends. In such a mode a hand on
/// the fader is meant to be kept.
///
/// Asked of the whole song: a mixer is drawn from one without envelopes.
#[must_use]
pub fn armed(project: &ProjectState, edit: Edit) -> Edit {
    let Edit::Together(mut actions) = edit else { return edit };
    let writing: Vec<ModeOwner> = actions
        .iter()
        .filter_map(|action| match action {
            ProjectAction::Automation(AutomationAction::SetTrackMode { owner, mode }) if writes(*mode) => Some(*owner),
            _ => None,
        })
        .collect();
    let faders = |address: &parameters::Address| {
        let is = |name: &str| address.parameter == name.into();
        is(parameters::strip::VOLUME)
            || is(parameters::strip::PAN)
            || (matches!(address.holder, Holder::Track(_) | Holder::Master)
                && (is(parameters::strip::MUTE) || is(parameters::strip::WIDTH)))
    };
    let owner = |address: &parameters::Address| match address.holder {
        Holder::Track(track) => Some(ModeOwner::Track(TrackId(track))),
        Holder::Master => Some(ModeOwner::Master),
        Holder::Send(send) => project.routing.send(routing::SendId(send)).map(|send| ModeOwner::Track(send.from)),
        _ => None,
    };
    // Asked again of an edit that arms them already.
    let armed: Vec<automation::EnvelopeId> = actions
        .iter()
        .filter_map(|action| match action {
            ProjectAction::Automation(AutomationAction::SetEnvelopeArmed { id, armed: true }) => Some(*id),
            _ => None,
        })
        .collect();
    let unarmed = project
        .automation
        .envelopes()
        .iter()
        .filter(|envelope| !envelope.armed && !armed.contains(&envelope.id) && faders(&envelope.target));
    let theirs = unarmed.filter(|envelope| owner(&envelope.target).is_some_and(|owner| writing.contains(&owner)));
    actions.extend(theirs.map(|envelope| {
        ProjectAction::from(AutomationAction::SetEnvelopeArmed {
            id: envelope.id,
            armed: true,
        })
    }));
    Edit::Together(actions)
}

/// The list the automation button opens.
#[must_use]
pub fn automation_menu(project: &ProjectState, id: StripId, picked: &[TrackId]) -> Vec<Row> {
    let (now, ids) = (mode_of(project, id), whose(id, picked));
    let row = |mode: Mode| Row::Pick {
        label: mode_name(mode).into(),
        checked: mode == now,
        edit: together(&ids, |id| AutomationAction::SetTrackMode { owner: owner(id), mode }),
    };
    std::iter::once(Row::Heading("Automation".into())).chain(MODES.map(row)).collect()
}

/// One colour for the clicked track or its selection, in one undo step.
pub fn colours(project: &ProjectState, track: TrackId, picked: &[TrackId]) -> Vec<Row> {
    let tracks = chosen(track, picked);
    [
        ("Blue", Some(0x428de5)),
        ("Teal", Some(0x32a49b)),
        ("Green", Some(0x78a74a)),
        ("Amber", Some(0xd7a044)),
        ("Red", Some(0xd45a61)),
        ("Purple", Some(0x9871d6)),
        ("None", None),
    ]
    .into_iter()
    .map(|(label, color)| Row::Pick {
        label: label.into(),
        checked: tracks.iter().all(|id| project.mixer.look(*id).color == color),
        edit: Edit::Together(tracks.iter().map(|&id| MixerAction::SetColor { id, color }.into()).collect()),
    })
    .collect()
}

/// What a list calls a pan mode.
#[must_use]
pub fn pan_mode_name(mode: PanMode) -> &'static str {
    match mode {
        PanMode::Balance => "Balance",
        PanMode::Classic => "Classic balance",
        PanMode::StereoPan => "Stereo pan",
        PanMode::DualPan => "Dual pan",
    }
}

/// The list the pan mode button opens: the project's own way, or one of the
/// strip's.
#[must_use]
pub fn pan_menu(project: &ProjectState, id: StripId, picked: &[TrackId]) -> Vec<Row> {
    let strip = match id {
        StripId::Track(track) => project.mixer.strip(track),
        StripId::Master(_) => project.mixer.master,
    };
    let ids = whose(id, picked);
    let row = |label: String, mode: Option<PanMode>| Row::Pick {
        label,
        checked: strip.pan_mode == mode,
        edit: together(&ids, |id| MixerAction::SetPanMode { id, mode }),
    };
    let default = pan_mode_name(project.mixer.panning(&mixer::Strip { pan_mode: None, ..strip }).mode);
    let modes = [PanMode::Balance, PanMode::Classic, PanMode::StereoPan, PanMode::DualPan];
    [
        Row::Heading("Pan".into()),
        row(format!("The song's: {default}"), None),
        Row::Separator,
    ]
    .into_iter()
    .chain(modes.map(|mode| row(pan_mode_name(mode).into(), Some(mode))))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use track::Track;

    fn pick(rows: &[Row], named: &str) -> Vec<ProjectAction> {
        let found = rows.iter().find_map(|row| match row {
            Row::Pick {
                label,
                edit: Edit::Together(actions),
                ..
            } if label == named => Some(actions.clone()),
            _ => None,
        });
        found.unwrap_or_else(|| panic!("no {named} in {rows:?}"))
    }

    fn ticked(rows: &[Row]) -> Vec<&str> {
        rows.iter()
            .filter_map(|row| {
                if let Row::Pick { label, checked: true, .. } = row {
                    Some(label.as_str())
                } else {
                    None
                }
            })
            .collect()
    }

    #[test]
    fn colour_is_one_edit_for_the_selection_or_the_clicked_track() {
        let [a, b, c] = [1, 2, 3].map(TrackId);
        let song = ProjectState::from_parts([Track::new(a, "A"), Track::new(b, "B"), Track::new(c, "C")], []);
        let set = song.apply_all(&pick(&colours(&song, a, &[a, b]), "Teal")).unwrap();
        assert_eq!(ticked(&colours(&set, b, &[a, b])), ["Teal"]);
        assert_eq!(ticked(&colours(&set, c, &[a, b])), ["None"]);
        assert_eq!(set.apply_all(&pick(&colours(&set, a, &[a, b]), "None")).unwrap(), song);
    }

    #[test]
    fn a_mode_is_set_on_every_track_picked() {
        let [a, b, c] = [1, 2, 3].map(TrackId);
        let song = ProjectState::from_parts([Track::new(a, "A"), Track::new(b, "B"), Track::new(c, "C")], []);
        assert_eq!(ticked(&automation_menu(&song, a.into(), &[])), ["Trim/Read"]);
        let touch = song
            .apply_all(&pick(&automation_menu(&song, a.into(), &[a, b]), "Touch"))
            .expect("set");
        assert_eq!(
            [a, b, c].map(|id| mode_of(&touch, id.into())),
            [Mode::Touch, Mode::Touch, Mode::TrimRead]
        );
        let c_alone = touch
            .apply_all(&pick(&automation_menu(&touch, c.into(), &[a, b]), "Write"))
            .expect("set");
        assert_eq!(
            [a, c].map(|id| mode_of(&c_alone, id.into())),
            [Mode::Touch, Mode::Write],
            "one not picked is changed alone"
        );
        assert_eq!(ticked(&automation_menu(&c_alone, c.into(), &[])), ["Write"]);
    }

    /// An envelope kept from being written (as REAPER saves one) is written
    /// once its track is put in Touch, and not by being shown.
    #[test]
    fn a_mode_that_writes_arms_the_faders_envelopes() {
        let a = TrackId(1);
        let envelope = automation::Envelope {
            points: vec![curve::Point::new(0.0, 1.0)],
            ..automation::Envelope::new(automation::EnvelopeId(4), automation::Target::Volume(a))
        };
        let send = automation::Envelope {
            target: automation::Target::SendVolume(routing::SendId(5)).into(),
            id: automation::EnvelopeId(5),
            ..envelope.clone()
        };
        let (volume, sent) = (envelope.target.clone(), send.target.clone());
        let song = ProjectState::from_parts([Track::new(a, "A")], [])
            .apply_all(&[
                track::TrackAction::AddTrack {
                    track: Track::new(TrackId(2), "Verb"),
                }
                .into(),
                routing::RoutingAction::AddSend {
                    send: routing::Send::to_track(routing::SendId(5), a, TrackId(2)),
                }
                .into(),
                AutomationAction::AddEnvelope { envelope }.into(),
                AutomationAction::AddEnvelope { envelope: send }.into(),
            ])
            .expect("two envelopes");
        let set = |mode: &str| {
            let picked = Edit::Together(pick(&automation_menu(&song, a.into(), &[]), mode));
            let Edit::Together(actions) = armed(&song, picked) else {
                panic!("one step")
            };
            song.apply_all(&actions).expect("set")
        };
        assert!(is_written(&set("Touch"), &volume) && is_written(&set("Touch"), &sent));
        let Edit::Together(panel) = set_mode(&song, a.into(), &[], Mode::Touch) else {
            panic!("one step")
        };
        assert!(
            is_written(&song.apply_all(&panel).expect("set"), &volume),
            "the track panel's list too"
        );
        let read = set("Read");
        assert!(!is_written(&read, &volume) && !read.automation.on(&volume).expect("there").armed);
        let mode = AutomationAction::SetTrackMode {
            owner: owner(a.into()),
            mode: Mode::Touch,
        };
        let unarmed = song.apply(&mode.into()).expect("set");
        assert!(!is_written(&unarmed, &volume), "by its mode alone, an unarmed one isn't");
    }

    #[test]
    fn a_pan_mode_is_chosen_and_given_back_to_the_song() {
        let a = TrackId(1);
        let song = ProjectState::from_parts([Track::new(a, "A")], []);
        assert_eq!(ticked(&pan_menu(&song, a.into(), &[])), ["The song's: Balance"]);
        let dual = song.apply_all(&pick(&pan_menu(&song, a.into(), &[]), "Dual pan")).expect("set");
        assert_eq!(ticked(&pan_menu(&dual, a.into(), &[])), ["Dual pan"]);
        let back = dual
            .apply_all(&pick(&pan_menu(&dual, a.into(), &[]), "The song's: Balance"))
            .expect("set");
        assert_eq!(back.mixer.strip(a).pan_mode, None);
    }
}
