//! What was heard, kept beside the recording and read back.

use std::{fs, path::PathBuf, sync::atomic::AtomicUsize, time::UNIX_EPOCH};

use super::*;

/// A song's folder with a recording in it. The store answers with
/// [`take`] whatever the file holds, and counts the times it's read.
struct Song {
    folder: tempfile::TempDir,
    reads: Arc<AtomicUsize>,
}

fn lead() -> MediaId {
    "Media/Lead.wav".into()
}

/// All there is in it, to compare (the curve's NaNs never equal themselves).
fn all(heard: &Heard) -> String {
    format!("{heard:?}")
}

impl Song {
    fn new() -> Song {
        let song = Song {
            folder: tempfile::tempdir().unwrap(),
            reads: Arc::default(),
        };
        fs::create_dir(song.path("Media")).unwrap();
        fs::write(song.path("Media/Lead.wav"), "a take").unwrap();
        song
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// Where what's heard in the recording is kept.
    fn file(&self) -> PathBuf {
        self.path("Media/Peaks/Lead.wav.sessionpitch")
    }

    fn kept(&self, source: &MediaId) -> Option<Kept> {
        Kept::of(self.folder.path().to_str().unwrap(), source)
    }

    /// The recording heard by a tuner that has just started.
    fn heard(&self) -> Arc<Heard> {
        self.heard_by(TakeTuner::new)
    }

    fn heard_by(&self, tuner: impl FnOnce(MediaStoreRef) -> TakeTuner) -> Arc<Heard> {
        let media = FakeMediaStore::new();
        media.on_availability(|_| media::Availability::Offline);
        let reads = self.reads.clone();
        media.on_read(move |_| {
            reads.fetch_add(1, Ordering::Relaxed);
            Ok(Box::new(take()))
        });
        let tuner = tuner(Arc::new(media));
        tuner.set_folder(self.folder.path().to_str().unwrap().into());
        tuner.heard(&lead()).unwrap()
    }

    fn reads(&self) -> usize {
        self.reads.load(Ordering::Relaxed)
    }
}

#[test]
fn a_recording_heard_once_is_read_back_the_same_by_the_next_tuner() {
    let song = Song::new();
    let first = song.heard();
    assert!(!first.runs.is_empty() && !first.frames_16ms.is_empty());
    assert_eq!(song.reads(), 1);
    let names: Vec<_> = fs::read_dir(song.path("Media/Peaks"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["Lead.wav.sessionpitch"], "and nothing half written");

    let second = song.heard();
    assert_eq!(song.reads(), 1, "the recording wasn't read again");
    assert!(all(&second) == all(&first));
    assert_eq!(second.notes(), first.notes());
    assert_eq!(
        fs::read(song.path("Media/Lead.wav")).unwrap(),
        b"a take",
        "the recording's left alone"
    );
}

#[test]
fn a_file_thats_short_damaged_or_of_another_version_is_ignored_and_made_again() {
    let song = Song::new();
    song.heard();
    let good = fs::read(song.file()).unwrap();
    let kept = song.kept(&lead()).unwrap();
    assert!(kept.read().is_some());

    let changed = |at: usize| {
        let mut bytes = good.clone();
        bytes[at] ^= 1;
        bytes
    };
    let spoiled = [
        ("empty", vec![]),
        ("cut in its header", good[..10].to_vec()),
        ("cut in the middle", good[..good.len() / 2].to_vec()),
        ("a byte short", good[..good.len() - 1].to_vec()),
        ("a byte long", [good.as_slice(), &[0]].concat()),
        ("not one of these", changed(0)),
        ("another format", changed(4)),
        ("another detector's", changed(8)),
        ("damaged", changed(good.len() / 2)),
    ];
    for (what, bytes) in spoiled {
        fs::write(song.file(), bytes).unwrap();
        assert!(kept.read().is_none(), "{what}");
    }

    song.heard();
    assert_eq!(song.reads(), 2, "heard again");
    assert!(fs::read(song.file()).unwrap() == good, "and kept again");
}

#[test]
fn a_recording_thats_changed_is_heard_again() {
    let song = Song::new();
    let heard = song.heard();
    let before = song.kept(&lead()).unwrap();
    fs::write(song.path("Media/Lead.wav"), "another take").unwrap();
    fs::remove_file(song.file()).unwrap();
    before.write(&heard).unwrap();
    assert!(!song.file().exists(), "changed while it was heard: not kept");

    song.heard();
    assert_eq!(song.reads(), 2);
    song.heard();
    assert_eq!(song.reads(), 2);

    // As long as it was, written at another time.
    let file = fs::File::options().write(true).open(song.path("Media/Lead.wav")).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(1_000)).unwrap();
    assert!(song.kept(&lead()).unwrap().read().is_none());
    song.heard();
    assert_eq!(song.reads(), 3);
}

#[test]
fn a_recording_is_heard_where_nothing_can_be_kept() {
    let song = Song::new();
    fs::write(song.path("Media/Peaks"), "a file where the folder goes").unwrap();
    assert!(!song.heard().runs.is_empty());
    assert!(!song.heard().runs.is_empty());
    assert_eq!(song.reads(), 2);
}

#[test]
fn a_tuner_that_writes_nothing_reads_what_is_kept() {
    let song = Song::new();
    let quiet = |media| TakeTuner::with(media, None, false);
    assert!(!song.heard_by(quiet).runs.is_empty());
    assert!(!song.path("Media/Peaks").exists());
    song.heard();
    song.heard_by(quiet);
    assert_eq!(song.reads(), 2, "the third read what the second kept");
}

#[test]
fn a_recording_outside_the_song_is_kept_in_the_songs_own_folder() {
    let song = Song::new();
    let other = tempfile::tempdir().unwrap();
    fs::write(other.path().join("Take.wav"), "a take").unwrap();
    let source = MediaId(other.path().join("Take.wav").to_str().unwrap().into());
    let heard = Heard::from_track(&[0.0; 4_410], 44_100.0, vec![]);
    let kept = song.kept(&source).unwrap();
    kept.write(&heard).unwrap();
    assert!(all(&kept.read().unwrap()) == all(&heard));
    assert_eq!(fs::read_dir(other.path()).unwrap().count(), 1, "nothing written beside it");
    assert!(song.path("Peaks").is_dir());

    // The song's drive gone, with the recording's still there.
    fs::remove_dir_all(song.folder.path()).unwrap();
    assert!(kept.write(&heard).is_err());
    assert!(!song.folder.path().exists(), "the song's folder isn't made again");

    assert!(Kept::of("", &source).is_none(), "no song, nowhere to keep it");
    assert!(song.kept(&"Media/Gone.wav".into()).is_none());
}

/// A setlist's next song, made ready while another is open: its take is
/// heard and kept in its own folder, and once it's open what plays is that
/// take, not one of the same name from the song before.
#[test]
fn a_song_made_ready_plays_its_own_take_from_the_moment_it_opens() {
    let (open, next) = (Song::new(), Song::new());
    let folder = |song: &Song| song.folder.path().to_str().unwrap().to_owned();
    let asked = tuning(&after(
        analysed(&self::tuner()),
        &[TuningAction::SetTunedPitch {
            id: ID,
            note: NoteId(1),
            pitch: 57.0,
        }],
    ));
    let media = FakeMediaStore::new();
    media.on_availability(|_| media::Availability::Offline);
    media.on_read(|_| Ok(Box::new(take())));
    let tuner = TakeTuner::new(Arc::new(media));
    tuner.set_folder(folder(&open));
    let ahead = tuner.take_ahead(folder(&next), lead(), asked.clone(), 48_000).expect("it's heard");
    assert!(next.file().exists() && !open.path("Media/Peaks").exists() && !open.path("Peaks").exists());
    let by_path = MediaId(next.path("Media/Lead.wav").to_str().unwrap().into());
    let of_next = |source| {
        let take = tuner.take(source, asked.clone(), 48_000);
        take.is_some_and(|take| Arc::ptr_eq(&take, &ahead))
    };
    assert!(of_next(by_path), "its players, made ready");
    assert!(!of_next(lead()), "the open song's is another");
    assert!(tuner.wait_heard(Duration::from_secs(60)));

    tuner.set_folder(folder(&next));
    assert!(of_next(lead()));
    assert_eq!(tuner.pending(), 0, "nothing to listen to again");
}
