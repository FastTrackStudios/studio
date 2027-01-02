//! A render in the background, as the Render window and agents follow it:
//! its report from the start, each file measured as written, finished
//! (how long, how fast), kept beside its files, opened again, and its page.

use super::support;

use std::sync::Arc;

use marker::{MarkId, MarkerAction, Marks, Region};
use render::{Listening, Naming, Phase, Range, RenderMix, RenderRequest, Source};
use support::{Tones, tone};
use track::{Track, TrackId};

use crate::RenderEngine;

/// Two tones in a song of 3 s with a Verse region (0.5–1.5 s), the bass
/// loud enough to clip where the keys come in.
fn song(dir: &std::path::Path) -> Arc<Tones> {
    let marks = Marks::default()
        .apply(&MarkerAction::AddRegion {
            region: Region::new(MarkId(1), 0.5, 1.5, "Verse"),
        })
        .unwrap();
    Tones::new(
        vec![
            (Track::new(TrackId(1), "Bass"), tone(220.0, 0.9, 0.0, 3.0, 3.0)),
            (Track::new(TrackId(2), "Keys"), tone(330.0, 0.4, 1.0, 1.5, 3.0)),
        ],
        marks,
        &dir.display().to_string(),
    )
}

fn mix(request: RenderRequest) -> RenderMix {
    RenderMix {
        request,
        change: Vec::new(),
        bypass_signal: false,
        exact: true,
        full: false,
    }
}

#[test]
fn a_render_in_the_background_reports_its_files_as_they_go_and_is_kept_beside_them() {
    let dir = tempfile::tempdir().unwrap();
    let engine = RenderEngine::new(song(dir.path()));
    let stems = RenderRequest {
        source: Source::Stems {
            tracks: [TrackId(1), TrackId(2)].into(),
        },
        range: Range::WholeSong,
        naming: Naming {
            folder: "Renders".into(),
            pattern: "$track".into(),
        },
        ..RenderRequest::default()
    };
    let started = engine.start_render(mix(stems.clone())).unwrap();
    assert!(started.phase.running(), "{:?}", started.phase);
    assert_eq!(
        started.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(),
        ["Renders/Bass.wav", "Renders/Keys.wav"]
    );
    assert_eq!(started.format, "WAV: 32bit FP, 48000Hz, 2ch, 3072kbps");
    assert!(
        started
            .files
            .iter()
            .all(|file| file.marks.len() == 1 && file.marks[0].name == "Verse"),
        "each file says the Verse is over it"
    );
    // One at a time: a second is refused while the first runs (it may
    // already have finished on a fast machine: then the second runs).
    match engine.start_render(mix(stems)) {
        Err(render::ListenError::RenderRunning) => {}
        Ok(second) => engine.wait_render(second.id),
        Err(other) => panic!("{other}"),
    }
    engine.wait_render(started.id);

    let done = engine.read_render(Some(started.id), true, None).unwrap();
    assert_eq!(done.phase, Phase::Finished);
    assert_eq!(done.progress, 1.0);
    assert!((done.rendered_s - 6.0).abs() < 0.01, "two files of 3 s: {}", done.rendered_s);
    assert!(done.realtime().is_some_and(|times| times > 1.0), "faster than playing it");
    assert!(done.status().starts_with("Finished in 0:0"), "{}", done.status());
    for file in &done.files {
        let stats = file.stats.as_ref().unwrap_or_else(|| panic!("{} is measured", file.path));
        assert!(
            stats.integrated_lufs > -40.0 && stats.integrated_lufs < 0.0,
            "{}: {}",
            file.path,
            stats.integrated_lufs
        );
        assert_eq!(file.series.peaks.len(), 300, "{}: 3 s in slices of 10 ms, the shortest", file.path);
        assert_eq!(file.series.momentary.len(), 300);
    }
    let bass = done.files[0].stats.as_ref().unwrap();
    assert!(
        (bass.peak_dbfs - 20.0 * 0.9_f64.log10()).abs() < 0.05,
        "the bass peaks at 0.9: {}",
        bass.peak_dbfs
    );
    assert_eq!(bass.clips, 0);

    // Kept beside the files, and opened again as it was.
    let saved = done.saved.clone().expect("kept beside its files");
    assert_eq!(saved, "Renders/Bass.render.json");
    let opened = engine.open_render(saved).unwrap();
    // Opened again as it was: every series exactly, the numbers to the
    // last digit or so (JSON's floats may differ in their last bit).
    assert_eq!(opened.files.len(), done.files.len());
    for (opened, done) in opened.files.iter().zip(&done.files) {
        assert_eq!(
            (&opened.path, &opened.series, &opened.marks),
            (&done.path, &done.series, &done.marks)
        );
        let (a, b) = (opened.stats.as_ref().unwrap(), done.stats.as_ref().unwrap());
        let close = |x: f64, y: f64| (x - y).abs() < 1e-9;
        assert!(
            close(a.peak_dbfs, b.peak_dbfs)
                && close(a.integrated_lufs, b.integrated_lufs)
                && close(a.true_peak_dbtp, b.true_peak_dbtp)
                && a.clips == b.clips,
            "{a:?} {b:?}"
        );
    }
    // Without series, an agent's poll is small.
    let polled = serde_json::to_string(&engine.read_render(None, false, None).unwrap()).unwrap();
    assert!(polled.len() < 4_000, "{} bytes", polled.len());

    // A window showing one file reads that one's series alone.
    let one = engine.read_render(None, true, Some(1)).unwrap();
    assert!(one.files[0].series.peaks.is_empty() && one.files[1].series.peaks.len() == 300);

    // Listed by an engine that didn't make it (the app opened again): kept
    // beside the song's files, by where.
    let later = RenderEngine::new(song(dir.path()));
    let listed = later.list_renders();
    assert_eq!(
        listed.iter().map(|report| report.saved.as_deref()).collect::<Vec<_>>(),
        [Some("Renders/Bass.render.json")]
    );
    assert!(
        listed[0]
            .files
            .iter()
            .all(|file| file.series.peaks.is_empty() && file.stats.is_some()),
        "without series, with its numbers"
    );
    assert_eq!(engine.list_renders().len(), 1, "the engine that made it lists it once");

    // The page, written beside them.
    let page = engine.export_render_page(None, None).unwrap();
    assert_eq!(page, "Renders/Bass.render.html");
    let html = std::fs::read_to_string(dir.path().join(&page)).unwrap();
    assert!(html.contains("<td>Bass.wav</td>") && html.contains("<td>Keys.wav</td>"));
}

/// A folder given as a whole path gets the sound alone; the song keeps the
/// report, so another start of the app still finds the render.
#[test]
fn a_render_elsewhere_leaves_its_report_with_the_song() {
    let (dir, desktop) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let engine = RenderEngine::new(song(dir.path()));
    let to = desktop.path().join("Mixes").display().to_string();
    let asked = |folder: &str| {
        mix(RenderRequest {
            naming: Naming {
                folder: folder.into(),
                pattern: "Mix".into(),
            },
            ..RenderRequest::default()
        })
    };
    let started = engine.start_render(asked(&to)).unwrap();
    engine.wait_render(started.id);
    let done = engine.read_render(Some(started.id), false, None).unwrap();
    assert_eq!(done.phase, Phase::Finished);
    assert_eq!(done.files[0].path, format!("{to}/Mix.wav"));
    let there: Vec<_> = std::fs::read_dir(&to).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(there, ["Mix.wav"], "the sound alone");
    assert_eq!(done.saved.as_deref(), Some("Renders/Mix (Mixes).render.json"));

    let later = RenderEngine::new(song(dir.path()));
    let listed = later.list_renders();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].files[0].path, done.files[0].path, "where it went");
    let opened = later.open_render("Renders/Mix (Mixes).render.json".into()).unwrap();
    assert!(!opened.files[0].series.peaks.is_empty());
}

/// A passage is named as the whole song unless a name is typed, and so is the
/// next mix: neither takes the place of the one before in the song's own
/// `Renders`, and Past renders lists each with a file that's there.
#[test]
fn a_render_never_takes_the_place_of_the_one_before() {
    let dir = tempfile::tempdir().unwrap();
    let engine = RenderEngine::new(song(dir.path()));
    let render = |range: Range| {
        let started = engine
            .start_render(mix(RenderRequest {
                range,
                ..RenderRequest::default()
            }))
            .unwrap();
        engine.wait_render(started.id);
        let done = engine.read_render(Some(started.id), false, None).unwrap();
        assert_eq!(done.phase, Phase::Finished);
        done.files[0].path.clone()
    };
    let bytes = |path: &str| std::fs::read(dir.path().join(path)).unwrap();
    assert_eq!(render(Range::WholeSong), "Renders/Song.wav");
    let whole = bytes("Renders/Song.wav");
    assert_eq!(render(Range::Span { from: 1.0, to: 2.0 }), "Renders/Song (2).wav");
    assert_eq!(render(Range::WholeSong), "Renders/Song (3).wav");
    assert!(bytes("Renders/Song.wav") == whole, "the first is as it was");
    assert!(bytes("Renders/Song (2).wav").len() < whole.len());
    let past = RenderEngine::new(song(dir.path())).list_renders();
    let mut listed: Vec<_> = past.iter().map(|report| report.files[0].path.as_str()).collect();
    listed.sort_unstable();
    assert_eq!(listed, ["Renders/Song (2).wav", "Renders/Song (3).wav", "Renders/Song.wav"]);
}

/// Outside the song's folder a file of that name is somebody's: it's kept,
/// and every file of the new render has the same number.
#[test]
fn a_file_already_elsewhere_is_kept() {
    let (dir, desktop) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let engine = RenderEngine::new(song(dir.path()));
    let to = desktop.path().display().to_string();
    std::fs::write(desktop.path().join("Keys.wav"), "another song's").unwrap();
    let stems = RenderRequest {
        source: Source::Stems {
            tracks: [TrackId(1), TrackId(2)].into(),
        },
        naming: Naming {
            folder: to.clone(),
            pattern: "$track".into(),
        },
        ..RenderRequest::default()
    };
    let paths = |n: &str| [format!("{to}/Bass{n}.wav"), format!("{to}/Keys{n}.wav")];
    for n in [" (2)", " (3)"] {
        let started = engine.start_render(mix(stems.clone())).unwrap();
        assert_eq!(started.files.iter().map(|file| file.path.clone()).collect::<Vec<_>>(), paths(n));
        engine.wait_render(started.id);
        let done = engine.read_render(Some(started.id), false, None).unwrap();
        assert_eq!(done.phase, Phase::Finished);
        assert!(paths(n).iter().all(|path| std::path::Path::new(path).is_file()));
    }
    assert_eq!(std::fs::read_to_string(desktop.path().join("Keys.wav")).unwrap(), "another song's");
    assert!(!desktop.path().join("Bass.wav").exists());
}

/// A song whose keys are only heard once the drive at `drive` has gone.
struct Unplugged {
    song: Arc<Tones>,
    drive: std::path::PathBuf,
}

impl render::Mixdown for Unplugged {
    fn rate(&self) -> u32 {
        self.song.rate()
    }
    fn song(&self) -> render::SongNow {
        self.song.song()
    }
    fn start(&self, hears: &render::Hears, from: f64, upto: f64) -> Result<Box<dyn render::Mixing>, String> {
        if matches!(hears, render::Hears::Solo { tracks } if tracks.contains(&TrackId(2))) {
            std::fs::rename(&self.drive, self.drive.with_extension("away")).unwrap();
        }
        self.song.start(hears, from, upto)
    }
}

/// A stick pulled out part way: the render says so in words, makes nothing
/// where the stick was, and what's on the stick is whole.
#[test]
fn a_drive_that_goes_part_way_ends_the_render_in_words() {
    let (dir, places) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let drive = places.path().join("USB");
    std::fs::create_dir(&drive).unwrap();
    let engine = RenderEngine::new(Arc::new(Unplugged {
        song: song(dir.path()),
        drive: drive.clone(),
    }));
    let to = drive.join("Mixes").display().to_string();
    let started = engine
        .start_render(mix(RenderRequest {
            source: Source::Stems {
                tracks: [TrackId(1), TrackId(2)].into(),
            },
            naming: Naming {
                folder: to.clone(),
                pattern: "$track".into(),
            },
            ..RenderRequest::default()
        }))
        .unwrap();
    engine.wait_render(started.id);
    let after = engine.read_render(Some(started.id), false, None).unwrap();
    assert_eq!(
        after.status(),
        format!("Failed: {to} isn't there any more. Is its drive still connected?")
    );
    assert!(!drive.exists(), "nothing made where the stick was");
    let left: Vec<_> = std::fs::read_dir(drive.with_extension("away").join("Mixes"))
        .unwrap()
        .map(|entry| entry.unwrap())
        .collect();
    assert_eq!(left.iter().map(std::fs::DirEntry::file_name).collect::<Vec<_>>(), ["Bass.wav"]);
    let bass = hound::WavReader::open(left[0].path()).unwrap();
    assert_eq!(bass.duration(), 3 * support::RATE, "whole");
}

/// What's in the way is said when a render is asked for, and nothing is made.
#[test]
fn a_folder_that_cant_take_the_files_is_said_before_the_render_starts() {
    let (dir, away) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let engine = RenderEngine::new(song(dir.path()));
    let start = |folder: &std::path::Path| {
        engine.start_render(mix(RenderRequest {
            naming: Naming {
                folder: folder.display().to_string(),
                pattern: "Mix".into(),
            },
            ..RenderRequest::default()
        }))
    };
    let no_drive = away.path().join("USB/Mixes");
    let why = start(&no_drive).unwrap_err().to_string();
    assert!(why.contains("USB") && why.contains("no such folder"), "{why}");
    assert!(!away.path().join("USB").exists(), "no folder made where the drive goes");
    // A file where the folder would be: nobody can write in it.
    let file = away.path().join("notes.txt");
    std::fs::write(&file, "mine").unwrap();
    let why = start(&file).unwrap_err().to_string();
    assert!(why.contains("notes.txt"), "{why}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
    assert!(engine.list_renders().is_empty(), "none was started");
}

#[test]
fn a_render_cancelled_stops_and_writes_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let engine = RenderEngine::new(song(dir.path()));
    let started = engine.start_render(mix(RenderRequest::default())).unwrap();
    // Asked to stop before its thread renders a block, or while it does.
    let asked = engine.cancel_render(started.id);
    engine.wait_render(started.id);
    let after = engine.read_render(None, false, None).unwrap();
    if asked {
        assert_eq!(after.phase, Phase::Cancelled);
        assert!(!dir.path().join("Renders/Song.wav").exists(), "no file left half written");
        assert!(after.status().starts_with("Cancelled after"));
    } else {
        assert_eq!(after.phase, Phase::Finished, "it finished before it was asked");
    }
    assert!(!engine.cancel_render(started.id), "a render that has stopped can't be stopped");
    assert!(engine.read_render(Some(99), false, None).is_err(), "no render 99");
}

#[test]
fn a_clean_normalized_file_replaces_the_clipped_live_peak() {
    let dir = tempfile::tempdir().unwrap();
    let engine = RenderEngine::new(song(dir.path()));
    let started = engine
        .start_render(mix(RenderRequest {
            normalize: render::Normalize::Peak { dbfs: -1.0 },
            ..RenderRequest::default()
        }))
        .unwrap();
    engine.wait_render(started.id);
    let done = engine.read_render(Some(started.id), true, None).unwrap();
    let stats = done.files[0].stats.as_ref().unwrap();
    assert_eq!(stats.clips, 0);
    assert!(!done.meter.clipped);
    assert!((done.meter.hold_db[0] + 1.0).abs() < 0.001);
}
