//! The editing tools from the track panel: a folder's hits found, its
//! takes comped by the proposed best comp, its hits quantised to the grid.
//! These are the engine's to do (it listens to the audio): each is asked of
//! the engine, in order, on its own copy of the project, as
//! [`Edit::Engine`]; a proposal it answers with is applied as comp areas.

use comping::{AUTO_COMP, BestCompChoice, Choice, CompId, CompingAction};
use editing::{EditGroup, EditGroupId, EditRequest, EditingAction};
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
    /// An edit of items that listens to them first.
    Arrange(item_editing::ArrangeRequest),
    /// The next (or last) note, word or edge on these tracks, for the edit cursor.
    NextAttack {
        tracks: Vec<TrackId>,
        at: f64,
        back: bool,
    },
}

impl EngineAsk {
    /// The edit group it edits, when that's all it does.
    fn edits(&self) -> Option<EditGroupId> {
        match self {
            EngineAsk::Editing(action) => Some(action.group()),
            EngineAsk::Edit(request) => Some(request.group()),
            EngineAsk::CompAnalysis { .. } | EngineAsk::Arrange(_) | EngineAsk::NextAttack { .. } => None,
        }
    }
}

/// What of one gesture's asks is one step: a kit's edits together (lanes
/// set up for the cut that needs them, a drum's sensitivity and its hits
/// found again), so one refused leaves the other kits' done; the rest each
/// by itself.
pub fn steps(asks: Vec<EngineAsk>) -> Vec<Vec<EngineAsk>> {
    let mut steps: Vec<Vec<EngineAsk>> = Vec::new();
    for ask in asks {
        let kit = ask.edits();
        let its = |step: &&mut Vec<EngineAsk>| kit.is_some() && step.first().and_then(EngineAsk::edits) == kit;
        match steps.iter_mut().find(its) {
            Some(step) => step.push(ask),
            None => steps.push(vec![ask]),
        }
    }
    steps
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

/// The edit groups of `folder`'s tracks: those already made, or a new one
/// (a kit's, each track's class read from its name and folders). A track of
/// audio put in the folder since is taken into the group its neighbours are
/// in: cut without it, it would play beside the others out of step.
fn groups(project: &ProjectState, folder: TrackId) -> (Vec<EditGroupId>, Vec<EngineAsk>) {
    let tracks = inside(project, folder);
    let all = project.editing.groups();
    let found: Vec<&EditGroup> = all
        .iter()
        .filter(|group| group.tracks.iter().any(|track| tracks.contains(&track.track)))
        .collect();
    if found.is_empty() {
        let id = EditGroupId(all.iter().map(|group| group.id.0).max().unwrap_or(0) + 1);
        let holds = |track| project.items.on(track).next().is_some();
        let preset = edit_classes_dsp::kit::preset_of(&project.tracks, folder);
        let made = edit_classes_dsp::kit::group_of_folder(id, preset, &project.tracks, folder, &holds);
        return (vec![id], vec![EngineAsk::Editing(EditingAction::AddEditGroup { group: made })]);
    }
    let parent = |track| project.tracks.get(track).and_then(|track| track.parent);
    // Beside one of its mics: what else is in the folder is not the kit's.
    let beside = |group: &EditGroup, track| group.tracks.iter().any(|member| parent(member.track) == parent(track));
    let new = |track| all.iter().all(|group| !group.has(track)) && project.items.on(track).any(|item| item.kind == audio_item::KIND);
    let joined = found.iter().filter_map(|group| {
        let theirs = |track| {
            found
                .iter()
                .find(|group| beside(group, track))
                .is_some_and(|theirs| theirs.id == group.id)
        };
        let joining = edit_classes_dsp::kit::joining(group, &project.tracks, folder, &|track| new(track) && theirs(track));
        (!joining.is_empty()).then(|| {
            EngineAsk::Editing(EditingAction::SetGroupTracks {
                id: group.id,
                tracks: group.tracks.iter().cloned().chain(joining).collect(),
            })
        })
    });
    (found.iter().map(|group| group.id).collect(), joined.collect())
}

/// The hits button on `folder`: its tracks made an edit group if they
/// aren't one, then every hit found.
pub fn hits(project: &ProjectState, folder: TrackId) -> Edit {
    let (ids, made) = groups(project, folder);
    let detect = |id: EditGroupId| -> EditRequest {
        serde_json::from_value(serde_json::json!({"action": "detect", "group": id.0})).expect("detect reads with its defaults")
    };
    Edit::Engine(
        made.into_iter()
            .chain(ids.into_iter().map(|id| EngineAsk::Edit(detect(id))))
            .collect(),
    )
}

/// `q` on `folder`'s hits: every one moved to its line, sixteenths unless
/// the group's settings say otherwise.
pub fn quantise(project: &ProjectState, folder: TrackId) -> Edit {
    let (ids, made) = groups(project, folder);
    let asks = ids.into_iter().flat_map(|id| {
        let quantise: EditRequest =
            serde_json::from_value(serde_json::json!({"action": "quantize_events", "group": id.0, "settings": {"grid": 16}}))
                .expect("quantize_events reads with a grid");
        // Quantising cuts an edit lane: each track's source and edit lanes set
        // up first (kept as they are where they already are).
        let lanes = EditRequest::SetUpLanes { group: id, reset: false };
        [EngineAsk::Edit(lanes), EngineAsk::Edit(quantise)]
    });
    Edit::Engine(made.into_iter().chain(asks).collect())
}

/// The best-comp button on `folder`: the engine asked which take is best
/// for each phrase (its answer is applied with [`apply_best_comp`]).
pub fn best_comp(folder: TrackId) -> Edit {
    Edit::Engine(vec![EngineAsk::CompAnalysis {
        group: folder,
        action: comping::CompAnalysisAction::ProposeBestComp {
            stretches: Vec::new(),
            phrase_bars: comping::PHRASE_BARS,
            auto: true,
        },
    }])
}

/// A proposed best comp applied to every track in `folder` with takes, as
/// one step: on each, a new comp named [`AUTO_COMP`] (a copy of the comp
/// that plays; with a lane playing, that lane over the track's items) is
/// chosen, and each choice is an area of it on the lane of the take chosen.
/// The comp that played is left as it was, to go back to. None when nothing
/// applies.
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
        let comp = CompId(comping.comps().iter().map(|comp| comp.id.0).max().map_or(1, |most| most + 1));
        let name = comping.unused_comp_name(AUTO_COMP);
        match comping.active() {
            Some(Choice::Comp(playing)) => actions.push(lane_comp(CompingAction::DuplicateComp {
                id: playing,
                new_id: comp,
                name,
            })),
            active => {
                actions.push(lane_comp(CompingAction::CreateComp { id: comp, name }));
                let (start, end) = project
                    .items
                    .on(track)
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(start, end), item| {
                        (start.min(item.position), end.max(item.end()))
                    });
                if let (Some(Choice::Lane(lane)), true) = (active, start < end) {
                    actions.push(lane_comp(CompingAction::CompWholeLane { comp, lane, start, end }));
                }
            }
        }
        for choice in choices {
            let Some(lane) = comping.lanes().iter().find(|lane| lane.name == choice.take.0).map(|lane| lane.id) else {
                continue;
            };
            actions.push(lane_comp(CompingAction::AddCompArea {
                comp,
                area: crate::drag::seamed(choice.stretch.start, choice.stretch.end, lane),
            }));
        }
    }
    (!actions.is_empty()).then_some(Edit::Together(actions))
}

#[cfg(test)]
mod tests {
    use super::*;
    use item::{Item, ItemAction, ItemId};
    use track::{Track, TrackAction};

    fn kit() -> ProjectState {
        let tracks = [(1, "Drums", None), (2, "Kick", Some(1)), (3, "Snare", Some(1)), (4, "Bass", None)];
        let audio = |id: u64| ItemAction::AddItem {
            item: Item::new(ItemId(id), TrackId(id), "audio", 0.0, 8.0),
        };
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
            .chain([2, 3, 4].map(|id| audio(id).into()))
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
    fn hits_of_a_percussion_folder_are_percussions() {
        let folder = |id, parent: Option<u64>, name: &str| -> ProjectAction {
            let track = Track {
                parent: parent.map(TrackId),
                ..Track::new(TrackId(id), name)
            };
            TrackAction::AddTrack { track }.into()
        };
        let item = Item::new(ItemId(6), TrackId(6), "audio", 0.0, 8.0);
        let actions = [
            folder(5, None, "Percussion"),
            folder(6, Some(5), "Shaker"),
            ItemAction::AddItem { item }.into(),
        ];
        let project = kit().apply_all(&actions).unwrap();
        let Edit::Engine(asks) = hits(&project, TrackId(5)) else {
            panic!("the engine's")
        };
        let Some(EngineAsk::Editing(EditingAction::AddEditGroup { group })) = asks.first() else {
            panic!("{asks:?}")
        };
        assert_eq!(group.preset.name, "percussion");
        assert_eq!(group.tracks[0].classes, [editing::ClassLabel::new("Shaker")]);
    }

    /// Two kits in one folder, and a mic put beside the first one's since.
    #[test]
    fn a_folder_of_several_groups_is_quantised_whole_with_what_joined_it() {
        let member = |id| editing::GroupTrack::new(TrackId(id), []);
        let group = |id, track| {
            ProjectAction::from(EditingAction::AddEditGroup {
                group: EditGroup {
                    tracks: vec![member(track)],
                    ..EditGroup::new(EditGroupId(id), "Kit", editing::Preset::plain())
                },
            })
        };
        let folder = |id, parent: u64, name: &str| {
            ProjectAction::from(TrackAction::AddTrack {
                track: Track {
                    parent: Some(TrackId(parent)),
                    ..Track::new(TrackId(id), name)
                },
            })
        };
        let audio = |id| {
            ProjectAction::from(ItemAction::AddItem {
                item: Item::new(ItemId(id), TrackId(id), "audio", 0.0, 8.0),
            })
        };
        let more = [
            folder(5, 1, "Percussion"),
            folder(6, 5, "Shaker"),
            folder(7, 5, "Tambourine"),
            // Neither's: beside no mic of them.
            folder(8, 1, "Loops"),
            folder(9, 8, "Loop"),
        ];
        let mut actions = more.to_vec();
        actions.extend([audio(6), audio(7), audio(9), group(1, 2), group(2, 6)]);
        let project = kit().apply_all(&actions).unwrap();
        let Edit::Engine(asks) = quantise(&project, TrackId(1)) else {
            panic!("the engine's")
        };
        let joined: Vec<(u64, Vec<u64>)> = asks
            .iter()
            .filter_map(|ask| match ask {
                EngineAsk::Editing(EditingAction::SetGroupTracks { id, tracks }) => {
                    Some((id.0, tracks.iter().map(|track| track.track.0).collect()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(joined, [(1, vec![2, 3]), (2, vec![6, 7])], "each beside its own");
        let quantised: Vec<u64> = asks
            .iter()
            .filter_map(|ask| match ask {
                EngineAsk::Edit(EditRequest::QuantizeEvents { group, .. }) => Some(group.0),
                _ => None,
            })
            .collect();
        assert_eq!(quantised, [1, 2]);
        // Each kit's a step of its own: one refused leaves the other's done.
        let steps: Vec<Vec<Option<EditGroupId>>> = steps(asks).iter().map(|step| step.iter().map(EngineAsk::edits).collect()).collect();
        assert_eq!(steps, [1, 2].map(|kit| vec![Some(EditGroupId(kit)); 3]));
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

    #[test]
    fn the_best_comp_button_asks_for_an_auto_comp_and_leaves_the_comp_that_played() {
        use comping::{Lane, LaneId, Stretch, Take};
        let Edit::Engine(asks) = best_comp(TrackId(1)) else {
            panic!("the engine's")
        };
        assert!(matches!(
            asks.as_slice(),
            [EngineAsk::CompAnalysis {
                action: comping::CompAnalysisAction::ProposeBestComp { auto: true, .. },
                ..
            }]
        ));
        let kick = |action| {
            ProjectAction::from(LaneAction {
                owner: Owner::Track(TrackId(2)),
                action,
            })
        };
        let mut set_up: Vec<ProjectAction> = [1, 2]
            .map(|n| {
                kick(CompingAction::AddLane {
                    lane: Lane::new(LaneId(n), n.to_string()),
                    at: None,
                })
            })
            .into();
        set_up.push(kick(CompingAction::CreateComp {
            id: CompId(5),
            name: "C1".into(),
        }));
        set_up.push(kick(CompingAction::CompWholeLane {
            comp: CompId(5),
            lane: LaneId(1),
            start: 0.0,
            end: 8.0,
        }));
        let project = kit().apply_all(&set_up).unwrap();
        let mine = project.comping(Owner::Track(TrackId(2))).comp(CompId(5)).cloned().unwrap();
        let choice = BestCompChoice {
            stretch: Stretch { start: 0.0, end: 4.0 },
            take: Take("2".into()),
            score: 1.0,
        };
        let Some(Edit::Together(actions)) = apply_best_comp(&project, TrackId(1), &[choice]) else {
            panic!("one step")
        };
        assert_eq!(
            actions[0],
            kick(CompingAction::DuplicateComp {
                id: CompId(5),
                new_id: CompId(6),
                name: "Auto".into()
            })
        );
        let after = project.apply_all(&actions).unwrap().comping(Owner::Track(TrackId(2)));
        let auto = after.active_comp().expect("Auto is chosen");
        assert_eq!((auto.id, auto.name.as_str()), (CompId(6), "Auto"));
        assert_eq!(
            auto.areas
                .iter()
                .map(|area| (area.start, area.end, area.lane.0))
                .collect::<Vec<_>>(),
            [(0.0, 4.0, 2), (4.0, 8.0, 1)]
        );
        assert_eq!(after.comp(CompId(5)), Some(&mine), "the comp that played is left as it was");
    }
}
