//! The song played with no card: the callback's end of the ring taken by hand.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::SystemTime;

use audio_item::AudioItem;
use item::{ItemAction, ItemId};
use setlist::Hearing;
use signal_assembly::{Beside, InKey, beside};
use track::{Track, TrackAction, TrackId};

use super::*;

const RATE: u32 = 48_000;

/// A song of `seconds`: a tone on one track, a louder one on its reference.
fn session(folder: &Path, seconds: f64) -> PathBuf {
    std::fs::create_dir_all(folder.join("Media")).expect("the media folder");
    let mut state = ProjectState::default();
    for (n, name, level) in [(1, "Drums", 0.2_f64), (2, "Reference", 0.4)] {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut wav = hound::WavWriter::create(folder.join(format!("Media/{name}.wav")), spec).expect("a WAV");
        for at in 0..(seconds * f64::from(RATE)) as u32 {
            let turned = f64::from(at) / f64::from(RATE) * 440.0 * std::f64::consts::TAU;
            wav.write_sample((turned.sin() * level) as f32).expect("written");
        }
        wav.finalize().expect("finished");
        let actions = [
            TrackAction::AddTrack {
                track: Track::new(TrackId(n), name),
            }
            .into(),
            ItemAction::AddItem {
                item: AudioItem::new(format!("Media/{name}.wav")).item(ItemId(n), TrackId(n), 0.0, seconds),
            }
            .into(),
        ];
        state = state.apply_all(&actions).expect("the song takes it");
    }
    let file = folder.join("Song.session");
    std::fs::write(&file, session_text::to_text(&state)).expect("the session is written");
    file
}

fn player() -> (EngineSong, Beside) {
    let feed = Feed::default();
    let (filler, played) = beside(RATE, RATE as usize / 2);
    feed.give(filler);
    (feed.player(Arc::new(|| Ok(Held::new(())))), played)
}

fn asked(session: &Path, from: f64, hear: Hearing) -> Asked {
    Asked {
        entry: EntryId(7),
        session: session.to_owned(),
        from,
        part: (0.0, None),
        hear,
        key: None,
    }
}

/// Blocks of the card's, silent rigs under them, until `done` says of one
/// that it's enough.
fn until(card: &mut Beside, what: &str, mut done: impl FnMut(f32) -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let (mut left, mut right) = ([0.0; 128], [0.0; 128]);
        card.add(&mut left, &mut right);
        if done(left.iter().fold(0.0, |peak, sample| sample.abs().max(peak))) {
            return;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::yield_now();
    }
}

/// Every file under `folder`: its size and when it was written.
fn files(folder: &Path) -> BTreeMap<PathBuf, (u64, SystemTime)> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(folder).expect("the folder").flatten() {
        let about = entry.metadata().expect("its size");
        if about.is_dir() {
            found.extend(files(&entry.path()));
        } else {
            found.insert(entry.path(), (about.len(), about.modified().expect("its time")));
        }
    }
    found
}

/// The song from its start as the card hears it, `seconds` of it, all
/// rendered first: nothing is late, however busy the machine.
fn played_whole(song: Asked, seconds: u32) -> Vec<f32> {
    let feed = Feed::default();
    let (filler, mut card) = beside(RATE, 12 * RATE as usize);
    feed.give(filler);
    let player = feed.player(Arc::new(|| Ok(Held::new(()))));
    player.play(song);
    let frames = (seconds * RATE) as usize;
    let end = Instant::now() + Duration::from_secs(60);
    while card.waiting() < frames {
        assert!(Instant::now() < end, "never rendered: {} frames", card.waiting());
        std::thread::sleep(Duration::from_millis(5));
    }
    let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
    card.add(&mut left, &mut right);
    left.into_iter().zip(right).flat_map(|(left, right)| [left, right]).collect()
}

/// Session with the song in `folder` open, playing it from its start:
/// `seconds` of it, `moved` first.
fn as_session_plays(folder: &Path, seconds: u32, moved: &[project::ProjectAction]) -> Vec<f32> {
    use project::Project as _;
    let session = engine(RATE).expect("an engine");
    session.open(folder).expect("Session opens it");
    session.project.execute_all(moved.to_vec()).expect("the song moves");
    let _ = session.transport.execute(TransportAction::SetMetronome { on: false });
    session.transport.execute(TransportAction::Play).expect("it plays");
    let mut samples = Vec::new();
    session.render_into(u64::from(seconds * RATE), &mut samples).expect("rendered");
    samples
}

/// The furthest apart two renders are, once the song has come in (a
/// hundredth of a second's fade, so its start never clicks over the rig).
fn furthest(one: &[f32], other: &[f32]) -> f32 {
    assert_eq!(one.len(), other.len());
    let come_in = RATE as usize / 50 * 2;
    let apart = one.iter().zip(other).skip(come_in).map(|(one, other)| (one - other).abs());
    apart.fold(0.0, f32::max)
}

#[test]
fn a_song_with_all_a_song_can_have_sounds_as_session_plays_it_in_the_sets_key_too() {
    use project::Project as _;
    let folder = tempfile::tempdir().expect("a folder");
    let file = song_fixture::write_song(folder.path(), &song_fixture::Part::ALL);
    let before = files(folder.path());
    let song = asked(&file, 0.0, Hearing::Stems);
    let ours = played_whole(song.clone(), 4);

    // Session's own folder: it writes beside what it opens.
    let theirs = tempfile::tempdir().expect("a folder");
    song_fixture::write_song(theirs.path(), &song_fixture::Part::ALL);
    let as_written = as_session_plays(theirs.path(), 4, &[]);
    assert!(as_written.iter().any(|sample| sample.abs() > 0.1), "it sounds");
    assert!(
        furthest(&ours, &as_written) < 1e-6,
        "{} from Session's",
        furthest(&ours, &as_written)
    );

    // The metronome comes with the guide alone: nothing here turns it off.
    let guided = played_whole(
        Asked {
            hear: Hearing::ReferenceWithGuide,
            ..song.clone()
        },
        2,
    );
    let alone = played_whole(
        Asked {
            hear: Hearing::Reference,
            ..song.clone()
        },
        2,
    );
    assert!(furthest(&guided, &alone) > 0.1, "it clicks");

    // A set that has it a tone up: the same, moved, and its file as it was.
    let (own, up) = (song_key::Key::major(0), song_key::Key::major(2));
    let ours_up = played_whole(
        Asked {
            key: Some(InKey { key: up, own: Some(own) }),
            ..song
        },
        4,
    );
    let project = song_fixture::project(&song_fixture::Part::ALL);
    let moved = reference_playback::key_actions(&project, Some(own), up);
    let session_up = as_session_plays(theirs.path(), 4, &moved);
    assert!(furthest(&ours_up, &as_written) > 0.05, "it's moved");
    assert!(
        furthest(&ours_up, &session_up) < 1e-6,
        "{} from Session's",
        furthest(&ours_up, &session_up)
    );
    assert_eq!(files(folder.path()), before, "nothing in its folder is made, changed or touched");
}

#[test]
fn a_song_plays_beside_the_rig_and_nothing_is_written_near_it() {
    let folder = tempfile::tempdir().expect("a folder");
    let session = session(folder.path(), 4.0);
    let before = files(folder.path());
    let (song, mut card) = player();
    assert_eq!(song.now(), None);
    song.play(asked(&session, 1.0, Hearing::Stems));
    let now = song.now().expect("on at once");
    assert_eq!((now.entry, now.seconds, now.playing), (EntryId(7), 1.0, true));
    // Both tracks at their level, and the place goes on as the card plays.
    until(&mut card, "both tracks", |peak| (peak - 0.6).abs() < 0.02);
    until(&mut card, "a second on", |_| song.now().expect("on").seconds > 2.0);
    song.stop();
    let stopped = song.now().expect("still on");
    assert!(!stopped.playing && stopped.seconds > 2.0);
    until(&mut card, "silence", |peak| peak == 0.0);
    song.forget();
    assert_eq!(song.now(), None);
    assert_eq!(files(folder.path()), before);
}

#[test]
fn a_set_heard_by_its_references_plays_them_alone() {
    let folder = tempfile::tempdir().expect("a folder");
    let session = session(folder.path(), 4.0);
    let (song, mut card) = player();
    song.play(asked(&session, 0.0, Hearing::Reference));
    let mut loudest = 0.0_f32;
    until(&mut card, "a second of it", |peak| {
        loudest = loudest.max(peak);
        song.now().expect("on").seconds > 1.0
    });
    assert!((loudest - 0.4).abs() < 0.02, "the reference and no more: {loudest}");
}

/// Play and a place in the song clicked straight after: it plays from there,
/// whichever the player gets to first.
#[test]
fn a_place_clicked_straight_after_play_is_where_it_plays() {
    let folder = tempfile::tempdir().expect("a folder");
    let session = session(folder.path(), 4.0);
    let (song, mut card) = player();
    for _ in 0..10 {
        song.play(asked(&session, 0.0, Hearing::Stems));
        song.seek(2.0);
        until(&mut card, "it", |peak| peak > 0.5);
        let now = song.now().expect("on");
        assert!(now.playing && now.seconds >= 2.0, "{now:?}");
        song.stop();
        until(&mut card, "silence", |peak| peak == 0.0);
    }
}

/// The interface unplugged under a song: it's opened again and the song
/// goes on there, though it isn't there yet when it's first looked for.
#[test]
fn a_song_goes_on_once_its_interface_is_back() {
    let folder = tempfile::tempdir().expect("a folder");
    let session = session(folder.path(), 8.0);
    let (first, mut card) = beside(RATE, RATE as usize / 2);
    let (second, mut again) = beside(RATE, RATE as usize / 2);
    let feed = Feed::default();
    let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (gives, was) = (feed.clone(), gone.clone());
    let fillers = std::sync::Mutex::new(vec![Some(second), None, Some(first)]);
    let song = feed.player(Arc::new(move || {
        let filler = fillers.lock().expect("the fillers").pop().expect("another");
        gives.give(filler.ok_or_else(|| signal_performance::RigError::NoDevice {
            why: "the interface isn't plugged in".into(),
        })?);
        let is_first = !was.load(std::sync::atomic::Ordering::Relaxed);
        Ok(Held::of(was.clone(), move |gone| {
            is_first && gone.load(std::sync::atomic::Ordering::Relaxed)
        }))
    }));
    song.play(asked(&session, 0.0, Hearing::Stems));
    until(&mut card, "a second of it", |_| song.now().expect("on").seconds > 1.0);
    gone.store(true, std::sync::atomic::Ordering::Relaxed);
    until(&mut again, "it on the new card", |peak| peak > 0.5);
    let now = song.now().expect("on");
    assert!(now.playing && now.seconds >= 1.0, "{now:?}");
}

/// A part of a session ends where it ends: what the session has after it,
/// the next song's count, isn't heard.
#[test]
fn nothing_after_a_part_is_heard() {
    let folder = tempfile::tempdir().expect("a folder");
    let session = session(folder.path(), 4.0);
    let (song, mut card) = player();
    song.play(Asked {
        part: (1.0, Some(2.0)),
        ..asked(&session, 1.5, Hearing::Stems)
    });
    let (mut sounding, mut silent) = (0, 0);
    until(&mut card, "silence after it", |peak| {
        let sounds = peak > 0.01;
        sounding += u32::from(sounds);
        silent = if sounds { 0 } else { silent + 1 };
        !song.now().expect("on").playing && silent > 2_000
    });
    // A block may be part filled, so more of them than the half second is.
    let half_a_second = RATE / 2 / 128;
    assert!(sounding < 2 * half_a_second, "{sounding} blocks, not {half_a_second}");
}

#[test]
fn at_its_end_a_song_stops_and_plays_again_from_its_start() {
    let folder = tempfile::tempdir().expect("a folder");
    let session = session(folder.path(), 1.0);
    let (song, mut card) = player();
    song.play(asked(&session, 0.7, Hearing::Stems));
    until(&mut card, "its end", |_| !song.now().expect("on").playing);
    let ended = song.now().expect("still on");
    assert!((ended.seconds - 1.0).abs() < 1e-6, "{ended:?}");
    song.play(asked(&session, ended.seconds, Hearing::Stems));
    until(&mut card, "its start", |_| {
        song.now().is_some_and(|now| now.playing && now.seconds > 0.0 && now.seconds < 0.5)
    });
}

#[test]
fn a_part_of_a_session_ends_at_its_end_and_starts_again_at_its_start() {
    let folder = tempfile::tempdir().expect("a folder");
    let session = session(folder.path(), 4.0);
    let (song, mut card) = player();
    let part = |from| Asked {
        part: (1.0, Some(2.0)),
        ..asked(&session, from, Hearing::Stems)
    };
    song.play(part(1.8));
    until(&mut card, "the part's end", |_| !song.now().expect("on").playing);
    let ended = song.now().expect("still on").seconds;
    assert!((ended - 2.0).abs() < 1e-6, "{ended}");
    // As the bar has it, a hair before the end; and moved there, still stopped.
    song.seek(ended - 1e-4);
    assert!(!song.now().expect("still on").playing);
    song.play(part(ended - 1e-4));
    until(&mut card, "the part's start", |_| {
        song.now().is_some_and(|now| now.playing && now.seconds > 1.0 && now.seconds < 1.5)
    });
}

#[test]
fn a_song_let_go_while_it_loads_stays_gone() {
    let folder = tempfile::tempdir().expect("a folder");
    let session = session(folder.path(), 2.0);
    let (song, mut card) = player();
    song.play(asked(&session, 0.0, Hearing::Stems));
    song.forget();
    // One asked after it is the one heard, at its own place.
    assert_eq!(song.now(), None);
    song.play(asked(&session, 1.0, Hearing::Stems));
    until(&mut card, "the second", |peak| peak > 0.1);
    assert!(song.now().expect("on").seconds >= 1.0);
}

#[test]
fn a_song_that_isnt_there_is_not_shown_as_playing() {
    let (song, mut card) = player();
    song.play(asked(Path::new("/nowhere/Song.session"), 0.0, Hearing::Stems));
    until(&mut card, "said", |_| !song.now().expect("still on").playing);
}
