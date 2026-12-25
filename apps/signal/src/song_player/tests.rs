//! The song played with no card: the callback's end of the ring taken by hand.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::SystemTime;

use audio_item::AudioItem;
use item::{ItemAction, ItemId};
use setlist::Hearing;
use signal_assembly::{Beside, beside};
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
