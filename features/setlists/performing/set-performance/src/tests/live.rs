//! Stems, a pad and a tempo nudged, over the song (#1011): the performer
//! over the transport's own rule, a block at a time.

use setlist::{PerformAction as Act, StemMix, Transition, When};

use super::{
    within::{Band, SECOND},
    *,
};

fn tracked(names: &[&str]) -> ProjectState {
    let mut project = serde_json::to_value(session(24.0, None)).unwrap();
    let tracks: Vec<_> = (1..)
        .zip(names)
        .map(|(id, name)| serde_json::json!({"id": id, "name": name}))
        .collect();
    project["tracks"] = serde_json::json!(tracks);
    serde_json::from_value(project).unwrap()
}

fn stem(stem: &str, muted: bool, trim_tenths_db: i16) -> StemMix {
    StemMix {
        stem: stem.into(),
        muted,
        trim_tenths_db,
    }
}

#[test]
fn stems_muted_and_trimmed_are_heard_and_kept_with_the_entry_and_never_the_song() {
    let (performer, engine) = sunday();
    engine.room().sessions.insert("/One".into(), tracked(&["Keys", "BGVs"]));
    open(&performer);
    let song = engine.project();
    let act = |action| performer.perform(action);
    let mute = |stem: &str, muted| Act::SetStemMute { stem: stem.into(), muted };
    let level = |stem: &str, db| Act::SetStemLevel { stem: stem.into(), db };
    act(mute("keys ", true)).unwrap();
    act(level("BGVs", -3.04)).unwrap();
    act(level("Keys", 2.0)).unwrap();
    let now = [stem("keys", true, 20), stem("BGVs", false, -30)];
    assert_eq!(engine.room().stems, now);
    assert_eq!(performer.performance().unwrap().stems, now);
    let kept = |performer: &Performer<FakeEngine>| {
        let set = performer.store.resolve(id()).unwrap().setlist;
        plan_of(set.entry(EntryId(2)).unwrap()).unwrap().stems.clone()
    };
    assert_eq!(kept(&performer), now);
    assert_eq!(engine.project(), song, "the song is as it was");
    // As the song has it is no mix of its own.
    act(mute("Keys", false)).unwrap();
    act(level("Keys", 0.0)).unwrap();
    assert_eq!(kept(&performer), [stem("BGVs", false, -30)]);
    // Another song has its own; back, they're there again.
    act(Act::NextSong).unwrap();
    assert!(engine.room().stems.is_empty() && performer.performance().unwrap().stems.is_empty());
    act(Act::PreviousSong).unwrap();
    assert_eq!(engine.room().stems, [stem("BGVs", false, -30)]);
    act(Act::ResetStems).unwrap();
    assert!(engine.room().stems.is_empty() && kept(&performer).is_empty());
    let drums = act(mute("Drums", true)).unwrap_err();
    assert_eq!(drums, PerformError::NoSuchStem { stem: "Drums".into() });
    assert_eq!(act(level("Keys", 13.0)), Err(PerformError::LevelOutOfRange { db: 13.0 }));
    assert_eq!(act(level("Keys", f64::NAN)).is_err(), true);
    // Edited in the setlist while it's open: heard so.
    let stems = vec![stem("Keys", true, 0)];
    performer
        .store
        .execute(SetlistAction::SetEntryStems {
            setlist: id(),
            entry: EntryId(2),
            stems: stems.clone(),
        })
        .unwrap();
    performer.take_edits().unwrap();
    assert_eq!(
        (engine.room().stems.clone(), performer.performance().unwrap().stems),
        (stems.clone(), stems)
    );
    // So are its synths' patches, until another song is come to.
    let patches = vec![setlist::PatchOverride {
        track: "Keys".into(),
        channel: None,
        bank: Some(1),
        program: 12,
    }];
    let set = SetlistAction::SetEntryPatches {
        setlist: id(),
        entry: EntryId(2),
        patches: patches.clone(),
    };
    performer.store.execute(set).unwrap();
    performer.take_edits().unwrap();
    assert_eq!(engine.room().patches, patches);
    // And its place on the show's timecode: at once for the song that's open,
    // else from where it lands.
    let hour = "02:00:00:00".parse().unwrap();
    let set = SetlistAction::SetEntryTimecode {
        setlist: id(),
        entry: EntryId(2),
        timecode: Some(hour),
    };
    performer.store.execute(set).unwrap();
    performer.take_edits().unwrap();
    assert_eq!(engine.room().timecode, Some((hour, false)));
    performer.perform(PerformAction::GoToSong { entry: EntryId(3) }).unwrap();
    assert!(engine.room().patches.is_empty());
    assert_eq!(engine.room().timecode, None);
    performer.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
    assert_eq!(engine.room().patches, patches);
    assert_eq!(engine.room().timecode, Some((hour, true)));
}

/// The playhead's speed on each frame it went by at another than one.
fn speeds(band: &Band) -> (f64, f64) {
    let head = band.engine.playhead().unwrap();
    (head.rate, head.seconds)
}

#[test]
fn a_nudge_lands_on_the_next_bar_line_changes_no_song_and_goes_with_it() {
    let mut band = Band::playing_at(5.0);
    let song = band.engine.project();
    band.perform(Act::NudgeTempo { percent: 5.0 });
    assert_eq!(band.performer.performance().unwrap().nudge_percent, 5.0);
    band.roll(0.9);
    assert_eq!(speeds(&band).0, 1.0, "not before the bar");
    band.roll(1.1);
    // To the bar at 6 s at its own speed, then 5 % faster: to the frame.
    let clock = band.engine.playhead().unwrap().clock;
    let place = *band.played.last().unwrap() as f64 / SECOND as f64;
    let to_the_bar = band.played.iter().filter(|at| **at < 6 * SECOND as i64).count();
    let since = (band.played.len() - to_the_bar - 1) as f64 / SECOND as f64;
    assert!(
        (place - (6.0 + since * 1.05)).abs() < 2.0 / SECOND as f64,
        "{place} {since} {clock}"
    );
    assert_eq!(speeds(&band).0, 1.05);
    assert_eq!(band.engine.project(), song);
    // Asked again before it lands: the last.
    band.perform(Act::NudgeTempo { percent: -4.0 });
    band.perform(Act::ResetTempo);
    band.roll(2.0);
    assert_eq!(speeds(&band).0, 1.0);
    // A move of the song's own on that bar comes first, then the nudge.
    band.perform(Act::NextSection { when: When::EndOfBar });
    band.perform(Act::NudgeTempo { percent: 2.0 });
    band.roll(2.1);
    assert_eq!((band.performer.performance().unwrap().queued, speeds(&band).0), (None, 1.0));
    band.roll(2.0);
    assert_eq!(speeds(&band).0, 1.02);
    // The next song is at its own speed.
    band.perform(Act::NextSong);
    band.roll(0.1);
    assert_eq!((speeds(&band).0, band.performer.performance().unwrap().nudge_percent), (1.0, 0.0));
    assert_eq!(
        band.refused(Act::NudgeTempo { percent: 11.0 }),
        PerformError::NudgeOutOfRange { percent: 11.0 }
    );
}

#[test]
fn a_song_nudged_hands_over_on_the_frame_it_ends_at_that_speed() {
    let mut band = Band::playing_at(20.5);
    band.perform(Act::SetLive { on: true });
    band.perform(Act::NudgeTempo { percent: 10.0 });
    let started = band.engine.playhead().unwrap();
    band.roll(3.4);
    // To the bar at 22 s as it is, then its last 2 s in 1.8182.
    let to_the_end = (22.0 - started.seconds + 2.0 / 1.1) * SECOND as f64;
    let since = band.performer.lock().set.playing.unwrap().since;
    assert!((since as f64 - started.clock as f64 - to_the_end).abs() <= 2.0, "{since}");
    assert_eq!(current(&band.performer), 3);
    assert_eq!(speeds(&band).0, 1.0);
}

/// A folder on this disk holding the first song, its pad beside it.
fn with_a_pad(transition: Transition) -> (tempfile::TempDir, Band) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Pads")).unwrap();
    for name in ["A.wav", "E pad.wav", "Notes.txt"] {
        std::fs::write(dir.path().join("Pads").join(name), "").unwrap();
    }
    let band = Band::new();
    let set = |action| band.performer.store.execute(action).unwrap();
    // One is in E.
    set(SetlistAction::SetEntryPad {
        setlist: id(),
        entry: EntryId(2),
        pad: song::RelativePath::new("Pads").ok(),
    });
    set(SetlistAction::SetEntryTransition {
        setlist: id(),
        entry: EntryId(2),
        transition,
    });
    band.perform(Act::OpenSetlist { setlist: id(), from: None });
    let place = dir.path().join("Songs/One");
    std::fs::create_dir_all(&place).unwrap();
    {
        let mut room = band.engine.room();
        let (open, project) = room.open.as_mut().unwrap();
        *open = place.display().to_string();
        let project = project.clone();
        room.sessions.insert(place.display().to_string(), project);
    }
    let mut inner = band.performer.lock();
    let found = &mut inner.resolved.as_mut().unwrap().availability[1];
    let Availability::Here { folder, .. } = found else {
        panic!("{found:?}")
    };
    *folder = place.display().to_string();
    drop(inner);
    (dir, band)
}

#[test]
fn a_pad_rises_under_the_last_bar_and_falls_on_the_next_songs_first() {
    let (dir, mut band) = with_a_pad(Transition::Pad { fade_ms: 1_500 });
    band.perform(Act::PlaySetlist);
    band.perform(Act::SetLive { on: true });
    band.engine.room().transport(TransportAction::SeekNow { seconds: 20.0 }).unwrap();
    {
        // As an engine that goes by the transport has it.
        let mut inner = band.performer.lock();
        let performance = inner.stage.performance.clone().unwrap();
        band.performer.queue_again(&mut inner, &performance).unwrap();
    }
    band.roll(1.0);
    let head = band.engine.playhead().unwrap();
    let rises = head.clock + ((22.0 - head.seconds) * SECOND as f64).round() as u64;
    assert!(band.engine.room().pads.is_empty() && !band.performer.performance().unwrap().pad.on);
    band.roll(1.5);
    let pad = dir.path().join("Pads/E pad.wav");
    assert_eq!(
        band.engine.room().pads,
        [format!("{} at {rises} over {}", pad.display(), 2 * SECOND)]
    );
    assert!(band.performer.performance().unwrap().pad.on);
    band.roll(2.0);
    assert_eq!(current(&band.performer), 3, "rolled on");
    let fell = band.engine.room().pads[1..].join(", ");
    let at: u64 = fell.split(' ').nth(2).unwrap().parse().unwrap();
    assert_eq!(fell, format!("off at {at} over {}", SECOND * 3 / 2));
    let ends = rises + 2 * SECOND;
    assert!((ends..ends + SECOND / 20).contains(&at), "{at}, not {ends}");
    assert!(!band.performer.performance().unwrap().pad.on);
}

#[test]
fn a_pad_started_by_hand_is_stopped_by_hand_and_one_without_a_file_says_so() {
    let (_dir, mut band) = with_a_pad(Transition::Stop);
    band.perform(Act::PlaySetlist);
    band.perform(Act::StartPad);
    band.perform(Act::NextSong);
    band.roll(1.0);
    assert!(band.performer.performance().unwrap().pad.on, "it carries into the next");
    assert_eq!(band.refused(Act::StartPad), PerformError::NoPad, "which has none of its own");
    band.perform(Act::StopPad { fade_ms: 500 });
    assert_eq!(band.engine.room().pads[1..], [format!("off at 0 over {}", SECOND / 2)]);
    assert_eq!(band.refused(Act::StopPad { fade_ms: 0 }), PerformError::NoPad);
    assert_eq!(
        band.refused(Act::SetPadLevel { db: -61.0 }),
        PerformError::LevelOutOfRange { db: -61.0 }
    );
}
