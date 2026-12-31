//! A control of a strip worked by a knob, fader or key of a controller's:
//! waiting for one to be moved, and what its list says of those it has.

use mixer::StripId;
use project::ProjectState;

use crate::hit::Control;
use crate::list::Row;

/// The controls of a strip a controller can work, and what a list calls each.
pub const LEARNED: [(&str, Control); 5] = [
    ("Volume", Control::Fader),
    ("Pan", Control::Pan),
    ("Mute", Control::Mute),
    ("Solo", Control::Solo),
    ("Record arm", Control::Arm),
];

/// What a choice asks of the surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Learn {
    /// Wait for the next one moved.
    Start,
    /// Wait no more.
    Cancel,
    /// It works no controller's any more.
    Forget,
}

/// What a control of a strip has of the surfaces now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Learned {
    pub waiting: bool,
    /// Each controller's that works it: `Knobs, cc1.21`.
    pub by: Vec<String>,
}

/// Its rows.
#[must_use]
pub fn rows(now: &Learned) -> Vec<Row<Learn>> {
    let pick = |label: String, checked, edit| Row::Pick { label, checked, edit };
    let learn = if now.waiting {
        pick("Waiting for a knob or fader… (stop)".into(), true, Learn::Cancel)
    } else {
        pick("Learn a knob or fader…".into(), false, Learn::Start)
    };
    let known = now.by.iter().map(|by| pick(by.clone(), true, Learn::Forget));
    std::iter::once(learn).chain(known).collect()
}

/// What's waited for, in words: `Kick, volume`.
#[must_use]
pub fn words(project: &ProjectState, id: StripId, control: Control) -> String {
    let strip = match id {
        StripId::Track(track) => project.tracks.get(track).map_or("Track", |track| track.name.as_str()),
        StripId::Master(_) => "Master",
    };
    let what = LEARNED
        .iter()
        .find(|(_, is)| *is == control)
        .map_or(control.name(), |(name, _)| name);
    format!("{strip}, {}", what.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_waits_and_says_what_works_it() {
        let labels = |now: &Learned| -> Vec<(String, bool, Learn)> {
            let row = |row| match row {
                Row::Pick { label, checked, edit } => (label, checked, edit),
                other => panic!("{other:?}"),
            };
            rows(now).into_iter().map(row).collect()
        };
        assert_eq!(
            labels(&Learned::default()),
            [("Learn a knob or fader…".into(), false, Learn::Start)]
        );
        let now = Learned {
            waiting: true,
            by: vec!["Knobs, cc1.21".into()],
        };
        assert_eq!(
            labels(&now),
            [
                ("Waiting for a knob or fader… (stop)".into(), true, Learn::Cancel),
                ("Knobs, cc1.21".into(), true, Learn::Forget),
            ]
        );
        let song = ProjectState::from_parts([track::Track::new(track::TrackId(1), "Kick")], []);
        assert_eq!(words(&song, track::TrackId(1).into(), Control::Fader), "Kick, volume");
        assert_eq!(words(&song, StripId::MASTER, Control::Mute), "Master, mute");
    }
}
