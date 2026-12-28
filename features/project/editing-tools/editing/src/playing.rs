//! Where a group's events play now, asked of many events at once: each
//! deciding track's lanes read and sorted once ([`Playing::of`]), then each
//! event looked up by its recording ([`Playing::plays`]). [`Song::plays`]
//! is one lookup of it; a list of a thousand events reads the lanes once.

use alloc::{collections::BTreeMap, vec::Vec};

use comping::LaneId;
use item::Item;
use track::TrackId;

use crate::{ClassLabel, EditGroup, Event, GroupTrack, Song, service::source_of};

/// Two times this close are one place an event plays, heard over a
/// crossfade: which of the two items counts is the one it is deeper in, s.
const ONE_PLACE: f64 = 0.050;
/// A time this near an item's edge is inside it, s.
const EDGE: f64 = 1e-9;

/// One item by the stretch of its recording it plays.
struct Slice<'a> {
    from: f64,
    to: f64,
    item: &'a Item,
}

/// One track's two lanes.
struct Lanes<'a> {
    /// In time order.
    source: Vec<&'a Item>,
    // Only needed if the edit has its own placements.
    recorded: Option<ByRecording<'a>>,
    edit: ByRecording<'a>,
}

/// A lane's items by recording; each in order of `from`, with the furthest
/// `to` of it and every one before.
struct ByRecording<'a>(BTreeMap<&'a str, Vec<(Slice<'a>, f64)>>);

impl<'a> ByRecording<'a> {
    fn of(items: &[&'a Item]) -> Self {
        let mut out = Self(BTreeMap::new());
        for &item in items {
            let Some(file) = source_of(item) else { continue };
            let (a, b) = (item.content_time(item.position), item.content_time(item.end()));
            let slice = Slice {
                from: a.min(b),
                to: a.max(b),
                item,
            };
            out.0.entry(file).or_default().push((slice, 0.0));
        }
        for slices in out.0.values_mut() {
            slices.sort_by(|(a, _), (b, _)| a.from.total_cmp(&b.from));
            let mut furthest = f64::NEG_INFINITY;
            for (slice, till) in slices {
                furthest = furthest.max(slice.to);
                *till = furthest;
            }
        }
        out
    }

    /// Can a timeline interval be looked up in the recording index too?
    fn chronological(&self) -> bool {
        self.0
            .values()
            .all(|slices| slices.is_sorted_by(|(a, _), (b, _)| a.item.position <= b.item.position && a.item.end() <= b.item.end()))
    }

    /// Every item playing `content` of `file`, optionally limited to
    /// one place on the timeline when both lanes have the same timing.
    fn at(&self, file: &str, content: f64, near: Option<f64>) -> impl Iterator<Item = (f64, &Item)> {
        let slices = self.0.get(file).map_or(&[][..], Vec::as_slice);
        let last = slices.partition_point(|(slice, _)| slice.from <= content + EDGE);
        let mut slices = &slices[..last];
        if let Some(at) = near {
            // Use the same edges as the final item test, including the
            // tolerance at the start of an overlapping item.
            let first = slices.partition_point(|(s, _)| at - (s.item.end() - EDGE) > ONE_PLACE);
            slices = &slices[first..];
            let count = slices.partition_point(|(s, _)| s.item.position - EDGE - at <= ONE_PLACE);
            slices = &slices[..count];
        }
        slices
            .iter()
            .rev()
            .take_while(move |(_, furthest)| *furthest >= content - EDGE)
            .map(move |(slice, _)| (slice.item.timeline_time(content), slice.item))
            .filter(move |(t, item)| {
                *t >= item.position - EDGE && *t < item.end() - EDGE && near.is_none_or(|at| (at - t).abs() <= ONE_PLACE)
            })
    }
}

/// A group's lanes, read once.
pub struct Playing<'a> {
    /// Each class, the tracks that say where it plays, the first first.
    order: BTreeMap<ClassLabel, Vec<usize>>,
    /// What a class no track is a source for goes by.
    any: Vec<usize>,
    tracks: Vec<Lanes<'a>>,
}

/// Keep lane order independent of document order. Read the item list
/// once even when a kit spans dozens of tracks.
struct LaneItems<'a>(BTreeMap<(TrackId, LaneId), Vec<&'a Item>>);

impl<'a> LaneItems<'a> {
    fn read(items: impl IntoIterator<Item = &'a Item>, tracks: &[&GroupTrack]) -> Self {
        let mut lanes = BTreeMap::new();
        for track in tracks {
            if let Some(pair) = track.lanes {
                lanes.insert((track.track, pair.source), Vec::new());
                lanes.insert((track.track, pair.edit), Vec::new());
            }
        }
        if !lanes.is_empty() {
            for item in items {
                if let Some(lane) = item.lane
                    && let Some(row) = lanes.get_mut(&(item.track, lane))
                {
                    row.push(item);
                }
            }
            for row in lanes.values_mut() {
                row.sort_by(|a, b| a.position.total_cmp(&b.position).then(a.id.cmp(&b.id)));
            }
        }
        Self(lanes)
    }
}

impl<'a> Lanes<'a> {
    fn of(items: &LaneItems<'a>, track: &GroupTrack) -> Option<Self> {
        let lanes = track.lanes?;
        let source = items.0[&(track.track, lanes.source)].clone();
        let pieces = &items.0[&(track.track, lanes.edit)];
        let edit = ByRecording::of(pieces);
        let aligned = source.len() == pieces.len()
            && source.iter().zip(pieces).all(|(a, b)| {
                a.position == b.position
                    && a.length == b.length
                    && a.rate == b.rate
                    && a.offset == b.offset
                    && a.backwards() == b.backwards()
                    && source_of(a) == source_of(b)
            })
            && edit.chronological();
        let recorded = (!aligned).then(|| ByRecording::of(&source));
        Some(Lanes { recorded, source, edit })
    }

    /// Every edit item playing what the source lane plays at `at`, with
    /// where it plays it; none when the source lane has nothing there.
    fn playing(&self, at: f64) -> Option<Vec<(f64, &Item)>> {
        let after = self.source.partition_point(|s| s.position <= at + EDGE);
        let heard = self.source[..after].iter().rev().take(4).find(|s| at < s.end() - EDGE)?;
        let content = heard.content_time(at);
        let Some(file) = source_of(heard) else { return Some(Vec::new()) };
        // A part pasted together from one recording says the same thing in
        // several places: what plays is the nearest one's, not all of theirs.
        let Some(recorded) = &self.recorded else {
            // Every edit placement is its own nearest recorded copy,
            // at distance zero. Only the crossfade tolerance remains.
            return Some(self.edit.at(file, content, Some(at)).collect());
        };
        let mut twins: Vec<f64> = recorded.at(file, content, None).map(|(t, _)| t).collect();
        twins.sort_unstable_by(f64::total_cmp);
        Some(self.edit.at(file, content, None).filter(|(t, _)| belongs(&twins, at, *t)).collect())
    }
}

/// The closest copy gives the tightest distance bound. In timeline
/// order it must be one of the two neighbours of the edited time.
/// Keep the original comparison (including ties across a crossfade).
fn neighbours(times: &[f64], t: f64) -> &[f64] {
    let right = times.partition_point(|time| *time < t);
    &times[right.saturating_sub(1)..(right + 1).min(times.len())]
}

fn belongs(times: &[f64], at: f64, t: f64) -> bool {
    neighbours(times, t)
        .iter()
        .all(|twin| (at - t).abs() <= (twin - t).abs() + ONE_PLACE)
}

impl<'a> Playing<'a> {
    /// The lanes of every track of `group` that has them.
    #[must_use]
    pub fn of(song: &'a Song, group: &EditGroup) -> Self {
        let classes: Vec<ClassLabel> = group.tracks.iter().flat_map(|t| t.classes.iter().cloned()).collect();
        Playing::for_classes(song, group, &classes)
    }

    /// The lanes that say where events of `classes` play.
    #[must_use]
    pub fn for_classes(song: &'a Song, group: &EditGroup, classes: &[ClassLabel]) -> Self {
        let with_lanes: Vec<&GroupTrack> = group.tracks.iter().filter(|t| t.lanes.is_some()).collect();
        let order_of = |class: Option<&ClassLabel>| -> Vec<usize> {
            let source = |t: &&GroupTrack| class.is_some_and(|c| t.classes.contains(c));
            let own = with_lanes.iter().enumerate().filter(|(_, t)| source(t));
            let rest = with_lanes.iter().enumerate().filter(|(_, t)| !source(t));
            own.chain(rest).map(|(i, _)| i).collect()
        };
        let items = LaneItems::read(song.items.all().iter(), &with_lanes);
        Playing {
            order: classes.iter().map(|c| (c.clone(), order_of(Some(c)))).collect(),
            any: order_of(None),
            tracks: with_lanes.iter().filter_map(|t| Lanes::of(&items, t)).collect(),
        }
    }

    fn found(&self, at: f64, class: &ClassLabel) -> Option<Vec<(f64, &Item)>> {
        let order = self.order.get(class).unwrap_or(&self.any);
        let mut heard = order.iter().filter_map(|i| self.tracks[*i].playing(at)).peekable();
        // Recorded, and played by none of them: its sound has gone.
        heard.peek()?;
        Some(heard.find(|found| !found.is_empty()).unwrap_or_default())
    }

    /// Every time the edit plays the moment recorded at `at` for `class`,
    /// in order: on the class's first source that plays it, else any track
    /// of the group (taken out of one mic, the others still play it). With no
    /// lanes set up, where it was recorded.
    #[must_use]
    pub fn plays_all(&self, at: f64, class: &ClassLabel) -> Vec<f64> {
        if self.tracks.is_empty() {
            return alloc::vec![at];
        }
        let mut out: Vec<f64> = self.found(at, class).unwrap_or_default().into_iter().map(|(t, _)| t).collect();
        out.sort_by(f64::total_cmp);
        out
    }

    /// Every place `event` is heard, in order: a bar copied plays its
    /// strokes again, a muted slice plays none. Over a crossfade it's one
    /// place, as the item it is deeper inside plays it.
    #[must_use]
    pub fn heard(&self, event: &Event) -> Vec<f64> {
        if self.tracks.is_empty() {
            return alloc::vec![event.at];
        }
        let places = |at: f64, by: f64| -> Vec<(f64, f64)> {
            let found = self.found(at, &event.class).unwrap_or_default().into_iter();
            let mut found: Vec<(f64, f64)> = found
                .filter(|(_, item)| !item.muted)
                .map(|(t, item)| (t + by, (t - item.position).min(item.end() - t)))
                .collect();
            found.sort_by(|(a, _), (b, _)| a.total_cmp(b));
            found
        };
        let mut found = places(event.at, 0.0);
        // As in [`Playing::plays`]: a marker moved before its slice.
        if let (true, Some(first)) = (found.is_empty(), event.found_at.filter(|first| *first > event.at)) {
            found = places(first, event.at - first);
        }
        let mut out: Vec<(f64, f64)> = Vec::with_capacity(found.len());
        for (t, depth) in found {
            match out.last_mut() {
                Some(last) if t - last.0 < ONE_PLACE => {
                    if depth > last.1 {
                        *last = (t, depth);
                    }
                }
                _ => out.push((t, depth)),
            }
        }
        out.into_iter().map(|(t, _)| t).collect()
    }

    /// Where `event` plays now: the place nearest where it was recorded
    /// (the same take may be laid out twice); over a crossfade, as the item
    /// it is deeper inside plays it. None when its sound has gone.
    ///
    /// A marker a hand moved earlier after the cut can stand in what the cut
    /// left out before its slice: its stroke plays all the same, so it is as
    /// far from where the stroke was first marked as it was moved. (One moved
    /// later is inside its slice; where it isn't, its sound has gone.)
    #[must_use]
    pub fn plays(&self, event: &Event) -> Option<f64> {
        let first_marked = || {
            let first = event.found_at.filter(|first| *first > event.at)?;
            Some(self.nearest(first, &event.class)? + (event.at - first))
        };
        self.nearest(event.at, &event.class).or_else(first_marked)
    }

    /// Where what was recorded at `at` plays, nearest there.
    fn nearest(&self, at: f64, class: &ClassLabel) -> Option<f64> {
        if self.tracks.is_empty() {
            return Some(at);
        }
        let found = self.found(at, class)?;
        let nearest = found.iter().map(|(t, _)| (t - at).abs()).min_by(f64::total_cmp)?;
        found
            .into_iter()
            .filter(|(t, _)| (t - at).abs() <= nearest + ONE_PLACE)
            .map(|(t, item)| (t, (t - item.position).min(item.end() - t)))
            .max_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(t, _)| t)
    }
}

#[test]
fn a_thousand_copies_check_only_two_neighbours_and_keep_crossfade_ties() {
    let times: Vec<_> = (0..1000).map(|n| 2.0 + f64::from(n) * 0.875).collect();
    for copies in [&[][..], &[2.0][..], &[0., 0., 0.03, 0.05, 0.1, 0.1][..], &times[..]] {
        for at in [0.0_f64, 0.05, 2., 20.375, 875.] {
            for t in [-1., 0., 0.025, 0.05, 0.075, 1.99, 2., 2.4625, 1000.]
                .into_iter()
                .chain(copies.iter().copied())
            {
                let reference = copies.iter().all(|twin| (at - t).abs() <= (twin - t).abs() + ONE_PLACE);
                assert_eq!(belongs(copies, at, t), reference, "{at} → {t}");
                assert!(neighbours(copies, t).len() <= 2);
            }
        }
    }
}

#[test]
fn a_kit_reads_every_item_once_and_borrows_the_lane_in_time_order() {
    let tracks: Vec<_> = (1..=32)
        .map(|i| {
            let mut track = GroupTrack::new(TrackId(i), []);
            track.lanes = Some(crate::EditLanes {
                source: LaneId(1),
                edit: LaneId(2),
            });
            track
        })
        .collect();
    let items: Vec<_> = (1..=1000)
        .rev()
        .map(|i| {
            let mut item = Item::new(item::ItemId(i), TrackId(1), "audio", (i / 3) as f64, 1.);
            item.lane = Some(LaneId(1));
            item
        })
        .collect();
    let mut visits = 0;
    let lanes = LaneItems::read(items.iter().inspect(|_| visits += 1), &tracks.iter().collect::<Vec<_>>());
    assert_eq!(visits, items.len());
    let first = Lanes::of(&lanes, &tracks[0]).unwrap();
    assert!(first.source.iter().zip(items.iter().rev()).all(|(a, b)| core::ptr::eq(*a, b)));
    assert_eq!(first.source.len(), items.len());
    assert!(Lanes::of(&lanes, &tracks[1]).unwrap().source.is_empty());
}
