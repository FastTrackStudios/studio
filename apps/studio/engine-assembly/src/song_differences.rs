//! What one version of a song has otherwise than another, in the words a
//! person mixing it would use: a line a track, its fader first.

use std::collections::BTreeMap;

use effect_chains::Owner;
use item::ItemId;
use mixer::Strip;
use project::ProjectState;
use track::TrackId;

/// What `theirs` has otherwise than `mine`, a line for each track in the
/// order they stand in, then the song's own things.
#[must_use]
pub(crate) fn differences(mine: &ProjectState, theirs: &ProjectState) -> Vec<String> {
    let mut said = Vec::new();
    let clips = changed_items(mine, theirs);
    for track in theirs.tracks.all() {
        let Some(was) = mine.tracks.get(track.id) else {
            said.push(format!("{}: a track more", track.name));
            continue;
        };
        let mut parts = Vec::new();
        if was.name != track.name {
            parts.push(format!("was {}", was.name));
        }
        strip(&mine.mixer.strip(track.id), &theirs.mixer.strip(track.id), &mut parts);
        let effects = |song: &ProjectState, owner| song.effects.chain(owner).cloned();
        if [Owner::Track(track.id), Owner::Input(track.id)]
            .into_iter()
            .any(|owner| effects(mine, owner) != effects(theirs, owner))
        {
            parts.push("effects".into());
        }
        match clips.get(&track.id) {
            Some(1) => parts.push("1 clip".into()),
            Some(count) => parts.push(format!("{count} clips")),
            None => {}
        }
        let envelopes = |song: &ProjectState| {
            let of_it = song.automation.envelopes().iter();
            of_it
                .filter(|envelope| automation::track_of(&envelope.target) == Some(track.id))
                .cloned()
                .collect::<Vec<_>>()
        };
        if envelopes(mine) != envelopes(theirs) {
            parts.push("automation".into());
        }
        if mine.compings.get(project::lanes::Owner::Track(track.id)) != theirs.compings.get(project::lanes::Owner::Track(track.id)) {
            parts.push("takes".into());
        }
        if parts.is_empty() && was != track {
            parts.push("track settings".into());
        }
        if !parts.is_empty() {
            said.push(format!("{}: {}", track.name, parts.join(", ")));
        }
    }
    for track in mine.tracks.all().iter().filter(|track| theirs.tracks.get(track.id).is_none()) {
        said.push(format!("{}: not there", track.name));
    }
    let mut master = Vec::new();
    strip(&mine.mixer.master, &theirs.mixer.master, &mut master);
    if mine.effects.chain(Owner::Master) != theirs.effects.chain(Owner::Master) {
        master.push("effects".into());
    }
    if !master.is_empty() {
        said.push(format!("Master: {}", master.join(", ")));
    }
    for (differs, what) in [
        (mine.tempo != theirs.tempo, "Tempo"),
        (mine.marks != theirs.marks, "Markers and sections"),
        (mine.routing != theirs.routing, "Sends and outputs"),
        (mine.groups != theirs.groups, "Groups"),
        (mine.snapshots != theirs.snapshots, "Mix snapshots"),
        (mine.chart != theirs.chart || mine.key != theirs.key, "Chart and key"),
        (mine.editing != theirs.editing, "Drum hits and edit groups"),
        (mine.show != theirs.show, "Lights"),
    ] {
        if differs {
            said.push(what.into());
        }
    }
    if said.is_empty() {
        said.push("Settings of the song".into());
    }
    said
}

/// What was changed both `here` and `there` since `base`: a track by its
/// name, or one of the song's own things.
#[must_use]
pub(crate) fn changed_in_both(base: &ProjectState, here: &ProjectState, there: &ProjectState) -> Vec<String> {
    let changed = |song: &ProjectState| -> Vec<String> {
        if song == base {
            return Vec::new();
        }
        let lines = differences(base, song).into_iter();
        lines
            .map(|line| line.split_once(": ").map_or(line.clone(), |(whose, _)| whose.to_owned()))
            .collect()
    };
    let there = changed(there);
    changed(here).into_iter().filter(|whose| there.contains(whose)).collect()
}

fn strip(mine: &Strip, theirs: &Strip, parts: &mut Vec<String>) {
    if mine == theirs {
        return;
    }
    let here = parts.len();
    if mine.gain != theirs.gain {
        parts.push(format!("fader {} → {} dB", decibels(mine.gain), decibels(theirs.gain)));
    }
    if mine.pan != theirs.pan {
        parts.push("pan".into());
    }
    if mine.muted != theirs.muted {
        parts.push(if theirs.muted { "muted" } else { "not muted" }.into());
    }
    if parts.len() == here {
        parts.push("mixer settings".into());
    }
}

fn decibels(gain: f64) -> String {
    if gain <= 0.0 {
        "−∞".into()
    } else {
        format!("{:.1}", 20.0 * gain.log10()).replace('-', "−")
    }
}

/// How many clips of each track aren't the same in both.
fn changed_items(mine: &ProjectState, theirs: &ProjectState) -> BTreeMap<TrackId, usize> {
    let of =
        |song: &ProjectState| -> BTreeMap<ItemId, item::Item> { song.items.all().iter().map(|item| (item.id, item.clone())).collect() };
    let (was, is) = (of(mine), of(theirs));
    let mut count = BTreeMap::new();
    for (id, item) in &is {
        if was.get(id) != Some(item) {
            *count.entry(item.track).or_default() += 1;
        }
    }
    for (id, item) in &was {
        if !is.contains_key(id) {
            *count.entry(item.track).or_default() += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use mixer::MixerAction;
    use project::ProjectAction;
    use track::{Track, TrackAction};

    use super::*;

    #[test]
    fn a_line_a_track_with_its_fader_in_decibels() {
        let mine = ProjectState::from_parts(
            [
                Track::new(TrackId(1), "Kick"),
                Track::new(TrackId(2), "Vocal"),
                Track::new(TrackId(3), "Old"),
            ],
            [],
        );
        let fader = |id: u64, gain| {
            ProjectAction::from(MixerAction::SetVolume {
                id: TrackId(id).into(),
                gain,
            })
        };
        let theirs = mine
            .apply_all(&[
                fader(2, 0.5),
                TrackAction::RemoveTrack { id: TrackId(3) }.into(),
                TrackAction::AddTrack {
                    track: Track::new(TrackId(4), "Choir"),
                }
                .into(),
            ])
            .unwrap();
        assert_eq!(
            differences(&mine, &theirs),
            ["Vocal: fader 0.0 → −6.0 dB", "Choir: a track more", "Old: not there"]
        );
        assert_eq!(decibels(0.0), "−∞");
    }
}
