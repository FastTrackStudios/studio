//! Editing by hand from the keyboard: what's selected, nudged, trimmed to
//! the cursor, copied, crossfaded, joined, closed up. What an edit comes to
//! is the item-editing contract's; here is what it's done to and with.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use item::{Fade, ItemAction, ItemId};
use item_editing::{ArrangeError, ArrangeRequest, On, Piece};
use key_bindings::{Command, Step};
use project::{ProjectAction, ProjectState};
use timeline::{Pick, Range, RazorArea, TimelineAction};
use track::TrackId;

use crate::Edit;
use crate::commands::{Asked, Now};
use crate::editing_ui::EngineAsk;

/// A crossfade made by its key, and the fade a cut gets, in seconds.
const CROSSFADE: f64 = 0.010;
/// One sample, at the rate songs are recorded.
const SAMPLE: f64 = 1.0 / 48_000.0;

/// What's edited: the razor areas (more than one: the items in them); else
/// the selected items; else what plays on the selected tracks inside the
/// time selection.
#[must_use]
pub fn on(now: &Now<'_>) -> On {
    selected(now.project, now.timeline)
}

/// The same for a window that cleans up whole parts: with nothing smaller
/// selected, all that plays on the selected tracks.
#[must_use]
pub fn chosen(project: &ProjectState, timeline: &timeline::Timeline) -> On {
    let on = selected(project, timeline);
    if on == On::default() && timeline.presence.razor.is_empty() {
        On {
            tracks: timeline.presence.tracks.clone(),
            ..on
        }
    } else {
        on
    }
}

fn selected(project: &ProjectState, timeline: &timeline::Timeline) -> On {
    let presence = &timeline.presence;
    if !presence.razor.is_empty() {
        let mut areas = areas(project, &presence.razor);
        if areas.len() == 1 {
            return areas.remove(0);
        }
        let reached = areas.iter().filter_map(|area| item_editing::reached(project, area).ok());
        let items: BTreeSet<ItemId> = reached.flatten().map(|item| item.id).collect();
        return On::items(items.into_iter().collect());
    }
    if !presence.items.is_empty() {
        // One of them may just have been removed by somebody else.
        return On::items(
            presence
                .items
                .iter()
                .copied()
                .filter(|id| project.items.get(*id).is_some())
                .collect(),
        );
    }
    match presence.time_selection {
        Some(range) => On {
            tracks: presence.tracks.clone(),
            from: Some(range.start),
            to: Some(range.end),
            ..On::default()
        },
        None => On::default(),
    }
}

/// A stretch of some tracks being made from razor areas.
struct Area {
    tracks: BTreeSet<TrackId>,
    /// Those, and what is edited along with them there.
    rows: BTreeSet<TrackId>,
    range: Range,
}

impl Area {
    fn of(project: &ProjectState, area: &RazorArea) -> Area {
        let mut rows = BTreeSet::from([area.track]);
        let kit = project.editing.group_of(area.track);
        rows.extend(kit.into_iter().flat_map(|kit| kit.tracks.iter().map(|member| member.track)));
        let there = item_editing::reached(project, &stretch([area.track], area.range));
        rows.extend(there.unwrap_or_default().iter().map(|item| item.track));
        Area {
            tracks: BTreeSet::from([area.track]),
            rows,
            range: area.range,
        }
    }

    fn meets(&self, other: &Area) -> bool {
        let together = self.range.start <= other.range.end && other.range.start <= self.range.end;
        together && !self.rows.is_disjoint(&other.rows)
    }
}

fn stretch(tracks: impl IntoIterator<Item = TrackId>, range: Range) -> On {
    On {
        tracks: tracks.into_iter().collect(),
        from: Some(range.start),
        to: Some(range.end),
        ..On::default()
    }
}

/// The razor areas as what edits are done to, the last first, so one closed
/// up leaves the rest where they are. Those that meet on one track, or on
/// tracks edited together, are one: nothing is edited twice.
fn areas(project: &ProjectState, razor: &[RazorArea]) -> Vec<On> {
    let mut apart: Vec<Area> = Vec::new();
    for area in razor {
        let mut area = Area::of(project, area);
        while let Some(at) = apart.iter().position(|other| other.meets(&area)) {
            let other = apart.remove(at);
            area.tracks.extend(other.tracks);
            area.rows.extend(other.rows);
            area.range = Range {
                start: area.range.start.min(other.range.start),
                end: area.range.end.max(other.range.end),
            };
        }
        apart.push(area);
    }
    by_stretch(apart.into_iter().map(|area| (area.tracks, area.range)))
}

/// One for each stretch of time, on every track it is on: the whole song's
/// tracks together are the whole song. The last first.
fn by_stretch(areas: impl IntoIterator<Item = (BTreeSet<TrackId>, Range)>) -> Vec<On> {
    let mut all: Vec<(BTreeSet<TrackId>, Range)> = Vec::new();
    for (tracks, range) in areas {
        match all.iter_mut().find(|(_, other)| *other == range) {
            Some((on, _)) => on.extend(tracks),
            None => all.push((tracks, range)),
        }
    }
    all.sort_by(|(_, a), (_, b)| b.start.total_cmp(&a.start));
    all.into_iter().map(|(tracks, range)| stretch(tracks, range)).collect()
}

/// What copying now holds: the pieces, cut to the razor or the time
/// selection. Those of several razor areas are as far apart as they were.
#[must_use]
pub fn held(now: &Now<'_>) -> Vec<Piece> {
    let razor = &now.timeline.presence.razor;
    if razor.is_empty() {
        return item_editing::pieces(now.project, &on(now)).unwrap_or_default();
    }
    let mut groups: BTreeMap<(usize, u32), u32> = BTreeMap::new();
    let mut held = Vec::new();
    for (n, area) in areas(now.project, razor).iter().enumerate() {
        for mut piece in item_editing::pieces(now.project, area).unwrap_or_default() {
            // Grouped with the pieces of its own area only.
            piece.item.group = piece.item.group.map(|group| {
                let next = groups.len() as u32 + 1;
                *groups.entry((n, group)).or_insert(next)
            });
            held.push(piece);
        }
    }
    held
}

/// How far a step is, in seconds.
fn far(now: &Now<'_>, by: i32, step: Step) -> f64 {
    let step = match step {
        Step::Grid => crate::snapping::step(now.timeline.view.grid, crate::ruler(now.project), now.timeline.view.zoom),
        Step::Milliseconds => 0.001,
        Step::Samples => SAMPLE,
    };
    f64::from(by) * step
}

/// The requests a command is, one after another as one step, or none for a
/// command that isn't one of these: one for each razor area where it is done
/// to what is in them.
fn requests(command: Command, now: &Now<'_>) -> Option<Vec<ArrangeRequest>> {
    use ArrangeRequest as R;
    let razor = &now.timeline.presence.razor;
    if razor.is_empty() {
        return request(command, now).map(|request| vec![request]);
    }
    let each = |request: fn(On) -> R| Some(areas(now.project, razor).into_iter().map(request).collect());
    match command {
        // At every edge drawn, also where two of them meet.
        Command::SplitAtCursor => {
            let drawn = razor.iter().map(|area| (BTreeSet::from([area.track]), area.range));
            let split = |on: On| {
                let at = [on.from, on.to].into_iter().flatten().collect();
                R::SplitItems { on, at }
            };
            Some(by_stretch(drawn).into_iter().map(split).collect())
        }
        Command::DeleteSelectedItems | Command::CutItems => each(|on| R::RemoveItems { on, close: false }),
        Command::RippleDelete => each(|on| R::RemoveItems { on, close: true }),
        Command::DuplicateItems => each(|on| R::DuplicateItems { on, times: 1 }),
        _ => request(command, now).map(|request| vec![request]),
    }
}

/// The request a command is, or none for a command that isn't one of these.
fn request(command: Command, now: &Now<'_>) -> Option<ArrangeRequest> {
    use ArrangeRequest as R;
    let cursor = now.timeline.presence.edit_cursor;
    let on = on(now);
    Some(match command {
        // Nothing selected: what plays under the cursor on the selected tracks.
        Command::SplitAtCursor if on.items.is_empty() => R::SplitItems {
            on: On {
                tracks: now.timeline.presence.tracks.clone(),
                ..On::default()
            },
            at: vec![cursor],
        },
        Command::SplitAtCursor => R::SplitItems { on, at: vec![cursor] },
        Command::CutItems => R::RemoveItems { on, close: false },
        Command::RippleDelete => R::RemoveItems { on, close: true },
        Command::PasteItems => R::PasteItems {
            items: now.held.to_vec(),
            to: cursor,
            track: onto(now),
        },
        Command::DuplicateItems => R::DuplicateItems { on, times: 1 },
        Command::NudgeItems { by, step } => R::NudgeItems {
            on,
            by: far(now, by, step),
        },
        Command::SlipItems { by, step } => R::SlipItems {
            on,
            by: far(now, by, step),
        },
        Command::TrimStartToCursor => R::TrimItems {
            on,
            start: Some(cursor),
            end: None,
        },
        Command::TrimEndToCursor => R::TrimItems {
            on,
            start: None,
            end: Some(cursor),
        },
        Command::CrossfadeItems => R::CrossfadeItems {
            on,
            seconds: CROSSFADE,
            shape: item::FadeShape::EqualPower,
        },
        Command::JoinItems => R::JoinPieces { on, across: 0.002 },
        Command::CloseItemGaps => R::CloseGaps { on, gap: 0.0 },
        Command::ChangeItemGain { db } => R::ChangeGain { on, by_db: f64::from(db) },
        Command::ReverseItems => R::ReverseItems { on },
        Command::SplitAtAttacks => R::SplitAtAttacks { on, sensitivity: 0.5 },
        _ => return None,
    })
}

/// Where a paste goes: the selected track when what's held came from one
/// track (else each to its own).
fn onto(now: &Now<'_>) -> Option<TrackId> {
    let from = now.held.first()?.item.track;
    let one = now.held.iter().all(|piece| piece.item.track == from);
    now.timeline.presence.tracks.first().copied().filter(|_| one)
}

/// A fade from the item's edge to the cursor, on each selected item under it.
fn fade_to_cursor(now: &Now<'_>, start: bool) -> Vec<Asked> {
    let cursor = now.timeline.presence.edit_cursor;
    let Ok(items) = item_editing::reached(now.project, &on(now)) else {
        return Vec::new();
    };
    let mut edited = item_editing::Edited::new(now.project);
    for item in items.iter().filter(|item| cursor > item.position && cursor < item.end()) {
        let (end, seconds, was) = if start {
            (item::FadeEnd::In, cursor - item.position, item.fade_in)
        } else {
            (item::FadeEnd::Out, item.end() - cursor, item.fade_out)
        };
        if edited.fade(item.id, end, Fade { seconds, ..was }).is_err() {
            return Vec::new();
        }
    }
    let outcome = edited.outcome();
    let mut all = Planned::default();
    all.then(outcome.report.made, with_carried(outcome.items, outcome.carried));
    done(all, now)
}

/// The item actions of an edit with the envelopes, markers, hits and comps
/// that go with the items; nothing where no item changes.
fn with_carried(items: Vec<ItemAction>, carried: Vec<ProjectAction>) -> Vec<ProjectAction> {
    if items.is_empty() {
        return Vec::new();
    }
    items.into_iter().map(Into::into).chain(carried).collect()
}

/// What requests come to: the actions, as one step, and what they made.
#[derive(Default)]
struct Planned {
    actions: Vec<ProjectAction>,
    made: Vec<ItemId>,
}

impl Planned {
    /// `actions` after those, which made `made`.
    fn then(&mut self, made: Vec<ItemId>, actions: Vec<ProjectAction>) {
        let gone = |id: &ItemId| {
            let is_gone = |action: &ProjectAction| matches!(action, ProjectAction::Item(ItemAction::RemoveItem { id: gone }) if gone == id);
            actions.iter().any(is_gone)
        };
        self.made.retain(|id| !gone(id));
        self.made.extend(made);
        self.actions.extend(actions);
    }
}

fn done(planned: Planned, now: &Now<'_>) -> Vec<Asked> {
    if planned.actions.is_empty() {
        return Vec::new();
    }
    let made = planned.made;
    let mut asked = vec![Asked::Edit(Edit::Together(planned.actions))];
    // What was made joins the selection it was made from.
    if !made.is_empty() && !now.timeline.presence.items.is_empty() {
        asked.push(Asked::Edit(
            TimelineAction::SelectItems {
                items: made,
                how: Pick::Add,
            }
            .into(),
        ));
    }
    asked
}

/// What one of these commands asks for; none for any other command.
#[must_use]
pub fn resolve(command: Command, now: &Now<'_>) -> Option<Vec<Asked>> {
    match command {
        Command::CopyItems => return Some(Vec::new()),
        Command::FadeInToCursor => return Some(fade_to_cursor(now, true)),
        Command::FadeOutFromCursor => return Some(fade_to_cursor(now, false)),
        Command::NextAttack { back } => {
            let tracks = tracks_heard(now);
            let ask = EngineAsk::NextAttack {
                tracks,
                at: now.timeline.presence.edit_cursor,
                back,
            };
            return Some(vec![Asked::Edit(Edit::Engine(vec![ask]))]);
        }
        _ => {}
    }
    let requests = requests(command, now)?;
    if requests.iter().any(ArrangeRequest::listens) {
        let asks = requests.into_iter().map(EngineAsk::Arrange).collect();
        return Some(vec![Asked::Edit(Edit::Engine(asks))]);
    }
    let Some(planned) = planned(now, &requests) else {
        return Some(Vec::new());
    };
    Some(if matches!(command, Command::PasteItems | Command::DuplicateItems) {
        only_made(planned)
    } else {
        done(planned, now)
    })
}

/// What `requests` come to, each on the song as the ones before leave it, or
/// none where that is nothing. One that is refused refuses them all.
fn planned(now: &Now<'_>, requests: &[ArrangeRequest]) -> Option<Planned> {
    let mut song = Cow::Borrowed(now.project);
    let mut all = Planned::default();
    for request in requests {
        let outcome = match item_editing::plan(&song, request) {
            Ok(outcome) => outcome,
            // Nothing in this area; there may be in the next.
            Err(ArrangeError::NothingThere) => continue,
            Err(ArrangeError::NothingToDo { .. }) if requests.len() > 1 && matches!(request, ArrangeRequest::SplitItems { .. }) => continue,
            Err(why) => {
                tracing::info!(%why, "an edit came to nothing");
                return None;
            }
        };
        let actions = with_carried(outcome.items, outcome.carried);
        if requests.len() > 1 {
            match song.apply_all(&actions) {
                Ok(next) => song = Cow::Owned(next),
                Err(why) => {
                    tracing::info!(%why, "an edit came to nothing");
                    return None;
                }
            }
        }
        all.then(outcome.report.made, actions);
    }
    (!all.actions.is_empty()).then_some(all)
}

/// What was pasted is what's selected, and the cursor is at its end, so the
/// next paste follows it.
fn only_made(planned: Planned) -> Vec<Asked> {
    let ends = planned.actions.iter().filter_map(|action| match action {
        ProjectAction::Item(ItemAction::AddItem { item }) => Some(item.end()),
        _ => None,
    });
    let end = ends.reduce(f64::max);
    let mut asked = vec![Asked::Edit(Edit::Together(planned.actions))];
    if let Some(end) = end {
        asked.push(Asked::Edit(
            TimelineAction::SelectItems {
                items: planned.made,
                how: Pick::Only,
            }
            .into(),
        ));
        asked.push(Asked::Edit(TimelineAction::SetEditCursor { at: end }.into()));
    }
    asked
}

/// The tracks tab to transient listens to: the selected ones, or the
/// selected items'.
fn tracks_heard(now: &Now<'_>) -> Vec<TrackId> {
    let presence = &now.timeline.presence;
    if !presence.tracks.is_empty() {
        return presence.tracks.clone();
    }
    let mut tracks: Vec<TrackId> = presence
        .items
        .iter()
        .filter_map(|id| now.project.items.get(*id))
        .map(|item| item.track)
        .collect();
    tracks.sort_unstable();
    tracks.dedup();
    tracks
}

#[cfg(test)]
mod tests {
    use audio_item::AudioItem;
    use item::{Item, ItemId};
    use project::ProjectAction;
    use timeline::Timeline;
    use track::{Track, TrackAction};

    use super::*;

    const AMP: TrackId = TrackId(1);
    const DI: TrackId = TrackId(2);

    fn song() -> ProjectState {
        let tracks = [(AMP, "Amp"), (DI, "DI")].map(|(id, name)| {
            ProjectAction::Track(TrackAction::AddTrack {
                track: Track::new(id, name),
            })
        });
        let items = [(1, AMP), (2, DI)].map(|(id, track)| {
            ProjectAction::Item(item::ItemAction::AddItem {
                item: Item {
                    offset: 1.0,
                    ..AudioItem::new("a.wav").item(ItemId(id), track, 1.0, 4.0)
                },
            })
        });
        ProjectState::default().apply_all(&tracks).unwrap().apply_all(&items).unwrap()
    }

    fn press(project: &mut ProjectState, timeline: &mut Timeline, held: &[Piece], command: Command) {
        let now = Now {
            project,
            timeline,
            held,
            playing: false,
            looping: false,
            metronome: false,
            playhead: 0.0,
            loop_range: None,
        };
        for asked in resolve(command, &now).expect("one of these") {
            match asked {
                Asked::Edit(Edit::Together(actions)) => *project = project.apply_all(&actions).unwrap(),
                Asked::Edit(Edit::Timeline(action)) => *timeline = timeline.apply(&action).unwrap(),
                other => panic!("{other:?}"),
            }
        }
    }

    fn selecting(items: &[u64], cursor: f64) -> Timeline {
        let select = TimelineAction::SelectItems {
            items: items.iter().copied().map(ItemId).collect(),
            how: Pick::Only,
        };
        Timeline::default()
            .apply(&select)
            .unwrap()
            .apply(&TimelineAction::SetEditCursor { at: cursor })
            .unwrap()
    }

    #[test]
    fn cut_split_and_paste_again_selects_whats_pasted_and_moves_the_cursor_on() {
        let (mut project, mut timeline) = (song(), selecting(&[1, 2], 2.0));
        press(&mut project, &mut timeline, &[], Command::SplitAtCursor);
        assert_eq!(
            (project.items.all().len(), timeline.presence.items.len()),
            (4, 4),
            "both halves of both stay selected"
        );
        timeline = selecting(&[1, 2], 10.0);
        let copied = held(&Now {
            project: &project,
            timeline: &timeline,
            held: &[],
            playing: false,
            looping: false,
            metronome: false,
            playhead: 0.0,
            loop_range: None,
        });
        press(&mut project, &mut timeline, &[], Command::CutItems);
        assert_eq!(project.items.all().len(), 2);
        press(&mut project, &mut timeline, &copied, Command::PasteItems);
        press(&mut project, &mut timeline, &copied, Command::PasteItems);
        let mut amp: Vec<f64> = project.items.on(AMP).map(|item| item.position).collect();
        amp.sort_by(f64::total_cmp);
        assert_eq!(amp, [2.0, 10.0, 11.0]);
        assert_eq!((timeline.presence.items.len(), timeline.presence.edit_cursor), (2, 12.0));
    }

    #[test]
    fn what_is_cut_and_pasted_keeps_its_volume_ride() {
        use automation::{AutomationAction, Envelope, EnvelopeId, Target};
        let ride = Envelope {
            points: vec![curve::Point::new(0.0, 0.0), curve::Point::new(4.0, 1.0)],
            ..Envelope::new(EnvelopeId(1), Target::ItemVolume(ItemId(1)))
        };
        let mut project = song().apply(&AutomationAction::AddEnvelope { envelope: ride }.into()).unwrap();
        let mut timeline = selecting(&[1], 10.0);
        let copied = held(&Now {
            project: &project,
            timeline: &timeline,
            held: &[],
            playing: false,
            looping: false,
            metronome: false,
            playhead: 0.0,
            loop_range: None,
        });
        press(&mut project, &mut timeline, &[], Command::CutItems);
        assert!(project.automation.envelopes().is_empty(), "gone with the item");
        press(&mut project, &mut timeline, &copied, Command::PasteItems);
        let pasted = project.items.on(AMP).next().unwrap();
        let ride = project.automation.on(&Target::ItemVolume(pasted.id).address()).unwrap();
        assert_eq!((pasted.position, curve::value_at(&ride.points, 1.0)), (10.0, Some(0.25)));
    }

    #[test]
    fn nudges_go_by_the_step_and_trims_and_fades_to_the_cursor() {
        let (mut project, mut timeline) = (song(), selecting(&[1], 2.0));
        press(
            &mut project,
            &mut timeline,
            &[],
            Command::NudgeItems {
                by: -2,
                step: Step::Milliseconds,
            },
        );
        assert!((project.items.get(ItemId(1)).unwrap().position - 0.998).abs() < 1e-9);
        press(&mut project, &mut timeline, &[], Command::TrimStartToCursor);
        assert_eq!(project.items.get(ItemId(1)).unwrap().position, 2.0);
        timeline = timeline.apply(&TimelineAction::SetEditCursor { at: 2.5 }).unwrap();
        press(&mut project, &mut timeline, &[], Command::FadeInToCursor);
        assert_eq!(project.items.get(ItemId(1)).unwrap().fade_in.seconds, 0.5);
    }

    #[test]
    fn a_razor_area_is_edited_before_the_selection() {
        let area = timeline::RazorArea {
            track: DI,
            range: timeline::Range { start: 2.0, end: 3.0 },
        };
        let mut timeline = selecting(&[1], 0.0)
            .apply(&TimelineAction::SetRazor {
                areas: vec![area],
                how: Pick::Only,
            })
            .unwrap();
        let mut project = song();
        press(&mut project, &mut timeline, &[], Command::DeleteSelectedItems);
        assert_eq!(
            (project.items.on(AMP).count(), project.items.on(DI).count()),
            (1, 2),
            "a second out of the middle of the DI"
        );
    }
}
