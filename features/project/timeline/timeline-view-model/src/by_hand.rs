//! Editing by hand from the keyboard: what's selected, nudged, trimmed to
//! the cursor, copied, crossfaded, joined, closed up. What an edit comes to
//! is the item-editing contract's; here is what it's done to and with.

use item::{Fade, Item, ItemId};
use item_editing::{ArrangeError, ArrangeRequest, On};
use key_bindings::{Command, Step};
use project::{ProjectAction, ProjectState};
use timeline::{Pick, Range, TimelineAction};
use track::TrackId;

use crate::Edit;
use crate::commands::{Asked, Now};
use crate::drag;
use crate::editing_ui::EngineAsk;

/// A crossfade made by its key, and the fade a cut gets, in seconds.
#[cfg(test)]
const CROSSFADE: f64 = 0.010;
/// One sample, at the rate songs are recorded.
const SAMPLE: f64 = 1.0 / 48_000.0;

/// What's edited: the razor areas, each stretch of time by itself, the
/// latest first (closing one up leaves the ones before it where they are);
/// else the selected items; else what plays on the selected tracks inside
/// the time selection.
fn stretches(now: &Now<'_>) -> Vec<On> {
    on_each(now, |razor| {
        if now.timeline.view.independent {
            razor
        } else {
            apart(now.project, razor)
        }
    })
}

/// The same, with every razor area's own edges.
fn each_area(now: &Now<'_>) -> Vec<On> {
    on_each(now, |razor| razor)
}

fn on_each(now: &Now<'_>, areas: impl FnOnce(Vec<Stretch>) -> Vec<Stretch>) -> Vec<On> {
    let mut razor = drag::razor_stretches(&now.timeline.presence.razor);
    for (range, tracks) in &mut razor {
        crate::folds::expand_razor(now.project, &now.timeline.view.folded, tracks, *range);
    }
    if razor.is_empty() {
        return vec![selected(now.project, now.timeline)];
    }
    let mut razor = areas(razor);
    razor.sort_by(|(a, _), (b, _)| b.start.total_cmp(&a.start));
    razor
        .into_iter()
        .map(|area| On {
            independent: now.timeline.view.independent,
            ..inside(area)
        })
        .collect()
}

/// A stretch of time, and the tracks it's on.
type Stretch = (Range, Vec<TrackId>);

/// `razor` with the areas that overlap on a track made one: an amp and its
/// DI are edited together, so an area on each reaches both, and what's in
/// both areas would be taken twice. A track no other area reaches keeps its
/// own.
fn apart(project: &ProjectState, razor: Vec<Stretch>) -> Vec<Stretch> {
    let mut apart: Vec<(Stretch, Vec<TrackId>)> = Vec::new();
    let each = razor
        .into_iter()
        .flat_map(|(range, tracks)| tracks.into_iter().map(move |track| (range, track)));
    for (mut range, track) in each {
        let mut tracks = vec![track];
        let mut reach = reach(project, range, &tracks);
        let meets = |range: Range, reach: &[TrackId], ((other, _), theirs): &(Stretch, Vec<TrackId>)| {
            other.start < range.end && range.start < other.end && theirs.iter().any(|track| reach.contains(track))
        };
        // One made longer may meet another it didn't before.
        while let Some(met) = apart.iter().position(|other| meets(range, &reach, other)) {
            let ((other, on), theirs) = apart.remove(met);
            range = Range {
                start: range.start.min(other.start),
                end: range.end.max(other.end),
            };
            tracks.extend(on);
            reach.extend(theirs);
        }
        apart.push(((range, tracks), reach));
    }
    // Over the same time they're one again: all of the tracks is the song.
    let mut stretches: Vec<Stretch> = Vec::new();
    for ((range, tracks), _) in apart {
        match stretches.iter_mut().find(|(other, _)| *other == range) {
            Some((_, on)) => on.extend(tracks),
            None => stretches.push((range, tracks)),
        }
    }
    for (_, tracks) in &mut stretches {
        tracks.sort_unstable();
        tracks.dedup();
    }
    stretches
}

/// The tracks an edit of `range` on `tracks` reaches: those, and their groups'.
fn reach(project: &ProjectState, range: Range, tracks: &[TrackId]) -> Vec<TrackId> {
    let items = item_editing::reached(project, &inside((range, tracks.to_vec()))).unwrap_or_default();
    let mut reach: Vec<TrackId> = items.iter().map(|item| item.track).chain(tracks.iter().copied()).collect();
    reach.sort_unstable();
    reach.dedup();
    reach
}

/// The same for an edit of whole items: every item reached, once, however
/// many razor areas it's in.
fn whole(now: &Now<'_>) -> On {
    let mut each = stretches(now);
    if each.len() == 1 {
        return each.pop().unwrap_or_default();
    }
    let mut items: Vec<ItemId> = each
        .iter()
        .filter_map(|on| item_editing::reached(now.project, on).ok())
        .flatten()
        .map(|item| item.id)
        .collect();
    items.sort_unstable();
    items.dedup();
    On {
        independent: now.timeline.view.independent,
        ..On::items(items)
    }
}

/// The same for a window that cleans up whole parts: the razor area made
/// last, and with nothing selected, all that plays on the selected tracks.
#[must_use]
pub fn chosen(project: &ProjectState, timeline: &timeline::Timeline) -> On {
    if let Some(last) = drag::razor_stretches(&timeline.presence.razor).pop() {
        return On {
            independent: timeline.view.independent,
            ..inside(last)
        };
    }
    let on = selected(project, timeline);
    if on == On::default() {
        On {
            tracks: timeline.presence.tracks.clone(),
            ..on
        }
    } else {
        on
    }
}

/// What plays on `tracks` inside `range`.
fn inside((range, tracks): (Range, Vec<TrackId>)) -> On {
    On {
        tracks,
        from: Some(range.start),
        to: Some(range.end),
        ..On::default()
    }
}

fn selected(project: &ProjectState, timeline: &timeline::Timeline) -> On {
    On {
        independent: timeline.view.independent,
        ..selection(project, timeline)
    }
}

fn selection(project: &ProjectState, timeline: &timeline::Timeline) -> On {
    let presence = &timeline.presence;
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
    presence
        .time_selection
        .map(|range| inside((range, presence.tracks.clone())))
        .unwrap_or_default()
}

/// All members of an edited kit, plus the followers of media-edit leads.
fn ripple_tracks(project: &ProjectState, mode: timeline::Ripple, tracks: impl IntoIterator<Item = TrackId>) -> Vec<TrackId> {
    if mode == timeline::Ripple::All {
        return project.tracks.all().iter().map(|t| t.id).collect();
    }
    let mut set = std::collections::BTreeSet::new();
    for track in tracks {
        set.insert(track);
        set.extend(project.groups.followers(track, group::Family::MediaEdit).iter().map(|m| m.track));
    }
    for kit in project.editing.groups() {
        if kit.tracks.iter().any(|t| set.contains(&t.track)) {
            set.extend(kit.tracks.iter().map(|m| m.track));
        }
    }
    set.into_iter().collect()
}

/// Work out every cut against the result of the preceding cut. If any
/// part is refused, keep the whole song as it was.
pub(crate) fn ripple(project: &ProjectState, timeline: &timeline::Timeline, requests: &[ArrangeRequest]) -> Option<Edit> {
    use ArrangeRequest as R;
    let mut after = project.clone();
    let mut actions = Vec::new();
    for request in requests {
        let on = match request {
            R::RemoveItems { on, .. } | R::TrimItems { on, .. } | R::NudgeItems { on, .. } => on,
            _ => return None,
        };
        let items = match item_editing::reached(&after, on) {
            Err(ArrangeError::NothingThere) if on.from.is_some() && on.to.is_some() => Vec::new(),
            result => result.ok()?,
        };
        let tracks = if timeline.view.independent && timeline.view.ripple == timeline::Ripple::Track {
            on.tracks
                .iter()
                .copied()
                .chain(items.iter().map(|i| i.track))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect()
        } else {
            ripple_tracks(
                &after,
                timeline.view.ripple,
                on.tracks.iter().copied().chain(items.iter().map(|i| i.track)),
            )
        };
        if tracks.is_empty() {
            return None;
        }
        let close = |start, end| R::RemoveItems {
            on: On {
                independent: timeline.view.independent,
                tracks: tracks.clone(),
                from: Some(start),
                to: Some(end),
                ..On::default()
            },
            close: true,
        };
        let mut edits = Vec::new();
        match request {
            R::NudgeItems { by, .. } => {
                let step = item_editing::ripple_move(&after, on, *by, &tracks, timeline.view.ripple == timeline::Ripple::All).ok()?;
                return one_step(Planned::of(step).actions);
            }
            R::RemoveItems { .. } => {
                if let (Some(a), Some(b)) = (on.from, on.to) {
                    edits.push(close(a, b))
                } else if timeline.view.ripple == timeline::Ripple::Track {
                    edits.push(R::RemoveItems {
                        on: on.clone(),
                        close: true,
                    });
                } else {
                    let mut spans: Vec<(f64, f64)> = Vec::new();
                    for item in items {
                        if let Some(last) = spans.last_mut().filter(|s| s.1 >= item.position) {
                            last.1 = last.1.max(item.end())
                        } else {
                            spans.push((item.position, item.end()))
                        }
                    }
                    edits.extend(spans.into_iter().rev().map(|(a, b)| close(a, b)));
                }
            }
            R::TrimItems { start, end, .. } => {
                let item = on
                    .items
                    .first()
                    .and_then(|id| items.iter().find(|i| i.id == *id))
                    .or_else(|| items.first())?;
                let (left, right) = (item.position, item.end());
                let (a, b) = match (*start, *end) {
                    (Some(at), None) if at < right => (left, at),
                    (None, Some(at)) if at > left => (at, right),
                    _ => return None,
                };
                if a < b {
                    edits.push(close(a, b))
                } else if a > b {
                    let at = if start.is_some() { left } else { right };
                    edits.push(R::InsertTime {
                        at,
                        seconds: a - b,
                        tracks: tracks.clone(),
                    });
                    edits.push(R::TrimItems {
                        on: on.clone(),
                        start: start.map(|_| left),
                        end: *end,
                    });
                }
            }
            _ => return None,
        }
        for edit in edits {
            let step = scoped(&after, &edit, timeline.view.ripple)?;
            after = after.apply_all(&step.actions).ok()?;
            actions.extend(step.actions);
        }
    }
    one_step(actions)
}

/// What copying now holds: the pieces, cut to the razor or the time selection.
#[must_use]
pub fn held(now: &Now<'_>) -> Vec<Item> {
    stretches(now)
        .iter()
        .filter_map(|on| item_editing::pieces(now.project, on).ok())
        .flatten()
        .collect()
}

fn selected_area(now: &Now<'_>) -> Option<On> {
    let range = now.timeline.presence.time_selection?;
    let mut on = selected(now.project, now.timeline);
    if on.items.is_empty() && on.tracks.is_empty() {
        return None;
    }
    on.from = Some(range.start);
    on.to = Some(range.end);
    Some(on)
}

/// The clipboard and removal must cover exactly the same interval.
pub fn held_area(now: &Now<'_>) -> Vec<Item> {
    selected_area(now)
        .and_then(|on| item_editing::pieces(now.project, &on).ok())
        .unwrap_or_default()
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

/// The requests a command is, one step together, or none for a command that
/// isn't one of these.
fn requests(command: Command, now: &Now<'_>) -> Option<Vec<ArrangeRequest>> {
    use ArrangeRequest as R;
    let each = |request: fn(On) -> R| Some(stretches(now).into_iter().map(request).collect());
    match command {
        Command::NormalizePeaks | Command::NormalizeTogether => Some(vec![R::NormalizeItems {
            on: whole(now),
            db: 0.0,
            by: Default::default(),
            together: command == Command::NormalizeTogether,
        }]),
        Command::CutArea => Some(vec![R::RemoveItems {
            on: selected_area(now)?,
            close: false,
        }]),
        Command::SplitSelection if !now.timeline.presence.razor.is_empty() => Some(split(now)),
        Command::SplitSelection => {
            let range = now.timeline.presence.time_selection?;
            let mut on = whole(now);
            if on.items.is_empty() && on.tracks.is_empty() {
                on.tracks = now.project.tracks.all().iter().map(|t| t.id).collect();
            }
            Some(vec![R::SplitItems {
                on,
                at: vec![range.start, range.end],
            }])
        }
        Command::SplitAtCursor => Some(split(now)),
        Command::CutItems | Command::DeleteSelectedItems => each(|on| R::RemoveItems { on, close: false }),
        Command::RippleDelete => each(|on| R::RemoveItems { on, close: true }),
        Command::DuplicateItems => each(|on| R::DuplicateItems { on, times: 1 }),
        Command::SplitAtAttacks => each(|on| R::SplitAtAttacks { on, sensitivity: 0.5 }),
        _ => request(command, now).map(|request| vec![request]),
    }
}

/// The request a command on whole items is.
fn request(command: Command, now: &Now<'_>) -> Option<ArrangeRequest> {
    use ArrangeRequest as R;
    let cursor = now.timeline.presence.edit_cursor;
    let on = || whole(now);
    Some(match command {
        Command::NudgeItems { by, step } => R::NudgeItems {
            on: on(),
            by: far(now, by, step),
        },
        Command::SlipItems { by, step } => R::SlipItems {
            on: on(),
            by: far(now, by, step),
        },
        Command::TrimStartToCursor => R::TrimItems {
            on: on(),
            start: Some(cursor),
            end: None,
        },
        Command::TrimEndToCursor => R::TrimItems {
            on: on(),
            start: None,
            end: Some(cursor),
        },
        Command::CrossfadeItems => R::CrossfadeItems {
            on: folded_cut(now).unwrap_or_else(on),
            seconds: f64::from(now.timeline.view.fades.crossfade_ms) / 1000.,
            shape: now.timeline.view.fades.shape.unwrap_or(item::FadeShape::EqualPower),
        },
        Command::JoinItems => R::JoinPieces { on: on(), across: 0.002 },
        Command::CloseItemGaps => R::CloseGaps { on: on(), gap: 0.0 },
        Command::ChangeItemGain { db } => R::ChangeGain {
            on: on(),
            by_db: f64::from(db),
        },
        Command::ReverseItems => R::ReverseItems { on: on() },
        Command::AddStretchMarker => R::PinSound {
            on: on(),
            at: vec![cursor],
        },
        Command::RemoveStretchMarker => R::UnpinSound {
            on: on(),
            at: Some(cursor),
        },
        Command::ClearStretchMarkers => R::UnpinSound { on: on(), at: None },
        _ => return None,
    })
}

/// A closed folder selects whole spans. At a common cut crossfade the
/// facing edges only, even if one of the two spans was toggled off.
/// Do not shorten unrelated overlaps elsewhere in either span.
fn folded_cut(now: &Now<'_>) -> Option<On> {
    let presence = &now.timeline.presence;
    let folded = &now.timeline.view.folded;
    if folded.is_empty() || !presence.razor.is_empty() || presence.items.is_empty() {
        return None;
    }
    let at = presence.edit_cursor;
    let spans = crate::folds::spans(now.project, folded);
    let selected = |span: &crate::folds::Span| span.items.iter().all(|id| presence.items.contains(id));
    let mut edges = Vec::new();
    for pair in spans.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if a.folder != b.folder || (a.end - at).abs() > 1e-9 || (b.start - at).abs() > 1e-9 || !(selected(a) || selected(b)) {
            continue;
        }
        for left in a
            .items
            .iter()
            .filter_map(|id| now.project.items.get(*id))
            .filter(|i| (i.end() - at).abs() < 1e-9)
        {
            if let Some(right) = b
                .items
                .iter()
                .filter_map(|id| now.project.items.get(*id))
                .find(|i| i.track == left.track && i.lane == left.lane && (i.position - at).abs() < 1e-9)
            {
                edges.extend([left.id, right.id]);
            }
        }
    }
    (!edges.is_empty()).then(|| On::items(edges))
}

/// Splits at the razor areas' edges, else at the edit cursor: the selected
/// items, or with none, what plays under it on the selected tracks.
fn split(now: &Now<'_>) -> Vec<ArrangeRequest> {
    let presence = &now.timeline.presence;
    if !presence.razor.is_empty() {
        let at_its_edges = |on: On| ArrangeRequest::SplitItems {
            at: [on.from, on.to].into_iter().flatten().collect(),
            on,
        };
        return each_area(now).into_iter().map(at_its_edges).collect();
    }
    let mut on = selected(now.project, now.timeline);
    if on.items.is_empty() {
        on = On {
            tracks: presence.tracks.clone(),
            independent: now.timeline.view.independent,
            ..On::default()
        };
    }
    vec![ArrangeRequest::SplitItems {
        on,
        at: vec![presence.edit_cursor],
    }]
}

/// What was copied or cut, at the cursor.
fn paste(now: &Now<'_>) -> Vec<Asked> {
    let from = now.held_from.unwrap_or(item_editing::CopiedFrom {
        project: now.project,
        elsewhere: false,
    });
    let to = now.timeline.presence.edit_cursor;
    if now.timeline.view.ripple != timeline::Ripple::Off && !now.held.is_empty() {
        let tracks = ripple_tracks(
            now.project,
            now.timeline.view.ripple,
            now.held.iter().map(|i| onto(now).unwrap_or(i.track)),
        );
        let end = now.held.iter().map(Item::end).fold(0.0, f64::max);
        let start = now.held.iter().map(|i| i.position).fold(f64::INFINITY, f64::min);
        let Some(room) = scoped(
            now.project,
            &ArrangeRequest::InsertTime {
                at: to,
                seconds: end - start,
                tracks,
            },
            now.timeline.view.ripple,
        ) else {
            return Vec::new();
        };
        let Ok(opened) = now.project.apply_all(&room.actions) else {
            return Vec::new();
        };
        let Ok(paste) = item_editing::paste(&opened, from, now.held, to, onto(now)) else {
            return Vec::new();
        };
        let mut edits = Planned::of(paste).pasted();
        if let Some(Asked::Edit(first)) = edits.first_mut() {
            let mut actions = room.actions;
            match first {
                Edit::Project(a) => actions.push(a.clone()),
                Edit::Together(a) => actions.append(a),
                _ => return Vec::new(),
            }
            *first = Edit::Together(actions);
        }
        return edits;
    }
    match item_editing::paste(now.project, from, now.held, to, onto(now)) {
        Ok(outcome) => Planned::of(outcome).pasted(),
        Err(why) => {
            tracing::info!(%why, "a paste came to nothing");
            Vec::new()
        }
    }
}

/// Where a paste goes: the selected track when what's held came from one
/// track (else each to its own).
fn onto(now: &Now<'_>) -> Option<TrackId> {
    let from = now.held.first()?.track;
    let one = now.held.iter().all(|item| item.track == from);
    now.timeline.presence.tracks.first().copied().filter(|_| one)
}

/// A fade from the item's edge to the cursor, on each selected item under it.
fn fade_to_cursor(now: &Now<'_>, start: bool) -> Vec<Asked> {
    let cursor = now.timeline.presence.edit_cursor;
    let Ok(items) = item_editing::reached(now.project, &whole(now)) else {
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
    Planned::of(edited.outcome()).asked(now)
}

/// What a command comes to: its actions, one step, and the items it makes.
#[derive(Default)]
struct Planned {
    actions: Vec<ProjectAction>,
    made: Vec<ItemId>,
}

impl Planned {
    /// `outcome`, with the automation and markers that go along.
    fn of(outcome: item_editing::Outcome) -> Planned {
        Planned {
            actions: outcome.items.into_iter().map(ProjectAction::from).chain(outcome.carried).collect(),
            made: outcome.report.made,
        }
    }

    /// `requests` in turn, each on what the ones before it leave. One that
    /// comes to nothing is left out.
    fn from(project: &ProjectState, requests: &[ArrangeRequest]) -> Planned {
        if let [request] = requests {
            return worked_out(project, request).unwrap_or_default();
        }
        let mut after = project.clone();
        let mut all = Planned::default();
        for step in requests {
            let Some(step) = worked_out(&after, step) else { continue };
            match after.apply_all(&step.actions) {
                Ok(next) => after = next,
                Err(why) => {
                    tracing::info!(?why, "an edit came to nothing");
                    continue;
                }
            }
            all.actions.extend(step.actions);
            all.made.extend(step.made);
        }
        all.made.retain(|id| after.items.get(*id).is_some());
        all
    }

    fn asked(self, now: &Now<'_>) -> Vec<Asked> {
        // What was made joins the selection it was made from.
        let joins = !self.made.is_empty() && !now.timeline.presence.items.is_empty();
        let select = joins.then_some(TimelineAction::SelectItems {
            items: self.made,
            how: Pick::Add,
        });
        one_step(self.actions)
            .into_iter()
            .chain(select.map(Edit::from))
            .map(Asked::Edit)
            .collect()
    }

    /// The same for a paste: what was pasted is what's selected, and the
    /// cursor is at its end, so the next paste follows it.
    fn pasted(self) -> Vec<Asked> {
        let added = self.actions.iter().filter_map(|action| match action {
            ProjectAction::Item(item::ItemAction::AddItem { item }) => Some(item.end()),
            _ => None,
        });
        let after = added.reduce(f64::max).map(|end| {
            [
                TimelineAction::SelectItems {
                    items: self.made,
                    how: Pick::Only,
                },
                TimelineAction::SetEditCursor { at: end },
            ]
        });
        one_step(self.actions)
            .into_iter()
            .chain(after.into_iter().flatten().map(Edit::from))
            .map(Asked::Edit)
            .collect()
    }
}

/// `actions` as the one edit they are.
fn one_step(mut actions: Vec<ProjectAction>) -> Option<Edit> {
    match actions.len() {
        0 | 1 => actions.pop().map(Edit::Project),
        _ => Some(Edit::Together(actions)),
    }
}

fn worked_out(project: &ProjectState, request: &ArrangeRequest) -> Option<Planned> {
    scoped(project, request, timeline::Ripple::Off)
}

fn scoped(project: &ProjectState, request: &ArrangeRequest, mode: timeline::Ripple) -> Option<Planned> {
    match item_editing::plan_scoped(project, request, mode != timeline::Ripple::Track) {
        Ok(outcome) => Some(Planned::of(outcome)),
        Err(ArrangeError::NothingThere) => None,
        Err(why) => {
            tracing::info!(%why, "an edit came to nothing");
            None
        }
    }
}

/// Whether there's a stretch or an item to edit: with neither, Delete is
/// for the selected tracks.
fn picked(timeline: &timeline::Timeline) -> bool {
    let presence = &timeline.presence;
    !presence.razor.is_empty() || !presence.items.is_empty() || presence.time_selection.is_some()
}

/// What one of these commands asks for; none for any other command.
#[must_use]
pub fn resolve(command: Command, now: &Now<'_>) -> Option<Vec<Asked>> {
    match command {
        Command::CopyItems | Command::SmartCopy => return Some(Vec::new()),
        // With only tracks selected, the duplicate keys act on those tracks.
        Command::DuplicateItems | Command::SmartDuplicate if !picked(now.timeline) => {
            let changes = crate::track_edits::plan(now.project, &now.timeline.presence.tracks, Command::DuplicateTracks);
            return Some(one_step(changes).into_iter().map(Asked::Edit).collect());
        }
        Command::SmartCut | Command::SmartDuplicate => {
            let p = &now.timeline.presence;
            if p.time_selection.is_none() || !p.razor.is_empty() {
                return resolve(
                    if command == Command::SmartCut {
                        Command::CutItems
                    } else {
                        Command::DuplicateItems
                    },
                    now,
                );
            }
            if command == Command::SmartCut {
                return resolve(Command::CutArea, now);
            }
            let Some(on) = selected_area(now) else { return Some(Vec::new()) };
            return Some(Planned::from(now.project, &[ArrangeRequest::DuplicateItems { on, times: 1 }]).pasted());
        }
        Command::PasteInsert => {
            let mut timeline = now.timeline.clone();
            if timeline.view.ripple == timeline::Ripple::Off {
                timeline.view.ripple = timeline::Ripple::Track;
            }
            return Some(paste(&Now {
                timeline: &timeline,
                ..*now
            }));
        }
        Command::SplitRight => {
            let mut requests = split(now);
            if now.timeline.presence.razor.is_empty() {
                for r in &mut requests {
                    if let ArrangeRequest::SplitItems { on, at } = r {
                        if now.playing {
                            *at = vec![now.playhead];
                        }
                        if on.items.is_empty() && on.tracks.is_empty() {
                            on.tracks = now.project.tracks.all().iter().map(|t| t.id).collect();
                        }
                    }
                }
            }
            let mut step = Planned::from(now.project, &requests);
            if matches!(
                command,
                Command::SplitRight | Command::SplitAtCursor | Command::SplitAtAttacks | Command::SplitSelection
            ) {
                split_fades(now, &mut step.actions);
            }
            let mut asked = Vec::new();
            if let Some(edit) = one_step(step.actions) {
                asked.push(Asked::Edit(edit));
                asked.push(Asked::Edit(
                    TimelineAction::SelectItems {
                        items: step.made,
                        how: Pick::Only,
                    }
                    .into(),
                ));
            }
            return Some(asked);
        }
        Command::GlueItems => {
            return Some(vec![Asked::Edit(Edit::Engine(vec![EngineAsk::Arrange(
                ArrangeRequest::GlueItems { on: whole(now) },
            )]))]);
        }
        Command::PrintEffects => {
            return Some(vec![Asked::Edit(Edit::Engine(vec![EngineAsk::Arrange(
                ArrangeRequest::PrintEffects { on: whole(now) },
            )]))]);
        }
        Command::InsertTime => {
            let p = &now.timeline.presence;
            let Some(range) = p.time_selection else { return Some(Vec::new()) };
            let tracks = if now.timeline.view.ripple == timeline::Ripple::Track {
                let ids = p.items.iter().filter_map(|id| now.project.items.get(*id)).map(|i| i.track);
                let tracks = ripple_tracks(now.project, timeline::Ripple::Track, p.tracks.iter().copied().chain(ids));
                if tracks.is_empty() {
                    return Some(Vec::new());
                }
                tracks
            } else {
                Vec::new()
            };
            let request = ArrangeRequest::InsertTime {
                at: range.start,
                seconds: range.end - range.start,
                tracks,
            };
            return Some(
                scoped(now.project, &request, now.timeline.view.ripple)
                    .unwrap_or_default()
                    .asked(now),
            );
        }
        Command::FadeInToCursor => return Some(fade_to_cursor(now, true)),
        Command::FadeOutFromCursor => return Some(fade_to_cursor(now, false)),
        Command::DeleteSelectedItems if !picked(now.timeline) => return None,
        Command::PasteItems => return Some(paste(now)),
        Command::NextZero | Command::PreviousZero => {
            return Some(vec![Asked::Edit(Edit::Engine(vec![EngineAsk::ZeroCrossing {
                tracks: tracks_heard(now),
                at: now.timeline.presence.edit_cursor,
                back: command == Command::PreviousZero,
            }]))]);
        }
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
    if now.timeline.view.ripple != timeline::Ripple::Off
        && matches!(
            command,
            Command::DeleteSelectedItems
                | Command::CutArea
                | Command::CutItems
                | Command::RippleDelete
                | Command::NudgeItems { .. }
                | Command::TrimStartToCursor
                | Command::TrimEndToCursor
        )
    {
        return Some(ripple(now.project, now.timeline, &requests).into_iter().map(Asked::Edit).collect());
    }
    if requests.iter().any(ArrangeRequest::listens) {
        let asks = requests.into_iter().map(EngineAsk::Arrange).collect();
        return Some(vec![Asked::Edit(Edit::Engine(asks))]);
    }
    let mut step = Planned::from(now.project, &requests);
    if matches!(
        command,
        Command::SplitRight | Command::SplitAtCursor | Command::SplitAtAttacks | Command::SplitSelection
    ) {
        split_fades(now, &mut step.actions);
    }
    Some(if command == Command::DuplicateItems {
        step.pasted()
    } else {
        step.asked(now)
    })
}

fn split_fades(now: &Now<'_>, actions: &mut Vec<ProjectAction>) {
    use item::{FadeEnd, ItemAction};
    let prefs = now.timeline.view.fades;
    if prefs.split_ms == 0 {
        return;
    }
    let mut edges = std::collections::BTreeMap::new();
    for action in actions.iter() {
        if let ProjectAction::Item(ItemAction::SplitItem { id, new_id, .. }) = action {
            // A second cut may split a piece which already owns a cut at its far end.
            let pair = edges.entry(*id).or_insert((false, false));
            let out = pair.1;
            pair.1 = true;
            edges.insert(*new_id, (true, out));
        }
    }
    if edges.is_empty() {
        return;
    }
    let Ok(after) = now.project.apply_all(actions) else { return };
    for (id, (start, end)) in edges {
        let Some(piece) = after.items.get(id) else { continue };
        let allowed = piece.length - if start { 0. } else { piece.fade_in.seconds } - if end { 0. } else { piece.fade_out.seconds };
        let duration = (f64::from(prefs.split_ms) / 1000.).min(allowed.max(0.) / if start && end { 2. } else { 1. });
        actions.push(
            ItemAction::SetFades {
                id,
                fade_in: if start { duration } else { piece.fade_in.seconds },
                fade_out: if end { duration } else { piece.fade_out.seconds },
            }
            .into(),
        );
        for (cut, end) in [(start, FadeEnd::In), (end, FadeEnd::Out)] {
            if cut {
                actions.push(
                    ItemAction::SetFadeShape {
                        id,
                        end,
                        shape: prefs.shape.unwrap_or(item::FadeShape::EqualPower),
                        curve: 0.,
                    }
                    .into(),
                )
            }
        }
    }
}

/// The tracks tab to transient listens to: the selected ones, or the
/// selected items'.
pub(crate) fn tracks_heard(now: &Now<'_>) -> Vec<TrackId> {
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
    use timeline::Timeline;
    use track::{Track, TrackAction};

    use super::*;

    const AMP: TrackId = TrackId(1);
    const DI: TrackId = TrackId(2);
    const KEYS: TrackId = TrackId(3);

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

    fn press(project: &mut ProjectState, timeline: &mut Timeline, held: &[Item], command: Command) {
        let now = Now {
            project,
            timeline,
            held,
            held_from: None,
            playing: false,
            looping: false,
            metronome: false,
            playhead: 0.0,
            loop_range: None,
        };
        for asked in resolve(command, &now).expect("one of these") {
            match asked {
                Asked::Edit(Edit::Together(actions)) => *project = project.apply_all(&actions).unwrap(),
                Asked::Edit(Edit::Project(action)) => *project = project.apply(&action).unwrap(),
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
    fn a_razor_on_just_the_shut_folder_reaches_nested_recordings() {
        let mut song = ProjectState::from_parts(
            [
                Track::new(KEYS, "Folder"),
                Track {
                    parent: Some(KEYS),
                    ..Track::new(AMP, "Subgroup")
                },
                Track {
                    parent: Some(AMP),
                    ..Track::new(DI, "Direct")
                },
            ],
            [AudioItem::new("bass.wav").item(ItemId(1), DI, 0., 6.)],
        );
        let mut timeline = razored(&[razor(KEYS, 2., 4.)]);
        timeline.view.folded = vec![KEYS];
        press(&mut song, &mut timeline, &[], Command::DeleteSelectedItems);
        let kept: Vec<_> = song.items.on(DI).map(|i| (i.position, i.end())).collect();
        assert_eq!(kept, [(0., 2.), (4., 6.)]);
    }

    #[test]
    fn folded_bass_crossfades_the_cut_on_both_tracks_and_leaves_a_later_overlap_alone() {
        let child = |id| Track {
            parent: Some(KEYS),
            ..Track::new(id, "Bass")
        };
        let audio = |id, t, at, length| Item {
            offset: 1.,
            ..AudioItem::new("bass.wav").item(ItemId(id), t, at, length)
        };
        let song = ProjectState::from_parts(
            [Track::new(KEYS, "Folder"), child(AMP), child(DI)],
            [audio(1, AMP, 0., 5.), audio(2, DI, 0., 5.), audio(3, AMP, 4.9, 2.)],
        );
        let mut timeline = selecting(&[1, 2, 3], 2.);
        timeline.view.folded = vec![KEYS];
        let mut project = song.clone();
        press(&mut project, &mut timeline, &[], Command::SplitAtCursor);
        let spans = crate::folds::spans(&project, &[KEYS]);
        assert_eq!(spans.len(), 2);
        for ids in [timeline.presence.items.clone(), spans[0].items.clone(), spans[1].items.clone()] {
            timeline.presence.items = ids;
            let mut copy = project.clone();
            press(&mut copy, &mut timeline, &[], Command::CrossfadeItems);
            assert_eq!(copy.items.get(ItemId(3)), song.items.get(ItemId(3)));
            for id in [1, 2] {
                let left = copy.items.get(ItemId(id)).unwrap();
                assert!((left.fade_out.seconds - CROSSFADE).abs() < 1e-9);
                let right = copy.items.on(left.track).find(|i| (i.position - 1.995).abs() < 1e-9).unwrap();
                assert_eq!(right.fade_in, left.fade_out);
            }
        }
    }

    #[test]
    fn ripple_moves_later_items_and_opens_room_on_paste_only_in_scope() {
        for mode in [timeline::Ripple::Track, timeline::Ripple::All] {
            let mut project = song();
            let mut timeline = selecting(&[1], 2.0);
            timeline.view.ripple = mode;
            let copied = project.items.get(ItemId(1)).unwrap().clone();
            press(
                &mut project,
                &mut timeline,
                &[],
                Command::NudgeItems {
                    by: 1000,
                    step: Step::Milliseconds,
                },
            );
            let other = if mode == timeline::Ripple::Track { 1.0 } else { 2.0 };
            assert_eq!(spans(&project, AMP), [(2.0, 6.0)]);
            assert_eq!(spans(&project, DI), [(other, other + 4.0)]);
            timeline.presence.edit_cursor = 0.0;
            press(&mut project, &mut timeline, &[copied], Command::PasteItems);
            assert_eq!(spans(&project, AMP), [(0.0, 4.0), (6.0, 10.0)]);
            press(&mut project, &mut timeline, &[], Command::CutItems);
            assert_eq!(spans(&project, AMP), [(2.0, 6.0)]);
            assert_eq!(spans(&project, DI), [(other, other + 4.0)]);
        }
    }

    #[test]
    fn smart_cut_copies_only_the_removed_interval_and_leaves_the_other_track_alone() {
        let (mut project, mut timeline) = (song(), selecting(&[1], 2.0));
        timeline.presence.time_selection = Some(Range { start: 2.0, end: 3.0 });
        let copied = held_area(&Now {
            project: &project,
            timeline: &timeline,
            held: &[],
            held_from: None,
            playing: false,
            looping: false,
            metronome: false,
            playhead: 0.0,
            loop_range: None,
        });
        assert_eq!(copied.len(), 1);
        assert_eq!((copied[0].position, copied[0].length), (2.0, 1.0));
        press(&mut project, &mut timeline, &[], Command::SmartCut);
        assert_eq!(project.items.all().len(), 3);
        assert_eq!(project.items.get(ItemId(2)).unwrap().length, 4.0);
    }

    #[test]
    fn split_defaults_fade_each_new_edge_in_one_edit() {
        let (mut project, mut timeline) = (song(), selecting(&[1], 2.));
        timeline.view.fades.split_ms = 5;
        timeline.view.fades.shape = Some(item::FadeShape::SlowStartEnd);
        press(&mut project, &mut timeline, &[], Command::SplitAtCursor);
        let left = project.items.get(ItemId(1)).unwrap();
        assert_eq!(left.fade_out.seconds, 0.005);
        assert_eq!(left.fade_out.shape, item::FadeShape::SlowStartEnd);
        assert!(
            project
                .items
                .all()
                .iter()
                .any(|piece| piece.position == 2. && piece.fade_in.seconds == 0.005)
        );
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
            held_from: None,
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
    fn grid_nudges_move_exactly_one_frame_or_sample_in_either_direction() {
        for (grid, step) in [
            (timeline::Grid::Frames { fps: 25 }, 0.04),
            (timeline::Grid::Samples { hz: 48000 }, 1.0 / 48000.0),
        ] {
            let (mut project, mut timeline) = (song(), selecting(&[1], 2.0));
            timeline.view.grid = grid;
            for (by, expected) in [(1, 1.0 + step), (-1, 1.0)] {
                press(&mut project, &mut timeline, &[], Command::NudgeItems { by, step: Step::Grid });
                assert!((project.items.get(ItemId(1)).unwrap().position - expected).abs() < 1e-12);
            }
        }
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

    fn razor(track: TrackId, start: f64, end: f64) -> timeline::RazorArea {
        timeline::RazorArea {
            track,
            range: Range { start, end },
        }
    }

    fn razored(areas: &[timeline::RazorArea]) -> Timeline {
        Timeline::default()
            .apply(&TimelineAction::SetRazor {
                areas: areas.to_vec(),
                how: Pick::Only,
            })
            .unwrap()
    }

    fn spans(project: &ProjectState, track: TrackId) -> Vec<(f64, f64)> {
        let mut spans: Vec<(f64, f64)> = project.items.on(track).map(|item| (item.position, item.end())).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        spans
    }

    #[test]
    fn razor_areas_apart_are_each_deleted_and_whats_between_them_stays() {
        let areas = [razor(AMP, 1.5, 2.0), razor(AMP, 3.0, 4.0), razor(DI, 4.0, 4.5)];
        let mut project = song();
        press(&mut project, &mut razored(&areas), &[], Command::DeleteSelectedItems);
        assert_eq!(spans(&project, AMP), [(1.0, 1.5), (2.0, 3.0), (4.0, 5.0)]);
        assert_eq!(spans(&project, DI), [(1.0, 4.0), (4.5, 5.0)]);
        let mut closed = song();
        press(&mut closed, &mut razored(&areas), &[], Command::RippleDelete);
        assert_eq!(spans(&closed, AMP), [(1.0, 1.5), (1.5, 2.5), (2.5, 3.5)], "each closed up");
        assert_eq!(spans(&closed, DI), [(1.0, 4.0), (4.0, 4.5)]);
    }

    #[test]
    fn an_item_in_two_razor_areas_is_nudged_once() {
        let mut project = song();
        let nudge = Command::NudgeItems {
            by: 100,
            step: Step::Milliseconds,
        };
        press(
            &mut project,
            &mut razored(&[razor(AMP, 1.5, 2.0), razor(AMP, 3.0, 4.0)]),
            &[],
            nudge,
        );
        assert!((spans(&project, AMP)[0].0 - 1.1).abs() < 1e-9, "{:?}", spans(&project, AMP));
        assert_eq!(spans(&project, DI), [(1.0, 5.0)]);
    }

    #[test]
    fn delete_takes_whats_in_the_time_selection_never_the_track() {
        let mut timeline = Timeline::default()
            .apply(&TimelineAction::SelectTracks {
                tracks: vec![AMP],
                how: Pick::Only,
            })
            .unwrap()
            .apply(&TimelineAction::SetTimeSelection {
                range: Some(Range { start: 2.0, end: 3.0 }),
            })
            .unwrap();
        let mut project = song();
        press(&mut project, &mut timeline, &[], Command::DeleteSelectedItems);
        assert_eq!(project.tracks.all().len(), 2);
        assert_eq!(spans(&project, AMP), [(1.0, 2.0), (3.0, 5.0)], "nothing closed up");
        assert_eq!(spans(&project, DI), [(1.0, 5.0)]);
    }

    #[test]
    fn delete_takes_the_rest_of_the_group_and_items_of_any_kind() {
        let project = song();
        let other = |id, kind: &str| {
            ProjectAction::Item(item::ItemAction::AddItem {
                item: Item::new(ItemId(id), DI, kind, 10.0, 2.0),
            })
        };
        let group = |id| {
            ProjectAction::Item(item::ItemAction::SetItemGroup {
                id: ItemId(id),
                group: Some(1),
            })
        };
        let mut project = project
            .apply_all(&[group(1), group(2), other(3, "midi"), other(4, "lighting")])
            .unwrap();
        press(&mut project, &mut selecting(&[1, 3, 4], 0.0), &[], Command::DeleteSelectedItems);
        assert!(project.items.all().is_empty(), "{:?}", project.items.all());
    }

    #[test]
    fn ripple_track_never_changes_song_marks_even_with_every_track_selected() {
        for (mode, at) in [(timeline::Ripple::Track, 8.0), (timeline::Ripple::All, 4.0)] {
            let marker = marker::Marker::new(marker::MarkId(1), 8.0, "Chorus");
            let mut project = song().apply(&marker::MarkerAction::AddMarker { marker }.into()).unwrap();
            let mut both = selecting(&[1, 2], 0.0);
            both.view.ripple = mode;
            press(&mut project, &mut both, &[], Command::DeleteSelectedItems);
            assert_eq!(project.marks.markers()[0].at, at);
        }
    }

    #[test]
    fn closing_up_takes_the_markers_along() {
        let marker = marker::Marker::new(marker::MarkId(1), 8.0, "Chorus");
        let mut project = song().apply(&marker::MarkerAction::AddMarker { marker }.into()).unwrap();
        press(&mut project, &mut selecting(&[1, 2], 0.0), &[], Command::RippleDelete);
        assert_eq!(project.marks.markers()[0].at, 4.0);
    }

    #[test]
    fn areas_that_overlap_on_grouped_tracks_are_one_stretch() {
        let group = |id| {
            ProjectAction::Item(item::ItemAction::SetItemGroup {
                id: ItemId(id),
                group: Some(1),
            })
        };
        let song = song().apply_all(&[group(1), group(2)]).unwrap();
        let areas = [razor(AMP, 2.0, 3.0), razor(DI, 2.5, 3.5)];
        let mut closed = song.clone();
        press(&mut closed, &mut razored(&areas), &[], Command::RippleDelete);
        for track in [AMP, DI] {
            assert_eq!(spans(&closed, track), [(1.0, 2.0), (2.0, 3.5)], "a second and a half gone, once");
        }
        // A track of no group, in the first area only, keeps to that area.
        let other = Item {
            offset: 1.0,
            ..AudioItem::new("a.wav").item(ItemId(3), KEYS, 1.0, 4.0)
        };
        let with_keys: [ProjectAction; 2] = [
            TrackAction::AddTrack {
                track: Track::new(KEYS, "Keys"),
            }
            .into(),
            item::ItemAction::AddItem { item: other }.into(),
        ];
        let mut deleted = song.apply_all(&with_keys).unwrap();
        let three = [areas[0], razor(KEYS, 2.0, 3.0), areas[1]];
        press(&mut deleted, &mut razored(&three), &[], Command::DeleteSelectedItems);
        assert_eq!(spans(&deleted, AMP), [(1.0, 2.0), (3.5, 5.0)]);
        assert_eq!(spans(&deleted, KEYS), [(1.0, 2.0), (3.0, 5.0)]);
        let timeline = razored(&areas);
        let copied = held(&Now {
            project: &song,
            timeline: &timeline,
            held: &[],
            held_from: None,
            playing: false,
            looping: false,
            metronome: false,
            playhead: 0.0,
            loop_range: None,
        });
        assert_eq!(copied.len(), 2, "each part held once");
    }
}
