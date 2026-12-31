//! The editing tools from the track panel: a folder's hits found, its
//! takes comped by the proposed best comp, its hits quantised to the grid.
//! These are the engine's to do (it listens to the audio): each is asked of
//! the engine, in order, on its own copy of the project, as
//! [`Edit::Engine`]; a proposal it answers with is applied as comp areas.

use comping::{AUTO_COMP, BestCompChoice, Choice, CompId, CompingAction};
use edit_classes_dsp::kit;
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
    /// An edit of items that listens to them first.
    Arrange(item_editing::ArrangeRequest),
    /// Adjacent sign change in the audio at the edit cursor.
    ZeroCrossing {
        tracks: Vec<TrackId>,
        at: f64,
        back: bool,
    },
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
            EngineAsk::CompAnalysis { .. } | EngineAsk::Arrange(_) | EngineAsk::NextAttack { .. } | EngineAsk::ZeroCrossing { .. } => None,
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

/// The edit groups of `folder`'s tracks: those already made, or new ones: a
/// kit's, each track's class read from its name and folders, or one for each
/// percussion part recorded by itself. A track of audio put in the folder
/// since is taken into the group its neighbours are in: cut without it, it
/// would play beside the others out of step. Percussion only joins what it
/// was recorded with, and is a group of its own otherwise.
pub fn groups(project: &ProjectState, folder: TrackId) -> (Vec<EditGroupId>, Vec<EngineAsk>) {
    let tracks = inside(project, folder);
    let all = project.editing.groups();
    let found: Vec<&EditGroup> = all
        .iter()
        .filter(|group| group.tracks.iter().any(|track| tracks.contains(&track.track)))
        .collect();
    let next = all.iter().map(|group| group.id.0).max().unwrap_or(0) + 1;
    let add = |made: Vec<EditGroup>| -> (Vec<EditGroupId>, Vec<EngineAsk>) {
        let ids = made.iter().map(|group| group.id).collect();
        let asks = made
            .into_iter()
            .map(|group| EngineAsk::Editing(EditingAction::AddEditGroup { group }));
        (ids, asks.collect())
    };
    let preset = kit::preset_of(&project.tracks, folder);
    let whole_is_percussion = preset.name == "percussion";
    let audio = |track| project.items.on(track).any(|item| item.kind == audio_item::KIND);
    if found.is_empty() {
        let holds = |track| project.items.on(track).next().is_some();
        let made = kit::group_of_folder(EditGroupId(next), preset, &project.tracks, folder, &holds);
        let parts = if whole_is_percussion { by_part(project, &made) } else { Vec::new() };
        return add(if parts.len() > 1 { parts } else { vec![made] });
    }
    let parent = |track| project.tracks.get(track).and_then(|track| track.parent);
    // Beside one of its mics: what else is in the folder is not the kit's.
    let beside = |group: &EditGroup, track| group.tracks.iter().any(|member| parent(member.track) == parent(track));
    let new = |track| all.iter().all(|group| !group.has(track)) && audio(track);
    let is_over = |track| whole_is_percussion || kit::is_played_over(&project.tracks, track);
    let of_percussion = |group: &EditGroup| match group.preset.name.as_str() {
        "percussion" => true,
        "drums" => false,
        _ => group.tracks.iter().all(|member| is_over(member.track)),
    };
    // Percussion overdubbed beside another part keeps its own time.
    let with = |group: &EditGroup, track| {
        let pass: Vec<GroupTrack> = group.tracks.iter().cloned().chain([GroupTrack::new(track, None)]).collect();
        let parts = kit::performances(&pass, &|track| spans(project, track));
        parts.iter().any(|part| part.len() > 1 && part.iter().any(|t| t.track == track))
    };
    let takes = |group: &EditGroup, track| {
        let its = match group.preset.name.as_str() {
            _ if of_percussion(group) => is_over(track) && with(group, track),
            // A kit with percussion in it already takes more.
            "drums" => {
                let over = |member: &GroupTrack| is_over(member.track) && parent(member.track) == parent(track);
                !is_over(track) || group.tracks.iter().any(over)
            }
            _ => !is_over(track) || with(group, track),
        };
        its && beside(group, track)
    };
    let theirs = |track| found.iter().find(|group| takes(group, track)).map(|group| group.id);
    let apart = |track| {
        let near = whole_is_percussion || found.iter().any(|group| of_percussion(group) && beside(group, track));
        near && new(track) && is_over(track) && theirs(track).is_none()
    };
    let parts = kit::group_of_folder(
        EditGroupId(next),
        edit_classes_dsp::presets::percussion(),
        &project.tracks,
        folder,
        &apart,
    );
    let mut own = by_part(project, &parts);
    // Its percussion alone was edited before: the kit is still to be made.
    if !whole_is_percussion && found.iter().all(|group| of_percussion(group)) {
        let id = EditGroupId(next + own.len() as u64);
        let kit = kit::group_of_folder(id, preset, &project.tracks, folder, &|track| new(track) && !is_over(track));
        own.extend((!kit.tracks.is_empty()).then_some(kit));
    }
    let (own, made) = add(own);
    let joined = found.iter().filter_map(|group| {
        let joining = kit::joining(group, &project.tracks, folder, &|track| {
            new(track) && theirs(track) == Some(group.id)
        });
        (!joining.is_empty()).then(|| {
            EngineAsk::Editing(EditingAction::SetGroupTracks {
                id: group.id,
                tracks: group.tracks.iter().cloned().chain(joining).collect(),
            })
        })
    });
    let ids = found.iter().map(|group| group.id).chain(own).collect();
    (ids, joined.chain(made).collect())
}

/// `asks`, with what a drum kit they quantize is to be joined by first: a
/// mic put in its folder since would play beside the others out of step.
#[must_use]
pub fn with_joining(project: &ProjectState, asks: Vec<EngineAsk>) -> Vec<EngineAsk> {
    let quantized = asks.iter().find_map(|ask| match ask {
        EngineAsk::Edit(EditRequest::QuantizeEvents { group, .. }) => Some(*group),
        _ => None,
    });
    let joined = quantized.and_then(|id| {
        // Another part is only what was opened: a bass isn't its song's.
        let kit = project.editing.group(id).filter(|group| group.preset.name == "drums")?;
        let folder = kit::folder_of(kit, &project.tracks)?;
        let is_its = |ask: &EngineAsk| matches!(ask, EngineAsk::Editing(EditingAction::SetGroupTracks { id: of, .. }) if *of == id);
        let joins = groups(project, folder).1.into_iter().find(is_its)?;
        Some([joins, EngineAsk::Edit(EditRequest::SetUpLanes { group: id, reset: false })])
    });
    joined.into_iter().flatten().chain(asks).collect()
}

/// From where to where each item of `track` is.
fn spans(project: &ProjectState, track: TrackId) -> Vec<(f64, f64)> {
    project.items.on(track).map(|item| (item.position, item.end())).collect()
}

/// `percussion` as one group for each part recorded by itself, numbered on
/// from its own: one late against another isn't moved with it.
fn by_part(project: &ProjectState, percussion: &EditGroup) -> Vec<EditGroup> {
    let parts = kit::performances(&percussion.tracks, &|track| spans(project, track));
    let name = |track: TrackId| project.tracks.get(track).map_or_else(String::new, |track| track.name.clone());
    let named = |part: &[GroupTrack]| part.iter().map(|t| name(t.track)).collect::<Vec<_>>().join(", ");
    (percussion.id.0..)
        .zip(parts)
        .map(|(id, part)| EditGroup {
            id: EditGroupId(id),
            name: named(&part),
            tracks: part,
            ..percussion.clone()
        })
        .collect()
}

/// The hits button on `folder`: its tracks made an edit group if they
/// aren't one, then every hit found.
pub fn hits(project: &ProjectState, folder: TrackId) -> Edit {
    find_hits(project, folder, false)
}
pub fn find_hits(project: &ProjectState, folder: TrackId, all_takes: bool) -> Edit {
    let (ids, made) = groups(project, folder);
    let detect = |id: EditGroupId| -> EditRequest {
        serde_json::from_value(serde_json::json!({"action": "detect", "group": id.0,"all_takes":all_takes}))
            .expect("detect reads with its defaults")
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
/// for each phrase, going by what `listen` says counts (its answer is applied
/// with [`apply_best_comp`]).
pub fn best_comp(folder: TrackId, listen: comping::Listening) -> Edit {
    Edit::Engine(vec![EngineAsk::CompAnalysis {
        group: folder,
        action: comping::CompAnalysisAction::ProposeBestComp {
            stretches: Vec::new(),
            phrase_bars: comping::PHRASE_BARS,
            auto: true,
            listen,
        },
    }])
}

/// Those of `choices` whose take is still as it was in `before`, the song they
/// were worked out from, on every track in `folder`: the same lane by name,
/// and the same items on it there. A long song's best comp takes a while, and
/// the takes may be moved or cut meanwhile.
pub fn still_fit(before: &ProjectState, now: &ProjectState, folder: TrackId, choices: Vec<BestCompChoice>) -> Vec<BestCompChoice> {
    let mut tracks = inside(now, folder);
    tracks.extend(inside(before, folder));
    tracks.push(folder);
    // What `choice`'s take is made of on `track`: none where it has no lane.
    let plays = |song: &ProjectState, track: TrackId, choice: &BestCompChoice| {
        let lane = song
            .comping(Owner::Track(track))
            .lanes()
            .iter()
            .find(|lane| lane.name == choice.take.0)?
            .id;
        let on_it = song.items.on(track).filter(|item| item.lane == Some(lane));
        let there = on_it.filter(|item| item.position < choice.stretch.end && item.end() > choice.stretch.start);
        Some(there.cloned().collect::<Vec<_>>())
    };
    let fits = |choice: &BestCompChoice| {
        tracks
            .iter()
            .all(|track| plays(before, *track, choice) == plays(now, *track, choice))
    };
    choices.into_iter().filter(fits).collect()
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

/// A take can contribute only where there is recorded sound.
fn recorded(item: &item::Item, selection: Option<timeline::Range>) -> Option<(f64, f64)> {
    let start = selection.map_or(item.position, |r| r.start.max(item.position));
    let end = selection.map_or(item.end(), |r| r.end.min(item.end()));
    (!item.muted && item.kind == audio_item::KIND && start < end).then_some((start, end))
}

/// Whether the track menu can offer promotion.
pub fn can_promote(project: &ProjectState, track: TrackId, selection: Option<timeline::Range>) -> bool {
    project.comping(Owner::Track(track)).lanes().len() >= 2
        && project
            .items
            .on(track)
            .any(|item| item.lane.is_some() && recorded(item, selection).is_some())
}

/// Takes available here, in lane order, with the mics missing each pass.
pub fn promotions(project: &ProjectState, track: TrackId, selection: Option<timeline::Range>) -> Vec<(comping::LaneId, String, String)> {
    let takes = project.comping(Owner::Track(track));
    if takes.lanes().len() < 2 {
        return Vec::new();
    }
    let present: std::collections::BTreeSet<_> = project
        .items
        .on(track)
        .filter(|item| recorded(item, selection).is_some())
        .filter_map(|item| item.lane)
        .collect();
    let group = project.editing.group_of(track);
    takes
        .lanes()
        .iter()
        .enumerate()
        .filter(|(_, lane)| present.contains(&lane.id))
        .map(|(n, lane)| {
            let name = if lane.name.is_empty() {
                format!("Take {}", n + 1)
            } else {
                lane.name.clone()
            };
            let on_it = project.items.on(track).filter(|item| item.lane == Some(lane.id));
            let parts: Vec<_> = on_it.filter_map(|item| recorded(item, selection)).collect();
            let missing = group
                .into_iter()
                .flat_map(|g| &g.tracks)
                .map(|m| m.track)
                .filter(|&other| {
                    let named = project::lanes::matching_lane(&project.comping(Owner::Track(other)), lane.id, &lane.name);
                    let has = |span: &(f64, f64)| !project.pass_on((track, lane.id), other, *span, named).is_empty();
                    other != track && !parts.iter().any(has)
                })
                .filter_map(|other| project.tracks.get(other).map(|t| t.name.as_str()))
                .collect::<Vec<_>>()
                .join(", ");
            (lane.id, name, missing)
        })
        .collect()
}

/// Promote the recorded parts of a take. Holes between clips keep the
/// previous comp, as if the person had swiped each clip in turn.
pub fn promote(project: &ProjectState, track: TrackId, lane: comping::LaneId, selection: Option<timeline::Range>) -> Option<Edit> {
    let takes = project.comping(Owner::Track(track));
    takes.lane(lane)?;
    let mut ranges: Vec<_> = project
        .items
        .on(track)
        .filter(|item| item.lane == Some(lane))
        .filter_map(|item| recorded(item, selection))
        .collect();
    ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
    ranges.dedup_by(|next, prior| {
        if next.0 > prior.1 {
            return false;
        }
        prior.1 = prior.1.max(next.1);
        true
    });
    let comp = crate::drag::swipe_comp(project, track);
    let mut areas = ranges.into_iter().map(|(start, end)| CompingAction::AddCompArea {
        comp,
        area: crate::drag::seamed(start, end, lane),
    });
    let first = areas.next()?;
    let mut actions = if takes.comp(comp).is_some() {
        vec![first]
    } else {
        crate::drag::first_comp(project, track, comp, first)
    };
    actions.extend(areas);
    let heard = crate::drag::heard(project, track, comp, actions);
    let spread = project.comped_across_group(track, &heard).ok()?;
    Some(Edit::Together(spread.into_iter().map(ProjectAction::from).collect()))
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
    fn promote_a_take_keeps_gaps_and_uses_matching_passes_across_the_kit() {
        use comping::{Lane, LaneId};
        let kick = TrackId(2);
        let snare = TrackId(3);
        let mut group = EditGroup::new(EditGroupId(1), "Kit", editing::Preset::plain());
        group.tracks = vec![
            GroupTrack::new(kick, []),
            GroupTrack::new(snare, []),
            GroupTrack::new(TrackId(4), []),
        ];
        let mut setup = vec![ProjectAction::from(EditingAction::AddEditGroup { group })];
        for (track, pass) in [(kick, 2), (snare, 7)] {
            let mut add = |action| {
                setup.push(
                    LaneAction {
                        owner: Owner::Track(track),
                        action,
                    }
                    .into(),
                )
            };
            for (lane, name) in [(1, "First"), (pass, "Second")] {
                add(CompingAction::AddLane {
                    lane: Lane::new(LaneId(lane), name),
                    at: None,
                });
            }
            add(CompingAction::CreateComp {
                id: CompId(1),
                name: "Comp".into(),
            });
            add(CompingAction::CompWholeLane {
                comp: CompId(1),
                lane: LaneId(1),
                start: 0.,
                end: 8.,
            });
            add(CompingAction::SetActiveComp { id: Some(CompId(1)) });
            for (i, start) in [0., 1., 3., 5.].into_iter().enumerate() {
                let mut item = Item::new(ItemId(track.0 * 10 + i as u64), track, "audio", start, 2.);
                item.lane = Some(LaneId(pass));
                item.muted = i == 2;
                setup.push(ItemAction::AddItem { item }.into());
            }
        }
        let project = kit().apply_all(&setup).unwrap();
        let span = Some(timeline::Range { start: 2., end: 6. });
        assert_eq!(promotions(&project, kick, span), [(LaneId(2), "Second".into(), "Bass".into())]);
        assert_eq!(promote(&project, kick, LaneId(9), span), None);
        assert_eq!(
            promote(&project, kick, LaneId(2), Some(timeline::Range { start: 3., end: 5. })),
            None
        );
        let Some(Edit::Together(actions)) = promote(&project, kick, LaneId(2), span) else {
            panic!("one edit")
        };
        let after = project.apply_all(&actions).unwrap();
        for (track, pass) in [(kick, 2), (snare, 7)] {
            let takes = after.comping(Owner::Track(track));
            let areas = &takes.comp(CompId(1)).unwrap().areas;
            assert_eq!(
                areas.iter().map(|a| (a.start, a.end, a.lane.0)).collect::<Vec<_>>(),
                [(0., 2., 1), (2., 3., pass), (3., 5., 1), (5., 6., pass), (6., 8., 1)]
            );
        }
    }

    #[test]
    fn the_hits_button_makes_the_folders_group_then_finds_the_hits() {
        assert!(
            matches!(find_hits(&kit(),TrackId(1),true),Edit::Engine(asks) if matches!(asks.last(), Some(EngineAsk::Edit(EditRequest::Detect{all_takes:true,..}))))
        );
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

    /// `kit()`, and percussion under a folder: a shaker, two mics of a
    /// conga recorded in one pass, and a tambourine.
    fn percussion() -> ProjectState {
        let track = |id, parent: Option<u64>, name: &str| -> ProjectAction {
            let track = Track {
                parent: parent.map(TrackId),
                ..Track::new(TrackId(id), name)
            };
            TrackAction::AddTrack { track }.into()
        };
        let audio = |id, from, length| -> ProjectAction {
            let item = Item::new(ItemId(id), TrackId(id), "audio", from, length);
            ItemAction::AddItem { item }.into()
        };
        let actions = [
            track(5, None, "Percussion"),
            track(6, Some(5), "Shaker"),
            track(7, Some(5), "Conga L"),
            track(8, Some(5), "Conga R"),
            track(9, Some(5), "Tambourine"),
            track(10, Some(5), "Bongos"),
            track(11, Some(10), "Close"),
            audio(6, 0.0, 8.0),
            audio(7, 1.0, 6.0),
            audio(8, 1.0, 6.0),
            audio(9, 4.0, 3.0),
            audio(11, 2.0, 3.0),
        ];
        kit().apply_all(&actions).unwrap()
    }

    /// Each group made of `asks`, with its tracks.
    fn made_of(asks: &[EngineAsk]) -> Vec<(u64, &str, Vec<u64>)> {
        asks.iter()
            .filter_map(|ask| match ask {
                EngineAsk::Editing(EditingAction::AddEditGroup { group }) => {
                    Some((group.id.0, group.name.as_str(), group.tracks.iter().map(|t| t.track.0).collect()))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn percussion_recorded_apart_is_a_group_for_each_part() {
        let project = percussion();
        let Edit::Engine(asks) = hits(&project, TrackId(5)) else {
            panic!("the engine's")
        };
        assert_eq!(
            made_of(&asks),
            [
                (1, "Shaker", vec![6]),
                (2, "Conga L, Conga R", vec![7, 8]),
                (3, "Tambourine", vec![9]),
                (4, "Close", vec![11])
            ]
        );
        let heard = |ask: &EngineAsk| matches!(ask, EngineAsk::Edit(EditRequest::Detect { .. }));
        assert_eq!(asks.iter().filter(|ask| heard(ask)).count(), 4, "each heard");
    }

    #[test]
    fn percussion_added_later_joins_only_what_it_was_recorded_with() {
        let project = percussion();
        let group = |id: u64, tracks: &[u64]| -> ProjectAction {
            let tracks = tracks.iter().map(|id| GroupTrack::new(TrackId(*id), None)).collect();
            let group = EditGroup {
                tracks,
                ..EditGroup::new(EditGroupId(id), "Part", edit_classes_dsp::presets::percussion())
            };
            EditingAction::AddEditGroup { group }.into()
        };
        let project = project.apply_all(&[group(1, &[6]), group(2, &[7])]).unwrap();
        let (ids, asks) = groups(&project, TrackId(5));
        assert_eq!(made_of(&asks), [(3, "Tambourine", vec![9]), (4, "Close", vec![11])]);
        assert_eq!(ids, [1, 2, 3, 4].map(EditGroupId));
        let joined: Vec<_> = asks
            .iter()
            .filter_map(|ask| match ask {
                EngineAsk::Editing(EditingAction::SetGroupTracks { id, tracks }) => Some((id.0, tracks.len())),
                _ => None,
            })
            .collect();
        assert_eq!(joined, [(2, 2)], "the conga's other mic");
    }

    /// Parts of no kit, whatever they're called.
    #[test]
    fn a_track_added_to_any_folder_of_parts_is_edited_too() {
        let track = |id, parent: Option<u64>, name: &str| -> ProjectAction {
            let track = Track {
                parent: parent.map(TrackId),
                ..Track::new(TrackId(id), name)
            };
            TrackAction::AddTrack { track }.into()
        };
        let audio = |id, length| -> ProjectAction {
            let item = Item::new(ItemId(id), TrackId(id), "audio", 0.0, length);
            ItemAction::AddItem { item }.into()
        };
        let group = EditGroup {
            tracks: vec![GroupTrack::new(TrackId(6), None)],
            ..EditGroup::new(EditGroupId(1), "Guitars", edit_classes_dsp::presets::percussion())
        };
        let actions = [
            track(5, None, "Guitars"),
            track(6, Some(5), "Gtr L"),
            track(7, Some(5), "Gtr R"),
            track(8, Some(5), "Gtr Lead"),
            audio(6, 8.0),
            audio(7, 8.0),
            audio(8, 5.0),
            EditingAction::AddEditGroup { group }.into(),
        ];
        let (ids, asks) = groups(&kit().apply_all(&actions).unwrap(), TrackId(5));
        assert_eq!(ids, [1, 2].map(EditGroupId));
        assert_eq!(made_of(&asks), [(2, "Gtr Lead", vec![8])]);
        let joins = |ask: &&EngineAsk| matches!(ask, EngineAsk::Editing(EditingAction::SetGroupTracks { tracks, .. }) if tracks.len() == 2);
        assert_eq!(asks.iter().filter(joins).count(), 1, "the other side, played with it");
    }

    /// From the drum editor too, which knows the kit and no folder.
    #[test]
    fn a_mic_added_later_is_quantized_with_its_kit() {
        let made = groups(&kit(), TrackId(1)).1;
        let Some(EngineAsk::Editing(add)) = made.into_iter().next() else {
            panic!("a kit made");
        };
        let quantize = |group| {
            let request = serde_json::json!({"action": "quantize_events", "group": group, "settings": {"grid": 16}});
            vec![EngineAsk::Edit(serde_json::from_value(request).unwrap())]
        };
        let project = kit().apply_all(&[add.clone().into()]).unwrap();
        let id = project.editing.groups()[0].id;
        assert_eq!(with_joining(&project, quantize(id.0)).len(), 1, "nothing to join");
        let track = Track {
            parent: Some(TrackId(1)),
            ..Track::new(TrackId(9), "Room")
        };
        let item = Item::new(ItemId(9), TrackId(9), "audio", 0.0, 8.0);
        let actions: [ProjectAction; 2] = [TrackAction::AddTrack { track }.into(), ItemAction::AddItem { item }.into()];
        let asks = with_joining(&project.apply_all(&actions).unwrap(), quantize(id.0));
        let [
            EngineAsk::Editing(EditingAction::SetGroupTracks { tracks, .. }),
            EngineAsk::Edit(EditRequest::SetUpLanes { .. }),
            _,
        ] = &asks[..]
        else {
            panic!("{asks:?}");
        };
        assert!(tracks.iter().any(|mic| mic.track == TrackId(9)));
        // A part of another kind is quantized alone, whatever is beside it.
        let part = EditGroup {
            tracks: vec![GroupTrack::new(TrackId(4), None)],
            ..EditGroup::new(EditGroupId(7), "Bass", editing::Preset::plain())
        };
        let beside = [(5, None), (4, Some(TrackId(5))), (6, Some(TrackId(5)))];
        let mut song = ProjectState::default();
        for (id, parent) in beside {
            let track = Track {
                parent,
                ..Track::new(TrackId(id), "Part")
            };
            let item = Item::new(ItemId(id), TrackId(id), "audio", 0.0, 8.0);
            let actions: [ProjectAction; 2] = [TrackAction::AddTrack { track }.into(), ItemAction::AddItem { item }.into()];
            song = song.apply_all(&actions).unwrap();
        }
        let song = song.apply_all(&[EditingAction::AddEditGroup { group: part }.into()]).unwrap();
        assert_eq!(with_joining(&song, quantize(7)).len(), 1);
    }

    /// The shaker in the drums' folder found first: the kit is still made,
    /// and none of its mics is the shaker's.
    #[test]
    fn a_kit_is_made_beside_an_overdub_that_has_a_group() {
        let track = Track {
            parent: Some(TrackId(1)),
            ..Track::new(TrackId(5), "Shaker")
        };
        let group = EditGroup {
            tracks: vec![GroupTrack::new(TrackId(5), None)],
            ..EditGroup::new(EditGroupId(1), "Shaker", edit_classes_dsp::presets::percussion())
        };
        let actions: [ProjectAction; 3] = [
            TrackAction::AddTrack { track }.into(),
            ItemAction::AddItem {
                item: Item::new(ItemId(5), TrackId(5), "audio", 0.0, 8.0),
            }
            .into(),
            EditingAction::AddEditGroup { group }.into(),
        ];
        let project = kit().apply_all(&actions).unwrap();
        let (ids, asks) = groups(&project, TrackId(1));
        assert_eq!(made_of(&asks), [(2, "Drums", vec![2, 3])]);
        assert_eq!((ids, asks.len()), (vec![EditGroupId(1), EditGroupId(2)], 1));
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
            matches!(best_comp(TrackId(1), comping::Listening::default()), Edit::Engine(asks) if matches!(asks.as_slice(), [EngineAsk::CompAnalysis { group: TrackId(1), .. }]))
        );
        assert_eq!(apply_best_comp(&kit(), TrackId(1), &[]), None, "no takes, nothing to comp");
    }

    #[test]
    fn the_best_comp_button_asks_for_an_auto_comp_and_leaves_the_comp_that_played() {
        use comping::{Lane, LaneId, Stretch, Take};
        let Edit::Engine(asks) = best_comp(TrackId(1), comping::Listening::default()) else {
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

    #[test]
    fn a_choice_fits_while_its_take_is_as_it_was() {
        use comping::{Lane, LaneId, Stretch, Take};
        let mut set_up = Vec::new();
        for n in [1, 2] {
            set_up.push(ProjectAction::from(LaneAction {
                owner: Owner::Track(TrackId(2)),
                action: CompingAction::AddLane {
                    lane: Lane::new(LaneId(n), n.to_string()),
                    at: None,
                },
            }));
            for (id, from) in [(10 * n, 0.0), (10 * n + 1, 4.0)] {
                let mut item = Item::new(ItemId(id), TrackId(2), "take", from, 4.0);
                item.lane = Some(LaneId(n));
                set_up.push(ItemAction::AddItem { item }.into());
            }
        }
        let before = kit().apply_all(&set_up).unwrap();
        let choice = |start: f64, take: &str| BestCompChoice {
            stretch: Stretch { start, end: start + 4.0 },
            take: Take(take.into()),
            score: 1.0,
        };
        let choices = vec![choice(0.0, "1"), choice(4.0, "2")];
        let fit = |after: ProjectAction| {
            let now = before.apply_all(&[after]).unwrap();
            still_fit(&before, &now, TrackId(1), choices.clone())
        };
        let moved = |id, position| {
            fit(ItemAction::MoveItem {
                id: ItemId(id),
                track: TrackId(2),
                position,
            }
            .into())
        };
        assert_eq!(moved(3, 1.0), choices, "a track without takes");
        assert_eq!(moved(20, 0.5), choices[..1], "it reaches the second take's stretch now");
        assert_eq!(moved(11, 4.5), choices, "the first take where the second plays");
        assert_eq!(moved(10, 9.0), choices[1..], "the first take where it plays");
        assert_eq!(fit(TrackAction::RemoveTrack { id: TrackId(3) }.into()), choices);
        assert_eq!(fit(TrackAction::RemoveTrack { id: TrackId(2) }.into()), [], "the takes are gone");
    }
}
