//! A shut folder's lane, as old Studio drew it: its children's items merged
//! into spans on the folder's own row (`song/folded.rs` on `main`), so a
//! shut folder still shows where its parts play. A span is each stretch at
//! least one child's item covers; it names the items it was made from.

use item::ItemId;
use project::ProjectState;
use project::lanes::Owner;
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

/// Imported stacks share slots, even when their comp labels differ.
/// If a mic lacks a slot, match by an unambiguous take name instead.
pub(crate) fn matching_pass(from: &comping::Comping, index: usize, to: &comping::Comping) -> Option<usize> {
    // Fixed backing parts play alongside every pass of a sibling.
    if from.lanes().len() == 1 && to.lanes().len() > 1 {
        return None;
    }
    let lane = from.lanes().get(index)?;
    let same = to.lanes().get(index);
    if from.lanes().len() == to.lanes().len() || same.is_some_and(|other| other.name == lane.name) {
        return same.map(|_| index);
    }
    if lane.name.is_empty() {
        return None;
    }
    let mut matches = to.lanes().iter().enumerate().filter(|(_, other)| other.name == lane.name);
    let (found, _) = matches.next()?;
    matches.next().is_none().then_some(found)
}

/// The child with the fullest take stack supplies the displayed lane ids.
pub fn stack_track(project: &ProjectState, folder: TrackId) -> TrackId {
    children(project, folder)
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
/// merged where they touch or overlap, except at a common hard split. One pass over the items: each
/// track's shut folders worked out first (each item asked its track's
/// chain of folders was most of an arrangement's build).
#[must_use]
pub fn spans(project: &ProjectState, shut: &[TrackId]) -> Vec<Span> {
    if shut.is_empty() {
        return Vec::new();
    }
    let parent: std::collections::HashMap<TrackId, TrackId> = project
        .tracks
        .all()
        .iter()
        .filter_map(|track| Some((track.id, track.parent?)))
        .collect();
    // Each track's shut folders, at any depth above it.
    let folders_of: std::collections::HashMap<TrackId, Vec<TrackId>> = project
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
        .collect();
    let mut stacks = std::collections::HashMap::new();
    let mut passes = std::collections::HashMap::new();
    for (&track, folders) in &folders_of {
        let lanes = project.comping(Owner::Track(track));
        for &folder in folders {
            let display = stacks.entry(folder).or_insert_with(|| stack(project, shut, folder));
            for (index, lane) in lanes.lanes().iter().enumerate() {
                if let Some(pass) = matching_pass(&lanes, index, display) {
                    passes.insert((folder, track, lane.id), pass);
                }
            }
        }
    }
    let mut each: std::collections::HashMap<TrackId, Vec<(usize, f64, f64, ItemId)>> = std::collections::HashMap::new();
    for item in project.items.all() {
        for folder in folders_of.get(&item.track).into_iter().flatten() {
            each.entry(*folder).or_default().push((
                item.lane
                    .and_then(|lane| passes.get(&(*folder, item.track, lane)).copied())
                    .unwrap_or(usize::MAX),
                item.position,
                item.position + item.length,
                item.id,
            ));
        }
    }
    let mut out = Vec::new();
    // A folder holding the whole of a chart shows the chart, shut: its
    // tracks are the chart's parts, already in it (#1139).
    let holds_chart = |folder: TrackId| {
        project
            .items
            .on(folder)
            .any(|item| item.data.contains_key(midi_conventions::chart::SOURCE))
    };
    for folder in shut.iter().copied().filter(|folder| !holds_chart(*folder)) {
        let mut items = each.remove(&folder).unwrap_or_default();
        let Some(stack) = stacks.get(&folder) else { continue };
        items.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.total_cmp(&b.2)));
        let mut current: Option<Span> = None;
        for (index, start, end, id) in items {
            let lane = stack.lanes().get(index).map(|lane| lane.id);
            match current.as_mut() {
                Some(span) if span.lane == lane && start <= span.end + SAME_EDGE && !split_at(project, span, id, start) => {
                    span.end = span.end.max(end);
                    span.items.push(id);
                }
                _ => {
                    out.extend(current.take());
                    current = Some(Span {
                        folder,
                        lane,
                        start,
                        end,
                        items: vec![id],
                    });
                }
            }
        }
        out.extend(current);
    }
    out
}

/// A split through the whole folder needs two targets even at zero gap.
/// Ordinary touching clips (and any overlap) still form one span.
fn split_at(project: &ProjectState, span: &Span, right: ItemId, start: f64) -> bool {
    if (span.end - start).abs() > 1e-9 {
        return false;
    }
    let Some(right) = project.items.get(right) else { return false };
    let Some(source) = right.data.get("source") else { return false };
    span.items.iter().rev().filter_map(|id| project.items.get(*id)).any(|left| {
        left.track == right.track
            && left.lane == right.lane
            && (left.end() - start).abs() < 1e-9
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
    let mut stacks = std::collections::HashMap::new();
    let mut numbered: Vec<(TrackId, usize)> = Vec::new();
    spans
        .iter()
        .map(|span| {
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
                    .or_insert_with(|| stack(project, &[span.folder], span.folder))
                    .lane(id)
            });
            let label: std::sync::Arc<str> = match take {
                Some(take) if !take.name.is_empty() => take.name.as_str().into(),
                _ => format!("{name} {n}").into(),
            };
            let first = span.items.first().and_then(|id| project.items.get(*id));
            let label = match first {
                Some(item) if crate::rating_of(item).is_some() => crate::starred(item, label.to_string()).into(),
                _ => label,
            };
            let last = span
                .items
                .iter()
                .filter_map(|id| project.items.get(*id))
                .max_by(|a, b| a.end().total_cmp(&b.end()));
            ItemRow {
                id: ItemId(0),
                guid: span_guid(span, n).into(),
                track_guid: mixer_view_model::guid_of(span.folder.into()).into(),
                position: crate::Seconds(span.start),
                length: crate::Seconds(span.end - span.start),
                label: Some(label.clone()),
                name: label,
                muted: project.mixer.strip(span.folder).muted
                    || span.items.iter().all(|id| project.items.get(*id).is_some_and(|item| item.muted)),
                selected: !span.items.is_empty() && span.items.iter().all(|id| picked.contains(id)),
                color: None,
                kind: "folder".into(),
                media: None,
                offset: crate::Seconds(0.0),
                rate: 1.0,
                warp: None,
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
