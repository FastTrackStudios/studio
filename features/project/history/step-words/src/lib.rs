//! What a step of the song did, in a person's words: [`said`] compares the
//! song before it with the song after it.
//!
//! The words come from the song, not from the action that made the step: a
//! fader, a key and an agent's batch of forty actions read the same, and a
//! step says what it came to, not what was asked for. The one that needs its
//! action is a mix gone back to ([`went_back`]): a hundred settings, and what
//! was made since and left.

mod chains;
mod items;
mod strips;

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

pub use items::far;

use history::ChangeKind;
use mix_snapshot::{Snapshot, SnapshotAction};
use project::{ProjectState, lanes::Owner};
use track::{TrackId, Tracks};

/// What a step did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    /// As a person reads it: "Snare: volume -6.0 → -9.0 dB".
    pub words: String,
    /// What it changed, as the history groups it.
    pub kind: ChangeKind,
    /// The one track it changed, when it changed one.
    pub track: Option<TrackId>,
    /// It moved a whole edited kit, or many clips a little: what a slip of
    /// the hand does unseen.
    pub slid: bool,
}

/// How many different changes a step names before it counts the rest.
const NAMED: usize = 2;
/// How many tracks a change names before it counts the rest.
const TRACKS: usize = 3;

/// One change of a step, on one track or on none (the master, the song).
#[derive(Debug, Clone, PartialEq)]
struct Change {
    on: On,
    /// "volume -6.0 → -9.0 dB", "muted", "EQ added".
    what: String,
    kind: ChangeKind,
}

/// Where a change was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum On {
    Track(TrackId),
    /// Something with a name of its own: the master, the monitoring chain.
    Named(&'static str),
    /// The song as a whole.
    Song,
}

impl Change {
    fn on(track: TrackId, kind: ChangeKind, what: impl Into<String>) -> Change {
        Change {
            on: On::Track(track),
            what: what.into(),
            kind,
        }
    }

    fn song(kind: ChangeKind, what: impl Into<String>) -> Change {
        Change {
            on: On::Song,
            what: what.into(),
            kind,
        }
    }
}

/// What came of `before` to make `after`; none when nothing a person would
/// call a change did.
#[must_use]
pub fn said(before: &ProjectState, after: &ProjectState) -> Option<Said> {
    let mut changes = tracks(&before.tracks, &after.tracks);
    strips::changes(before, after, &mut changes);
    chains::changes(before, after, &mut changes);
    let slid = items::changes(before, after, &mut changes);
    rest(before, after, &mut changes);
    let kind = changes.first()?.kind;
    let mut on = changes.iter().map(|change| change.on);
    let track = match on.next() {
        Some(On::Track(track)) if on.all(|other| other == On::Track(track)) => Some(track),
        _ => None,
    };
    Some(Said {
        words: together(&changes, before, after),
        kind,
        track,
        slid,
    })
}

/// A mix gone back to by `recall`, in `after`, the song it left: its name,
/// how much newer than it there is, left as it was, and how much of it the
/// song no longer has: "Back to “Mix 1”, 2 newer tracks and 1 newer effect
/// left as they are, 1 thing missing". None for another action.
#[must_use]
pub fn went_back(after: &ProjectState, recall: &SnapshotAction) -> Option<String> {
    let SnapshotAction::RecallSnapshot { id, scope, only } = recall else {
        return None;
    };
    let snapshot = after.snapshots.get(*id)?;
    let whole = scope.is_none() && only.as_ref().is_none_or(|only| only.is_empty() || only.is_superset(&snapshot.only));
    let name = quoted(&snapshot.name);
    let mut said = if whole {
        format!("Back to {name}")
    } else {
        format!("Part of {name} put back")
    };
    let left = after.snapshots.but_safe(snapshot, after.mix());
    let left = mix_snapshot::go_back(&left, scope.as_ref(), only.as_ref(), after.mix());
    let newer = left.newer;
    let counted = [
        (newer.tracks.len(), "newer track"),
        (newer.sends.len(), "newer send"),
        (newer.effects.len(), "newer effect"),
    ];
    let counted: Vec<String> = counted
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, what)| format!("{count} {what}{}", if count == 1 { "" } else { "s" }))
        .collect();
    let list = match counted.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    };
    if !list.is_empty() {
        let as_is = if newer.len() == 1 { "left as it is" } else { "left as they are" };
        said.push_str(&format!(", {list} {as_is}"));
    }
    match after.heard_over(*id, scope.as_ref(), only.as_ref()).len() {
        0 => {}
        1 => said.push_str(", 1 control follows its automation"),
        many => said.push_str(&format!(", {many} controls follow their automation")),
    }
    match left.missing.len() {
        0 => {}
        1 => said.push_str(", 1 thing missing"),
        many => said.push_str(&format!(", {many} things missing")),
    }
    Some(said)
}

/// Tracks made, taken away, renamed and moved.
fn tracks(before: &Tracks, after: &Tracks) -> Vec<Change> {
    if before == after {
        return Vec::new();
    }
    let on = |id, what: &str| Change::on(id, ChangeKind::Track, what);
    let mut changes = Vec::new();
    for track in after.all() {
        match before.get(track.id) {
            None => changes.push(on(track.id, "track added")),
            Some(was) if was.name != track.name => changes.push(Change::on(
                track.id,
                ChangeKind::Track,
                format!("renamed from {}", quoted(&was.name)),
            )),
            Some(was) if was.parent != track.parent => changes.push(on(track.id, "moved to another folder")),
            Some(_) => {}
        }
    }
    let gone = before.all().iter().filter(|track| after.get(track.id).is_none());
    changes.extend(gone.map(|track| on(track.id, "track deleted")));
    let order = |tracks: &Tracks| tracks.all().iter().map(|track| track.id).collect::<Vec<_>>();
    if changes.is_empty() && order(before) != order(after) {
        changes.push(Change::song(ChangeKind::Track, "tracks in another order"));
    }
    changes
}

/// What isn't a strip, a chain or a clip: automation, comps, and the song's
/// own parts, each by its name.
fn rest(before: &ProjectState, after: &ProjectState, changes: &mut Vec<Change>) {
    envelopes(before, after, changes);
    comps(before, after, changes);
    comments(before, after, changes);
    snapshots(before, after, changes);
    let mut song = |changed: bool, kind, what: &str| {
        if changed {
            changes.push(Change::song(kind, what));
        }
    };
    song(before.marks != after.marks, ChangeKind::Marker, "markers changed");
    song(before.tempo != after.tempo, ChangeKind::Song, "tempo changed");
    song(before.key != after.key, ChangeKind::Song, "key changed");
    song(before.chart != after.chart, ChangeKind::Song, "chart changed");
    song(before.groups != after.groups, ChangeKind::Mix, "groups changed");
    song(before.mix_variants != after.mix_variants, ChangeKind::Mix, "mixes changed");
    song(before.note_maps != after.note_maps, ChangeKind::Items, "note names changed");
    song(before.levelers != after.levelers, ChangeKind::Mix, "vocal leveler changed");
    song(before.editing != after.editing, ChangeKind::Items, "drum edit changed");
    song(before.recording != after.recording, ChangeKind::Song, "recording settings changed");
    song(before.show != after.show, ChangeKind::Song, "light show changed");
    // The same song read again shares nothing with the one before: compared
    // by what's in it, once nothing else was found.
    if changes.is_empty() && !after.same_as(before) && after != before {
        changes.push(Change::song(ChangeKind::Song, "song settings changed"));
    }
}

/// What a person said about the mix, or took back. (An agent's comments are
/// no step.)
fn comments(before: &ProjectState, after: &ProjectState, changes: &mut Vec<Change>) {
    let mut say = |what: &str| changes.push(Change::song(ChangeKind::Song, what));
    for comment in after.comments.all().iter().filter(|comment| !comment.by.agent) {
        match before.comments.get(&comment.id) {
            None if comment.is_reply() => say("comment answered"),
            None => say("comment added"),
            Some(was) if was.text != comment.text => say("comment changed"),
            Some(_) => {}
        }
    }
    let gone = |comment: &&comment::Comment| !comment.by.agent && after.comments.get(&comment.id).is_none();
    if before.comments.all().iter().any(|comment| gone(&comment)) {
        say("comment removed");
    }
    for thread in after.comments.threads() {
        match before.comments.get(&thread.comment.id) {
            Some(was) if !was.done && thread.comment.done => say("comment done"),
            Some(was) if was.done && !thread.comment.done => say("comment opened again"),
            _ => {}
        }
    }
}

/// Mixes taken away, kept, kept again under the same name and renamed.
fn snapshots(before: &ProjectState, after: &ProjectState, changes: &mut Vec<Change>) {
    if before.snapshots == after.snapshots {
        return;
    }
    let only_in = |song: &ProjectState, other: &ProjectState| -> Vec<String> {
        let its = song.snapshots.all().filter(|(id, _)| other.snapshots.get(*id).is_none());
        its.map(|(_, snapshot)| snapshot.name.clone()).collect()
    };
    let (gone, new) = (only_in(before, after), only_in(after, before));
    // One replaced by a new one of its name is stored again, not deleted.
    let deleted = gone.iter().filter(|name| !new.contains(name));
    let mut named: Vec<String> = deleted.map(|name| format!("snapshot {} deleted", quoted(name))).collect();
    for (id, kept) in after.snapshots.all() {
        let how = match before.snapshots.get(id) {
            None if gone.contains(&kept.name) => "stored again",
            None => "stored",
            Some(was) if was.name != kept.name => "renamed",
            Some(was) if same_mix(was, kept) => continue,
            Some(_) => "stored again",
        };
        named.push(format!("snapshot {} {how}", quoted(&kept.name)));
    }
    if named.is_empty() {
        named.push("snapshots changed".to_owned());
    }
    changes.extend(named.into_iter().map(|what| Change::song(ChangeKind::Mix, what)));
}

/// Whether two hold the same mix, whichever each was taken from: one whose
/// parent is deleted has none from then on.
fn same_mix(was: &Snapshot, now: &Snapshot) -> bool {
    was == now
        || *was
            == Snapshot {
                parent: was.parent,
                ..now.clone()
            }
}

/// A take swiped in, a comp made or chosen: on the track it's on.
fn comps(before: &ProjectState, after: &ProjectState, changes: &mut Vec<Change>) {
    if before.compings == after.compings {
        return;
    }
    let differs = |owner| before.compings.get(owner) != after.compings.get(owner);
    let owners = |song: &ProjectState| song.compings.all().iter().map(|owned| owned.owner).collect::<BTreeSet<_>>();
    for owner in owners(before).union(&owners(after)).copied().filter(|owner| differs(*owner)) {
        let on = match owner {
            Owner::Track(track) => Some(track),
            Owner::Item(item) => after.items.get(item).or_else(|| before.items.get(item)).map(|item| item.track),
        };
        changes.push(Change {
            on: on.map_or(On::Song, On::Track),
            what: "comp changed".to_owned(),
            kind: ChangeKind::Items,
        });
    }
}

/// The strip whose automation it is.
fn owned(owner: automation::ModeOwner) -> On {
    match owner {
        automation::ModeOwner::Track(track) => On::Track(track),
        automation::ModeOwner::Master => On::Named("Master"),
    }
}

/// How strips' automation plays and writes: "Guitars: automation in Touch".
fn modes(before: &ProjectState, after: &ProjectState, changes: &mut Vec<Change>) {
    let (was, now) = (before.automation.modes(), after.automation.modes());
    let owners: BTreeSet<_> = was.iter().chain(now.iter()).map(|set| set.owner).collect();
    let there = |owner| match owner {
        automation::ModeOwner::Track(track) => after.tracks.get(track).is_some(),
        automation::ModeOwner::Master => true,
    };
    for owner in owners.into_iter().filter(|owner| there(*owner)) {
        let mode = now.mode_of(owner);
        if was.mode_of(owner) != mode {
            changes.push(Change {
                on: owned(owner),
                what: format!("automation in {}", mixer_view_model::modes::mode_name(mode)),
                kind: ChangeKind::Mix,
            });
        }
    }
}

/// Automation drawn, moved, added and taken away.
fn envelopes(before: &ProjectState, after: &ProjectState, changes: &mut Vec<Change>) {
    if before.automation == after.automation {
        return;
    }
    modes(before, after, changes);
    let mut push = |song: &ProjectState, envelope: &automation::Envelope, how: &str| {
        let what = format!("{} automation {how}", timeline_view_model::envelope_name(song, &envelope.target));
        let on = automation::mode_owner_of(&envelope.target)
            .or_else(|| song.mode_owner(&envelope.target))
            .map_or(On::Song, owned);
        changes.push(Change {
            on,
            what,
            kind: ChangeKind::Mix,
        });
    };
    for envelope in after.automation.envelopes() {
        match before.automation.get(envelope.id) {
            None => push(after, envelope, "added"),
            Some(was) if was.points != envelope.points => push(after, envelope, "changed"),
            Some(was) if was.bypassed != envelope.bypassed => push(after, envelope, if envelope.bypassed { "off" } else { "on" }),
            Some(_) => {}
        }
    }
    for envelope in before.automation.envelopes() {
        if after.automation.get(envelope.id).is_none() && before.has_target(&envelope.target) && after.has_target(&envelope.target) {
            push(before, envelope, "deleted");
        }
    }
}

/// The changes as one line: the same change on several tracks once, with
/// their names, and what's left counted.
fn together(changes: &[Change], before: &ProjectState, after: &ProjectState) -> String {
    let mut lines: Vec<(&str, Vec<On>)> = Vec::new();
    for change in changes {
        match lines.iter_mut().find(|(what, _)| *what == change.what) {
            Some((_, on)) if on.contains(&change.on) => {}
            Some((_, on)) => on.push(change.on),
            None => lines.push((&change.what, vec![change.on])),
        }
    }
    let name = |on: &On| match on {
        On::Track(track) => {
            let there = after.tracks.get(*track).or_else(|| before.tracks.get(*track));
            there.map_or_else(|| "A track".to_owned(), |track| shown(&track.name))
        }
        On::Named(name) => (*name).to_owned(),
        On::Song => String::new(),
    };
    let more = lines.len().saturating_sub(NAMED);
    let mut said = Vec::new();
    let mut last: Option<&[On]> = None;
    for (what, on) in lines.iter().take(NAMED) {
        // The same track again isn't named again.
        if last == Some(on.as_slice()) || on == &[On::Song] {
            said.push((*what).to_owned());
        } else {
            said.push(format!("{}: {what}", listed(on.iter().map(name).collect())));
        }
        last = Some(on);
    }
    let line = said.join(", ");
    match more {
        0 => sentence(line),
        1 => sentence(format!("{line} and 1 more change")),
        more => sentence(format!("{line} and {more} more changes")),
    }
}

/// "Kick", "Kick and Snare", "Kick, Snare, Hat and 4 more".
fn listed(names: Vec<String>) -> String {
    let more = names.len().saturating_sub(TRACKS);
    if more > 0 {
        return format!("{} and {more} more", names[..TRACKS].join(", "));
    }
    match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// A line starts with a capital.
fn sentence(line: String) -> String {
    let mut letters = line.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => line,
    }
}

/// A track's name, or what one without a name is called.
fn shown(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() { "A track".to_owned() } else { name.to_owned() }
}

fn quoted(name: &str) -> String {
    if name.trim().is_empty() {
        "no name".to_owned()
    } else {
        format!("\u{201c}{}\u{201d}", name.trim())
    }
}
