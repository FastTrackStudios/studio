use super::*;

/// A song with no reference: one track of drums.
fn stems() -> ProjectState {
    serde_json::from_value(serde_json::json!({
        "tracks": [{"id": 1, "name": "Drums"}],
        "items": [{"id": 1, "track": 1, "kind": "audio", "position": 0, "length": 1.0, "data": {"source": "a.wav"}}]
    }))
    .unwrap()
}

/// A song as the setlists have them: a muted `Reference` folder (its
/// track tagged as old Studio did), a drum folder, the guide, a vocal bus,
/// a lone top-level `reference` track, and a lighting track. Each track
/// but the folders holds one item of `kind` (lighting's a lighting item).
fn band() -> ProjectState {
    let tracks = [
        (1, "Reference", None),
        (2, "SONG REFERENCE Reference +G:REFERENCE", Some(1)),
        (3, "Drums", None),
        (4, "Kick", Some(3)),
        (5, "Guide", None),
        (6, "Click", Some(5)),
        (7, "Vocal Bus", None),
        (8, "Lead", Some(7)),
        (9, " reference ", None),
        (10, "Lights", None),
    ];
    let items: Vec<serde_json::Value> = [(2, "audio"), (4, "audio"), (6, "audio"), (8, "midi"), (9, "audio"), (10, "lighting")]
        .into_iter()
        .map(|(track, kind)| serde_json::json!({"id": track, "track": track, "kind": kind, "position": 0, "length": 1.0, "data": {"source": format!("{track}.wav")}}))
        .collect();
    let tracks: Vec<serde_json::Value> = tracks
        .into_iter()
        .map(|(id, name, parent)| serde_json::json!({"id": id, "name": name, "parent": parent}))
        .collect();
    let project: ProjectState = serde_json::from_value(serde_json::json!({"tracks": tracks, "items": items})).unwrap();
    // The reference folder muted, as the sessions save it.
    project
        .apply(&ProjectAction::Mixer(MixerAction::SetMute {
            id: StripId::Track(TrackId(1)),
            muted: true,
        }))
        .unwrap()
}

fn sounds(kind: &str) -> bool {
    matches!(kind, "audio" | "midi")
}

#[test]
fn the_reference_tracks_are_named_or_tagged_or_in_a_reference_folder() {
    assert_eq!(reference_tracks(&band()), [1, 2, 9].map(TrackId).into_iter().collect());
    assert!(reference_tracks(&stems()).is_empty());
}

#[test]
fn heard_by_reference_only_the_references_sound_unmuted_and_nothing_else_is_there_to_load() {
    let project = band();
    let heard = heard_by_reference(&project, sounds, false).expect("it has a reference");
    let on: Vec<(u64, String)> = heard.items.all().iter().map(|item| (item.track.0, item.kind.clone())).collect();
    assert_eq!(
        on,
        [(2, "audio".to_string()), (9, "audio".to_string()), (10, "lighting".to_string())],
        "the stems, the guide and the MIDI left out; the lights kept"
    );
    assert!(
        !heard.mixer.strip(TrackId(1)).muted,
        "the reference folder heard though the session mutes it"
    );
    assert!(project.mixer.strip(TrackId(1)).muted, "the session itself unchanged");
    assert_eq!(
        (heard.tracks.clone(), heard.marks.clone()),
        (project.tracks.clone(), project.marks.clone()),
        "tracks and markers as they were"
    );
    // No reference, or one with nothing to hear: the song as its session says.
    assert_eq!(heard_by_reference(&stems(), sounds, false), None);
    let silent = ProjectState {
        items: Items::from_items(project.items.all().iter().filter(|item| ![2, 9].contains(&item.track.0)).cloned()),
        ..project
    };
    assert_eq!(heard_by_reference(&silent, sounds, false), None);
}

#[test]
fn without_its_sound_only_what_makes_none_is_left_whatever_the_song_has() {
    for (project, left) in [(band(), vec![(10, "lighting".to_string())]), (stems(), vec![])] {
        let heard = without_its_sound(&project, sounds);
        let on: Vec<(u64, String)> = heard.items.all().iter().map(|item| (item.track.0, item.kind.clone())).collect();
        assert_eq!(on, left);
        assert!(heard.effects == Default::default());
        assert_eq!((heard.tracks.clone(), heard.marks.clone()), (project.tracks, project.marks));
    }
}

#[test]
fn with_the_guide_its_click_is_heard_too_and_still_no_stem() {
    assert_eq!(
        guide_tracks(&band()),
        [5, 6].map(TrackId).into_iter().collect(),
        "the Guide folder and the Click in it"
    );
    let heard = heard_by_reference(&band(), sounds, true).expect("it has a reference");
    let on: Vec<u64> = heard.items.all().iter().map(|item| item.track.0).collect();
    assert_eq!(on, [2, 6, 9, 10], "the references, the click, the lights");
}

fn keyed(key: Option<Key>) -> ProjectState {
    let set = |key| {
        ProjectAction::SongKey(SongKeyAction::SetKeyChange {
            change: KeyChange { at: 0.0, key },
        })
    };
    key.map_or_else(ProjectState::default, |key| {
        ProjectState::default().apply(&set(key)).expect("a key")
    })
}

#[test]
fn the_key_moves_from_the_session_s_key_or_the_song_s() {
    let in_e = keyed(Some(Key::major(4)));
    assert_eq!(key_actions(&in_e, None, Key::major(4)), vec![], "already in it");
    assert_eq!(
        key_actions(&in_e, None, Key::major(2)),
        vec![ProjectAction::SongKey(SongKeyAction::ChangeSongKey { root: 2, sharps: false })]
    );
    let keyless = keyed(None);
    assert_eq!(key_actions(&keyless, None, Key::major(2)), vec![], "nothing to move from");
    assert_eq!(key_actions(&keyless, Some(Key::major(4)), Key::major(2)).len(), 2);
    // Played: in the key, and as it is when there's nothing to move from.
    assert_eq!(in_key(&in_e, None, Key::major(2)).key.key(), Some(Key::major(2)));
    assert_eq!(in_key(&keyless, None, Key::major(2)), keyless);
}

#[test]
fn the_set_entry_moves_both_chart_representations_without_changing_the_file() {
    let song = keyed(Some(Key::major(0)));
    let source = "#C 120bpm 4/4\n\nVS 4\nC\nF\nG\nC\n";
    let mut legacy = song.clone();
    legacy.chart.text = Some(source.to_owned());
    let text = "#D 120bpm 4/4\n\nVS 4\nD\nG\nA\nD\n";
    assert_eq!(in_key(&legacy, None, Key::major(2)).chart.text.as_deref(), Some(text));
    assert_eq!(legacy.chart.text.as_deref(), Some(source));

    let edits = session_chart::edit(&song, &chart::ChartAction::SetChartText { text: source.into() }).unwrap();
    let typed = song.apply_all(&edits).unwrap();
    let shifted = in_key(&typed, Some(Key::major(0)), Key::major(2));
    assert_eq!(shifted.key.key(), Some(Key::major(2)));
    assert_eq!(shifted.marks, typed.marks);
    assert_eq!(shifted.tempo, typed.tempo);
    assert_eq!(
        session_chart::text_of(&shifted, shifted.chart.document.as_ref().unwrap()).trim(),
        text.trim()
    );
    assert!(chart_editing::chart_text(&shifted, "Test").unwrap().contains("\nD\nG\nA\nD"));
    assert_eq!(
        session_chart::text_of(&typed, typed.chart.document.as_ref().unwrap()).trim(),
        source.trim()
    );
}
