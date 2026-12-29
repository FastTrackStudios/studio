//! What happened to clips.

use history::ChangeKind;
use item::Item;
use project::ProjectState;
use track::TrackId;

use crate::Change;

/// What was done to clips of one track, and to how many.
type Done = (TrackId, &'static str, usize);

pub(crate) fn changes(before: &ProjectState, after: &ProjectState, changes: &mut Vec<Change>) {
    let changed = after.items.changed_since(&before.items);
    let mut done: Vec<Done> = Vec::new();
    for id in changed.iter() {
        let (track, what) = match (before.items.get(*id), after.items.get(*id)) {
            (None, Some(now)) => (now.track, "added"),
            (Some(was), None) => (was.track, "deleted"),
            // Written again as it was: nothing a person did.
            (Some(was), Some(now)) if was == now => continue,
            (Some(was), Some(now)) => (now.track, how(was, now)),
            (None, None) => continue,
        };
        match done.iter_mut().find(|(on, how, _)| (*on, *how) == (track, what)) {
            Some((_, _, count)) => *count += 1,
            None => done.push((track, what, 1)),
        }
    }
    cut(&mut done);
    for (track, what, count) in done {
        // A track deleted takes its clips with it, and one made brings them.
        if before.tracks.get(track).is_none() || after.tracks.get(track).is_none() {
            continue;
        }
        let what = match count {
            1 => format!("1 clip {what}"),
            count => format!("{count} clips {what}"),
        };
        changes.push(Change::on(track, ChangeKind::Items, what));
    }
}

/// A clip trimmed where another was added is a clip cut in two.
fn cut(done: &mut Vec<Done>) {
    let trimmed: Vec<(TrackId, usize)> = done
        .iter()
        .filter(|(_, what, _)| *what == "trimmed")
        .map(|(track, _, count)| (*track, *count))
        .collect();
    for (track, trims) in trimmed {
        if done
            .iter()
            .any(|(on, what, count)| *on == track && *what == "added" && *count >= trims)
        {
            done.retain(|(on, what, _)| *on != track || !["trimmed", "added"].contains(what));
            done.push((track, "cut", trims));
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
