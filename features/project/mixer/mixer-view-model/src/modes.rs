//! Two choices a strip has one of: how its automation plays and writes, and
//! how its pan places the sound. What each button says, and the list it
//! opens, for the strip and the tracks picked with it.

use automation::{AutomationAction, Mode, ModeOwner};
use mixer::{MixerAction, PanMode, StripId};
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

/// Whether moving a control in `mode` writes its automation.
#[must_use]
pub fn writes(mode: Mode) -> bool {
    matches!(mode, Mode::Touch | Mode::Latch | Mode::LatchPreview | Mode::Write)
}

/// The mode an owner's strip shows.
#[must_use]
pub fn mode_of(project: &ProjectState, id: StripId) -> Mode {
    project.automation.mode_of(owner(id))
}

fn owner(id: StripId) -> ModeOwner {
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
