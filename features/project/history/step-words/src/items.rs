//! What happened to clips.

use std::collections::BTreeMap;

use history::ChangeKind;
use item::Item;
use project::ProjectState;
use track::TrackId;

use crate::{Change, shown};

/// What was done to clips of one track, and to how many.
struct Done {
    track: TrackId,
    what: &'static str,
    count: usize,
    /// How far they went, seconds, the least and the most: of clips moved
    /// along their own track.
    by: (f64, f64),
}

/// Clips that went as far as each other to within this, seconds, are said to
/// have gone one distance.
const ALIKE: f64 = 0.001;
/// As many clips of one track moved by less than [`A_LITTLE`] are easily
/// moved unseen.
const MANY: usize = 8;
/// Seconds.
const A_LITTLE: f64 = 1.0;

impl Done {
    /// How far all of them went, when that's one distance.
    fn distance(&self) -> Option<f64> {
        (self.what == "moved" && self.by.1 - self.by.0 < ALIKE).then_some(self.by.0)
    }
}

/// What was done to clips, a change a track; whether it slid a whole edited
/// kit, or many clips a little.
pub(crate) fn changes(before: &ProjectState, after: &ProjectState, changes: &mut Vec<Change>) -> bool {
    let changed = after.items.changed_since(&before.items);
    let mut done: BTreeMap<(TrackId, &'static str), Done> = BTreeMap::new();
    for id in changed.iter() {
        let (track, what, by) = match (before.items.get(*id), after.items.get(*id)) {
            (None, Some(now)) => (now.track, "added", 0.0),
            (Some(was), None) => (was.track, "deleted", 0.0),
            // Written again as it was: nothing a person did.
            (Some(was), Some(now)) if was == now => continue,
            (Some(was), Some(now)) => (now.track, how(was, now), now.position - was.position),
            (None, None) => continue,
        };
        let done = done.entry((track, what)).or_insert(Done {
            track,
            what,
            count: 0,
            by: (by, by),
        });
        done.count += 1;
        done.by = (done.by.0.min(by), done.by.1.max(by));
    }
    let mut done: Vec<Done> = done.into_values().collect();
    cut(&mut done);
    // A track deleted takes its clips with it, and one made brings them.
    done.retain(|done| before.tracks.get(done.track).is_some() && after.tracks.get(done.track).is_some());
    let kit = kit(after, &done);
    let slid = kit.as_ref().is_some_and(|kit| kit.whole)
        || done
            .iter()
            .any(|done| done.count >= MANY && done.distance().is_some_and(|by| by.abs() < A_LITTLE));
    if let Some(Kit { name, clips, by, .. }) = kit {
        changes.push(Change::song(
            ChangeKind::Items,
            format!("{name}: {} moved {}", counted(clips), far(by)),
        ));
        return slid;
    }
    for done in done {
        let clips = counted(done.count);
        let what = match done.distance() {
            Some(by) => format!("{clips} moved {}", far(by)),
            None => format!("{clips} {}", done.what),
        };
        changes.push(Change::on(done.track, ChangeKind::Items, what));
    }
    slid
}

fn counted(clips: usize) -> String {
    match clips {
        1 => "1 clip".to_owned(),
        clips => format!("{clips} clips"),
    }
}

/// How far, `by` seconds, and which way: "262 ms earlier", "3.5 s later".
#[must_use]
pub fn far(by: f64) -> String {
    let way = if by < 0.0 { "earlier" } else { "later" };
    let ms = by.abs() * 1000.0;
    let (amount, decimals, unit) = match ms {
        ..9.95 => (ms, 1, "ms"),
        9.95..999.5 => (ms, 0, "ms"),
        _ => (ms / 1000.0, 2, "s"),
    };
    let said = format!("{amount:.decimals$}");
    let said = if decimals > 0 {
        said.trim_end_matches('0').trim_end_matches('.')
    } else {
        &said
    };
    format!("{said} {unit} {way}")
}

/// A kit that moved.
struct Kit {
    name: String,
    clips: usize,
    /// Seconds.
    by: f64,
    /// Every clip of it, and more than one moment's.
    whole: bool,
}

/// The edited kit whose tracks all went one way in this step, when nothing
/// else was done to clips.
fn kit(after: &ProjectState, done: &[Done]) -> Option<Kit> {
    let by = done.first()?.distance()?;
    let alike = |done: &Done| done.distance().is_some_and(|its| (its - by).abs() < ALIKE);
    if done.len() < 2 || !done.iter().all(alike) {
        return None;
    }
    let moved = |track| done.iter().find(|done| done.track == track).map_or(0, |done| done.count);
    let of = |group: &editing::EditGroup| {
        // Nothing of another track went along.
        let is_its = |done: &Done| group.tracks.iter().any(|track| track.track == done.track);
        if !done.iter().all(is_its) {
            return None;
        }
        let edited = group.tracks.iter().filter_map(|track| Some((track.track, track.lanes?.edit)));
        let clips = |(track, lane)| (track, after.items.on(track).filter(|item| item.lane == Some(lane)).count());
        let there: Vec<(TrackId, usize)> = edited.map(clips).filter(|(_, count)| *count > 0).collect();
        if there.is_empty() || there.iter().any(|(track, _)| moved(*track) == 0) {
            return None;
        }
        let all = there.iter().all(|(track, count)| moved(*track) >= *count);
        Some(Kit {
            name: shown(&group.name),
            clips: done.iter().map(|done| done.count).sum(),
            by,
            whole: all && there.iter().any(|(_, count)| *count > 1),
        })
    };
    after.editing.groups().iter().find_map(of)
}

/// A clip trimmed where another was added is a clip cut in two.
fn cut(done: &mut Vec<Done>) {
    let trimmed: Vec<(TrackId, usize)> = done
        .iter()
        .filter(|done| done.what == "trimmed")
        .map(|done| (done.track, done.count))
        .collect();
    for (track, count) in trimmed {
        if done
            .iter()
            .any(|done| done.track == track && done.what == "added" && done.count >= count)
        {
            done.retain(|done| done.track != track || !["trimmed", "added"].contains(&done.what));
            let (what, by) = ("cut", (0.0, 0.0));
            done.push(Done { track, what, count, by });
        }
    }
}

/// What was done to a clip, the largest first.
fn how(was: &Item, now: &Item) -> &'static str {
    if was.track != now.track {
        "moved to another track"
    } else if was.length != now.length {
        "trimmed"
    } else if was.position != now.position {
        "moved"
    } else if was.offset != now.offset {
        "slipped"
    } else if (&was.fade_in, &was.fade_out) != (&now.fade_in, &now.fade_out) {
        "faded"
    } else if was.muted != now.muted {
        if now.muted { "muted" } else { "unmuted" }
    } else if was.stretch_markers != now.stretch_markers || was.rate != now.rate {
        "stretched"
    } else if was.pitch != now.pitch {
        "pitched"
    } else {
        "changed"
    }
}
