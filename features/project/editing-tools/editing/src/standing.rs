//! Where an edit put the clips of a kit, and which of them are somewhere
//! else now.
//!
//! A clip an edit lays down carries one number, [`PLACED`]: how far from its
//! recording (the same content on the track's source lane) it plays. Cutting
//! or trimming it changes nothing of that, and time put into or taken out of
//! the whole song moves the two alike; only moving the clip alone does. So a
//! clip whose distance is another than it carries was moved since the edit,
//! whoever moved it and however long ago.
//!
//! A clip from before edits wrote this carries none and is never listed;
//! locking its kit in place ([`EditRequest::LockInPlace`](crate::EditRequest))
//! writes where it stands.

use alloc::{collections::BTreeMap, collections::BTreeSet, string::ToString, vec::Vec};

use comping::LaneId;
use item::{Item, ItemAction, ItemId, KindValue};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::{TrackAction, TrackId};

use crate::{EditGroup, EditOutcome, EditingAction, Song, Span, service::source_of};

/// The kind-data field that says how far from its recording an edit put a
/// clip, seconds.
pub const PLACED: &str = "edit_placed";

/// Nearer than this to where it was put, seconds, a clip hasn't moved.
const STILL: f64 = 0.0005;
/// Clips moved as far as each other to within this, seconds, went together.
const TOGETHER: f64 = 0.001;
/// The most clips one answer lists, unless asked for more.
pub const LISTED: u32 = 200;

/// A clip that is no longer where the edit put it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MovedClip {
    pub item: ItemId,
    pub track: TrackId,
    /// Where it starts now, project seconds.
    pub at: f64,
    /// How far it is from where the edit put it, ms: early is negative.
    pub by_ms: f64,
}

/// Clips next to each other in time that went the same way.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MovedRun {
    /// Where the first starts and the last ends now, project seconds.
    pub from: f64,
    pub to: f64,
    /// How far they are from where the edit put them, ms: early is negative.
    pub by_ms: f64,
    pub clips: u32,
    pub tracks: u32,
}

/// What moved in a kit since its edit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MovedClips {
    /// How many, listed or not.
    pub count: u32,
    /// Every one of the kit's tracks is locked: nothing on it can move.
    pub locked: bool,
    /// How many clips on its edit lanes say where the edit put them. None of
    /// them: the kit was edited before that was kept, or not at all.
    pub known: u32,
    /// The same clips as the stretches that went together, in time order.
    pub runs: Vec<MovedRun>,
    /// In time order, `limit` of them at most.
    pub clips: Vec<MovedClip>,
}

/// Where the content of `item` begins on the timeline, were it all there.
/// The same for every part of a clip that was cut or trimmed.
fn begins(item: &Item) -> f64 {
    item.position - item.offset / item.rate
}

/// The recordings of one track's source lane, by what they play.
struct Recordings<'a>(BTreeMap<&'a str, Vec<&'a Item>>);

impl<'a> Recordings<'a> {
    fn of(source: impl IntoIterator<Item = &'a Item>) -> Recordings<'a> {
        let mut by: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
        for item in source {
            if let Some(media) = source_of(item) {
                by.entry(media).or_default().push(item);
            }
        }
        Recordings(by)
    }

    /// How far `clip` plays from its recording: where the source lane has it
    /// more than once, the distance nearest `like`.
    fn distance(&self, clip: &Item, like: f64) -> Option<f64> {
        let middle = clip.offset + clip.length * clip.rate / 2.0;
        let has = |item: &&&Item| item.offset <= middle && middle < item.offset + item.length * item.rate;
        let all = self.0.get(source_of(clip)?)?;
        let near = |a: &f64, b: &f64| (a - like).abs().total_cmp(&(b - like).abs());
        let from = |item: &&Item| begins(clip) - begins(item);
        all.iter().filter(has).map(from).min_by(near)
    }
}

fn placed(item: &Item) -> Option<f64> {
    match item.data.get(PLACED)? {
        KindValue::Number(at) => Some(*at),
        KindValue::Flag(_) | KindValue::Text(_) => None,
    }
}

/// How far each clip that moved went, seconds, in time order, and how many
/// say where they were put.
fn moved(song: &Song, group: &EditGroup) -> (Vec<(Item, f64)>, u32) {
    let mut known = 0;
    let mut out = Vec::new();
    for track in &group.tracks {
        let Some(lanes) = track.lanes else { continue };
        let source = song.items.on(track.track).filter(|item| item.lane == Some(lanes.source));
        let recordings = Recordings::of(source);
        for clip in song.items.on(track.track).filter(|item| item.lane == Some(lanes.edit)) {
            let Some(put) = placed(clip) else { continue };
            known += 1;
            let Some(by) = recordings.distance(clip, put).map(|now| now - put) else {
                continue;
            };
            if by.abs() > STILL {
                out.push((clip.clone(), by));
            }
        }
    }
    out.sort_by(|(a, _), (b, _)| a.position.total_cmp(&b.position).then(a.id.cmp(&b.id)));
    (out, known)
}

fn runs(moved: &[(Item, f64)]) -> Vec<MovedRun> {
    let alike = |a: &(Item, f64), b: &(Item, f64)| (a.1 - b.1).abs() < TOGETHER;
    moved
        .chunk_by(alike)
        .map(|run| MovedRun {
            from: run[0].0.position,
            to: run.iter().map(|(clip, _)| clip.end()).fold(f64::MIN, f64::max),
            by_ms: run[0].1 * 1000.0,
            clips: run.len() as u32,
            tracks: run.iter().map(|(clip, _)| clip.track).collect::<BTreeSet<_>>().len() as u32,
        })
        .collect()
}

/// Whether nothing on any of `group`'s tracks can be moved.
#[must_use]
pub fn is_locked(song: &Song, group: &EditGroup) -> bool {
    let locked = |id: TrackId| song.tracks.get(id).is_some_and(|track| track.edit_locked);
    !group.tracks.is_empty() && group.tracks.iter().all(|track| locked(track.track))
}

/// The clips of `group` that are no longer where the edit put them, those
/// over `span` when given.
#[must_use]
pub fn moved_clips(song: &Song, group: &EditGroup, span: Option<Span>, limit: Option<u32>) -> MovedClips {
    let (mut moved, known) = moved(song, group);
    if let Some(span) = span {
        moved.retain(|(clip, _)| clip.position < span.to && clip.end() > span.from);
    }
    let clips = moved.iter().take(limit.unwrap_or(LISTED) as usize).map(|(clip, by)| MovedClip {
        item: clip.id,
        track: clip.track,
        at: clip.position,
        by_ms: by * 1000.0,
    });
    MovedClips {
        count: moved.len() as u32,
        locked: is_locked(song, group),
        known,
        runs: runs(&moved),
        clips: clips.collect(),
    }
}

/// The clips that moved put where the edit had them: those over `span` and
/// those that went `by_ms`, when given, or all of them.
#[must_use]
pub fn put_back(song: &Song, group: &EditGroup, span: Option<Span>, by_ms: Option<f64>) -> EditOutcome {
    let (moved, _) = moved(song, group);
    // A clip locked by itself was told to stay where it is.
    let asked = |clip: &Item| !clip.locked && span.is_none_or(|span| clip.position < span.to && clip.end() > span.from);
    let items: Vec<ItemAction> = moved
        .into_iter()
        .filter(|(clip, by)| asked(clip) && by_ms.is_none_or(|went| (by - went / 1000.0).abs() < TOGETHER))
        .map(|(clip, by)| ItemAction::MoveItem {
            id: clip.id,
            track: clip.track,
            position: (clip.position - by).max(0.0),
        })
        .collect();
    let mut outcome = EditOutcome::default();
    outcome.report.moved = items.len() as u32;
    outcome.report.notes.push(match items.len() {
        0 => "every clip is where the edit put it".to_string(),
        1 => "1 clip put back".to_string(),
        count => alloc::format!("{count} clips put back"),
    });
    outcome.items = items;
    outcome
}

/// `group`'s tracks locked where their clips are, which is where they belong
/// from now on; or let go again.
#[must_use]
pub fn lock_in_place(song: &Song, group: &EditGroup, locked: bool) -> EditOutcome {
    let mut outcome = EditOutcome::default();
    let lock = |id: TrackId| {
        let track = song.tracks.get(id)?;
        (track.edit_locked != locked).then_some(TrackAction::SetTrackEditLock { id, locked })
    };
    outcome.tracks = group.tracks.iter().filter_map(|track| lock(track.track)).collect();
    if !locked {
        return outcome;
    }
    let is_open = |id: TrackId| song.tracks.get(id).is_some_and(|track| !track.edit_locked);
    for track in group.tracks.iter().filter(|track| is_open(track.track)) {
        let Some(lanes) = track.lanes else { continue };
        let source = song.items.on(track.track).filter(|item| item.lane == Some(lanes.source));
        let recordings = Recordings::of(source);
        let clips = song.items.on(track.track).filter(|item| item.lane == Some(lanes.edit));
        outcome.items.extend(clips.filter_map(|clip| {
            let put = placed(clip);
            let now = recordings.distance(clip, put.unwrap_or(0.0))?;
            if put.is_some_and(|put| (now - put).abs() <= STILL) {
                return None;
            }
            let mut data = clip.data.clone();
            data.insert(PLACED.to_string(), KindValue::Number(now));
            Some(ItemAction::SetItemData { id: clip.id, data })
        }));
    }
    outcome
}

/// The clips `outcome`, worked out from `song`, lays on `group`'s edit lanes
/// told where they are put.
pub fn remember(song: &Song, group: &EditGroup, outcome: &mut EditOutcome) {
    // What goes onto a source lane is a recording too, and so is what is made there.
    let mut made: BTreeMap<(TrackId, LaneId), Vec<Item>> = BTreeMap::new();
    let mut shifted: BTreeMap<ItemId, LaneId> = BTreeMap::new();
    for action in &outcome.items {
        match action {
            ItemAction::AddItem { item } => {
                if let Some(lane) = item.lane {
                    made.entry((item.track, lane)).or_default().push(item.clone());
                }
            }
            ItemAction::SetItemLane { id, lane: Some(lane) } => {
                shifted.insert(*id, *lane);
            }
            _ => {}
        }
    }
    let mut at: BTreeMap<ItemId, f64> = BTreeMap::new();
    for track in &group.tracks {
        // The lanes may be this outcome's own.
        let given = outcome.editing.iter().find_map(|action| match action {
            EditingAction::SetTrackLanes { track: of, lanes, .. } if *of == track.track => *lanes,
            _ => None,
        });
        let Some(lanes) = given.or(track.lanes) else { continue };
        let Some(laid) = made.get(&(track.track, lanes.edit)) else {
            continue;
        };
        let source = made.get(&(track.track, lanes.source)).into_iter().flatten();
        let on_source = |item: &&Item| shifted.get(&item.id).copied().or(item.lane) == Some(lanes.source);
        let recordings = Recordings::of(song.items.on(track.track).filter(on_source).chain(source));
        at.extend(laid.iter().filter_map(|item| Some((item.id, recordings.distance(item, 0.0)?))));
    }
    for action in &mut outcome.items {
        if let ItemAction::AddItem { item } = action
            && let Some(at) = at.get(&item.id)
        {
            item.data.insert(PLACED.to_string(), KindValue::Number(*at));
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::{string::String, vec};

    use item::{Items, KindData};
    use track::{Track, Tracks};

    use super::*;
    use crate::{EditGroupId, EditLanes, EditQuery, EditRequest, Editing, GroupTrack, Preset};

    const KIT: EditGroupId = EditGroupId(1);
    const SOURCE: LaneId = LaneId(1);
    const EDIT: LaneId = LaneId(2);

    fn clip(id: u64, track: u64, lane: LaneId, at: f64, from: f64, length: f64) -> Item {
        let media = KindValue::Text(alloc::format!("mic{track}.wav"));
        Item {
            lane: Some(lane),
            offset: from,
            data: KindData::from([(String::from("source"), media)]),
            ..Item::new(ItemId(id), TrackId(track), "audio", at, length)
        }
    }

    /// Two mics recorded from 1 s, cut by an edit into four clips each, the
    /// third 20 ms later than it was played.
    fn kit() -> Song {
        let mut group = EditGroup::new(KIT, "Drums", Preset::plain());
        group.tracks = [1, 2]
            .map(|track| GroupTrack {
                lanes: Some(EditLanes {
                    source: SOURCE,
                    edit: EDIT,
                }),
                ..GroupTrack::new(TrackId(track), [])
            })
            .to_vec();
        let song = Song {
            editing: Editing::from_groups([group.clone()]),
            tracks: Tracks::from_tracks([1, 2].map(|id| Track::new(TrackId(id), "Mic"))),
            items: Items::from_items([1, 2].map(|track| clip(track, track, SOURCE, 1.0, 0.0, 8.0))),
            ..Song::default()
        };
        let slice = |track: u64, n: u32| {
            let (n, late) = (f64::from(n), if n == 2 { 0.02 } else { 0.0 });
            clip(track * 10 + n as u64, track, EDIT, 1.0 + 2.0 * n + late, 2.0 * n, 2.0)
        };
        let mut outcome = EditOutcome {
            items: [1, 2]
                .into_iter()
                .flat_map(|track| (0..4).map(move |n| ItemAction::AddItem { item: slice(track, n) }))
                .collect(),
            ..EditOutcome::default()
        };
        remember(&song, &group, &mut outcome);
        song.after(&outcome).expect("applies")
    }

    fn with(song: &Song, items: Vec<ItemAction>) -> Song {
        let outcome = EditOutcome {
            items,
            ..EditOutcome::default()
        };
        song.after(&outcome).expect("applies")
    }

    fn read(song: &Song) -> MovedClips {
        moved_clips(song, song.group(KIT).unwrap(), None, None)
    }

    /// Every clip after the first, on both mics, moved `by` seconds.
    fn slid(song: &Song, by: f64) -> Song {
        let later = song
            .items
            .all()
            .iter()
            .filter(|item| item.lane == Some(EDIT) && item.position > 2.0);
        let moves = later.map(|item| ItemAction::MoveItem {
            id: item.id,
            track: item.track,
            position: item.position + by,
        });
        with(song, moves.collect())
    }

    #[test]
    fn what_an_edit_laid_down_has_not_moved() {
        let song = kit();
        let now = read(&song);
        assert_eq!((now.count, now.known, now.locked), (0, 8, false));
        assert!(put_back(&song, song.group(KIT).unwrap(), None, None).is_empty());
    }

    #[test]
    fn a_kit_moved_later_is_listed_as_one_stretch_and_put_back_exactly() {
        let song = kit();
        let moved = slid(&song, -0.262);
        let now = read(&moved);
        assert_eq!((now.count, now.clips.len(), now.runs.len()), (6, 6, 1));
        let run = now.runs[0];
        assert_eq!((run.clips, run.tracks), (6, 2));
        assert!((run.by_ms + 262.0).abs() < 1e-6, "{run:?}");
        assert!((run.from - 2.738).abs() < 1e-9 && (run.to - 8.738).abs() < 1e-9, "{run:?}");
        let back = put_back(&moved, moved.group(KIT).unwrap(), None, None);
        let back = moved.after(&back).unwrap();
        for item in song.items.all() {
            let there = back.items.get(item.id).unwrap();
            assert!((there.position - item.position).abs() < 1e-9, "{there:?}");
        }
        // Only what was asked for.
        let some = put_back(&moved, moved.group(KIT).unwrap(), Some(Span { from: 7.5, to: 9.0 }), None);
        assert_eq!(some.items.len(), 2);
        let count = |by| put_back(&moved, moved.group(KIT).unwrap(), None, Some(by)).items.len();
        assert_eq!((count(-262.0), count(10.0)), (6, 0));
    }

    #[test]
    fn one_mic_that_slid_from_the_others_is_listed_alone() {
        let song = kit();
        let id = ItemId(21);
        let track = TrackId(2);
        let moved = with(&song, vec![ItemAction::MoveItem { id, track, position: 3.01 }]);
        let now = read(&moved);
        assert_eq!(now.clips.iter().map(|clip| clip.item).collect::<Vec<_>>(), [id]);
        assert!((now.clips[0].by_ms - 10.0).abs() < 1e-6);
    }

    #[test]
    fn a_clip_cut_or_trimmed_or_moved_with_its_recording_has_not_moved() {
        let song = kit();
        let new_id = ItemId(90);
        let cut = with(
            &song,
            vec![
                ItemAction::SplitItem {
                    id: ItemId(11),
                    at: 4.0,
                    new_id,
                },
                ItemAction::TrimItem {
                    id: ItemId(12),
                    start: 5.5,
                    end: 6.5,
                },
            ],
        );
        assert_eq!(read(&cut).count, 0);
        // Two seconds put into the song before everything.
        let all = song.items.all().iter().map(|item| ItemAction::MoveItem {
            id: item.id,
            track: item.track,
            position: item.position + 2.0,
        });
        assert_eq!(read(&with(&song, all.collect())).count, 0);
    }

    #[test]
    fn a_kit_locked_in_place_cannot_move_and_belongs_where_it_is() {
        let moved = slid(&kit(), 0.1);
        let lock = lock_in_place(&moved, moved.group(KIT).unwrap(), true);
        assert_eq!(lock.tracks.len(), 2);
        let locked = moved.after(&lock).unwrap();
        let now = read(&locked);
        assert_eq!((now.count, now.locked, now.known), (0, true, 8));
        assert!(lock_in_place(&locked, locked.group(KIT).unwrap(), true).is_empty(), "it is already");
        let open = lock_in_place(&locked, locked.group(KIT).unwrap(), false);
        assert!(open.items.is_empty(), "nothing else is touched");
        assert!(!read(&locked.after(&open).unwrap()).locked);
    }

    #[test]
    fn a_kit_from_before_says_nothing_till_it_is_locked() {
        let mut song = kit();
        let forgets = song.items.all().iter().filter(|item| item.lane == Some(EDIT)).map(|item| {
            let mut data = item.data.clone();
            data.remove(PLACED);
            ItemAction::SetItemData { id: item.id, data }
        });
        song = with(&song, forgets.collect());
        assert_eq!((read(&slid(&song, 0.2)).count, read(&song).known), (0, 0));
        let lock = lock_in_place(&song, song.group(KIT).unwrap(), true);
        assert_eq!(read(&song.after(&lock).unwrap()).known, 8);
    }

    #[test]
    fn they_are_asked_for_by_name() {
        let lock: EditRequest = serde_json::from_str(r#"{"action":"lock_in_place","group":1}"#).unwrap();
        assert_eq!(lock, EditRequest::LockInPlace { group: KIT, locked: true });
        let back: EditRequest = serde_json::from_str(r#"{"action":"put_back","group":1}"#).unwrap();
        assert_eq!(
            back,
            EditRequest::PutBack {
                group: KIT,
                span: None,
                by_ms: None
            }
        );
        let song = kit();
        let query: EditQuery = serde_json::from_str(r#"{"action":"moved_clips","group":1}"#).unwrap();
        let answer = crate::service::read_document(&song, &query).expect("the document answers").unwrap();
        assert_eq!(answer, crate::EditAnswer::MovedClips(read(&song)));
    }
}
