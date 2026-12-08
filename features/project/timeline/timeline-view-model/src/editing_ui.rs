//! The editing tools from the track panel: a folder's hits found, its
//! takes comped by the proposed best comp, its hits quantised to the grid.
//! These are the engine's to do (it listens to the audio): each is asked of
//! the engine, in order, on its own copy of the project, as
//! [`Edit::Engine`]; a proposal it answers with is applied as comp areas.

use comping::{Area, BestCompChoice, CompId, CompingAction};
use editing::{EditGroup, EditGroupId, EditRequest, EditingAction, GroupTrack};
use project::{
    ProjectAction, ProjectState,
    lanes::{LaneAction, Owner},
};
use track::TrackId;

use crate::Edit;

/// One thing asked of the engine.
#[allow(
    clippy::large_enum_variant,
    reason = "one a gesture, handed on at once: a project action is large (704 bytes since rewrite 2b1f4a8ce), boxing it would only move the copy"
)]
#[derive(Debug, Clone, PartialEq)]
pub enum EngineAsk {
    Editing(EditingAction),
    Edit(EditRequest),
    /// A comp analysis of the folder `group`'s tracks.
    CompAnalysis {
        group: TrackId,
        action: comping::CompAnalysisAction,
    },
}

/// The tracks inside `folder` (its children, deepest first not needed:
/// every track whose parent chain reaches it), in the project's order.
pub fn inside(project: &ProjectState, folder: TrackId) -> Vec<TrackId> {
    project
        .tracks
        .all()
        .iter()
        .filter(|track| {
            let mut parent = track.parent;
            while let Some(at) = parent {
                if at == folder {
                    return true;
                }
                parent = project.tracks.get(at).and_then(|track| track.parent);
            }
            false
        })
        .map(|track| track.id)
        .collect()
}

/// The edit group of `folder`'s tracks: the one already made, or a new one
/// (the drums preset, the kick and snare labelled by their names).
fn group(project: &ProjectState, folder: TrackId) -> (EditGroupId, Option<EngineAsk>) {
    let tracks = inside(project, folder);
    if let Some(found) = project
        .editing
        .groups()
        .iter()
        .find(|group| group.tracks.iter().any(|track| tracks.contains(&track.track)))
    {
        return (found.id, None);
    }
    let id = EditGroupId(project.editing.groups().iter().map(|group| group.id.0).max().unwrap_or(0) + 1);
    let name = project
        .tracks
        .get(folder)
        .map_or_else(|| "Group".to_owned(), |track| track.name.clone());
    let mut made = EditGroup::new(id, name, edit_classes_dsp::presets::drums());
    made.tracks = tracks
        .iter()
        .map(|track| {
            let name = project.tracks.get(*track).map(|track| track.name.clone()).unwrap_or_default();
            let class = ["Kick", "Snare"].into_iter().find(|label| name.eq_ignore_ascii_case(label));
            GroupTrack::new(*track, class.map(editing::ClassLabel::new))
        })
        .collect();
    (id, Some(EngineAsk::Editing(EditingAction::AddEditGroup { group: made })))
}

/// The hits button on `folder`: its tracks made an edit group if they
/// aren't one, then every hit found.
pub fn hits(project: &ProjectState, folder: TrackId) -> Edit {
    let (id, made) = group(project, folder);
    let detect: EditRequest =
        serde_json::from_value(serde_json::json!({"action": "detect", "group": id.0})).expect("detect reads with its defaults");
    Edit::Engine(made.into_iter().chain([EngineAsk::Edit(detect)]).collect())
}

/// `q` on `folder`'s hits: every one moved to the sixteenth-note grid.
pub fn quantise(project: &ProjectState, folder: TrackId) -> Edit {
    let (id, made) = group(project, folder);
    let quantise: EditRequest =
        serde_json::from_value(serde_json::json!({"action": "quantize_events", "group": id.0, "settings": {"grid": 16, "target": "Grid"}}))
            .expect("quantize_events reads with a grid");
    // Quantising cuts an edit lane: each track's source and edit lanes set
    // up first (kept as they are where they already are).
    let lanes = EditRequest::SetUpLanes { group: id, reset: false };
    Edit::Engine(
        made.into_iter()
            .chain([EngineAsk::Edit(lanes), EngineAsk::Edit(quantise)])
            .collect(),
    )
}

/// The best-comp button on `folder`: the engine asked which take is best
/// for each phrase (its answer is applied with [`apply_best_comp`]).
pub fn best_comp(folder: TrackId) -> Edit {
    Edit::Engine(vec![EngineAsk::CompAnalysis {
        group: folder,
        action: comping::CompAnalysisAction::ProposeBestComp {
            stretches: Vec::new(),
            phrase_bars: comping::PHRASE_BARS,
        },
    }])
}

/// A proposed best comp applied to every track in `folder` with takes: each
/// choice an area of the comp on the lane of the take chosen (a comp made
/// first where a track has none), one step. None when nothing applies.
pub fn apply_best_comp(project: &ProjectState, folder: TrackId, choices: &[BestCompChoice]) -> Option<Edit> {
    let mut actions = Vec::new();
    for track in inside(project, folder).into_iter().chain([folder]) {
        let comping = project.comping(Owner::Track(track));
        if comping.lanes().len() < 2 {
            continue;
        }
        let lane_comp = |action: CompingAction| {
            ProjectAction::from(LaneAction {
                owner: Owner::Track(track),
                action,
            })
        };
        let comp = match comping.active_comp().or_else(|| comping.comps().first()).map(|comp| comp.id) {
            Some(comp) => comp,
            None => {
                let id = CompId(1);
                actions.push(lane_comp(CompingAction::CreateComp { id, name: "Best".into() }));
                id
            }
        };
        for choice in choices {
            let Some(lane) = comping.lanes().iter().find(|lane| lane.name == choice.take.0).map(|lane| lane.id) else {
                continue;
            };
            actions.push(lane_comp(CompingAction::AddCompArea {
                comp,
                area: Area::new(choice.stretch.start, choice.stretch.end, lane),
            }));
        }
    }
    (!actions.is_empty()).then_some(Edit::Together(actions))
}

#[cfg(test)]
mod tests {
    use super::*;
    use track::{Track, TrackAction};

    fn kit() -> ProjectState {
        let tracks = [(1, "Drums", None), (2, "Kick", Some(1)), (3, "Snare", Some(1)), (4, "Bass", None)];
        let actions: Vec<ProjectAction> = tracks
            .iter()
            .map(|(id, name, parent)| {
                TrackAction::AddTrack {
                    track: Track {
                        parent: parent.map(TrackId),
                        ..Track::new(TrackId(*id), *name)
                    },
                }
                .into()
            })
            .collect();
        ProjectState::default().apply_all(&actions).unwrap()
    }

    #[test]
    fn the_hits_button_makes_the_folders_group_then_finds_the_hits() {
        let Edit::Engine(asks) = hits(&kit(), TrackId(1)) else {
            panic!("the engine's")
        };
        let [
            EngineAsk::Editing(EditingAction::AddEditGroup { group }),
            EngineAsk::Edit(EditRequest::Detect { group: detect, .. }),
        ] = asks.as_slice()
        else {
            panic!("{asks:?}")
        };
        assert_eq!(
            group.tracks.iter().map(|track| track.track.0).collect::<Vec<_>>(),
            [2, 3],
            "the folder's tracks"
        );
        assert_eq!(*detect, group.id);
    }

    #[test]
    fn quantise_and_best_comp_are_asked_of_the_engine() {
        assert!(
            matches!(quantise(&kit(), TrackId(1)), Edit::Engine(asks) if matches!(asks.last(), Some(EngineAsk::Edit(EditRequest::QuantizeEvents { .. }))))
        );
        assert!(
            matches!(best_comp(TrackId(1)), Edit::Engine(asks) if matches!(asks.as_slice(), [EngineAsk::CompAnalysis { group: TrackId(1), .. }]))
        );
        assert_eq!(apply_best_comp(&kit(), TrackId(1), &[]), None, "no takes, nothing to comp");
    }
}
