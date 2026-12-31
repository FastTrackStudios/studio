use super::*;

fn target() -> Target {
    Target {
        track: None,
        lane: None,
        seconds: 2.,
        separate: false,
        recorded: false,
    }
}

fn print() -> Prepared {
    Prepared {
        file: "Media/print.wav".into(),
        content: Content::Audio {
            seconds: 1.25,
            recorded: Some(48001. / 48000.),
            info: Default::default(),
        },
    }
}

#[test]
fn multiple_files_share_one_track_or_start_together() {
    let state = project::ProjectState::default();
    for separate in [false, true] {
        let actions = edits(&state, vec![print(), print()], Target { separate, ..target() }).unwrap();
        let next = state.apply_all(&actions).unwrap();
        let items = next.items.all();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].position, 2.);
        assert_eq!(items[1].position, if separate { 2. } else { 3.25 });
        assert_eq!(items[0].track != items[1].track, separate);
    }
}

#[test]
fn recorded_sample_overrides_cursor_and_odd_chunks_are_padded() {
    use std::io::Write;
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(b"RIFF\0\0\0\0WAVEJUNK\x01\0\0\0x\0bext\x5a\x01\0\0").unwrap();
    file.write_all(&[0; 338]).unwrap();
    file.write_all(&48001u64.to_le_bytes()).unwrap();
    file.rewind().unwrap();
    assert_eq!(reference(&mut file).unwrap(), Some(48001));
    let state = project::ProjectState::default();
    let target = Target {
        recorded: true,
        ..target()
    };
    let next = state.apply_all(&edits(&state, vec![print()], target).unwrap()).unwrap();
    assert_eq!((next.items.all()[0].position * 48000.).round(), 48001.);
    let mut missing = print();
    missing.content = Content::Audio {
        seconds: 1.,
        recorded: None,
        info: Default::default(),
    };
    assert!(edits(&state, vec![missing], target).is_err());
}

#[test]
fn midi_notes_follow_song_quarters_and_preserve_channel() {
    let bytes = b"MThd\0\0\0\x06\0\0\0\x01\x01\xe0MTrk\0\0\0\x11\0\xb2\x07\x40\0\x92\x3c\x60\x83\x60\x82\x3c\x2a\0\xff\x2f\0";
    let content = midi_file::read(bytes).unwrap();
    assert_eq!(content.events.len(), 1);
    let note = content.notes.values().next().unwrap();
    assert_eq!((note.length, note.channel, note.release), (960, 2, 42));
    let state = project::ProjectState::default();
    let file = Prepared {
        file: "Media/test.mid".into(),
        content: Content::Midi(content),
    };
    let next = state.apply_all(&edits(&state, vec![file], target()).unwrap()).unwrap();
    assert!(midi_item::MidiItem::of(&next.items.all()[0]).is_some());
    assert!(midi_file::read(b"broken").is_err());
}

#[test]
fn drops_keep_the_selected_lane_and_track() {
    let id = TrackId(7);
    let lane = comping::LaneId(9);
    let mut state = project::ProjectState::from_parts([track::Track::new(id, "Guide")], []);
    state = state
        .apply(&project::ProjectAction::Lanes(project::lanes::LaneAction {
            owner: project::lanes::Owner::Track(id),
            action: comping::CompingAction::AddLane {
                lane: comping::Lane::new(lane, "Print"),
                at: None,
            },
        }))
        .unwrap();
    let actions = edits(
        &state,
        vec![print(), print()],
        Target {
            track: Some(id),
            lane: Some(lane),
            ..target()
        },
    )
    .unwrap();
    let next = state.apply_all(&actions).unwrap();
    assert_eq!(next.items.all().len(), 2);
    assert!(next.items.all().iter().all(|clip| clip.track == id && clip.lane == Some(lane)));
}

#[test]
fn a_file_on_its_way_in_says_how_long_it_plays_and_whether_it_can() {
    // Mono, 16 bits at 48 kHz: 96,000 bytes a second.
    let mut wave = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    wave.extend(48_000_u32.to_le_bytes());
    wave.extend(96_000_u32.to_le_bytes());
    wave.extend(b"\x02\0\x10\0data");
    wave.extend(144_000_u32.to_le_bytes());
    assert_eq!(wave_seconds(&mut std::io::Cursor::new(&wave)), Some(1.5));
    assert_eq!(wave_seconds(&mut std::io::Cursor::new(&wave[..30])), None);
    let folder = tempfile::tempdir().unwrap();
    let (loops, notes) = (folder.path().join("Loop.WAV"), folder.path().join("Notes.txt"));
    std::fs::write(&loops, &wave).unwrap();
    std::fs::write(&notes, "hello").unwrap();
    let told: Vec<_> = offered(&[loops, notes])
        .into_iter()
        .map(|file| (file.name, file.seconds, file.plays))
        .collect();
    assert_eq!(
        told,
        [("Loop.WAV".to_owned(), Some(1.5), true), ("Notes.txt".to_owned(), None, false)]
    );
}

#[test]
fn a_loop_lands_at_the_songs_tempo_and_key_and_stays_on_its_beats() {
    let mut state = project::ProjectState::default();
    state.tempo.bpm = 90.;
    state = state
        .apply(
            &song_key::SongKeyAction::SetKeyChange {
                change: song_key::KeyChange {
                    at: 0.,
                    key: song_key::Key::major(2),
                },
            }
            .into(),
        )
        .unwrap();
    let mut file = print();
    // A bar at 120, in C.
    file.content = Content::Audio {
        seconds: 2.,
        recorded: None,
        info: loop_info::LoopInfo::of_name("Pluck 120bpm C.wav", 2.),
    };
    let next = state.apply_all(&edits(&state, vec![file], target()).unwrap()).unwrap();
    let clip = &next.items.all()[0];
    assert_eq!((clip.rate, clip.pitch, clip.preserve_pitch), (0.75, 2., true));
    assert!((clip.length - 60. / 90. * 4.).abs() < 1e-9, "a bar of the song: {}", clip.length);
    let faster = next
        .apply(&tempo_map::TempoAction::SetTempoAt { at: 0., bpm: 120. }.into())
        .unwrap();
    let clip = &faster.items.all()[0];
    assert!(
        (clip.length - 2.).abs() < 1e-6 && (clip.rate - 1.).abs() < 1e-6,
        "still a bar: {} at {}",
        clip.length,
        clip.rate
    );
}
