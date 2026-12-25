//! Where a group's events play now, asked of many events at once: each
//! deciding track's lanes read and sorted once ([`Playing::of`]), then each
//! event looked up by its recording ([`Playing::plays`]). [`Song::plays`]
//! is one lookup of it; a list of a thousand events reads the lanes once.

use alloc::{collections::BTreeMap, vec::Vec};

use item::Item;

use crate::{ClassLabel, EditGroup, Event, GroupTrack, Song, service::source_of};

/// Two times this close are one place an event plays, heard over a
/// crossfade: which of the two items counts is the one it is deeper in, s.
const ONE_PLACE: f64 = 0.050;
/// A time this near an item's edge is inside it, s.
const EDGE: f64 = 1e-9;

/// One item by the stretch of its recording it plays.
struct Slice {
    from: f64,
    to: f64,
    item: Item,
}

/// One track's two lanes.
struct Lanes {
    /// In time order.
    source: Vec<Item>,
    recorded: ByRecording,
    edit: ByRecording,
}

/// A lane's items by recording; each in order of `from`, with the furthest
/// `to` of it and every one before.
struct ByRecording(BTreeMap<alloc::string::String, Vec<(Slice, f64)>>);

impl ByRecording {
    fn of(items: &[Item]) -> ByRecording {
        let mut out: BTreeMap<alloc::string::String, Vec<(Slice, f64)>> = BTreeMap::new();
        for item in items {
            let Some(file) = source_of(item) else { continue };
            let (a, b) = (item.content_time(item.position), item.content_time(item.end()));
            let slice = Slice {
                from: a.min(b),
                to: a.max(b),
                item: item.clone(),
            };
            out.entry(file.into()).or_default().push((slice, 0.0));
        }
        for slices in out.values_mut() {
            slices.sort_by(|(a, _), (b, _)| a.from.total_cmp(&b.from));
            let mut furthest = f64::NEG_INFINITY;
            for (slice, till) in slices {
                furthest = furthest.max(slice.to);
                *till = furthest;
            }
        }
        ByRecording(out)
    }

    /// Every item playing `content` of `file`, with where it plays it.
    fn at(&self, file: &str, content: f64) -> impl Iterator<Item = (f64, &Item)> {
        let slices = self.0.get(file).map_or(&[][..], Vec::as_slice);
        let last = slices.partition_point(|(slice, _)| slice.from <= content + EDGE);
        slices[..last]
            .iter()
            .rev()
            .take_while(move |(_, furthest)| *furthest >= content - EDGE)
            .map(move |(slice, _)| (slice.item.timeline_time(content), &slice.item))
            .filter(|(t, item)| *t >= item.position - EDGE && *t < item.end() - EDGE)
    }
}

/// A group's lanes, read once.
pub struct Playing {
    /// Each class, the tracks that say where it plays, the first first.
    order: BTreeMap<ClassLabel, Vec<usize>>,
    /// What a class no track is a source for goes by.
    any: Vec<usize>,
    tracks: Vec<Lanes>,
}

impl Lanes {
    fn of(song: &Song, track: &GroupTrack) -> Option<Lanes> {
        let lanes = track.lanes?;
        let source = song.on_lane(track.track, Some(lanes.source));
        Some(Lanes {
            recorded: ByRecording::of(&source),
            source,
            edit: ByRecording::of(&song.on_lane(track.track, Some(lanes.edit))),
        })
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
        let twins: Vec<f64> = self.recorded.at(file, content).map(|(t, _)| t).collect();
        let its = |t: f64| twins.iter().all(|twin| (at - t).abs() <= (twin - t).abs() + ONE_PLACE);
        Some(self.edit.at(file, content).filter(|(t, _)| its(*t)).collect())
    }
}

impl Playing {
    /// The lanes of every track of `group` that has them.
    #[must_use]
    pub fn of(song: &Song, group: &EditGroup) -> Playing {
        let classes: Vec<ClassLabel> = group.tracks.iter().flat_map(|t| t.classes.iter().cloned()).collect();
        Playing::for_classes(song, group, &classes)
    }

    /// The lanes that say where events of `classes` play.
    #[must_use]
    pub fn for_classes(song: &Song, group: &EditGroup, classes: &[ClassLabel]) -> Playing {
        let with_lanes: Vec<&GroupTrack> = group.tracks.iter().filter(|t| t.lanes.is_some()).collect();
        let order_of = |class: Option<&ClassLabel>| -> Vec<usize> {
            let source = |t: &&GroupTrack| class.is_some_and(|c| t.classes.contains(c));
            let own = with_lanes.iter().enumerate().filter(|(_, t)| source(t));
            let rest = with_lanes.iter().enumerate().filter(|(_, t)| !source(t));
            own.chain(rest).map(|(i, _)| i).collect()
        };
        Playing {
            order: classes.iter().map(|c| (c.clone(), order_of(Some(c)))).collect(),
            any: order_of(None),
            tracks: with_lanes.iter().filter_map(|t| Lanes::of(song, t)).collect(),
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
