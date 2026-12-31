//! A track's items on a lane for each kind (audio, MIDI, lighting, video, images),
//! for a track that holds several at once: which tracks are laid out so in
//! a window, and where each kind's lane is down the row.

use std::collections::HashMap;

use item::Item;
use project::ProjectState;
use timeline::View;
use track::{TrackId, TrackKind};

/// Each track drawn by kind, and the kinds it holds, top first.
pub type KindLanes = HashMap<TrackId, Vec<String>>;

/// Where a kind's lane goes: the kinds we draw in this order, any other after.
fn order(kind: &str) -> usize {
    ["audio", "midi", "lighting", "video", "image"]
        .iter()
        .position(|known| *known == kind)
        .unwrap_or(5)
}

/// What a kind's lane says it holds.
#[must_use]
pub fn said(kind: &str) -> &str {
    match kind {
        "audio" => "Audio",
        "midi" => "MIDI",
        "lighting" => "Lighting",
        "video" => "Video",
        "image" => "Image",
        other => other,
    }
}

/// The kinds of item `track` holds, each once, in their lanes' order.
#[must_use]
pub fn held(project: &ProjectState, track: TrackId) -> Vec<String> {
    let mut kinds: Vec<String> = Vec::new();
    for item in project.items.on(track) {
        if !kinds.contains(&item.kind) {
            kinds.push(item.kind.clone());
        }
    }
    kinds.sort_by(|a, b| order(a).cmp(&order(b)).then(a.cmp(b)));
    kinds
}

/// What `track` is for: as it was said, else what it holds.
#[must_use]
pub fn kind_of(project: &ProjectState, track: TrackId) -> TrackKind {
    if let Some(kind) = project.tracks.get(track).and_then(|track| track.kind) {
        return kind;
    }
    if project.tracks.all().iter().any(|child| child.parent == Some(track)) {
        return TrackKind::Folder;
    }
    match held(project, track).as_slice() {
        [] => TrackKind::Audio,
        [one] => TrackKind::from_word(one).unwrap_or(TrackKind::Audio),
        _ => TrackKind::Mixed,
    }
}

/// The kinds `track` has a lane for in `view`. None when they share one: the
/// view says so, it holds a single kind, its take lanes show, or it's a
/// shut folder (which shows what's in it).
#[must_use]
pub fn on(project: &ProjectState, view: &View, track: TrackId) -> Option<Vec<String>> {
    let asked = project.tracks.get(track).is_some_and(|track| view.splits_kinds(track));
    if !asked || view.lanes_shown.contains(&track) || view.folded.contains(&track) {
        return None;
    }
    Some(held(project, track)).filter(|kinds| kinds.len() > 1)
}

/// Every track drawn by kind in `view`.
#[must_use]
pub fn of(project: &ProjectState, view: &View) -> KindLanes {
    project
        .tracks
        .all()
        .iter()
        .filter_map(|track| Some((track.id, on(project, view, track.id)?)))
        .collect()
}

/// Where lane `n` of `count` is in a row `height` tall: its top from the
/// row's and its height. They share the row equally.
#[must_use]
pub fn band(height: f64, count: usize, n: usize) -> (f64, f64) {
    let each = height / count.max(1) as f64;
    (each * n as f64, each)
}

/// Where `item` is down a row `1.0` tall with a lane for each of `kinds`.
#[must_use]
pub fn place(kinds: &[String], item: &Item) -> Option<(f64, f64)> {
    let n = kinds.iter().position(|kind| *kind == item.kind)?;
    Some(band(1.0, kinds.len(), n))
}

#[cfg(test)]
mod tests {
    use item::ItemId;
    use timeline::{Timeline, TimelineAction};
    use track::Track;

    use super::*;

    const PAD: TrackId = TrackId(1);
    const VOX: TrackId = TrackId(2);

    fn song() -> ProjectState {
        let item = |id, track, kind: &str| Item::new(ItemId(id), track, kind, 0.0, 4.0);
        ProjectState::from_parts(
            [Track::new(PAD, "Pad"), Track::new(VOX, "Vox")],
            [
                item(1, PAD, "lighting"),
                item(2, PAD, "midi"),
                item(3, PAD, "audio"),
                item(4, PAD, "midi"),
                item(5, VOX, "audio"),
            ],
        )
    }

    fn split(track: TrackId, split: bool) -> Timeline {
        Timeline::default()
            .apply(&TimelineAction::SplitKinds { track, split })
            .expect("a view action")
    }

    #[test]
    fn a_track_split_by_kind_has_one_lane_for_each_kind_it_holds() {
        let song = song();
        assert_eq!(on(&song, &Timeline::default().view, PAD), None, "on one lane until asked");
        assert_eq!(on(&song, &split(PAD, true).view, PAD).unwrap(), ["audio", "midi", "lighting"]);
        assert_eq!(on(&song, &split(VOX, true).view, VOX), None, "one kind needs no lanes");
    }

    #[test]
    fn a_mixed_track_is_split_until_the_window_says_not() {
        let mut song = song();
        song = song
            .apply(
                &track::TrackAction::SetTrackType {
                    id: PAD,
                    kind: Some(TrackKind::Mixed),
                }
                .into(),
            )
            .unwrap();
        assert!(on(&song, &Timeline::default().view, PAD).is_some());
        assert_eq!(on(&song, &split(PAD, false).view, PAD), None);
    }

    #[test]
    fn take_lanes_and_a_shut_folder_come_before_kinds() {
        let song = song();
        let asked = split(PAD, true);
        let takes = asked.apply(&TimelineAction::ShowLanes { track: PAD, shown: true }).unwrap();
        assert_eq!(on(&song, &takes.view, PAD), None);
        let shut = asked.apply(&TimelineAction::FoldTrack { track: PAD, folded: true }).unwrap();
        assert_eq!(on(&song, &shut.view, PAD), None);
        let again = takes.apply(&TimelineAction::SplitKinds { track: PAD, split: true }).unwrap();
        assert!(on(&song, &again.view, PAD).is_some(), "asked for again: the take lanes make way");
    }

    #[test]
    fn a_kind_never_said_is_told_from_what_the_track_holds() {
        let song = song();
        assert_eq!((kind_of(&song, PAD), kind_of(&song, VOX)), (TrackKind::Mixed, TrackKind::Audio));
        let inside = Track {
            parent: Some(VOX),
            ..Track::new(TrackId(3), "Double")
        };
        let song = song.apply(&track::TrackAction::AddTrack { track: inside }.into()).unwrap();
        assert_eq!(
            kind_of(&song, VOX),
            TrackKind::Folder,
            "a folder already holding clips keeps them and is a folder"
        );
        assert_eq!(song.items.on(VOX).count(), 1);
    }

    #[test]
    fn a_marquee_over_one_lane_takes_that_kind_only() {
        let (song, asked) = (song(), split(PAD, true));
        let lanes = crate::drag::lanes::TakeLanes::of(&song, &asked);
        let range = timeline::Range { start: 1.0, end: 2.0 };
        let taken = |rows| {
            song.items
                .on(PAD)
                .filter(|item| lanes.crossed(item, rows, range))
                .map(|item| item.id.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(taken((0.05, 0.3)), [3]);
        assert_eq!(taken((0.4, 0.6)), [2, 4]);
        assert_eq!(taken((0.0, 1.0)), [1, 2, 3, 4]);
    }
}
