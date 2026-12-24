//! The base out of plain projects, as the sessions hold them.

use super::*;

/// A song of a reference folder and its child, drums, a click, a stray
/// " reference " track and lights; Intro 0–4 s and Verse 4–12 s on the
/// ruler, and a song-long region on another lane.
fn song() -> ProjectState {
    let tracks = [
        (1, "Reference", None),
        (2, "SONG REFERENCE Reference +G:REFERENCE", Some(1)),
        (3, "Drums", None),
        (5, "Click", None),
        (9, " reference ", None),
        (10, "Lights", None),
    ];
    let items = [
        (2, "audio", 3.0, false),
        (9, "audio", 0.0, false),
        (9, "audio", 50.0, true),
        (3, "audio", 0.0, false),
        (5, "audio", 0.0, false),
        (10, "lighting", 0.0, false),
    ];
    let tracks: Vec<serde_json::Value> = tracks
        .into_iter()
        .map(|(id, name, parent)| serde_json::json!({"id": id, "name": name, "parent": parent}))
        .collect();
    let items: Vec<serde_json::Value> = items
        .into_iter()
        .enumerate()
        .map(|(n, (track, kind, at, muted))| serde_json::json!({"id": n + 1, "track": track, "kind": kind, "position": at, "length": 12.0, "muted": muted, "data": {"source": format!("{track}-{n}.wav")}}))
        .collect();
    let regions = serde_json::json!([
        {"id": 1, "start": 0.0, "end": 60.0, "name": "SONG", "lane": 0},
        {"id": 2, "start": 0.0, "end": 4.0, "name": "Intro", "lane": 1, "color": 0xff0000},
        {"id": 3, "start": 4.0, "end": 12.0, "name": "Verse", "lane": 1},
    ]);
    serde_json::from_value(serde_json::json!({"tracks": tracks, "items": items, "marks": {"regions": regions}})).expect("a project")
}

#[test]
fn the_base_is_the_songs_sections_tempo_and_reference_clips_in_time_order() {
    let project = song();
    let base = base_of(&project);
    assert_eq!(
        base.sections
            .iter()
            .map(|s| (s.name.as_str(), s.colour, s.start, s.end))
            .collect::<Vec<_>>(),
        [("Intro", Some(0xff0000), 0.0, 4.0), ("Verse", None, 4.0, 12.0)]
    );
    assert_eq!(
        base.reference.iter().map(|r| (r.source.as_str(), r.at)).collect::<Vec<_>>(),
        [("9-1.wav", 0.0), ("2-0.wav", 3.0)],
        "the reference tracks' audio, a muted clip left out; not the drums or the click"
    );
    assert_eq!(base.tempo, project.tempo);
    assert_eq!((base.start, base.end), (0.0, project.end()));
}

#[test]
fn a_song_with_no_reference_track_has_no_reference() {
    let base = base_of(&ProjectState::default());
    assert!(base.reference.is_empty() && base.sections.is_empty());
    assert_eq!(base.length(), 0.0);
}

#[test]
fn the_service_answers_the_open_songs_base() {
    let project = project::FakeProject::new();
    project.on_state(song);
    let bases = ProjectBases::new(project);
    assert_eq!(bases.base(), base_of(&song()));
}
