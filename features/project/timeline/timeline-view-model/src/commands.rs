//! Studio's key commands (`key_bindings::Command`), each as the contracts'
//! actions it asks for given what the window shows now: play/stop on
//! whether it plays, the next track on which is selected, delete on what's
//! selected. Old Studio's window ran its `window_queue::Action`s against
//! REAPER; here each is a pure function from what's shown to actions, as
//! the gestures beside it ([`crate::gesture`]) are.

use comping::CompingAction;
use item::ItemAction;
use key_bindings::Command;
use marker::{MarkId, Marker, MarkerAction};
use mixer::MixerAction;
use mixer_view_model::gang;
use project::{
    HistoryAction, ProjectAction, ProjectState,
    lanes::{LaneAction, Owner},
};
use recording::RecorderAction;
use timeline::{Pick, Timeline, TimelineAction};
use track::TrackId;
use transport::TransportAction;

use crate::drag::{self, TakeLanes};
use crate::{Edit, gesture, ruler};

/// What a command needs to know of the window: the document, this
/// person's timeline, and the transport as shown.
#[derive(Debug, Clone, Copy)]
pub struct Now<'a> {
    pub project: &'a ProjectState,
    pub timeline: &'a Timeline,
    pub playing: bool,
    pub looping: bool,
    pub metronome: bool,
    /// Where the playhead is heard, seconds: where a pause stops.
    pub playhead: f64,
    /// The transport's loop, seconds from the start.
    pub loop_range: Option<(f64, f64)>,
    /// What was copied or cut last, for a paste.
    pub held: &'a [item::Item],
    /// The project it was copied or cut from: what hangs on those items is
    /// there, wherever they are by now.
    pub held_from: Option<item_editing::CopiedFrom<'a>>,
}

/// One thing a command asks for, in order.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum Asked {
    /// Of the project, the timeline or the transport.
    Edit(Edit),
    /// Undo or redo: this person's own steps.
    History(HistoryAction),
    /// Of the recorder.
    Recorder(RecorderAction),
    /// The window's screenset in this slot (the workspace's: recalled by
    /// the window, which holds it).
    Screenset(u8),
}

impl From<Edit> for Asked {
    fn from(edit: Edit) -> Asked {
        Asked::Edit(edit)
    }
}

/// What `command` asks for now, in order; empty when there's nothing to do
/// it to (no track to step to, nothing selected to delete).
pub fn resolve(command: Command, now: &Now<'_>) -> Vec<Asked> {
    let mut asked = crate::by_hand::resolve(command, now).unwrap_or_else(|| the_rest(command, now));
    if !now.timeline.presence.razor.is_empty() && ends_razor(command, &asked) {
        asked.push(Asked::Edit(TimelineAction::ClearRazor.into()));
    }
    asked
}

/// Whether the razor areas go with `command`: nothing is selected any more,
/// what was in them is gone, or something else is selected in their place.
fn ends_razor(command: Command, asked: &[Asked]) -> bool {
    match command {
        Command::ClearSelection => true,
        Command::SmartCut | Command::CutItems | Command::DeleteSelectedItems | Command::RippleDelete => !asked.is_empty(),
        _ => asked.iter().any(|asked| {
            matches!(
                asked,
                Asked::Edit(Edit::Timeline(TimelineAction::SelectItems { how: Pick::Only, .. }))
            )
        }),
    }
}

/// What a command that isn't an edit by hand asks for.
fn the_rest(command: Command, now: &Now<'_>) -> Vec<Asked> {
    let presence = &now.timeline.presence;
    let cursor = presence.edit_cursor;
    let edit = |edit: Edit| vec![Asked::Edit(edit)];
    let together = |actions: Vec<ProjectAction>| match actions.len() {
        0 => Vec::new(),
        1 => edit(Edit::Project(actions.into_iter().next().expect("one"))),
        _ => edit(Edit::Together(actions)),
    };
    let ruler = ruler(now.project);
    match command {
        Command::PlayStop if now.playing => edit(TransportAction::Stop.into()),
        Command::PlayStop | Command::Play => edit(TransportAction::Play.into()),
        Command::Stop => edit(TransportAction::Stop.into()),
        // Stopped where it's heard: the seek after the stop wins over the
        // one a stop makes back to where play started.
        Command::PlayPause if now.playing => vec![
            Asked::Edit(TransportAction::Stop.into()),
            Asked::Edit(TransportAction::Seek { seconds: now.playhead.max(0.0) }.into()),
        ],
        Command::PlayPause => edit(TransportAction::Play.into()),
        Command::GoToStart => edit(TransportAction::Seek { seconds: 0.0 }.into()),
        Command::GoToEnd => edit(TransportAction::Seek { seconds: song_end(now.project) }.into()),
        Command::GoToLoopStart => now.loop_range.map_or_else(Vec::new, |(start, _)| edit(TransportAction::Seek { seconds: start }.into())),
        Command::GoToLoopEnd => now.loop_range.map_or_else(Vec::new, |(_, end)| edit(TransportAction::Seek { seconds: end }.into())),
        Command::ToggleFollow => edit(TimelineAction::SetFollow { on: !now.timeline.view.follow }.into()),
        Command::ToggleRecording => vec![Asked::Recorder(RecorderAction::ToggleRecording)],
        // Turned on over a time selection, the loop is the selection
        // (REAPER's loop points linked to the time selection).
        Command::ToggleRepeat => match (now.looping, presence.time_selection) {
            (false, Some(range)) => vec![
                Asked::Edit(TransportAction::SetLoopRange { start: range.start, end: range.end }.into()),
                Asked::Edit(TransportAction::SetLooping { on: true }.into()),
            ],
            (looping, _) => edit(TransportAction::SetLooping { on: !looping }.into()),
        },
        Command::ToggleMetronome => edit(TransportAction::SetMetronome { on: !now.metronome }.into()),
        Command::MoveCursorBars { by } => edit(cursor_to(cursor + f64::from(by) * gesture::bar_seconds(ruler.bpm, ruler.beats_per_bar))),
        Command::MoveCursorBeats { by } => edit(cursor_to(cursor + f64::from(by) * 60.0 / ruler.bpm.max(1.0))),
        Command::StepMarker { by } => step_start(now.project.marks.markers().iter().map(|m|m.at),cursor,by).map_or_else(Vec::new,|at|edit(cursor_to(at))),
        Command::StepRegion { by,sections } => {
            let starts=now.project.marks.regions().iter()
                .filter(|r|!sections || r.lane==Some(chart_apply::SECTIONS_LANE)).map(|r|r.start);
            step_start(starts,cursor,by).map_or_else(Vec::new,|at|edit(cursor_to(at)))
        }
        Command::GoToMarker { number } => marker_numbered(now.project, number).map_or_else(Vec::new, |at| edit(cursor_to(at))),
        Command::SmartCut | Command::SmartCopy | Command::SmartDuplicate | Command::TogglePianoRoll | Command::SplitSelection | Command::NormalizePeaks | Command::NormalizeTogether | Command::CutArea => {
            Vec::new()
        }
        Command::ProjectStart | Command::ProjectEnd => {
            let seconds = if command == Command::ProjectStart {
                0.0
            } else {
                song_end(now.project)
            };
            vec![
                Asked::Edit(cursor_to(seconds)),
                Asked::Edit(TransportAction::Seek { seconds }.into()),
            ]
        }
        Command::PreviousMark | Command::NextMark => {
            let next = command == Command::NextMark;
            let at = step_start(now.project.marks.markers().iter().map(|m|m.at),cursor,if next {1}else{-1})
                .unwrap_or_else(|| if next { song_end(now.project) } else { 0.0 });
            edit(cursor_to(at))
        }
        Command::InsertEq | Command::InsertCompressor => {
            let Some(track) = presence
                .tracks
                .first()
                .copied()
                .or_else(|| presence.items.first().and_then(|id| now.project.items.get(*id)).map(|i| i.track))
            else {
                return Vec::new();
            };
            let processor = if command == Command::InsertEq { "fts:eq" } else { "fts:comp" };
            mixer_view_model::inserts::add(now.project, effect_chains::Owner::Track(track), processor)
                .map_or_else(Vec::new, |(_, added)| edit(added.into()))
        }
        Command::NextGrid | Command::PreviousGrid => {
            let step = crate::snapping::step(now.timeline.view.grid, ruler, now.timeline.view.zoom);
            let at = if command == Command::NextGrid {
                (cursor / step + 1e-8).floor() + 1.0
            } else {
                (cursor / step - 1e-8).ceil() - 1.0
            };
            edit(cursor_to((at * step).max(0.0)))
        }
        Command::ShiftRangeLeft | Command::ShiftRangeRight | Command::NudgeTimeLeft | Command::NudgeTimeRight => {
            let Some(range) = presence.time_selection else { return Vec::new() };
            let step = if matches!(command, Command::ShiftRangeLeft | Command::ShiftRangeRight) {
                range.end - range.start
            } else {
                1.0 / now.timeline.view.zoom
            };
            let by = if matches!(command, Command::NudgeTimeLeft | Command::ShiftRangeLeft) {
                (-step).max(-range.start)
            } else {
                step
            };
            edit(
                TimelineAction::SetTimeSelection {
                    range: Some(timeline::Range {
                        start: range.start + by,
                        end: range.end + by,
                    }),
                }
                .into(),
            )
        }
        Command::PeaksUp | Command::PeaksDown | Command::PlayHoveredTake | Command::NextZero | Command::PreviousZero => Vec::new(),
        Command::ToggleVolumeEnvelope | Command::TogglePanEnvelope => {
            let tracks = crate::by_hand::tracks_heard(now);
            if tracks.is_empty() {
                return Vec::new();
            }
            let visible = now.timeline.view.automation;
            let pan = command == Command::TogglePanEnvelope;
            let mut asks = together(crate::envelope::toggle(now.project, &tracks, pan, visible));
            if !visible {
                asks.push(Asked::Edit(TimelineAction::ShowAllAutomation { on: true }.into()));
            }
            asks
        }
        Command::ToggleTakes => {
            let shown = now.timeline.view.lanes_shown.is_empty();
            now.project
                .tracks
                .all()
                .iter()
                .filter(|t| now.project.compings.get(Owner::Track(t.id)).is_some())
                .map(|t| Asked::Edit(TimelineAction::ShowLanes { track: t.id, shown }.into()))
                .collect()
        }
        Command::SplitRight | Command::PasteInsert => Vec::new(),
        Command::ClearTime => edit(TimelineAction::SetTimeSelection { range: None }.into()),
        Command::GroupItems | Command::UngroupItems => {
            let group = if command == Command::GroupItems {
                let Some(next) = now
                    .project
                    .items
                    .all()
                    .iter()
                    .filter_map(|i| i.group)
                    .max()
                    .unwrap_or(0)
                    .checked_add(1)
                else {
                    return Vec::new();
                };
                Some(next)
            } else {
                None
            };
            together(
                presence
                    .items
                    .iter()
                    .map(|id| ItemAction::SetItemGroup { id: *id, group }.into())
                    .collect(),
            )
        }
        Command::SelectGroups => edit(
            TimelineAction::SelectItems {
                items: item_editing::with_followers(now.project, &presence.items),
                how: Pick::Add,
            }
            .into(),
        ),
        Command::CursorLeft | Command::CursorRight | Command::ExtendLeft | Command::ExtendRight => {
            let sign = if matches!(command, Command::CursorLeft | Command::ExtendLeft) {
                -1.0
            } else {
                1.0
            };
            let at = (cursor + sign / now.timeline.view.zoom).max(0.0);
            if matches!(command, Command::CursorLeft | Command::CursorRight) {
                return edit(cursor_to(at));
            }
            let anchor = presence
                .time_selection
                .map_or(cursor, |r| if cursor == r.start { r.end } else { r.start });
            let range = (anchor != at).then_some(timeline::Range {
                start: anchor.min(at),
                end: anchor.max(at),
            });
            vec![
                Asked::Edit(TimelineAction::SetTimeSelection { range }.into()),
                Asked::Edit(cursor_to(at)),
            ]
        }
        Command::NextEdge | Command::PreviousEdge => {
            let next = command == Command::NextEdge;
            now.project
                .items
                .all()
                .iter()
                .filter(|i| presence.tracks.is_empty() || presence.tracks.contains(&i.track))
                .flat_map(|i| [i.position, i.end()])
                .filter(|x| if next { *x > cursor + 1e-8 } else { *x < cursor - 1e-8 })
                .min_by(|a, b| (a - cursor).abs().total_cmp(&(b - cursor).abs()))
                .map_or_else(Vec::new, |at| edit(cursor_to(at)))
        }
        Command::DuplicateTracks | Command::WrapTracks | Command::DissolveFolders => together(crate::track_edits::plan(now.project, &presence.tracks,command)),
        Command::InsertTrack => edit(crate::gesture::add_track_under(now.project, &now.timeline.view.folded, &presence.tracks).edit),
        Command::KeepFolderTake => {
            let Some(range) = presence.time_selection else { return Vec::new() };
            let Some(folder) = selected_folder(now) else {return Vec::new()};
            let stack = crate::folds::stack(now.project,&now.timeline.view.folded,folder);
            let Some(take) = active_take(&stack,range.start).and_then(|lane|stack.lane(lane)) else {return Vec::new()};
            together(vec![project::CompHoldsAction {group:folder,action:comping::CompHoldAction::KeepCompStretch {
                start:range.start,end:range.end,take:comping::Take(take.name.clone())
            }}.into()])
        }
        Command::RankFolderTake { up } => together(rank_folder(now,up)),
        Command::NextTake | Command::PreviousTake => {
            if let Some(range) = presence.time_selection
                && let Some(folder) = selected_folder(now)
            {
                return cycle_folder(now,folder,range,command == Command::PreviousTake).map_or_else(Vec::new,edit);
            }
            let mut tracks = presence.tracks.clone();
            tracks.extend(presence.items.iter().filter_map(|id| now.project.items.get(*id).map(|i| i.track)));
            tracks.sort_unstable();
            tracks.dedup();
            let swaps = swap_comp_areas(now.project, &tracks, cursor, command == Command::PreviousTake);
            if !swaps.is_empty() {
                return together(swaps);
            }
            let mut owners = Vec::new();
            for id in &presence.items {
                let Some(item) = now.project.items.get(*id) else { continue };
                let owner = if now.project.compings.get(Owner::Item(*id)).is_some() {
                    Owner::Item(*id)
                } else {
                    Owner::Track(item.track)
                };
                if !owners.contains(&owner) && now.project.compings.get(owner).is_some() {
                    owners.push(owner);
                }
            }
            together(
                owners
                    .into_iter()
                    .map(|owner| {
                        LaneAction {
                            owner,
                            action: CompingAction::PlayNextLane {
                                back: command == Command::PreviousTake,
                            },
                        }
                        .into()
                    })
                    .collect(),
            )
        }
        Command::InsertRegion => {
            let Some(range) = presence.time_selection else { return Vec::new() };
            let marks = &now.project.marks;
            let id = marks
                .markers()
                .iter()
                .map(|m| m.id.0)
                .chain(marks.regions().iter().map(|r| r.id.0))
                .max()
                .unwrap_or(0)
                + 1;
            edit(Edit::Project(
                MarkerAction::AddRegion {
                    region: marker::Region::new(MarkId(id), range.start, range.end, ""),
                }
                .into(),
            ))
        }
        Command::InsertSection => {
            let Some(range) = presence.time_selection else { return Vec::new() };
            // One it can't be (over another section) says so where it's refused.
            let (id, made) = crate::song_lanes::kinds::section(&now.project.marks, range);
            let mut asked = edit(made);
            // Selected, so the inspector has its name to type.
            asked.extend(edit(TimelineAction::SelectMarks { marks: vec![id], how: Pick::Only }.into()));
            asked
        }
        Command::InsertMarker => {
            let marks = &now.project.marks;
            let id = marks.markers().iter().map(|marker| marker.id.0).chain(marks.regions().iter().map(|region| region.id.0)).max().unwrap_or(0) + 1;
            edit(Edit::Project(MarkerAction::AddMarker { marker: Marker::new(MarkId(id), if now.playing {now.playhead.max(0.)} else {cursor}, "") }.into()))
        }
        Command::Undo => vec![Asked::History(HistoryAction::Undo)],
        Command::Redo => vec![Asked::History(HistoryAction::Redo)],
        Command::StepTrack { by, extend } => step_track(now.project, now.timeline, by, extend).map_or_else(Vec::new, edit),
        Command::SelectNextItem { back } => next_item(now, back),
        Command::SelectAllItems => edit(
            TimelineAction::SelectItems {
                items: seen(now, None, |_| true),
                how: Pick::Only,
            }
            .into(),
        ),
        Command::SelectItemsOnSelectedTracks => edit(
            TimelineAction::SelectItems {
                items: seen(now, None, |item| presence.tracks.contains(&item.track)),
                how: Pick::Only,
            }
            .into(),
        ),
        Command::SelectItemsInTimeSelection => presence.time_selection.map_or_else(Vec::new, |range| {
            let items = seen(now, Some(range), |item| item.position < range.end && item.end() > range.start);
            edit(TimelineAction::SelectItems { items, how: Pick::Only }.into())
        }),
        Command::TimeSelectionToItems => {
            let selected = presence.items.iter().filter_map(|id| now.project.items.get(*id));
            let span = selected.map(|item| (item.position, item.end())).reduce(|(lo, hi), (a, b)| (lo.min(a), hi.max(b)));
            span.map_or_else(Vec::new, |(start, end)| edit(TimelineAction::SetTimeSelection { range: Some(timeline::Range { start, end }) }.into()))
        }
        Command::ClearSelection => vec![
            Asked::Edit(TimelineAction::ClearSelection.into()),
            Asked::Edit(TimelineAction::SetTimeSelection { range: None }.into()),
        ],
        // The tracks selected, with no item, razor area or stretch of time
        // to delete (that's `by_hand`'s, above). One undo step.
        Command::DeleteSelectedItems if !presence.marks.is_empty() => {
            let marks = &now.project.marks;
            let mut asked = together(presence.marks.iter().filter_map(|&id| {
                if marks.marker(id).is_some() {Some(MarkerAction::RemoveMarker {id}.into())}
                else {marks.region(id).map(|_| MarkerAction::RemoveRegion {id}.into())}
            }).collect());
            asked.extend(edit(TimelineAction::SelectMarks {marks:Vec::new(),how:Pick::Only}.into()));
            asked
        }
        Command::DeleteSelectedItems => {
            if now.project.tracks.all().iter().any(|t|t.parent.is_some_and(|parent|presence.tracks.contains(&parent))){
                return edit(TimelineAction::ConfirmTrackRemoval{tracks:presence.tracks.clone()}.into());
            }
            let mut asked = together(gesture::remove_tracks(now.project, &presence.tracks));
            if !asked.is_empty() {
                asked.extend(edit(TimelineAction::SelectTracks { tracks: presence.tracks.clone(), how: Pick::Remove }.into()));
            }
            asked
        }
        // `by_hand`'s, above.
        Command::SplitAtCursor
        | Command::CopyItems
        | Command::CutItems
        | Command::PasteItems
        | Command::DuplicateItems
        | Command::NudgeItems { .. }
        | Command::SlipItems { .. }
        | Command::TrimStartToCursor
        | Command::TrimEndToCursor
        | Command::FadeInToCursor
        | Command::FadeOutFromCursor
        | Command::CrossfadeItems
        | Command::GlueItems
        | Command::PrintEffects
        | Command::InsertTime
        | Command::JoinItems
        | Command::CloseItemGaps
        | Command::RippleDelete
        | Command::ChangeItemGain { .. }
        | Command::ReverseItems
        | Command::AddStretchMarker
        | Command::RemoveStretchMarker
        | Command::ClearStretchMarkers
        | Command::SplitAtAttacks
        | Command::NextAttack { .. } => Vec::new(),
        Command::SwapCompArea { back } => together(swap_comp_areas(now.project, &presence.tracks, cursor, back)),
        Command::FlattenComp => together(flatten_comps(now.project, &presence.tracks)),
        Command::RateTake { stars } => together(rate_takes(now.project, now.timeline, stars)),
        Command::MuteSelectedItems => {
            let items: Vec<&item::Item> = presence.items.iter().filter_map(|id| now.project.items.get(*id)).collect();
            let muted = !items.iter().all(|item| item.muted);
            together(items.iter().map(|item| ItemAction::SetItemMute { id: item.id, muted }.into()).collect())
        }
        Command::SoloSelectedTracks => {
            let soloed = !presence.tracks.iter().all(|track| now.project.mixer.strip(*track).soloed);
            together(presence.tracks.iter().map(|id| gang::action(now.project, MixerAction::SetSolo { id: *id, soloed }, false)).collect())
        }
        Command::MuteSelectedTracks => {
            let muted = !presence.tracks.iter().all(|track| now.project.mixer.strip(*track).muted);
            together(presence.tracks.iter().map(|id| gang::action(now.project, MixerAction::SetMute { id: (*id).into(), muted }, false)).collect())
        }
        Command::ZoomIn => edit(gesture::zoom_by(&now.timeline.view, 1.25)),
        Command::ZoomOut => edit(gesture::zoom_by(&now.timeline.view, 0.8)),
        Command::ZoomRowsIn => edit(rows_by(&now.timeline.view, 1.25)),
        Command::ZoomRowsOut => edit(rows_by(&now.timeline.view, 0.8)),
        // A frame (`z z`, `z v`…) is worked out from the lanes' size on
        // screen, which only the window knows: it frames them itself
        // (`Command::zoom`), and asks nothing here.
        Command::ZoomAll
        | Command::ZoomToggleHorizontal
        | Command::ZoomSong
        | Command::ZoomFitTracks
        | Command::ZoomToggleTracks
        | Command::ZoomSelection
        | Command::ZoomItems
        | Command::ZoomBack
        | Command::ZoomForward => Vec::new(),
        Command::CycleRipple => edit(TimelineAction::CycleRipple.into()),
        Command::ToggleAutomationFollowsItems => edit(ProjectAction::from(automation::AutomationAction::SetAutomationFollowsItems { on: now.project.automation.leave_points }).into()),
        Command::ToggleMasterTrack => edit(TimelineAction::ShowMaster {on:!crate::envelope::master_shown(&now.project,&now.timeline.view)}.into()),
        Command::RecallTrackView { slot } => mixer_view_model::views::slot(now.project, slot).map_or_else(Vec::new, |layout| edit(TimelineAction::ApplyTrackView { layout: Some(layout) }.into())),
        Command::ToggleOverview => edit(TimelineAction::ShowOverview { on: !now.timeline.view.overview }.into()),
        Command::ToggleSnap => edit(TimelineAction::SetSnap { on: !now.timeline.view.snap }.into()),
        Command::RecallScreenset { slot } => vec![Asked::Screenset(slot)],
        // The window's layout is the window's: it shows or hides the panel
        // itself (`Command::panel`), and asks nothing here.
        Command::ToggleMixer
        | Command::ToggleStage3d
        | Command::ToggleBrowser
        | Command::ToggleInspector
        | Command::ToggleMediaBay
        | Command::ToggleFxBay
        | Command::ToggleEffectChain
        | Command::ToggleReview
        | Command::ToggleTrackManager
        | Command::ToggleMarkManager
        | Command::ToggleTrackOrganizer
        | Command::TogglePerformance
        | Command::ToggleBigClock
        | Command::TogglePerformer
        | Command::ToggleCollect
        | Command::TogglePlayers
        | Command::ToggleClips
        | Command::ToggleKeyboard
        | Command::ToggleShowButtons
        | Command::ToggleShow
        | Command::ToggleTakesPanel
        | Command::ToggleEnvelopeManager
        | Command::ToggleCleanUp
        | Command::ToggleNoHitMarkers
        | Command::ToggleMixCheck
        | Command::ToggleRoutingMatrix
        | Command::OpenSettings
        | Command::OpenAudioSettings
        | Command::ShowStartHere
        | Command::OpenExampleSong
        | Command::BringOldSettings
        | Command::InsertMedia
        | Command::PrintPath
            | Command::ToggleProgressBar
            | Command::ToggleMultiTool
            | Command::ToggleMixerMaster
            | Command::MixVersions
            | Command::OpenSteps
            | Command::StepBrowser { .. }
            | Command::CompareInserts
            | Command::SpillMixer
            | Command::MasterHistory
            | Command::AlignTracks
            | Command::OpenRender
        | Command::NewProject
        | Command::OpenProject
        | Command::BringInCopy
        | Command::ToggleLightsManual
        | Command::ToggleActionList
        // The MIDI editor's: resolved against it, never the arrangement.
        | Command::MidiSelectAll
        | Command::MidiInvertSelection
        | Command::MidiSelectNone
        | Command::MidiDeleteNotes
        | Command::MidiTransposeNotes { .. }
        | Command::MidiNudgeNotes { .. }
        | Command::MidiDuplicateNotes
        | Command::MidiQuantizeNotes
        | Command::MidiMuteNotes
        | Command::MidiSpellSharps
        | Command::MidiSpellFlats
        | Command::MidiSpellByRule
        | Command::MidiMoveCursor { .. }
        | Command::MidiInsertNote
        | Command::MidiTieNotes
        | Command::MidiHearNotes
        | Command::MidiEditInline
        | Command::MidiLengthenNotes { .. }
        | Command::MidiChangeVelocity { .. }
        | Command::MidiApplyPanel => Vec::new(),
        // A kind of instrument's tracks at the selection, from the golden
        // template, as one step; its folder selected after.
        Command::CreateNewTracks { tracks } => match golden_template::golden().template() {
            Ok(golden) => crate::kits::add(now.project, &golden, &presence.tracks, &crate::kits::kit(tracks)).map_or_else(
                |why| {
                    tracing::warn!(%why, tracks = tracks.slug(), "new tracks not added");
                    Vec::new()
                },
                |edits| edits.into_iter().map(Asked::Edit).collect(),
            ),
            Err(why) => {
                tracing::warn!(%why, "the golden template doesn't make a template");
                Vec::new()
            }
        },
    }
}

/// Step from the outside of the selection, keeping simultaneous cuts on
/// the selected lanes together. With no items picked, start at the cursor.
fn next_item(now: &Now<'_>, back: bool) -> Vec<Asked> {
    let presence = &now.timeline.presence;
    let picked = presence.items.iter().filter_map(|id| now.project.items.get(*id));
    let lanes: std::collections::BTreeSet<_> = picked.clone().map(|item| (item.track, item.lane)).collect();
    let before = |a: f64, b: f64| if back { a > b } else { a < b };
    let edge = picked
        .map(|item| item.position)
        .reduce(|a, b| if before(a, b) { b } else { a })
        .unwrap_or(presence.edit_cursor);
    let candidates = seen(now, None, |item| {
        before(edge, item.position)
            && if lanes.is_empty() {
                presence.tracks.is_empty() || presence.tracks.contains(&item.track)
            } else {
                lanes.contains(&(item.track, item.lane))
            }
    });
    let mut items = Vec::new();
    let mut start = None;
    for item in candidates.iter().filter_map(|id| now.project.items.get(*id)) {
        if start.is_none_or(|at| before(item.position, at)) {
            start = Some(item.position);
            items.clear();
        }
        if start == Some(item.position) {
            items.push(item.id);
        }
    }
    let Some(at) = start else { return Vec::new() };
    vec![
        Asked::Edit(TimelineAction::SelectItems { items, how: Pick::Only }.into()),
        Asked::Edit(cursor_to(at)),
    ]
}

/// The items of `takes` on show: every lane's where a track shows its
/// lanes, else what plays (inside `range`), never a take or a kit's
/// recordings nobody sees.
fn seen(now: &Now<'_>, range: Option<timeline::Range>, takes: impl Fn(&item::Item) -> bool) -> Vec<item::ItemId> {
    let lanes = TakeLanes::of(now.project, now.timeline);
    let all = now.project.items.all().iter();
    all.filter(|item| takes(item))
        .filter(|item| {
            let whole = timeline::Range {
                start: item.position,
                end: item.end(),
            };
            lanes.razored(item, range.unwrap_or(whole))
        })
        .map(|item| item.id)
        .collect()
}

/// Where the song ends: its last item, region or marker, a second at least.
#[must_use]
pub fn song_end(project: &ProjectState) -> f64 {
    marks_end(&project.marks).max(items_end(&project.items))
}

/// Where the last of `items` ends; 0 with none.
#[must_use]
pub fn items_end(items: &item::Items) -> f64 {
    items.all().iter().map(item::Item::end).fold(0.0, f64::max)
}

/// Where the last region or marker is; at least a second in.
#[must_use]
pub fn marks_end(marks: &marker::Marks) -> f64 {
    let regions = marks.regions().iter().map(|region| region.end);
    let markers = marks.markers().iter().map(|marker| marker.at);
    regions.chain(markers).fold(1.0, f64::max)
}

fn selected_folder(now: &Now<'_>) -> Option<TrackId> {
    let presence = &now.timeline.presence;
    now.timeline
        .view
        .folded
        .iter()
        .copied()
        .find(|id| presence.tracks.contains(id))
        .or_else(|| {
            let track = now.project.items.get(*presence.items.first()?)?.track;
            now.timeline
                .view
                .folded
                .iter()
                .copied()
                .find(|folder| now.project.tracks.is_within(track, *folder))
        })
}

fn active_take(stack: &comping::Comping, at: f64) -> Option<comping::LaneId> {
    match stack.active() {
        Some(comping::Choice::Lane(lane)) => Some(lane),
        Some(comping::Choice::Comp(id)) => stack.comp(id).and_then(|comp| comp.area_at(at).map(|n| comp.areas[n].lane)),
        None => None,
    }
}

fn rank_folder(now: &Now<'_>, up: bool) -> Vec<ProjectAction> {
    let Some(folder) = selected_folder(now) else { return Vec::new() };
    let p = &now.timeline.presence;
    let at = p.time_selection.map_or(p.edit_cursor, |range| range.start);
    let mut actions = Vec::new();
    for track in crate::folds::children(now.project, folder) {
        let stack = now.project.comping(Owner::Track(track));
        let Some(lane) = active_take(&stack, at) else { continue };
        for item in now
            .project
            .items
            .on(track)
            .filter(|item| item.lane == Some(lane) && item.position <= at && item.end() > at)
        {
            let rating = match (crate::rating_of(item), up) {
                (Some(item::Rating::Up(n)), true) => Some(item::Rating::Up(n.saturating_add(1).min(5))),
                (Some(item::Rating::Up(n)), false) if n > 1 => Some(item::Rating::Up(n - 1)),
                (Some(item::Rating::Up(_)), false) | (Some(item::Rating::Down), true) => None,
                (None, true) => Some(item::Rating::Up(1)),
                (_, false) => Some(item::Rating::Down),
            };
            actions.push(ItemAction::RateTake { id: item.id, lane, rating }.into());
        }
    }
    actions
}

/// Cycle just the selected phrase, using the same swipe as the pointer.
fn cycle_folder(now: &Now<'_>, folder: TrackId, range: timeline::Range, back: bool) -> Option<Edit> {
    let source = crate::folds::stack_track(now.project, folder);
    let stack = now.project.comping(Owner::Track(source));
    let lanes = stack.lanes();
    let active = active_take(&stack, range.start);
    let start = active.and_then(|id| stack.lane_index(id)).unwrap_or_default();
    let count = lanes.len();
    for step in 1..count {
        let lane = lanes[(start + if back { count - step } else { step }) % count].id;
        if now.project.items.on(source).any(|item| {
            item.lane == Some(lane)
                && item.position < range.end
                && item.end() > range.start
                && crate::rating_of(item) != Some(item::Rating::Down)
        }) {
            if let Some(edit) = drag::swipe_edit(
                now.project,
                now.timeline,
                folder,
                drag::swipe_comp(now.project, source),
                lane,
                range.start,
                range.end,
            ) {
                return Some(edit);
            }
        }
    }
    None
}

/// Quick-swap on `tracks`: each one's active comp's area under `at` taken
/// from the next lane with a take there (or, `back`, the one before), and the same on every
/// track of its edit group ([`ProjectState::comped_across_group`]): a
/// group is swapped once, by its first track here. Where the group can't
/// follow, each of `tracks` in it is swapped alone. Over a finished edit it
/// is the phrase the edit was made of there, in a new comp of the edit. A
/// track with no comp, or no area there, is left as it is.
fn swap_comp_areas(project: &ProjectState, tracks: &[TrackId], at: f64, back: bool) -> Vec<ProjectAction> {
    let (mut together, mut apart) = (Vec::new(), Vec::new());
    let mut out: Vec<ProjectAction> = Vec::new();
    let mut followed = std::collections::BTreeSet::new();
    for track in tracks {
        if followed.contains(track) {
            continue;
        }
        let group = project.editing.group_of(*track).map(|group| group.id);
        if group.is_some_and(|group| together.contains(&group)) {
            continue;
        }
        let owner = Owner::Track(*track);
        let comping = project.comping(owner);
        // The one chosen, or the one behind the lane that is; over a finished
        // edit, a new one of it.
        let comp = drag::swipe_comp(project, *track);
        let here = comping.comp(comp).and_then(|comp| Some(comp.areas[comp.area_at(at)?].lane));
        let playing = match here {
            Some(lane) if !drag::made_since(project, *track, &comping, lane) => Some(lane),
            None if comping.comp(comp).is_some() => None,
            // The take the edit was made of there.
            _ => drag::phrase_behind(project, *track, at).map(|area| area.lane),
        };
        let Some(playing) = playing else { continue };
        let swapped = drag::swapped(project, *track, comp, playing, at, back);
        if swapped.is_empty() {
            continue;
        }
        let actions = drag::heard(project, *track, comp, swapped);
        let follows = !group.is_some_and(|group| apart.contains(&group));
        let spread = follows.then(|| project.comped_across_group(*track, &actions).ok()).flatten();
        if let Some(spread) = spread {
            together.extend(group);
            for lane in &spread {
                if let Owner::Track(id) = lane.owner {
                    followed.insert(id);
                }
            }
            out.extend(spread.into_iter().map(ProjectAction::from));
        } else {
            apart.extend(group);
            out.extend(actions.into_iter().map(|action| LaneAction { owner, action }.into()));
        }
    }
    out
}

/// Ids none of `taken` is, each once: past the highest while there are
/// any, then the gaps.
pub(crate) fn fresh_ids(taken: impl IntoIterator<Item = u64>) -> impl FnMut() -> u64 {
    let mut taken: std::collections::BTreeSet<u64> = taken.into_iter().collect();
    move || {
        let past = taken.last().map_or(Some(1), |last| last.checked_add(1));
        let id = past.or_else(|| (1..=u64::MAX).find(|id| !taken.contains(id))).unwrap_or_default();
        taken.insert(id);
        id
    }
}

/// The takes rated `stars` (0: no rating): the selected items that are on
/// a take lane, or with none selected the take that plays under the edit
/// cursor on each selected track.
fn rate_takes(project: &ProjectState, timeline: &timeline::Timeline, stars: u8) -> Vec<ProjectAction> {
    let (picked, cursor) = (&timeline.presence.items, timeline.presence.edit_cursor);
    let rating = (stars > 0).then(|| item::Rating::Up(stars.min(5)));
    let rate = |item: &item::Item| {
        Some(
            ItemAction::RateTake {
                id: item.id,
                lane: item.lane?,
                rating,
            }
            .into(),
        )
    };
    if !picked.is_empty() {
        return picked.iter().filter_map(|id| project.items.get(*id)).filter_map(rate).collect();
    }
    let playing = |track: &TrackId| {
        let comping = project.comping(Owner::Track(*track));
        let lane = match comping.active()? {
            comping::Choice::Lane(lane) => lane,
            comping::Choice::Comp(comp) => {
                let comp = comping.comp(comp)?;
                comp.areas.get(comp.area_at(cursor)?)?.lane
            }
        };
        project
            .items
            .on(*track)
            .find(|item| item.lane == Some(lane) && (item.position..item.end()).contains(&cursor))
            .and_then(rate)
    };
    timeline.presence.tracks.iter().filter_map(playing).collect()
}

/// The comp playing on each of `tracks` made into plain items on a lane of
/// its own, that lane chosen: what's heard doesn't change
/// ([`audio_item::comp::flatten`], the rule the comp plays by), and it is
/// items to edit from then on. The comp and its takes are left, to go back
/// to. Its audio only, which is all a comp plays: a track's other items
/// sound whichever lane they're on. The lane is the first of `C1`, `C2`… the
/// track hasn't, as REAPER names a comp's, so a recording takes it for no
/// take. A track with no comp playing, or with no audio under it, is left as
/// it is.
/// A mic's whole kit is flattened with it: on a lane of its own, one would
/// be left out of every edit of the others.
fn flatten_comps(project: &ProjectState, tracks: &[TrackId]) -> Vec<ProjectAction> {
    let mut item_id = fresh_ids(project.items.all().iter().map(|item| item.id.0));
    let mut envelope_id = fresh_ids(project.automation.envelopes().iter().map(|envelope| envelope.id.0));
    let mut out = Vec::new();
    let kits = tracks.iter().filter_map(|track| project.editing.group_of(*track));
    let mics = kits.flat_map(|kit| kit.tracks.iter().map(|member| member.track));
    let mut all = tracks.to_vec();
    all.extend(mics);
    let mut seen = std::collections::BTreeSet::new();
    all.retain(|track| seen.insert(*track));
    for track in &all {
        let owner = Owner::Track(*track);
        let comping = project.comping(owner);
        if comping.active_comp().is_none() {
            continue;
        }
        let lane = comping::LaneId(fresh_ids(comping.lanes().iter().map(|lane| lane.id.0))());
        let on_lanes = project
            .items
            .on(*track)
            .filter(|item| item.kind == audio_item::KIND && item.lane.is_some());
        let mut laid: Vec<ProjectAction> = Vec::new();
        for item in on_lanes {
            // Each take it plays by itself, for the ride on that take.
            let played = match project.compings.get(Owner::Item(item.id)) {
                Some(takes) => audio_item::comp::pieces_by_take(item, takes)
                    .into_iter()
                    .map(|(take, piece)| (Some(take), piece))
                    .collect(),
                None => vec![(None, item.clone())],
            };
            let on_its_lane = || {
                project
                    .items
                    .on(*track)
                    .filter(|other| other.lane == item.lane && other.kind == item.kind)
            };
            let joined = audio_item::comp::joined(item, on_its_lane());
            for (take, played) in &played {
                for piece in audio_item::comp::pieces_of(played, joined, &comping) {
                    let piece = audio_item::comp::laid(piece, lane, item::ItemId(item_id()));
                    let rides = project.rides_of_piece(item, *take, &piece);
                    laid.push(ItemAction::AddItem { item: piece }.into());
                    laid.extend(rides.into_iter().map(|ride| {
                        let envelope = automation::Envelope {
                            id: automation::EnvelopeId(envelope_id()),
                            ..ride
                        };
                        ProjectAction::from(automation::AutomationAction::AddEnvelope { envelope })
                    }));
                }
            }
        }
        if laid.is_empty() {
            continue;
        }
        let named = |name: &String| comping.lanes().iter().any(|lane| lane.name.trim().eq_ignore_ascii_case(name));
        let name = (1u32..).map(|n| format!("C{n}")).find(|name| !named(name)).unwrap_or_default();
        out.push(
            LaneAction {
                owner,
                action: CompingAction::AddLane {
                    lane: comping::Lane::new(lane, name),
                    at: None,
                },
            }
            .into(),
        );
        out.extend(laid);
        out.push(
            LaneAction {
                owner,
                action: CompingAction::PlayLane { lane },
            }
            .into(),
        );
    }
    out
}

/// The tracks drawn `factor` times as tall, kept inside the contract's range.
fn rows_by(view: &timeline::View, factor: f64) -> Edit {
    TimelineAction::SetRows {
        rows: (view.rows * factor).clamp(timeline::MIN_ROWS, timeline::MAX_ROWS),
    }
    .into()
}

/// The edit cursor to `at`, never before the start.
fn cursor_to(at: f64) -> Edit {
    TimelineAction::SetEditCursor { at: at.max(0.0) }.into()
}

/// Where the `by`th distinct start after `cursor` is (before it when `by` is below
/// zero); `None` when there's none that far.
fn step_start(starts: impl Iterator<Item = f64>, cursor: f64, by: i32) -> Option<f64> {
    const NEAR: f64 = 1e-6;
    let mut at: Vec<f64> = starts.collect();
    at.sort_by(f64::total_cmp);
    at.dedup_by(|a, b| (*a - *b).abs() < NEAR);
    let steps = usize::try_from(by.unsigned_abs()).ok()?.checked_sub(1)?;
    if by > 0 {
        at.into_iter().filter(|at| *at > cursor + NEAR).nth(steps)
    } else {
        at.into_iter().rev().filter(|at| *at < cursor - NEAR).nth(steps)
    }
}

/// Where marker `number` is: the one with that number on it, else the
/// `number`th from the start.
fn marker_numbered(project: &ProjectState, number: u32) -> Option<f64> {
    let markers = project.marks.markers();
    if let Some(marker) = markers.iter().find(|marker| marker.number == Some(number)) {
        return Some(marker.at);
    }
    let mut at: Vec<f64> = markers.iter().map(|marker| marker.at).collect();
    at.sort_by(f64::total_cmp);
    at.get(usize::try_from(number).ok()?.checked_sub(1)?).copied()
}

/// The tracks as the arrangement lists them: each in order, those inside a
/// folder shown shut left out.
pub(crate) fn shown_tracks(project: &ProjectState, timeline: &Timeline) -> Vec<TrackId> {
    let tracks = &project.tracks;
    let folded = &timeline.view.folded;
    tracks
        .all()
        .iter()
        .filter(|track| mixer_view_model::arrangement_visible(project, Some(timeline), track))
        .map(|track| track.id)
        .filter(|id| !folded.iter().any(|folder| folder != id && tracks.is_within(*id, *folder)))
        .collect()
}

/// The next (`by` 1) or previous (−1) track selected (old 40285/40286, j
/// and k: from the one selected first); with `extend`, the one past the
/// last picked added to the selection (40421/40420). Stops at either end.
fn step_track(project: &ProjectState, timeline: &Timeline, by: i32, extend: bool) -> Option<Edit> {
    let tracks = shown_tracks(project, timeline);
    let selected = &timeline.presence.tracks;
    if !extend {
        return gesture::step_track_selection(&tracks, selected, by);
    }
    let from = selected.last().and_then(|last| tracks.iter().position(|track| track == last))?;
    let to = i64::try_from(from).ok()? + i64::from(by);
    let next = *tracks.get(usize::try_from(to).ok()?)?;
    Some(
        TimelineAction::SelectTracks {
            tracks: vec![next],
            how: Pick::Add,
        }
        .into(),
    )
}

/// The take row under the pointer, excluding the composite head.
pub fn hovered_take(project: &ProjectState, timeline: &Timeline, track: TrackId, seconds: f64, down: f64, height: f64) -> Option<Edit> {
    if !timeline.view.lanes_shown.contains(&track) {
        return None;
    }
    let owner = Owner::Track(track);
    let order: Vec<_> = project.compings.get(owner)?.lanes().iter().map(|l| l.id).collect();
    let lane = drag::lane_at(down * height, height, &order)?;
    project
        .items
        .on(track)
        .find(|i| i.lane == Some(lane) && i.position <= seconds && seconds < i.end())?;
    Some(Edit::Project(
        LaneAction {
            owner,
            action: CompingAction::PlayLane { lane },
        }
        .into(),
    ))
}

#[cfg(test)]
mod tests {
    use audio_item::AudioItem;
    use item::ItemId;
    use tempo_map::{TempoAction, TimeSignature};
    use timeline::Range;
    use track::{Track, TrackAction};

    use super::*;

    const DRUMS: TrackId = TrackId(1);
    const BASS: TrackId = TrackId(2);
    const KEYS: TrackId = TrackId(3);
    const LOOP: ItemId = ItemId(10);
    const RIFF: ItemId = ItemId(11);

    /// Three tracks, an item on each of the first two, markers at 1 s and
    /// 5 s (the second numbered 7), at 120 bpm in 4/4: a bar is 2 s.
    fn project() -> ProjectState {
        let mut numbered = Marker::new(MarkId(31), 5.0, "Chorus");
        numbered.number = Some(7);
        let actions: Vec<ProjectAction> = vec![
            TrackAction::AddTrack {
                track: Track::new(DRUMS, "Drums"),
            }
            .into(),
            TrackAction::AddTrack {
                track: Track::new(BASS, "Bass"),
            }
            .into(),
            TrackAction::AddTrack {
                track: Track::new(KEYS, "Keys"),
            }
            .into(),
            ItemAction::AddItem {
                item: AudioItem::new("drums.wav").item(LOOP, DRUMS, 0.0, 4.0),
            }
            .into(),
            ItemAction::AddItem {
                item: AudioItem::new("bass.wav").item(RIFF, BASS, 2.0, 4.0),
            }
            .into(),
            MarkerAction::AddMarker {
                marker: Marker::new(MarkId(30), 1.0, "Verse"),
            }
            .into(),
            MarkerAction::AddMarker { marker: numbered }.into(),
            TempoAction::ReplaceTempoMap {
                bpm: 120.0,
                signature: TimeSignature::new(4, 4),
                points: Vec::new(),
            }
            .into(),
        ];
        ProjectState::default().apply_all(&actions).expect("the project builds")
    }

    fn timeline(actions: &[TimelineAction]) -> Timeline {
        actions
            .iter()
            .try_fold(Timeline::default(), |timeline, action| timeline.apply(action))
            .expect("applies")
    }

    #[test]
    fn reaper_editing_keys_work_from_the_current_selection() {
        let song = project();
        let mut view = Timeline::default();
        view.presence.items = vec![LOOP, RIFF];
        view.presence.tracks = vec![DRUMS];
        view.presence.edit_cursor = 3.0;
        view.presence.time_selection = Some(timeline::Range { start: 2.5, end: 3.5 });
        let glue = asked(Command::GlueItems, &song, &view);
        let [Asked::Edit(Edit::Engine(requests))] = glue.as_slice() else {
            panic!("expected glue")
        };
        let [crate::editing_ui::EngineAsk::Arrange(item_editing::ArrangeRequest::GlueItems { on })] = requests.as_slice() else {
            panic!("expected audio render")
        };
        assert_eq!(on, &item_editing::On::items(vec![LOOP, RIFF]));
        let print = item_editing::ArrangeRequest::PrintEffects { on: on.clone() };
        assert_eq!(
            asked(Command::PrintEffects, &song, &view),
            [Asked::Edit(Edit::Engine(vec![crate::editing_ui::EngineAsk::Arrange(print)]))]
        );
        for key in [
            Command::ToggleVolumeEnvelope,
            Command::TogglePanEnvelope,
            Command::NormalizePeaks,
            Command::NormalizeTogether,
            Command::CutArea,
            Command::ProjectStart,
            Command::ProjectEnd,
            Command::PreviousMark,
            Command::NextMark,
            Command::ShiftRangeLeft,
            Command::ShiftRangeRight,
            Command::InsertRegion,
            Command::InsertSection,
            Command::InsertTrack,
            Command::InsertEq,
            Command::InsertCompressor,
            Command::GroupItems,
            Command::UngroupItems,
            Command::SelectGroups,
            Command::SplitRight,
            Command::SplitSelection,
            Command::CursorLeft,
            Command::CursorRight,
            Command::ExtendLeft,
            Command::ExtendRight,
            Command::NextGrid,
            Command::PreviousGrid,
            Command::NextEdge,
            Command::PreviousEdge,
            Command::NudgeTimeLeft,
            Command::NudgeTimeRight,
            Command::ClearTime,
        ] {
            let changes = asked(key, &song, &view);
            assert!(!changes.is_empty(), "{key:?}");
            let mut project = song.clone();
            let mut timeline = view.clone();
            for change in changes {
                match change {
                    Asked::Edit(Edit::Together(actions)) => project = project.apply_all(&actions).unwrap(),
                    Asked::Edit(Edit::Project(action)) => project = project.apply(&action).unwrap(),
                    Asked::Edit(Edit::Timeline(action)) => timeline = timeline.apply(&action).unwrap(),
                    Asked::Edit(Edit::Engine(asks)) => {
                        let [crate::editing_ui::EngineAsk::Arrange(item_editing::ArrangeRequest::NormalizeItems { on, db, by, together })] =
                            asks.as_slice()
                        else {
                            panic!("{asks:?}")
                        };
                        assert_eq!(on.items, view.presence.items);
                        assert_eq!(
                            (*db, *by, *together),
                            (0.0, item_editing::Measure::Peak, key == Command::NormalizeTogether)
                        );
                    }
                    Asked::Edit(Edit::Transport(TransportAction::Seek { seconds })) => {
                        assert_eq!(seconds, timeline.presence.edit_cursor);
                        assert_eq!(seconds, if key == Command::ProjectStart { 0.0 } else { song_end(&song) });
                    }
                    other => panic!("{other:?}"),
                }
            }
            if key == Command::SplitRight {
                assert_eq!(timeline.presence.items.len(), 2);
                assert!(
                    timeline
                        .presence
                        .items
                        .iter()
                        .all(|id| project.items.get(*id).unwrap().position == 3.0)
                );
            }
        }
    }
    fn asked(command: Command, project: &ProjectState, timeline: &Timeline) -> Vec<Asked> {
        resolve(
            command,
            &Now {
                held: &[],
                held_from: None,
                project,
                timeline,
                playing: false,
                looping: false,
                metronome: false,
                playhead: 0.0,
                loop_range: None,
            },
        )
    }

    fn edit(edit: impl Into<Edit>) -> Vec<Asked> {
        vec![Asked::Edit(edit.into())]
    }

    #[test]
    fn automation_follows_items_toggles_the_song_default() {
        let mut song = project();
        for on in [false, true] {
            let action = ProjectAction::from(automation::AutomationAction::SetAutomationFollowsItems { on });
            assert_eq!(
                asked(Command::ToggleAutomationFollowsItems, &song, &Timeline::default()),
                edit(action.clone())
            );
            song = song.apply(&action).unwrap();
        }
    }

    #[test]
    fn j_and_k_step_the_track_selection_and_shift_extends_it() {
        let project = project();
        let none = Timeline::default();
        let only = |track| {
            edit(TimelineAction::SelectTracks {
                tracks: vec![track],
                how: Pick::Only,
            })
        };
        assert_eq!(
            asked(Command::StepTrack { by: 1, extend: false }, &project, &none),
            only(DRUMS),
            "j with none selected: the first"
        );
        let on_drums = timeline(&[TimelineAction::SelectTracks {
            tracks: vec![DRUMS],
            how: Pick::Only,
        }]);
        assert_eq!(
            asked(Command::StepTrack { by: 1, extend: false }, &project, &on_drums),
            only(BASS),
            "j: the next"
        );
        assert_eq!(
            asked(Command::StepTrack { by: -1, extend: false }, &project, &on_drums),
            only(DRUMS),
            "k at the top stays"
        );
        assert_eq!(
            asked(Command::StepTrack { by: 1, extend: true }, &project, &on_drums),
            edit(TimelineAction::SelectTracks {
                tracks: vec![BASS],
                how: Pick::Add
            }),
            "J adds the next"
        );
        let on_keys = timeline(&[TimelineAction::SelectTracks {
            tracks: vec![KEYS],
            how: Pick::Only,
        }]);
        assert!(
            asked(Command::StepTrack { by: 1, extend: true }, &project, &on_keys).is_empty(),
            "J past the last: nothing"
        );
    }

    #[test]
    fn a_folded_folders_tracks_are_stepped_over() {
        let actions: Vec<ProjectAction> = vec![
            TrackAction::AddTrack {
                track: Track::new(DRUMS, "Drums"),
            }
            .into(),
            TrackAction::AddTrack {
                track: Track {
                    parent: Some(DRUMS),
                    ..Track::new(BASS, "Kick")
                },
            }
            .into(),
            TrackAction::AddTrack {
                track: Track::new(KEYS, "Keys"),
            }
            .into(),
        ];
        let project = ProjectState::default().apply_all(&actions).expect("builds");
        let folded = timeline(&[
            TimelineAction::FoldTrack {
                track: DRUMS,
                folded: true,
            },
            TimelineAction::SelectTracks {
                tracks: vec![DRUMS],
                how: Pick::Only,
            },
        ]);
        assert_eq!(
            asked(Command::StepTrack { by: 1, extend: false }, &project, &folded),
            edit(TimelineAction::SelectTracks {
                tracks: vec![KEYS],
                how: Pick::Only
            })
        );
    }

    #[test]
    fn play_stop_depends_on_whether_it_plays_and_repeat_loops_the_time_selection() {
        let (project, none) = (project(), Timeline::default());
        let now = |playing, looping| Now {
            held: &[],
            held_from: None,
            project: &project,
            timeline: &none,
            playing,
            looping,
            metronome: true,
            playhead: 0.0,
            loop_range: None,
        };
        assert_eq!(resolve(Command::PlayStop, &now(false, false)), edit(TransportAction::Play));
        assert_eq!(resolve(Command::PlayStop, &now(true, false)), edit(TransportAction::Stop));
        assert_eq!(
            resolve(Command::ToggleRepeat, &now(false, true)),
            edit(TransportAction::SetLooping { on: false })
        );
        assert_eq!(
            resolve(Command::ToggleMetronome, &now(false, false)),
            edit(TransportAction::SetMetronome { on: false })
        );
        assert_eq!(
            resolve(Command::ToggleRecording, &now(false, false)),
            [Asked::Recorder(RecorderAction::ToggleRecording)]
        );
        let selected = timeline(&[TimelineAction::SetTimeSelection {
            range: Some(Range { start: 2.0, end: 4.0 }),
        }]);
        assert_eq!(
            resolve(
                Command::ToggleRepeat,
                &Now {
                    held: &[],
                    held_from: None,
                    timeline: &selected,
                    ..now(false, false)
                }
            ),
            [
                Asked::Edit(TransportAction::SetLoopRange { start: 2.0, end: 4.0 }.into()),
                Asked::Edit(TransportAction::SetLooping { on: true }.into())
            ]
        );
    }

    #[test]
    fn region_and_section_steps_visit_distinct_starts_without_touching_the_loop() {
        let add = |n, start, lane| {
            MarkerAction::AddRegion {
                region: marker::Region {
                    lane,
                    ..marker::Region::new(MarkId(n), start, start + 1.0, "")
                },
            }
            .into()
        };
        let project = ProjectState::default()
            .apply_all(&[add(10, 2., Some(1)), add(11, 4., None), add(12, 6., Some(1)), add(13, 4., Some(2))])
            .unwrap();
        let step = |at, by, sections| {
            asked(
                Command::StepRegion { by, sections },
                &project,
                &timeline(&[TimelineAction::SetEditCursor { at }]),
            )
        };
        let cursor = |at| edit(TimelineAction::SetEditCursor { at });
        assert_eq!(step(2., 1, false), cursor(4.));
        assert_eq!(step(6., -1, false), cursor(4.));
        assert_eq!(step(2., 2, false), cursor(6.));
        assert_eq!(step(2., 1, true), cursor(6.));
        assert_eq!(step(6., -1, true), cursor(2.));
        assert!(step(2., -1, true).is_empty());
        assert!(step(6., 1, false).is_empty());
    }

    #[test]
    fn dropping_a_marker_while_playing_uses_the_playhead_and_delete_takes_only_the_marks() {
        let project = project();
        let mut timeline = timeline(&[TimelineAction::SetEditCursor { at: 3. }]);
        let now = Now {
            project: &project,
            timeline: &timeline,
            playing: true,
            playhead: 7.,
            held: &[],
            held_from: None,
            looping: false,
            metronome: false,
            loop_range: None,
        };
        assert_eq!(
            resolve(Command::InsertMarker, &now),
            edit(Edit::Project(
                MarkerAction::AddMarker {
                    marker: Marker::new(MarkId(32), 7., "")
                }
                .into()
            ))
        );
        timeline.presence.marks = project.marks.markers().iter().map(|m| m.id).collect();
        let changes = asked(Command::DeleteSelectedItems, &project, &timeline);
        let Asked::Edit(Edit::Together(batch)) = &changes[0] else {
            panic!("expected both markers in one undo")
        };
        let after = project.apply_all(batch).unwrap();
        assert!(after.marks.markers().is_empty());
        assert_eq!(after.tracks, project.tracks);
        assert_eq!(after.marks.regions(), project.marks.regions());
    }

    #[test]
    fn the_edit_cursor_moves_by_bars_beats_and_markers() {
        let project = project();
        let at = |seconds| timeline(&[TimelineAction::SetEditCursor { at: seconds }]);
        let cursor = |seconds| edit(TimelineAction::SetEditCursor { at: seconds });
        assert_eq!(
            asked(Command::MoveCursorBars { by: 1 }, &project, &at(3.0)),
            cursor(5.0),
            "a bar is 2 s"
        );
        assert_eq!(
            asked(Command::MoveCursorBars { by: -1 }, &project, &at(1.0)),
            cursor(0.0),
            "never before the start"
        );
        assert_eq!(asked(Command::MoveCursorBeats { by: 1 }, &project, &at(3.0)), cursor(3.5));
        assert_eq!(
            asked(Command::StepMarker { by: 1 }, &project, &at(1.0)),
            cursor(5.0),
            "the next, not the one it's on"
        );
        assert_eq!(asked(Command::StepMarker { by: -1 }, &project, &at(3.0)), cursor(1.0));
        assert!(asked(Command::StepMarker { by: 1 }, &project, &at(6.0)).is_empty(), "none after");
        assert_eq!(
            asked(Command::GoToMarker { number: 7 }, &project, &at(0.0)),
            cursor(5.0),
            "the number on it"
        );
        assert_eq!(
            asked(Command::GoToMarker { number: 1 }, &project, &at(0.0)),
            cursor(1.0),
            "else the first"
        );
        assert!(asked(Command::GoToMarker { number: 3 }, &project, &at(0.0)).is_empty());
        assert_eq!(
            asked(Command::InsertMarker, &project, &at(3.0)),
            edit(Edit::Project(
                MarkerAction::AddMarker {
                    marker: Marker::new(MarkId(32), 3.0, "")
                }
                .into()
            ))
        );
    }

    #[test]
    fn selecting_everything_leaves_a_hidden_take_alone() {
        use comping::{Lane, LaneId};
        let lane = |action| {
            ProjectAction::from(LaneAction {
                owner: Owner::Track(BASS),
                action,
            })
        };
        let add = |id, name: &str| {
            lane(CompingAction::AddLane {
                lane: Lane::new(LaneId(id), name),
                at: None,
            })
        };
        let hidden = ItemId(77);
        let taken = |id, on| {
            ProjectAction::from(ItemAction::AddItem {
                item: item::Item {
                    lane: Some(LaneId(on)),
                    ..AudioItem::new("take.wav").item(id, BASS, 6.0, 1.0)
                },
            })
        };
        let heard = ItemId(78);
        let project = project()
            .apply_all(&[
                add(1, "Source"),
                add(2, "Edit"),
                lane(CompingAction::PlayLane { lane: LaneId(2) }),
                taken(hidden, 1),
                taken(heard, 2),
            ])
            .expect("builds");
        let here = [
            TimelineAction::SetTimeSelection {
                range: Some(timeline::Range { start: 5.0, end: 9.0 }),
            },
            TimelineAction::SelectTracks {
                tracks: vec![BASS],
                how: Pick::Only,
            },
        ];
        let timeline = timeline(&here);
        let picked = |command, timeline: &Timeline| match asked(command, &project, timeline).remove(0) {
            Asked::Edit(Edit::Timeline(TimelineAction::SelectItems { items, .. })) => items,
            other => panic!("{other:?}"),
        };
        for command in [
            Command::SelectAllItems,
            Command::SelectItemsOnSelectedTracks,
            Command::SelectItemsInTimeSelection,
        ] {
            let items = picked(command, &timeline);
            assert!(items.contains(&heard) && !items.contains(&hidden), "{command:?}: {items:?}");
        }
        let mut shown = timeline.clone();
        shown.view.lanes_shown = vec![BASS];
        assert_eq!(hovered_take(&project, &shown, BASS, 7.5, 0.95, 200.), None);
        assert_eq!(hovered_take(&project, &timeline, BASS, 6.5, 0.95, 200.), None);
        assert_eq!(hovered_take(&project, &shown, BASS, 6.5, 0.1, 200.), None);
        assert_eq!(
            hovered_take(&project, &shown, BASS, 6.5, 0.95, 200.),
            Some(Edit::Project(lane(CompingAction::PlayLane { lane: LaneId(2) })))
        );
        assert!(
            picked(Command::SelectAllItems, &shown).contains(&hidden),
            "on show, it's one of them"
        );
    }

    #[test]
    fn next_item_steps_over_other_tracks_and_keeps_aligned_cuts_together() {
        let mut project = project();
        for (id, track) in [(12, DRUMS), (13, BASS)] {
            project = project
                .apply(
                    &ItemAction::AddItem {
                        item: AudioItem::new("next.wav").item(ItemId(id), track, 6.0, 1.0),
                    }
                    .into(),
                )
                .expect("add");
        }
        let step = |items, back| {
            asked(
                Command::SelectNextItem { back },
                &project,
                &timeline(&[TimelineAction::SelectItems { items, how: Pick::Only }]),
            )
        };
        let expect = |items, at| {
            vec![
                Asked::Edit(TimelineAction::SelectItems { items, how: Pick::Only }.into()),
                Asked::Edit(cursor_to(at)),
            ]
        };
        assert_eq!(step(vec![LOOP], false), expect(vec![ItemId(12)], 6.0));
        assert_eq!(step(vec![LOOP, RIFF], false), expect(vec![ItemId(12), ItemId(13)], 6.0));
        assert_eq!(step(vec![ItemId(13)], true), expect(vec![RIFF], 2.0));
        assert!(step(vec![LOOP], true).is_empty());
    }

    #[test]
    fn item_commands_act_on_the_selection_as_one_step() {
        let project = project();
        let both = timeline(&[
            TimelineAction::SelectItems {
                items: vec![LOOP, RIFF],
                how: Pick::Only,
            },
            TimelineAction::SetEditCursor { at: 3.0 },
        ]);
        let Some(Asked::Edit(Edit::Together(removed))) = asked(Command::DeleteSelectedItems, &project, &both).pop() else {
            panic!("one step")
        };
        assert_eq!(removed.len(), 2);
        assert!(
            asked(Command::DeleteSelectedItems, &project, &Timeline::default()).is_empty(),
            "nothing selected"
        );
        assert_eq!(
            asked(Command::SplitAtCursor, &project, &both).len(),
            2,
            "one step for both, and the new halves selected"
        );
        let Some(Asked::Edit(Edit::Together(muted))) = asked(Command::MuteSelectedItems, &project, &both).pop() else {
            panic!("one step")
        };
        assert_eq!(muted[0], ItemAction::SetItemMute { id: LOOP, muted: true }.into());
        let Some(Asked::Edit(Edit::Timeline(TimelineAction::SelectItems { items, .. }))) =
            asked(Command::SelectAllItems, &project, &Timeline::default()).pop()
        else {
            panic!("selects")
        };
        assert_eq!(items, [LOOP, RIFF]);
    }

    #[test]
    fn the_razor_goes_on_escape_with_what_it_deletes_and_when_items_are_selected() {
        let project = project();
        let razored = timeline(&[TimelineAction::SetRazor {
            areas: vec![timeline::RazorArea {
                track: BASS,
                range: timeline::Range { start: 3.0, end: 4.0 },
            }],
            how: Pick::Only,
        }]);
        let clear = Asked::Edit(TimelineAction::ClearRazor.into());
        for command in [
            Command::ClearSelection,
            Command::DeleteSelectedItems,
            Command::CutItems,
            Command::RippleDelete,
            Command::SelectAllItems,
        ] {
            assert_eq!(asked(command, &project, &razored).last(), Some(&clear), "{command:?}");
        }
        assert!(
            !asked(Command::SplitAtCursor, &project, &razored).contains(&clear),
            "still there to move after a split"
        );
    }

    #[test]
    fn folder_keyboard_delete_needs_confirmation_before_removing_items() {
        let song = project()
            .apply(
                &TrackAction::MoveTrack {
                    id: BASS,
                    to: 1,
                    parent: Some(DRUMS),
                }
                .into(),
            )
            .unwrap();
        let selected = timeline(&[TimelineAction::SelectTracks {
            tracks: vec![DRUMS],
            how: Pick::Only,
        }]);
        let result = asked(Command::DeleteSelectedItems, &song, &selected);
        assert_eq!(
            result,
            vec![Asked::Edit(Edit::Timeline(TimelineAction::ConfirmTrackRemoval {
                tracks: vec![DRUMS]
            }))]
        );
        for command in [Command::DuplicateTracks, Command::WrapTracks] {
            let edits = asked(command, &song, &selected);
            let [Asked::Edit(Edit::Together(batch))] = edits.as_slice() else {
                panic!("{edits:?}")
            };
            assert!(song.apply_all(batch).unwrap().tracks.len() > song.tracks.len());
        }
    }

    #[test]
    fn delete_with_no_items_picked_deletes_the_tracks_picked_with_their_items_as_one_step() {
        let project = project();
        let two = timeline(&[TimelineAction::SelectTracks {
            tracks: vec![DRUMS, BASS],
            how: Pick::Only,
        }]);
        let deleting = asked(Command::DeleteSelectedItems, &project, &two);
        let [Asked::Edit(Edit::Together(removed)), Asked::Edit(Edit::Timeline(unpicked))] = deleting.as_slice() else {
            panic!("one step, then the selection let go: {deleting:?}")
        };
        let after = project.apply_all(removed).expect("the deletion applies");
        assert_eq!(after.tracks.all().iter().map(|track| track.id).collect::<Vec<_>>(), [KEYS]);
        assert!(after.items.all().is_empty(), "their items went with them");
        assert_eq!(
            *unpicked,
            TimelineAction::SelectTracks {
                tracks: vec![DRUMS, BASS],
                how: Pick::Remove
            }
        );
        let both = timeline(&[
            TimelineAction::SelectTracks {
                tracks: vec![DRUMS],
                how: Pick::Only,
            },
            TimelineAction::SelectItems {
                items: vec![RIFF],
                how: Pick::Only,
            },
        ]);
        assert_eq!(
            asked(Command::DeleteSelectedItems, &project, &both),
            vec![Asked::Edit(Edit::Project(ItemAction::RemoveItem { id: RIFF }.into()))],
            "items picked: only they go"
        );
    }

    #[test]
    fn alt_down_and_up_swap_the_comp_area_under_the_cursor_on_the_selected_tracks() {
        use comping::{Area, CompId, Lane, LaneId};
        let on = |track, action| {
            ProjectAction::from(LaneAction {
                owner: Owner::Track(track),
                action,
            })
        };
        let mut actions = Vec::new();
        for track in [DRUMS, BASS] {
            actions.extend([1, 2, 3].map(|lane| {
                on(
                    track,
                    CompingAction::AddLane {
                        lane: Lane::new(LaneId(lane), "take"),
                        at: None,
                    },
                )
            }));
            actions.push(on(
                track,
                CompingAction::CreateComp {
                    id: CompId(9),
                    name: "C1".into(),
                },
            ));
            actions.push(on(
                track,
                CompingAction::AddCompArea {
                    comp: CompId(9),
                    area: Area {
                        fade_in: 0.01,
                        fade_out: 0.01,
                        ..Area::new(0.0, 2.0, LaneId(1))
                    },
                },
            ));
            actions.push(on(
                track,
                CompingAction::AddCompArea {
                    comp: CompId(9),
                    area: Area {
                        fade_in: 0.01,
                        fade_out: 0.01,
                        ..Area::new(2.0, 4.0, LaneId(2))
                    },
                },
            ));
        }
        let takes = [DRUMS, BASS].into_iter().flat_map(|track| [1, 2, 3].map(|lane| (track, lane)));
        actions.extend(takes.zip(950..).map(|((track, lane), id)| {
            let item = item::Item {
                lane: Some(LaneId(lane)),
                ..item::Item::new(item::ItemId(id), track, audio_item::KIND, 0.0, 6.0)
            };
            ItemAction::AddItem { item }.into()
        }));
        let project = project().apply_all(&actions).expect("comps");
        let both = timeline(&[
            TimelineAction::SelectTracks {
                tracks: vec![DRUMS, BASS, KEYS],
                how: Pick::Only,
            },
            TimelineAction::SetEditCursor { at: 3.0 },
        ]);
        let swap = |back| CompingAction::SetCompAreaLane {
            comp: CompId(9),
            index: 1,
            lane: LaneId(if back { 1 } else { 3 }),
        };
        assert_eq!(
            asked(Command::SwapCompArea { back: false }, &project, &both),
            edit(Edit::Together(vec![on(DRUMS, swap(false)), on(BASS, swap(false))])),
            "one step over both comped tracks; Keys has no comp and is left"
        );
        let drums = timeline(&[
            TimelineAction::SelectTracks {
                tracks: vec![DRUMS],
                how: Pick::Only,
            },
            TimelineAction::SetEditCursor { at: 3.0 },
        ]);
        assert_eq!(
            asked(Command::SwapCompArea { back: true }, &project, &drums),
            edit(on(DRUMS, swap(true)))
        );
        let past = timeline(&[
            TimelineAction::SelectTracks {
                tracks: vec![DRUMS],
                how: Pick::Only,
            },
            TimelineAction::SetEditCursor { at: 5.0 },
        ]);
        assert!(
            asked(Command::SwapCompArea { back: false }, &project, &past).is_empty(),
            "no area under the cursor"
        );
        // Nothing recorded on the next lane down: the one after it.
        let short = project
            .apply(&ItemAction::RemoveItem { id: item::ItemId(952) }.into())
            .expect("removes");
        assert_eq!(
            asked(Command::SwapCompArea { back: false }, &short, &drums),
            edit(on(DRUMS, swap(true)))
        );
        // Drums and Bass an edit group: Drums' swap is the group's, Bass not swapped twice.
        let mut group = editing::EditGroup::new(editing::EditGroupId(1), "Band", editing::Preset::plain());
        group.tracks = vec![editing::GroupTrack::new(DRUMS, []), editing::GroupTrack::new(BASS, [])];
        let grouped = project
            .apply(&editing::EditingAction::AddEditGroup { group }.into())
            .expect("groups");
        let [Asked::Edit(Edit::Together(spread))] = &asked(Command::SwapCompArea { back: false }, &grouped, &both)[..] else {
            panic!("one step")
        };
        let done = grouped.apply_all(spread).expect("applies");
        let lanes = |track| {
            done.comping(Owner::Track(track))
                .comp(CompId(9))
                .map(|comp| comp.areas.iter().map(|area| area.lane).collect::<Vec<_>>())
        };
        assert_eq!(lanes(DRUMS), Some(vec![LaneId(1), LaneId(3)]));
        assert_eq!(lanes(BASS), lanes(DRUMS), "the group swapped once, together");
        // Bass without the take Drums swaps to keeps what it plays.
        let renamed = grouped
            .apply(&on(
                BASS,
                CompingAction::RenameLane {
                    id: LaneId(3),
                    name: "other".into(),
                },
            ))
            .expect("renames");
        assert_eq!(
            asked(Command::SwapCompArea { back: false }, &renamed, &both),
            edit(on(DRUMS, swap(false)))
        );
    }

    /// What plays of a track's items: where, from what, with which fades.
    fn heard(project: &ProjectState, track: TrackId) -> Vec<(f64, f64, f64, item::Fade, item::Fade, item::KindData)> {
        let comping = project.compings.get(Owner::Track(track));
        let pieces = audio_item::comp::pieces(project.items.on(track), comping, |item| project.compings.get(Owner::Item(item)));
        let mut heard: Vec<_> = pieces
            .into_iter()
            .map(|piece| {
                (
                    piece.position,
                    piece.length,
                    piece.offset,
                    piece.fade_in,
                    piece.fade_out,
                    piece.data,
                )
            })
            .collect();
        heard.sort_by(|a, b| a.0.total_cmp(&b.0));
        heard
    }

    /// The take playing under the edit cursor is rated on its lane, the
    /// selected takes when some are, and 0 takes a rating away; the item is
    /// named with its stars.
    #[test]
    fn a_take_is_rated_under_the_cursor_or_where_it_is_selected() {
        use comping::{Lane, LaneId};
        let on = |action| {
            ProjectAction::from(LaneAction {
                owner: Owner::Track(DRUMS),
                action,
            })
        };
        let take = |id: u64, lane: u64| {
            ProjectAction::from(ItemAction::AddItem {
                item: item::Item {
                    lane: Some(LaneId(lane)),
                    ..item::Item::new(ItemId(id), DRUMS, "audio", 0.0, 4.0)
                },
            })
        };
        let project = project()
            .apply_all(&[
                on(CompingAction::AddLane {
                    lane: Lane::new(LaneId(1), "Take 1"),
                    at: None,
                }),
                on(CompingAction::AddLane {
                    lane: Lane::new(LaneId(2), "Take 2"),
                    at: None,
                }),
                take(901, 1),
                take(902, 2),
                on(CompingAction::PlayLane { lane: LaneId(2) }),
            ])
            .expect("takes");
        let mut timeline = Timeline::default();
        timeline.presence.tracks = vec![DRUMS];
        timeline.presence.edit_cursor = 1.0;
        let rated = |project: &ProjectState, timeline: &Timeline, stars| {
            let actions = rate_takes(project, timeline, stars);
            project.apply_all(&actions).expect("rated")
        };
        let stars = |project: &ProjectState, id| crate::rating_of(project.items.get(ItemId(id)).expect("the take"));
        let four = rated(&project, &timeline, 4);
        assert_eq!(
            (stars(&four, 901), stars(&four, 902)),
            (None, Some(item::Rating::Up(4))),
            "the one playing"
        );
        assert!(
            crate::items(&four, None)
                .iter()
                .any(|row| row.name.starts_with("\u{2605}\u{2605}\u{2605}\u{2605} "))
        );
        timeline.presence.items = vec![ItemId(901), ItemId(902)];
        let none = rated(&four, &timeline, 0);
        assert_eq!((stars(&none, 901), stars(&none, 902)), (None, None));
    }

    /// Two takes comped with a crossfade: flattened, the same is heard, from
    /// plain items on a lane of their own, and the comp is there to go back to.
    #[test]
    fn a_comp_flattened_is_plain_items_that_sound_the_same_and_the_comp_stays() {
        use comping::{Area, Choice, CompId, Lane, LaneId};
        let on = |action| {
            ProjectAction::from(LaneAction {
                owner: Owner::Track(KEYS),
                action,
            })
        };
        let take = |id: u64, lane: u64, name: &str| {
            let mut item = item::Item::new(ItemId(id), KEYS, "audio", 1.0, 8.0);
            item.lane = Some(LaneId(lane));
            item.data.insert("source".into(), item::KindValue::Text(name.into()));
            ProjectAction::from(ItemAction::AddItem { item })
        };
        let areas = [
            Area {
                fade_out: 0.2,
                ..Area::new(1.0, 4.0, LaneId(1))
            },
            Area {
                fade_in: 0.2,
                ..Area::new(4.0, 6.0, LaneId(2))
            },
        ];
        let mut build = vec![
            on(CompingAction::AddLane {
                lane: Lane::new(LaneId(1), "1"),
                at: None,
            }),
            on(CompingAction::AddLane {
                lane: Lane::new(LaneId(2), "2"),
                at: None,
            }),
            on(CompingAction::AddLane {
                lane: Lane::new(LaneId(3), "C1"),
                at: None,
            }),
            take(101, 1, "a.wav"),
            take(102, 2, "b.wav"),
            // Down from full to nothing over the second take's 8 s.
            automation::AutomationAction::AddEnvelope {
                envelope: automation::Envelope {
                    points: vec![curve::Point::new(0.0, 1.0), curve::Point::new(8.0, 0.0)],
                    ..automation::Envelope::new(automation::EnvelopeId(70), automation::Target::ItemVolume(ItemId(102)))
                },
            }
            .into(),
            on(CompingAction::CreateComp {
                id: CompId(1),
                name: "Comp".into(),
            }),
        ];
        build.extend(areas.map(|area| on(CompingAction::AddCompArea { comp: CompId(1), area })));
        let comped = project().apply_all(&build).expect("builds");
        let tracks = timeline(&[TimelineAction::SelectTracks {
            tracks: vec![DRUMS, KEYS],
            how: Pick::Only,
        }]);
        let [Asked::Edit(Edit::Together(flat))] = &asked(Command::FlattenComp, &comped, &tracks)[..] else {
            panic!("one step; Drums has no comp")
        };
        let after = comped.apply_all(flat).expect("applies");
        let lanes = after.comping(Owner::Track(KEYS));
        assert_eq!(lanes.active(), Some(Choice::Lane(LaneId(4))));
        assert_eq!(lanes.lane(LaneId(4)).map(|lane| lane.name.as_str()), Some("C2"), "C1 is taken");
        assert_eq!(heard(&after, KEYS), heard(&comped, KEYS), "the same, to the crossfade");
        let plain: Vec<_> = after
            .items
            .on(KEYS)
            .filter(|item| item.lane == Some(LaneId(4)))
            .map(|item| (item.position, item.end()))
            .collect();
        assert_eq!(plain, [(1.0, 4.1), (3.9, 6.0)], "each half the crossfade past the join");
        let second = after
            .items
            .on(KEYS)
            .find(|item| item.lane == Some(LaneId(4)) && item.position == 3.9);
        let ride = automation::Target::ItemVolume(second.expect("the second take's piece").id).address();
        let ride = after.automation.on(&ride).expect("ridden as the take was");
        assert!((ride.value_at(1.1).expect("a value") - 0.5).abs() < 1e-9, "at 5 s, half way down");
        assert_eq!(lanes.comp(CompId(1)), comped.comping(Owner::Track(KEYS)).comp(CompId(1)));
        // A lane plays now, no comp: nothing to flatten.
        assert!(asked(Command::FlattenComp, &after, &tracks).is_empty());

        // Takes that snap past where a piece ends, a MIDI item on a lane (it
        // sounds whatever the comp says: not to be doubled), and the highest
        // ids taken.
        let mut awkward: Vec<ProjectAction> = [101, 102]
            .map(|id| {
                ItemAction::SetSnapOffset {
                    id: ItemId(id),
                    seconds: 5.0,
                }
                .into()
            })
            .into();
        let mut notes = item::Item::new(ItemId(u64::MAX), KEYS, "midi", 1.0, 8.0);
        notes.lane = Some(LaneId(1));
        awkward.push(ItemAction::AddItem { item: notes }.into());
        awkward.push(on(CompingAction::AddLane {
            lane: Lane::new(LaneId(u64::MAX), "3"),
            at: None,
        }));
        let comped = comped.apply_all(&awkward).expect("builds");
        let [Asked::Edit(Edit::Together(flat))] = &asked(Command::FlattenComp, &comped, &tracks)[..] else {
            panic!("one step")
        };
        let after = comped.apply_all(flat).expect("every piece is an item that can be kept");
        let kinds = |project: &ProjectState, kind: &str| project.items.on(KEYS).filter(|item| item.kind == kind).count();
        assert_eq!((kinds(&after, "midi"), kinds(&after, "audio")), (1, kinds(&comped, "audio") + 2));
        // MIDI alone on the lanes: the comp plays none of it.
        let midi_only = comped
            .apply_all(&[101, 102].map(|id| ItemAction::RemoveItem { id: ItemId(id) }.into()))
            .expect("removes");
        let audio = midi_only
            .items
            .on(KEYS)
            .filter(|item| item.kind == "audio" && item.lane.is_some())
            .count();
        assert_eq!(audio, 0);
        assert!(asked(Command::FlattenComp, &midi_only, &tracks).is_empty());
    }

    #[test]
    fn solo_and_mute_toggle_the_selected_tracks_together() {
        let project = project();
        let two = timeline(&[TimelineAction::SelectTracks {
            tracks: vec![DRUMS, BASS],
            how: Pick::Only,
        }]);
        let Some(Asked::Edit(Edit::Together(soloed))) = asked(Command::SoloSelectedTracks, &project, &two).pop() else {
            panic!("one step")
        };
        assert_eq!(soloed[1], MixerAction::SetSolo { id: BASS, soloed: true }.into());
        let muted = project
            .apply(
                &MixerAction::SetMute {
                    id: DRUMS.into(),
                    muted: true,
                }
                .into(),
            )
            .expect("mutes");
        let muted = muted
            .apply(
                &MixerAction::SetMute {
                    id: BASS.into(),
                    muted: true,
                }
                .into(),
            )
            .expect("mutes");
        let Some(Asked::Edit(Edit::Together(unmuted))) = asked(Command::MuteSelectedTracks, &muted, &two).pop() else {
            panic!("one step")
        };
        assert_eq!(
            unmuted[0],
            MixerAction::SetMute {
                id: DRUMS.into(),
                muted: false
            }
            .into(),
            "all muted: unmute"
        );
        // Drums leading Bass in a group: Drums alone selected, both solo.
        use group::{GroupAction, GroupId, Role};
        let id = GroupId(1);
        let make = GroupAction::CreateGroup {
            id,
            name: "Low".into(),
            linked: None,
        };
        let join = |track, role| ProjectAction::from(GroupAction::AddMember { id, track, role });
        let grouped = project
            .apply_all(&[make.into(), join(DRUMS, Role::Lead), join(BASS, Role::Follow)])
            .expect("groups");
        let one = timeline(&[TimelineAction::SelectTracks {
            tracks: vec![DRUMS],
            how: Pick::Only,
        }]);
        let Some(Asked::Edit(Edit::Project(solo))) = asked(Command::SoloSelectedTracks, &grouped, &one).pop() else {
            panic!("one edit")
        };
        let soloed = grouped.apply(&solo).expect("solos");
        assert_eq!(
            [DRUMS, BASS, KEYS].map(|track| soloed.mixer.strip(track).soloed),
            [true, true, false]
        );
    }

    #[test]
    fn the_rest_ask_for_their_one_action() {
        let (project, none) = (project(), Timeline::default());
        assert_eq!(
            asked(Command::ToggleMasterTrack, &project, &none),
            edit(TimelineAction::ShowMaster { on: true })
        );
        assert_eq!(asked(Command::Undo, &project, &none), [Asked::History(HistoryAction::Undo)]);
        assert_eq!(asked(Command::Redo, &project, &none), [Asked::History(HistoryAction::Redo)]);
        assert_eq!(
            asked(Command::GoToStart, &project, &none),
            edit(TransportAction::Seek { seconds: 0.0 })
        );
        assert_eq!(
            asked(Command::ToggleSnap, &project, &none),
            edit(TimelineAction::SetSnap { on: false }),
            "snap starts on"
        );
        assert_eq!(asked(Command::ZoomIn, &project, &none), edit(gesture::zoom_by(&none.view, 1.25)));
        assert_eq!(
            asked(Command::ClearSelection, &project, &none).len(),
            2,
            "the selection and the time selection"
        );
        assert_eq!(asked(Command::RecallScreenset { slot: 3 }, &project, &none), [Asked::Screenset(3)]);
    }

    #[test]
    fn the_rows_zoom_steps_inside_its_range_and_a_frame_is_the_windows() {
        let (project, none) = (project(), Timeline::default());
        assert_eq!(
            asked(Command::ZoomRowsIn, &project, &none),
            edit(TimelineAction::SetRows { rows: 1.25 })
        );
        assert_eq!(
            asked(Command::ZoomRowsOut, &project, &none),
            edit(TimelineAction::SetRows { rows: 0.8 })
        );
        let tall = timeline(&[TimelineAction::SetRows { rows: timeline::MAX_ROWS }]);
        assert_eq!(
            asked(Command::ZoomRowsIn, &project, &tall),
            edit(TimelineAction::SetRows { rows: timeline::MAX_ROWS }),
            "no taller than the most"
        );
        for frame in [Command::ZoomAll, Command::ZoomFitTracks, Command::ZoomSong, Command::ZoomBack] {
            assert!(asked(frame, &project, &none).is_empty(), "{frame:?}: framed by the window");
        }
    }

    #[test]
    fn play_pause_stops_where_it_is_heard_and_plays_from_there() {
        let (project, none) = (project(), Timeline::default());
        let now = |playing| Now {
            held: &[],
            held_from: None,
            project: &project,
            timeline: &none,
            playing,
            looping: false,
            metronome: false,
            playhead: 3.5,
            loop_range: Some((1.0, 2.0)),
        };
        assert_eq!(
            resolve(Command::PlayPause, &now(true)),
            vec![
                Asked::Edit(TransportAction::Stop.into()),
                Asked::Edit(TransportAction::Seek { seconds: 3.5 }.into())
            ],
            "stopped, then back where it was heard (not where play started)"
        );
        assert_eq!(resolve(Command::PlayPause, &now(false)), edit(TransportAction::Play));
        assert_eq!(
            resolve(Command::GoToEnd, &now(false)),
            edit(TransportAction::Seek { seconds: 6.0 }),
            "the bass ends last, at 6 s"
        );
        assert_eq!(
            resolve(Command::GoToLoopStart, &now(false)),
            edit(TransportAction::Seek { seconds: 1.0 })
        );
        assert_eq!(
            resolve(Command::GoToLoopEnd, &now(false)),
            edit(TransportAction::Seek { seconds: 2.0 })
        );
        assert_eq!(
            resolve(
                Command::GoToLoopEnd,
                &Now {
                    held: &[],
                    held_from: None,
                    loop_range: None,
                    ..now(false)
                }
            ),
            Vec::new(),
            "no loop: nowhere to go"
        );
        assert_eq!(
            resolve(Command::ToggleFollow, &now(false)),
            edit(TimelineAction::SetFollow { on: true })
        );
    }

    #[test]
    fn items_are_selected_by_track_or_time_and_the_time_selection_set_over_them() {
        let project = project();
        let at = |timeline: Timeline, action: TimelineAction| timeline.apply(&action).expect("applies");
        let timeline = at(
            Timeline::default(),
            TimelineAction::SelectTracks {
                tracks: vec![BASS],
                how: Pick::Only,
            },
        );
        let timeline = at(
            timeline,
            TimelineAction::SetTimeSelection {
                range: Some(Range { start: 4.5, end: 5.0 }),
            },
        );
        assert_eq!(
            asked(Command::SelectItemsOnSelectedTracks, &project, &timeline),
            edit(TimelineAction::SelectItems {
                items: vec![RIFF],
                how: Pick::Only
            })
        );
        assert_eq!(
            asked(Command::SelectItemsInTimeSelection, &project, &timeline),
            edit(TimelineAction::SelectItems {
                items: vec![RIFF],
                how: Pick::Only
            }),
            "only the bass reaches past 4 s"
        );
        assert_eq!(
            asked(Command::TimeSelectionToItems, &project, &timeline),
            Vec::new(),
            "no items selected"
        );
        let timeline = at(
            timeline,
            TimelineAction::SelectItems {
                items: vec![LOOP, RIFF],
                how: Pick::Only,
            },
        );
        assert_eq!(
            asked(Command::TimeSelectionToItems, &project, &timeline),
            edit(TimelineAction::SetTimeSelection {
                range: Some(Range { start: 0.0, end: 6.0 })
            })
        );
    }
}
