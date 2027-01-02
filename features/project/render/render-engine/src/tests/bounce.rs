//! A bounce: a song's mix and stems together, a set in one go, what is
//! already there kept, one that fails not keeping the others from being made.

use super::support::{RATE, Tones, tone};

use std::{path::Path, sync::Arc};

use marker::{MarkId, Marks, Region};
use render::{BouncePhase, BounceRequest, Holds, ListenError, Mixdown, Sample};
use track::{Track, TrackId};

use crate::bounce::{Bounces, Loaded, SongToBounce};

fn bounces() -> Bounces {
    Bounces::new(Arc::new(jobs_fake::BoardJobs::new()))
}

/// Three buses, the last silent, in a song of 2 s.
fn song(title: &str) -> SongToBounce {
    song_marked(title, Marks::default())
}

/// A set's `songs`, each with its place in it.
fn set(songs: impl IntoIterator<Item = SongToBounce>) -> Vec<SongToBounce> {
    let places = songs.into_iter().zip(1..);
    places.map(|(song, n)| SongToBounce { place: Some(n), ..song }).collect()
}

/// [`song`] with these markers and regions.
fn song_marked(title: &str, marks: Marks) -> SongToBounce {
    let mix = Tones::new(
        vec![
            (Track::new(TrackId(1), "Drums"), tone(220.0, 0.5, 0.0, 2.0, 2.0)),
            (Track::new(TrackId(2), "Keys"), tone(330.0, 0.3, 0.5, 1.5, 2.0)),
            (Track::new(TrackId(3), "Brass"), vec![0.0; 4 * RATE as usize]),
        ],
        marks,
        ".",
    );
    SongToBounce {
        title: title.into(),
        place: None,
        version: render::BounceVersion::default(),
        load: Box::new(move || {
            Ok(Loaded {
                mix: mix as Arc<dyn Mixdown>,
                span: None,
                buses: vec![TrackId(1), TrackId(2), TrackId(3)],
                missing: vec![],
                shared: vec![],
                revision: Some(3),
                edited_since: true,
            })
        }),
    }
}

fn asked() -> BounceRequest {
    BounceRequest {
        stems: true,
        sample: Sample::Float32,
        ..BounceRequest::default()
    }
}

fn samples(path: &str) -> Vec<f32> {
    hound::WavReader::open(path)
        .unwrap()
        .into_samples::<f32>()
        .map(Result::unwrap)
        .collect()
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_songs_stems_are_as_long_as_its_mix_and_add_up_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let bounces = bounces();
    bounces.start(vec![song("One")], asked(), dir.path().to_path_buf()).unwrap();
    bounces.wait();
    let report = bounces.read(None).unwrap();
    assert_eq!(report.phase, BouncePhase::Finished);
    let made = &report.songs[0];
    assert_eq!(made.silent, ["Brass"]);
    assert_eq!(
        made.files.iter().map(|file| file.holds.clone()).collect::<Vec<_>>(),
        [Holds::Mix, Holds::Stem { bus: "Drums".into() }, Holds::Stem { bus: "Keys".into() }]
    );
    // The song's 2 s, and the first quiet tenth of a second after it.
    assert!(made.files.iter().all(|file| file.frames == u64::from(RATE) * 21 / 10));
    let [mix, drums, keys] = [0, 1, 2].map(|n| samples(&made.files[n].path));
    assert!(
        mix.iter()
            .zip(drums.iter().zip(&keys))
            .all(|(mix, (a, b))| (mix - (a + b)).abs() < 1e-6)
    );
    // Measured as written.
    assert!(made.files[0].loudness.integrated_lufs > -40.0 && made.files[0].loudness.true_peak_dbtp < 0.0);
    assert_eq!(names(dir.path()), ["One - Stems", "One.wav"], "no parts are left");
}

/// Something far to the right of a song made a file of minutes of silence,
/// and nothing said so.
#[test]
fn a_mix_that_ends_in_silence_says_how_much_and_a_stem_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let bounces = bounces();
    let late = Marks::from_parts([], [Region::new(MarkId(1), 0.0, 10.0, "Song")], []);
    let songs = vec![song("One"), song_marked("Two", late)];
    bounces.start(songs, asked(), dir.path().to_path_buf()).unwrap();
    bounces.wait();
    let report = bounces.read(None).unwrap();
    let ends = |n: usize| report.songs[n].files.iter().map(|file| file.silent_end_s).collect::<Vec<_>>();
    assert_eq!(ends(0), [None, None, None]);
    let [Some(silent), None, None] = ends(1)[..] else {
        panic!("{:?}", ends(1))
    };
    // The song's 2 s in one of 10 s, and a tenth of a second of its tail.
    assert!((silent - 8.1).abs() < 0.01, "{silent}");
}

#[test]
fn a_set_is_numbered_in_order_and_a_song_that_cant_be_played_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let bounces = bounces();
    let gone = SongToBounce {
        place: None,
        version: render::BounceVersion::default(),
        title: "Two".into(),
        load: Box::new(|| Err("its session isn't here".into())),
    };
    let request = BounceRequest {
        tail_until_db: None,
        tail_ms: 500,
        sample_rate: Some(44_100),
        ..BounceRequest::default()
    };
    bounces
        .start(set([song("One"), gone, song("Three")]), request, dir.path().to_path_buf())
        .unwrap();
    bounces.wait();
    let report = bounces.read(None).unwrap();
    assert_eq!(names(dir.path()), ["01 One.wav", "03 Three.wav"]);
    assert_eq!(
        report.phase,
        BouncePhase::Failed {
            why: "not made: Two".into()
        }
    );
    let file = hound::WavReader::open(dir.path().join("03 Three.wav")).unwrap();
    assert_eq!((file.spec().bits_per_sample, file.spec().sample_rate), (24, 44_100));
    assert_eq!(file.duration(), 44_100 * 5 / 2, "2 s and its half-second tail, to the sample");
}

/// Each version once more at one loudness, in the files' own kind, and the
/// real ones as they were.
#[test]
fn versions_are_written_again_as_loud_as_the_quietest() {
    let dir = tempfile::tempdir().unwrap();
    let bounces = bounces();
    let version = |name: &str| render::BounceVersion {
        name: name.into(),
        ..render::BounceVersion::default()
    };
    let as_version = |name: &str| SongToBounce {
        version: version(name),
        ..song("One")
    };
    let quiet = Tones::new(
        vec![(Track::new(TrackId(1), "Drums"), tone(220.0, 0.1, 0.0, 2.0, 2.0))],
        Marks::default(),
        ".",
    );
    let quieter = SongToBounce {
        load: Box::new(move || {
            Ok(Loaded {
                mix: quiet as Arc<dyn Mixdown>,
                span: None,
                buses: vec![],
                missing: vec![],
                shared: vec![],
                revision: None,
                edited_since: false,
            })
        }),
        ..as_version("Quiet")
    };
    let gone = SongToBounce {
        load: Box::new(|| Err("its effects aren't here".into())),
        ..as_version("Gone")
    };
    let request = BounceRequest {
        versions: ["Loud", "Quiet", "Gone"].map(version).to_vec(),
        matched: true,
        ..BounceRequest::default()
    };
    bounces
        .start(vec![as_version("Loud"), quieter, gone], request, dir.path().to_path_buf())
        .unwrap();
    let report = bounces.read_when_over(None, std::time::Duration::from_secs(60)).unwrap();
    assert!(!report.running());
    let [loud, quiet, gone] = &report.songs[..] else {
        panic!("{report:?}")
    };
    assert_eq!((&quiet.phase, &gone.matched), (&BouncePhase::Finished, &None));
    let (turned, same) = (loud.matched.as_ref().unwrap(), quiet.matched.as_ref().unwrap());
    assert!(turned.gain_db < -10.0 && same.gain_db == 0.0, "{turned:?} {same:?}");
    assert!(
        turned.path.ends_with(" LUFS.wav") && turned.path.contains("One (Loud) at -"),
        "{turned:?}"
    );
    let level = |path: &str| {
        let samples = crate::files::read_wave(Path::new(path)).unwrap();
        crate::measure::loudness(&samples, RATE).integrated_lufs
    };
    assert!((level(&turned.path) - level(&same.path)).abs() < 0.05);
    assert!(
        (level(&loud.files[0].path) - loud.files[0].loudness.integrated_lufs).abs() < 0.05,
        "as it was"
    );
    let kind = hound::WavReader::open(&turned.path).unwrap().spec();
    assert_eq!((kind.bits_per_sample, kind.sample_rate), (24, RATE));
    assert_eq!(names(dir.path()).len(), 4);
}

#[test]
fn bounced_again_the_files_from_before_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let bounces = bounces();
    for _ in 0..2 {
        bounces.start(vec![song("One")], asked(), dir.path().to_path_buf()).unwrap();
        bounces.wait();
    }
    assert_eq!(names(dir.path()), ["One (2) - Stems", "One (2).wav", "One - Stems", "One.wav"]);
}

#[test]
fn nothing_to_bounce_is_refused_and_no_bounce_has_no_report() {
    let bounces = bounces();
    assert_eq!(bounces.read(None), Err(ListenError::NoSuchRender { id: 1 }));
    let refused = bounces.start(vec![], asked(), ".".into());
    assert_eq!(refused, Err(ListenError::Render(render::RenderError::NothingToRender)));
}

#[test]
fn parts_left_by_an_app_that_went_are_taken_away_and_nothing_else_is() {
    let dir = tempfile::tempdir().unwrap();
    let parts = |name: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir(&path).unwrap();
        std::fs::File::create(path.join("lock")).unwrap()
    };
    drop(parts(".bouncing-1-1"));
    drop(parts(".bouncing-3-1"));
    std::fs::write(dir.path().join(".bouncing-3-1/recording.wav"), b"keep").unwrap();
    let held = parts(".bouncing-2-1");
    held.try_lock().unwrap();
    std::fs::create_dir(dir.path().join(".bouncing-no-lock")).unwrap();
    let bounces = bounces();
    bounces.start(vec![song("One")], asked(), dir.path().to_path_buf()).unwrap();
    bounces.wait();
    assert_eq!(
        names(dir.path()),
        [".bouncing-2-1", ".bouncing-3-1", ".bouncing-no-lock", "One - Stems", "One.wav"]
    );
}

#[test]
fn nothing_is_made_where_a_drive_goes_that_isnt_connected() {
    let gone = Path::new("/mnt/A drive that never was/Renders");
    let why = "The drive “A drive that never was” isn’t connected: /mnt/A drive that never was/Renders";
    let bounces = bounces();
    let refused = bounces.start(vec![song("One")], asked(), gone.to_path_buf()).unwrap_err();
    assert!(refused.to_string().contains(why), "{refused}");
    let refused = crate::files::write(&gone.join("Mix.wav"), &[0.0; 8], asked().format(RATE)).unwrap_err();
    assert!(refused.to_string().contains(why), "{refused}");
    assert!(!gone.exists());
}

#[test]
fn a_name_taken_during_the_bounce_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Mix.wav");
    std::fs::write(&path, b"another recording").unwrap();
    assert!(crate::files::write_new(&path, &[0.0; 8], asked().format(RATE)).is_err());
    assert_eq!(std::fs::read(path).unwrap(), b"another recording");
}

/// A stick pulled out as the second song plays: the song made is whole, the
/// others say why they weren't, and nothing is made where the stick was.
#[test]
fn a_drive_that_goes_during_a_set_is_said_and_not_made_again() {
    let places = tempfile::tempdir().unwrap();
    let (drive, away) = (places.path().join("USB"), places.path().join("away"));
    std::fs::create_dir(&drive).unwrap();
    let (from, to) = (drive.clone(), away.clone());
    let two = song("Two");
    let unplugged = SongToBounce {
        place: None,
        version: render::BounceVersion::default(),
        title: "Two".into(),
        load: Box::new(move || {
            std::fs::rename(from, to).unwrap();
            (two.load)()
        }),
    };
    let bounces = bounces();
    let folder = drive.join("Mixes");
    let request = BounceRequest { stems: false, ..asked() };
    bounces
        .start(set([song("One"), unplugged, song("Three")]), request, folder.clone())
        .unwrap();
    bounces.wait();
    let report = bounces.read(None).unwrap();
    let said = BouncePhase::Failed {
        why: format!("{} isn't there any more. Is its drive still connected?", folder.display()),
    };
    let phases: Vec<_> = report.songs.iter().map(|song| song.phase.clone()).collect();
    assert_eq!(phases, [BouncePhase::Finished, said.clone(), said]);
    assert!(!drive.exists(), "nothing made where the stick was");
    assert_eq!(names(&away.join("Mixes")), ["01 One.wav"]);
    let one = hound::WavReader::open(away.join("Mixes/01 One.wav")).unwrap();
    assert!(one.duration() >= 2 * RATE, "whole");
}
