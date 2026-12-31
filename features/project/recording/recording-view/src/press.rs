//! What each press asks for: the project's own actions, so a key, a script
//! and an agent do the same.

use std::collections::BTreeSet;

use comping::{CompingAction, LaneId};
use item::ItemAction;
use mixer::MixerAction;
use project::lanes::{LaneAction, Owner};
use project::{ProjectAction, ProjectState};
use recording::{ClickWhen, LanePolicy, RecordingAction, RecordingSettings, recovered};
use track::TrackId;

use crate::model::{Pass, Verdict};

/// What a press asks of whoever shows the page.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// The song changed, one step of undo.
    Edit(Vec<ProjectAction>),
    /// The lanes heard, then played from there.
    Hear { lanes: Vec<ProjectAction>, from: f64 },
    /// Recording started, or stopped.
    Record,
    /// What's being recorded thrown away, and recorded again.
    Restart,
}

pub fn arm(track: TrackId, armed: bool) -> Ask {
    Ask::Edit(vec![MixerAction::SetRecordArm { id: track, armed }.into()])
}

pub fn arm_all(armed: bool) -> Ask {
    Ask::Edit(vec![MixerAction::ArmAll { armed }.into()])
}

fn lanes(pass: &Pass, action: impl Fn(LaneId) -> CompingAction) -> Vec<ProjectAction> {
    pass.parts
        .iter()
        .filter_map(|part| Some((part.track, part.lane?)))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|(track, lane)| {
            ProjectAction::Lanes(LaneAction {
                owner: Owner::Track(track),
                action: action(lane),
            })
        })
        .collect()
}

/// `pass` heard on all its tracks from its start; heard already, what's
/// chosen again.
pub fn hear(pass: &Pass) -> Ask {
    if pass.auditioned {
        return Ask::Edit(lanes(pass, |_| CompingAction::AuditionLane { lane: None }));
    }
    Ask::Hear {
        lanes: lanes(pass, |lane| CompingAction::AuditionLane { lane: Some(lane) }),
        from: pass.start.max(0.0),
    }
}

/// `pass` what the song plays, on every track it was recorded on.
pub fn choose(pass: &Pass) -> Ask {
    Ask::Edit(lanes(pass, |lane| CompingAction::PlayLane { lane }))
}

/// One track's part of a pass what the song plays there.
pub fn choose_part(track: TrackId, lane: LaneId) -> Ask {
    let owner = Owner::Track(track);
    let action = CompingAction::PlayLane { lane };
    Ask::Edit(vec![ProjectAction::Lanes(LaneAction { owner, action })])
}

/// `verdict` said of `pass`; said again, nothing is.
pub fn say(pass: &Pass, verdict: Verdict) -> Ask {
    let rating = (pass.verdict != Some(verdict)).then(|| verdict.rating());
    let rated = pass.parts.iter().filter_map(|part| {
        Some(ItemAction::RateTake {
            id: part.item,
            lane: part.lane?,
            rating,
        })
    });
    Ask::Edit(rated.map(ProjectAction::from).collect())
}

/// What was found after a crash kept, no longer marked, or (not `keep`)
/// taken out of the song. Its files stay either way.
pub fn settle(project: &ProjectState, pass: &Pass, keep: bool) -> Ask {
    let items = pass.parts.iter().filter_map(|part| project.items.get(part.item));
    let settled = items.map(|item| match keep {
        true => ItemAction::SetItemData {
            id: item.id,
            data: recovered(&item.data, false),
        },
        false => ItemAction::RemoveItem { id: item.id },
    });
    Ask::Edit(settled.map(ProjectAction::from).collect())
}

fn set(action: RecordingAction) -> Ask {
    Ask::Edit(vec![action.into()])
}

pub fn pre_roll(settings: &RecordingSettings) -> Ask {
    set(RecordingAction::SetPreRollOn { on: !settings.pre_roll.on })
}

pub fn count_in(settings: &RecordingSettings) -> Ask {
    set(RecordingAction::SetCountIn {
        on: !settings.pre_roll.count_in,
    })
}

/// The next of when the click sounds, round the end.
pub fn next_click(settings: &RecordingSettings) -> Ask {
    let at = ClickWhen::ALL.iter().position(|when| *when == settings.click).unwrap_or(0);
    set(RecordingAction::SetClickWhen {
        when: ClickWhen::ALL[(at + 1) % ClickWhen::ALL.len()],
    })
}

pub fn other_lanes(settings: &RecordingSettings) -> Ask {
    set(RecordingAction::SetTakeLanePolicy {
        policy: match settings.lanes {
            LanePolicy::LowestFree => LanePolicy::AlwaysNew,
            LanePolicy::AlwaysNew => LanePolicy::LowestFree,
        },
    })
}
