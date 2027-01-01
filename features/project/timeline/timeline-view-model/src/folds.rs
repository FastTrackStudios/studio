//! A shut folder's lane, as old Studio drew it: its children's items merged
//! into spans on the folder's own row (`song/folded.rs` on `main`), so a
//! shut folder still shows where its parts play. A span is each stretch at
//! least one child's item covers; it names the items it was made from.

use item::ItemId;
use project::ProjectState;
use project::lanes::Owner;
use rustc_hash::{FxHashMap, FxHashSet};
use track::TrackId;

use crate::ItemRow;

/// Two edges this close (seconds) are one: a span doesn't break for a gap
/// a millisecond wide (old Studio's).
const SAME_EDGE: f64 = 0.001;

/// One stretch of a shut folder's lane.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub folder: TrackId,
    pub lane: Option<comping::LaneId>,
    pub start: f64,
    pub end: f64,
    /// The children's items it was made from, in time order.
    pub items: Vec<ItemId>,
}

pub(crate) fn children(project: &ProjectState, folder: TrackId) -> impl Iterator<Item = TrackId> + '_ {
    project
        .tracks
        .all()
        .iter()
        .map(|t| t.id)
        .filter(move |&id| id != folder && project.tracks.is_within(id, folder) && project.items.on(id).any(|item| item.lane.is_some()))
}

/// A razor set by the pointer or over MCP reaches the same recorded
/// descendants. Leave the folder in the list so its row shows the area.
pub(crate) fn expand_razor(project: &ProjectState, shut: &[TrackId], tracks: &mut Vec<TrackId>, range: timeline::Range) {
    let folders: Vec<_> = tracks.iter().copied().filter(|id| shut.contains(id)).collect();
    for folder in folders {
        for track in project.tracks.all() {
            if !tracks.contains(&track.id)
                && project.tracks.is_within(track.id, folder)
                && project
                    .items
                    .on(track.id)
                    .any(|item| item.position < range.end && item.end() > range.start)
            {
                tracks.push(track.id);
            }
        }
    }
}

pub(crate) use comping::matching_pass;

/// The child with the fullest take stack supplies the displayed lane ids.
pub fn stack_track(project: &ProjectState, folder: TrackId) -> TrackId {
    let laned: FxHashSet<TrackId> = project
        .items
        .all()
        .iter()
        .filter(|item| item.lane.is_some())
        .map(|item| item.track)
        .collect();
    let children = project.tracks.all().iter().map(|track| track.id);
    fullest(
        project,
        folder,
        children.filter(|&id| id != folder && laned.contains(&id) && project.tracks.is_within(id, folder)),
    )
}

/// Of `children` (each with an item on a lane), in the tracks' order, the
/// one with the most lanes; `folder` itself when none has two.
fn fullest(project: &ProjectState, folder: TrackId, children: impl Iterator<Item = TrackId>) -> TrackId {
    children
        .filter_map(|track| {
            let count = project.compings.get(Owner::Track(track))?.lanes().len();
            (count > 1).then_some((count, track))
        })
        .max_by_key(|(count, _)| *count)
        .map_or(folder, |(_, id)| id)
}

pub fn stack(project: &ProjectState, shut: &[TrackId], track: TrackId) -> comping::Comping {
    let source = if shut.contains(&track) {
        stack_track(project, track)
    } else {
        track
    };
    project.comping(Owner::Track(source))
}

/// The spans of each folder in `shut`: its children's items (at any depth)
/// merged where they touch or overlap, except at a common hard split.
/// (Whoever asks again after each edit keeps a [`Folds`].)
#[must_use]
pub fn spans(project: &ProjectState, shut: &[TrackId]) -> Vec<Span> {
    let mut folds = Folds::default();
    folds.update_spans(project, shut);
    folds.spans(shut)
}

/// The shut folders' spans and rows, kept from one edit to the next: a
/// folder's are made again only when an item in it changed, or the tracks'
/// order and folders, the take lanes or which folders are shut did; its rows
/// also when it's renamed or muted. (All of them again after every edit took
/// 20 ms in a song of 25,000 items.)
#[derive(Default)]
pub struct Folds {
    seen: Option<Seen>,
    /// Each track's shut folders, at any depth above it.
    above: FxHashMap<TrackId, Vec<TrackId>>,
    kept: FxHashMap<TrackId, Kept>,
    /// The recording each item is of, for those that say: read from an
    /// item's fields only when it changed.
    passes: FxHashMap<ItemId, recording::PassId>,
    /// The serial the next folder made gets.
    next: u64,
    /// How many folders' spans the last look made.
    #[cfg(test)]
    made: usize,
}

/// What the kept folders were made from.
struct Seen {
    items: item::Items,
    tree: Vec<(TrackId, Option<TrackId>)>,
    compings: project::lanes::Compings,
    shut: Vec<TrackId>,
}

/// One shut folder's lane.
struct Kept {
    /// The track whose take lanes the folder shows ([`stack_track`]).
    source: TrackId,
    /// Which making of its spans this is: the same while nothing in it changed.
    serial: u64,
    spans: Vec<Span>,
    /// What each span's row says of its items.
    holds: Vec<Holds>,
    /// Its spans' rows, and the folder's name and mute they were made with.
    rows: Option<(String, bool, Vec<ItemRow>)>,
}

/// What a span's row says of the items it's made from.
#[derive(Clone, Copy)]
struct Holds {
    first: Option<ItemId>,
    /// The one that ends last.
    last: Option<ItemId>,
    muted: bool,
}

impl Holds {
    fn of<'a>(items: impl Iterator<Item = &'a item::Item>) -> Holds {
        let mut holds = Holds {
            first: None,
            last: None,
            muted: true,
        };
        let mut end = f64::NEG_INFINITY;
        for item in items {
            holds.first = holds.first.or(Some(item.id));
            holds.muted &= item.muted;
            if item.end() >= end {
                end = item.end();
                holds.last = Some(item.id);
            }
        }
        holds
    }
}

impl Folds {
    /// The spans of `shut` ([`spans`]) and their rows ([`rows`], none picked).
    pub fn of(&mut self, project: &ProjectState, shut: &[TrackId]) -> (Vec<Span>, Vec<ItemRow>) {
        self.update_spans(project, shut);
        let mut all = Vec::new();
        for folder in shut {
            let Some(kept) = self.kept.get_mut(folder) else { continue };
            let name = project.tracks.get(*folder).map_or("", |track| track.name.as_str());
            let muted = project.mixer.strip(*folder).muted;
            let (_, _, rows) = match kept.rows.take() {
                Some(rows) if rows.0 == name && rows.1 == muted => kept.rows.insert(rows),
                _ => {
                    let source = kept.source;
                    kept.rows.insert((
                        name.to_owned(),
                        muted,
                        rows_from(project, kept.spans.iter().zip(kept.holds.iter().copied()), &[], |_| source),
                    ))
                }
            };
            all.extend_from_slice(rows);
        }
        (self.spans(shut), all)
    }

    /// The track whose take lanes `track`'s row shows (call after
    /// [`Folds::of`]): its own, or a shut folder's fullest child's.
    #[must_use]
    pub fn source(&self, track: TrackId) -> TrackId {
        self.kept.get(&track).map_or(track, |kept| kept.source)
    }

    /// Each shut folder's serial: another once any item in it changed.
    #[must_use]
    pub fn serials(&self) -> FxHashMap<TrackId, u64> {
        self.kept.iter().map(|(folder, kept)| (*folder, kept.serial)).collect()
    }

    fn spans(&self, shut: &[TrackId]) -> Vec<Span> {
        shut.iter()
            .filter_map(|folder| self.kept.get(folder))
            .flat_map(|kept| kept.spans.iter().cloned())
            .collect()
    }

    fn update_spans(&mut self, project: &ProjectState, shut: &[TrackId]) {
        let tree = || project.tracks.all().iter().map(|track| (track.id, track.parent));
        let seen = self
            .seen
            .take()
            .filter(|seen| seen.shut == shut && seen.tree.iter().copied().eq(tree()) && seen.compings == project.compings);
        let (stale, seen): (FxHashSet<TrackId>, Seen) = match seen {
            Some(seen) => {
                let mut stale = FxHashSet::default();
                for &id in project.items.changed_since(&seen.items).iter() {
                    match project.items.get(id).and_then(recording::PassId::of) {
                        Some(pass) => self.passes.insert(id, pass),
                        None => self.passes.remove(&id),
                    };
                    // Where it was and where it is.
                    for item in [seen.items.get(id), project.items.get(id)].into_iter().flatten() {
                        stale.insert(item.track);
                        stale.extend(self.above.get(&item.track).into_iter().flatten());
                    }
                }
                stale.retain(|track| shut.contains(track));
                let items = project.items.clone();
                (stale, Seen { items, ..seen })
            }
            None => {
                self.above = above(project, shut);
                self.kept.clear();
                let pass = |item: &item::Item| Some((item.id, recording::PassId::of(item)?));
                self.passes = project.items.all().iter().filter_map(pass).collect();
                let seen = Seen {
                    items: project.items.clone(),
                    tree: tree().collect(),
                    compings: project.compings.clone(),
                    shut: shut.to_vec(),
                };
                (shut.iter().copied().collect(), seen)
            }
        };
        self.seen = Some(seen);
        #[cfg(test)]
        {
            self.made = stale.len();
        }
        if !stale.is_empty() {
            self.make(project, &stale);
        }
    }

    /// The spans of each folder in `stale`, made from its items. One pass
    /// over the song's items, whatever the folders.
    fn make(&mut self, project: &ProjectState, stale: &FxHashSet<TrackId>) {
        // Each stale folder's tracks, at any depth, in the tracks' order.
        let mut under: FxHashMap<TrackId, Vec<TrackId>> = stale.iter().map(|folder| (*folder, Vec::new())).collect();
        let mut on: FxHashMap<TrackId, Vec<&item::Item>> = stale.iter().map(|folder| (*folder, Vec::new())).collect();
        for track in project.tracks.all() {
            for folder in self.above.get(&track.id).into_iter().flatten() {
                if let Some(tracks) = under.get_mut(folder) {
                    tracks.push(track.id);
                    on.entry(track.id).or_default();
                }
            }
        }
        for item in project.items.all() {
            if let Some(items) = on.get_mut(&item.track) {
                items.push(item);
            }
        }
        for (folder, tracks) in under {
            let laned = tracks
                .iter()
                .copied()
                .filter(|track| on[track].iter().any(|item| item.lane.is_some()));
            let source = fullest(project, folder, laned);
            // A folder holding the whole of a chart shows the chart, shut: its
            // tracks are the chart's parts, already in it (#1139).
            let holds_chart = on[&folder]
                .iter()
                .any(|item| item.data.contains_key(midi_conventions::chart::SOURCE));
            let (spans, holds) = if holds_chart {
                Default::default()
            } else {
                let source_items = on.get(&source).map_or(&[][..], Vec::as_slice);
                merged(
                    project,
                    (folder, source, source_items),
                    &self.passes,
                    tracks.iter().map(|track| (*track, on[track].as_slice())),
                )
            };
            self.next += 1;
            self.kept.insert(
                folder,
                Kept {
                    source,
                    serial: self.next,
                    spans,
                    holds,
                    rows: None,
                },
            );
        }
    }
}

/// Each track's folders in `shut`, at any depth above it (each item asked
/// its track's chain of folders was most of an arrangement's build).
fn above(project: &ProjectState, shut: &[TrackId]) -> FxHashMap<TrackId, Vec<TrackId>> {
    let parent: FxHashMap<TrackId, TrackId> = project
        .tracks
        .all()
        .iter()
        .filter_map(|track| Some((track.id, track.parent?)))
        .collect();
    project
        .tracks
        .all()
        .iter()
        .filter_map(|track| {
            let mut found = Vec::new();
            let mut at = parent.get(&track.id).copied();
            for _ in 0..64 {
                let Some(folder) = at else { break };
                if shut.contains(&folder) {
                    found.push(folder);
                }
                at = parent.get(&folder).copied();
            }
            (!found.is_empty()).then_some((track.id, found))
        })
        .collect()
}

/// One folder's spans: the items of `tracks` on its lanes (`source`'s, whose
/// own items are `source_items`), merged where they meet.
fn merged<'a>(
    project: &ProjectState,
    (folder, source, source_items): (TrackId, TrackId, &[&item::Item]),
    passes: &FxHashMap<ItemId, recording::PassId>,
    tracks: impl Iterator<Item = (TrackId, &'a [&'a item::Item])>,
) -> (Vec<Span>, Vec<Holds>) {
    let none = comping::Comping::default();
    let lanes_of = |track| project.compings.get(Owner::Track(track)).unwrap_or(&none);
    let display = lanes_of(source);
    // The folder's lane each recording is on, whatever lane a mic has it on.
    let recorded: FxHashMap<ItemId, usize> = source_items
        .iter()
        .filter_map(|item| Some((passes.get(&item.id)?.0, display.lane_index(item.lane?)?)))
        .collect();
    let mut items: Vec<(usize, &item::Item)> = Vec::new();
    for (track, own) in tracks {
        let lanes = lanes_of(track);
        let matching: FxHashMap<comping::LaneId, usize> = lanes
            .lanes()
            .iter()
            .enumerate()
            .filter_map(|(index, lane)| Some((lane.id, matching_pass(lanes, index, display)?)))
            .collect();
        items.extend(own.iter().map(|item| {
            let index = passes
                .get(&item.id)
                .and_then(|pass| recorded.get(&pass.0))
                .or_else(|| matching.get(&item.lane?))
                .copied()
                .unwrap_or(usize::MAX);
            (index, *item)
        }));
    }
    items.sort_unstable_by(|(a_lane, a), (b_lane, b)| {
        a_lane
            .cmp(b_lane)
            .then(a.position.total_cmp(&b.position))
            .then(a.end().total_cmp(&b.end()))
            .then(a.id.cmp(&b.id))
    });
    let (mut out, mut holds): (Vec<Span>, Vec<Holds>) = Default::default();
    // The items of the span being made.
    let mut own: Vec<&item::Item> = Vec::new();
    for (index, item) in items {
        let lane = display.lanes().get(index).map(|lane| lane.id);
        match out.last_mut() {
            Some(span) if span.lane == lane && item.position <= span.end + SAME_EDGE && !split_at(&own, span.end, item) => {
                span.end = span.end.max(item.end());
                span.items.push(item.id);
            }
            _ => {
                if !own.is_empty() {
                    holds.push(Holds::of(own.drain(..)));
                }
                out.push(Span {
                    folder,
                    lane,
                    start: item.position,
                    end: item.end(),
                    items: vec![item.id],
                });
            }
        }
        own.push(item);
    }
    if !own.is_empty() {
        holds.push(Holds::of(own.into_iter()));
    }
    (out, holds)
}

/// A split through the whole folder needs two targets even at zero gap.
/// Ordinary touching clips (and any overlap) still form one span.
fn split_at(lefts: &[&item::Item], end: f64, right: &item::Item) -> bool {
    if (end - right.position).abs() > 1e-9 {
        return false;
    }
    let Some(source) = right.data.get("source") else { return false };
    lefts.iter().rev().any(|left| {
        left.track == right.track
            && left.lane == right.lane
            && (left.end() - right.position).abs() < 1e-9
            && left.data.get("source") == Some(source)
            && right.offset > left.offset
    })
}

/// The guid a span's row has: none of a real item's.
#[must_use]
pub fn span_guid(span: &Span, n: usize) -> String {
    format!("folded:{}:{n}", span.folder.0)
}

/// The items the span whose guid is `guid` ([`span_guid`]) was made from,
/// with the folders in `shut` shut: what a click on it picks. None when
/// `guid` names no span.
#[must_use]
pub fn items_of(project: &ProjectState, shut: &[TrackId], guid: &str) -> Option<Vec<ItemId>> {
    let (folder, n) = guid.strip_prefix("folded:")?.split_once(':')?;
    let (folder, n) = (TrackId(folder.parse().ok()?), n.parse::<usize>().ok()?);
    let span = spans(project, &[folder])
        .into_iter()
        .filter(|span| shut.contains(&span.folder))
        .nth(n.checked_sub(1)?)?;
    Some(span.items)
}

/// The spans as rows on their folders' lanes: named for the folder and
/// numbered (`Drums 1`), drawn as audio, picked when all their items are.
#[must_use]
pub fn rows(project: &ProjectState, spans: &[Span], picked: &[ItemId]) -> Vec<ItemRow> {
    let holds = |span: &Span| Holds::of(span.items.iter().filter_map(|id| project.items.get(*id)));
    rows_from(project, spans.iter().map(|span| (span, holds(span))), picked, |folder| {
        stack_track(project, folder)
    })
}

/// [`rows`], each folder's take lanes those of the track `source` says.
fn rows_from<'a>(
    project: &ProjectState,
    spans: impl Iterator<Item = (&'a Span, Holds)>,
    picked: &[ItemId],
    source: impl Fn(TrackId) -> TrackId,
) -> Vec<ItemRow> {
    let mut stacks = std::collections::HashMap::new();
    let mut numbered: Vec<(TrackId, usize)> = Vec::new();
    spans
        .map(|(span, holds)| {
            let n = match numbered.iter_mut().find(|(folder, _)| *folder == span.folder) {
                Some((_, count)) => {
                    *count += 1;
                    *count
                }
                None => {
                    numbered.push((span.folder, 1));
                    1
                }
            };
            let name = project
                .tracks
                .get(span.folder)
                .map_or_else(|| "Folder".to_owned(), |track| track.name.clone());
            let take = span.lane.and_then(|id| {
                stacks
                    .entry(span.folder)
                    .or_insert_with(|| project.compings.get(Owner::Track(source(span.folder))))
                    .as_ref()?
                    .lane(id)
            });
            let label: std::sync::Arc<str> = match take {
                Some(take) if !take.name.is_empty() => take.name.as_str().into(),
                _ => format!("{name} {n}").into(),
            };
            let first = holds.first.and_then(|id| project.items.get(id));
            let label = match first {
                Some(item) if crate::rating_of(item).is_some() => crate::starred(item, label.to_string()).into(),
                _ => label,
            };
            let last = holds.last.and_then(|id| project.items.get(id));
            ItemRow {
                id: ItemId(0),
                guid: span_guid(span, n).into(),
                track_guid: mixer_view_model::guid_of(span.folder.into()).into(),
                position: crate::Seconds(span.start),
                length: crate::Seconds(span.end - span.start),
                locked: false,
                label: Some(label.clone()),
                name: label,
                muted: project.mixer.strip(span.folder).muted || holds.muted,
                selected: !span.items.is_empty() && span.items.iter().all(|id| picked.contains(id)),
                color: None,
                kind: "folder".into(),
                media: None,
                offset: crate::Seconds(0.0),
                rate: 1.0,
                warp: None,
                looped: false,
                take_marks: Vec::new(),
                fade_in: first.map_or(0.0, |item| item.fade_in.seconds),
                fade_out: last.map_or(0.0, |item| item.fade_out.seconds),
                level: first.map_or_else(crate::level::Level::default, |item| {
                    crate::level::Level::of(item, crate::drag::gain::of(item).map(crate::drag::gain::from_db))
                }),
                lane: span.lane,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use item::{Item, ItemAction};
    use project::ProjectAction;
    use track::{Track, TrackAction};

    use super::*;

    const DRUMS: TrackId = TrackId(1);
    const KICK: TrackId = TrackId(2);
    const SNARE: TrackId = TrackId(3);
    const BASS: TrackId = TrackId(4);

    #[test]
    fn shared_slots_survive_different_comp_labels_and_fixed_parts_have_no_pass() {
        let stack = |names: &[&str]| {
            comping::Comping::from_parts(
                names
                    .iter()
                    .enumerate()
                    .map(|(i, name)| comping::Lane::new(comping::LaneId(i as u64 + 1), *name)),
                None,
                [],
                None,
            )
        };
        let audio = stack(&["C2", "C1", "1", "2"]);
        let triggers = stack(&["C1", "1", "2", "3"]);
        assert_eq!(matching_pass(&audio, 2, &triggers), Some(2));
        assert_eq!(matching_pass(&triggers, 2, &audio), Some(2));
        assert_eq!(matching_pass(&stack(&["1"]), 0, &audio), None);
        assert_eq!(matching_pass(&audio, 2, &stack(&["C1", "1"])), Some(1));
        assert_eq!(matching_pass(&audio, 3, &stack(&["C1", "1"])), None);
    }

    /// Drums (Kick, Snare) and Bass: the kick plays 0–4 and 8–12, the snare
    /// 2–6 and 20–24, the bass 0–30.
    fn project() -> ProjectState {
        let child = |id, name| Track {
            parent: Some(DRUMS),
            ..Track::new(id, name)
        };
        let item = |id, track, start: f64, end: f64| -> ProjectAction {
            ItemAction::AddItem {
                item: Item::new(ItemId(id), track, "audio", start, end - start),
            }
            .into()
        };
        let actions: Vec<ProjectAction> = vec![
            TrackAction::AddTrack {
                track: Track::new(DRUMS, "Drums"),
            }
            .into(),
            TrackAction::AddTrack {
                track: child(KICK, "Kick"),
            }
            .into(),
            TrackAction::AddTrack {
                track: child(SNARE, "Snare"),
            }
            .into(),
            TrackAction::AddTrack {
                track: Track::new(BASS, "Bass"),
            }
            .into(),
            item(10, KICK, 0.0, 4.0),
            item(11, KICK, 8.0, 12.0),
            item(20, SNARE, 2.0, 6.0),
            item(21, SNARE, 20.0, 24.0),
            item(40, BASS, 0.0, 30.0),
        ];
        ProjectState::default().apply_all(&actions).expect("builds")
    }

    /// Drums in Band, both shut, on top of [`project`]: the kit's takes on
    /// two lanes, the snare's second by another name.
    fn nested() -> ProjectState {
        let band = TrackId(9);
        let mut project = project()
            .apply(
                &TrackAction::AddTrack {
                    track: Track::new(band, "Band"),
                }
                .into(),
            )
            .unwrap();
        for (id, to) in [(DRUMS, 0), (BASS, 3)] {
            let action = TrackAction::MoveTrack {
                id,
                to,
                parent: Some(band),
            };
            project = project.apply(&action.into()).unwrap();
        }
        for track in [KICK, SNARE] {
            for n in [1, 2] {
                let action = comping::CompingAction::AddLane {
                    lane: comping::Lane::new(comping::LaneId(track.0 * 10 + n), format!("{n}")),
                    at: None,
                };
                let owner = Owner::Track(track);
                project = project.apply(&project::lanes::LaneAction { owner, action }.into()).unwrap();
            }
        }
        project
    }

    /// Whatever the edit, the lanes kept from before it are the lanes made
    /// from nothing; and only the folders it's in are made again.
    #[test]
    fn kept_lanes_follow_every_edit_as_if_made_again() {
        let band = TrackId(9);
        let shut = [band, DRUMS];
        let move_to = |id, track, position| {
            ProjectAction::from(ItemAction::MoveItem {
                id: ItemId(id),
                track,
                position,
            })
        };
        let edits: Vec<(ProjectAction, usize)> = vec![
            (move_to(11, KICK, 5.0), 2),
            (move_to(40, BASS, 3.0), 1),
            (move_to(21, BASS, 20.0), 2),
            (
                ItemAction::SetItemMute {
                    id: ItemId(20),
                    muted: true,
                }
                .into(),
                2,
            ),
            (
                TrackAction::RenameTrack {
                    id: DRUMS,
                    name: "Kit".into(),
                }
                .into(),
                0,
            ),
            (
                mixer::MixerAction::SetMute {
                    id: DRUMS.into(),
                    muted: true,
                }
                .into(),
                0,
            ),
            (
                ItemAction::AddItem {
                    item: Item {
                        lane: Some(comping::LaneId(22)),
                        ..Item::new(ItemId(50), KICK, "audio", 30.0, 2.0)
                    },
                }
                .into(),
                2,
            ),
            (
                ItemAction::AddItem {
                    item: Item {
                        lane: Some(comping::LaneId(31)),
                        ..Item::new(ItemId(51), SNARE, "audio", 31.0, 2.0)
                    },
                }
                .into(),
                2,
            ),
            (ItemAction::RemoveItem { id: ItemId(10) }.into(), 2),
            (
                TrackAction::MoveTrack {
                    id: SNARE,
                    to: 2,
                    parent: None,
                }
                .into(),
                2,
            ),
        ];
        let mut project = nested();
        let mut memo = crate::ItemsMemo::default();
        let mut check = |project: &ProjectState, shut: &[TrackId], what: &str| {
            let items = memo.items(project, None);
            assert_eq!(items, crate::items(project, None), "{what}");
            let (kept, kept_rows) = memo.folded(project, shut);
            let made = spans(project, shut);
            assert_eq!(kept, made, "{what}");
            assert_eq!(kept_rows, rows(project, &made, &[]), "{what}");
            for folder in shut {
                assert_eq!(memo.lanes_from(*folder), stack_track(project, *folder), "{what}");
            }
            memo.folds.made
        };
        check(&project, &shut, "as opened");
        for (edit, made) in edits {
            let before = project.clone();
            project = project.apply(&edit).unwrap();
            let what = format!("{edit:?}");
            assert_eq!(check(&project, &shut, &what), made, "{what}");
            check(&before, &shut, "undone");
            check(&project, &shut, "done again");
        }
        check(&project, &[DRUMS], "one opened");
        assert_eq!(check(&project, &[DRUMS], "nothing changed"), 0);
    }

    #[test]
    fn muted_folder_dims_every_span() {
        let project = project()
            .apply(
                &mixer::MixerAction::SetMute {
                    id: DRUMS.into(),
                    muted: true,
                }
                .into(),
            )
            .unwrap();
        let spans = spans(&project, &[DRUMS]);
        assert!(rows(&project, &spans, &[]).iter().all(|row| row.muted));
    }

    #[test]
    fn a_shut_folders_lane_is_its_childrens_items_merged_where_they_meet() {
        let spans = spans(&project(), &[DRUMS]);
        let stretches: Vec<(f64, f64)> = spans.iter().map(|span| (span.start, span.end)).collect();
        assert_eq!(
            stretches,
            [(0.0, 6.0), (8.0, 12.0), (20.0, 24.0)],
            "kick and snare overlap at 2–4: one span"
        );
        assert_eq!(spans[0].items, [ItemId(10), ItemId(20)]);
        assert!(spans.iter().all(|span| span.folder == DRUMS), "the bass isn't in it");
    }

    #[test]
    fn a_span_is_named_for_its_folder_and_picked_when_all_it_holds_is() {
        let project = project();
        let rows = rows(&project, &spans(&project, &[DRUMS]), &[ItemId(10), ItemId(20), ItemId(11)]);
        let named: Vec<(&str, bool)> = rows
            .iter()
            .map(|row| (row.label.as_deref().unwrap_or_default(), row.selected))
            .collect();
        assert_eq!(named, [("Drums 1", true), ("Drums 2", true), ("Drums 3", false)]);
        assert_eq!(&*rows[0].track_guid, mixer_view_model::guid_of(DRUMS.into()));
    }

    #[test]
    fn a_span_names_the_items_it_was_made_from() {
        let project = project();
        assert_eq!(items_of(&project, &[DRUMS], "folded:1:1"), Some(vec![ItemId(10), ItemId(20)]));
        assert_eq!(items_of(&project, &[DRUMS], "folded:1:3"), Some(vec![ItemId(21)]));
        assert_eq!(items_of(&project, &[DRUMS], "folded:1:4"), None, "Drums has three spans");
        assert_eq!(items_of(&project, &[DRUMS], "folded:1:0"), None, "spans count from 1");
        assert_eq!(items_of(&project, &[], "folded:1:1"), None, "an open folder has none");
        assert_eq!(items_of(&project, &[DRUMS], "10"), None, "an item's guid is no span's");
        let named = rows(&project, &spans(&project, &[DRUMS]), &[]);
        assert_eq!(
            items_of(&project, &[DRUMS], &named[1].guid),
            Some(vec![ItemId(11)]),
            "a row's own guid finds it"
        );
    }

    #[test]
    fn an_open_folder_has_no_spans() {
        assert!(spans(&project(), &[]).is_empty());
    }
}
