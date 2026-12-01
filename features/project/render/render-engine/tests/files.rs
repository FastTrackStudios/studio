//! Renders made into files, and listens kept: on a song of two generated
//! tones and two regions.

mod support;

use std::{path::Path, sync::Arc};

use marker::{MarkId, MarkerAction, Marks, Region};
use render::{
    Answered, Bands, Channels, FileType, Format, Listen, ListenError, Listening, Naming, Normalize, Point, Range, RenderRequest, Sample, Source,
    Span,
};
use render_engine::RenderEngine;
use support::{RATE, Tones, tone};
use track::{Track, TrackId};

/// Two tones (220 Hz on track 1 from 0.25 s, 330 Hz on track 2 from 1 s),
/// 3 s long, regions Verse (0.5–1.5 s) and Chorus (1.5–2.5 s), in `dir`.
fn song(dir: &Path) -> Arc<Tones> {
    let mut marks = Marks::default();
    for (id, from, to, name) in [(1, 0.5, 1.5, "Verse"), (2, 1.5, 2.5, "Chorus")] {
        marks = marks
            .apply(&MarkerAction::AddRegion {
                region: Region::new(MarkId(id), from, to, name),
            })
            .unwrap();
    }
    Tones::new(
        vec![
            (Track::new(TrackId(1), "Bass"), tone(220.0, 0.5, 0.25, 2.0, 3.0)),
            (Track::new(TrackId(2), "Keys"), tone(330.0, 0.4, 1.0, 1.5, 3.0)),
        ],
        marks,
        &dir.display().to_string(),
    )
}

/// A WAV file's samples as floats, and its spec.
fn read(path: &Path) -> (hound::WavSpec, Vec<f32>) {
    let mut reader = hound::WavReader::open(path).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
    let spec = reader.spec();
    let samples = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().map(Result::unwrap).collect(),
        hound::SampleFormat::Int => {
            let full = f32::from(1_u16 << (spec.bits_per_sample.min(16) - 1)) * if spec.bits_per_sample > 16 { (1 << (spec.bits_per_sample - 16)) as f32 } else { 1.0 };
            reader.samples::<i32>().map(|s| s.unwrap() as f32 / full).collect()
        }
    };
    (spec, samples)
}

fn request(source: Source, range: Range) -> RenderRequest {
    RenderRequest {
        source,
        range,
        ..RenderRequest::default()
    }
}

#[test]
fn stems_of_each_region_are_named_as_asked_and_sum_to_the_master() {
    let dir = tempfile::tempdir().unwrap();
    let engine = RenderEngine::new(song(dir.path()));
    let stems = RenderRequest {
        naming: Naming {
            folder: "Renders".into(),
            pattern: "$region $tracknumber $track".into(),
        },
        ..request(Source::Stems { tracks: [TrackId(1), TrackId(2)].into() }, Range::EachRegion)
    };
    let files = engine.render(&stems).unwrap();
    let names: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(names, [
        "Renders/Verse 01 Bass.wav",
        "Renders/Verse 02 Keys.wav",
        "Renders/Chorus 01 Bass.wav",
        "Renders/Chorus 02 Keys.wav"
    ]);
    for file in &files {
        let (spec, samples) = read(&dir.path().join(&file.path));
        assert_eq!((spec.sample_rate, spec.channels, file.frames), (48_000, 2, 48_000), "{}", file.path);
        assert_eq!(samples.len(), 2 * 48_000);
    }
    let master = engine
        .render(&RenderRequest {
            naming: Naming {
                folder: "Renders".into(),
                pattern: "$region master".into(),
            },
            ..request(Source::Master, Range::EachRegion)
        })
        .unwrap();
    for (region, master) in ["Verse", "Chorus"].into_iter().zip(&master) {
        let (_, whole) = read(&dir.path().join(&master.path));
        let (_, bass) = read(&dir.path().join(format!("Renders/{region} 01 Bass.wav")));
        let (_, keys) = read(&dir.path().join(format!("Renders/{region} 02 Keys.wav")));
        let worst = whole.iter().zip(bass.iter().zip(&keys)).map(|(m, (b, k))| (m - (b + k)).abs()).fold(0.0_f32, f32::max);
        assert_eq!(worst, 0.0, "{region}: the stems sum to the master exactly (nothing nonlinear on it)");
    }
}

#[test]
fn a_region_render_is_that_span_of_the_whole_song_render() {
    let dir = tempfile::tempdir().unwrap();
    let engine = RenderEngine::new(song(dir.path()));
    let whole = engine.render(&request(Source::Master, Range::WholeSong)).unwrap();
    assert_eq!((whole[0].path.as_str(), whole[0].frames), ("Renders/Song.wav", 3 * 48_000));
    let chorus = engine
        .render(&RenderRequest {
            naming: Naming {
                folder: "Renders".into(),
                pattern: "$region".into(),
            },
            ..request(Source::Master, Range::Region { region: MarkId(2) })
        })
        .unwrap();
    let (_, whole) = read(&dir.path().join(&whole[0].path));
    let (_, chorus) = read(&dir.path().join(&chorus[0].path));
    assert_eq!(chorus[..], whole[2 * 72_000..2 * 120_000], "1.5 s to 2.5 s, sample for sample");
}

#[test]
fn a_format_s_rate_channels_and_samples_are_what_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let engine = RenderEngine::new(song(dir.path()));
    let files = engine
        .render(&RenderRequest {
            format: Format {
                sample_rate: 44_100,
                sample: Sample::Int16,
                channels: Channels::Mono,
                file_type: FileType::Wav,
            },
            ..request(Source::Master, Range::Span { from: 0.0, to: 2.0 })
        })
        .unwrap();
    let (spec, samples) = read(&dir.path().join(&files[0].path));
    assert_eq!((spec.sample_rate, spec.channels, spec.bits_per_sample), (44_100, 1, 16));
    assert_eq!((samples.len(), files[0].frames), (88_200, 88_200));
    // Resampled, the tone is where it was: silent before 0.25 s, sounding after.
    assert!(samples[..11_000].iter().all(|s| s.abs() < 1e-3) && samples[11_200..11_700].iter().any(|s| s.abs() > 0.05));
    let flac = engine.render(&RenderRequest {
        format: Format {
            file_type: FileType::Flac,
            sample: Sample::Int24,
            ..Format::default()
        },
        ..request(Source::Master, Range::WholeSong)
    });
    assert!(matches!(flac, Err(ListenError::NotYet { .. })), "{flac:?}");
    assert!(!dir.path().join("Renders/Song.flac").exists());
}

#[test]
fn a_loudness_target_is_measured_on_the_file_and_a_tail_can_end_at_silence() {
    let dir = tempfile::tempdir().unwrap();
    let engine = RenderEngine::new(song(dir.path()));
    let loud = engine
        .render(&RenderRequest {
            normalize: Normalize::Loudness { lufs: -23.0, ceiling: None },
            ..request(Source::Master, Range::WholeSong)
        })
        .unwrap();
    assert!((loud[0].loudness.integrated_lufs + 23.0).abs() < 0.05, "{:?}", loud[0]);
    let (_, written) = read(&dir.path().join(&loud[0].path));
    let measured = render_engine::measure::loudness(&written, RATE);
    assert!((measured.integrated_lufs + 23.0).abs() < 0.05, "measured again from the file: {measured:?}");
    // A tail to silence ends where the tones have died away, not at its most.
    let tail = |until| {
        engine
            .render(&RenderRequest {
                tail_ms: 30_000,
                tail_until_db: until,
                ..request(Source::Master, Range::Span { from: 0.0, to: 1.0 })
            })
            .unwrap()[0]
            .frames
    };
    let (whole, until_quiet) = (tail(None), tail(Some(-60.0)));
    assert_eq!(whole, 31 * 48_000);
    assert!(until_quiet < whole && until_quiet > 48_000 * 2, "{until_quiet}");
}

/// Jobs that ask every job to stop the moment it starts.
struct StopAtOnce(jobs_fake::BoardJobs);

impl jobs::Jobs for StopAtOnce {
    fn start(&self, label: String, total: u64, cancellable: bool) -> jobs::JobId {
        let id = self.0.start(label, total, cancellable);
        self.0.cancel(id).unwrap();
        id
    }
    fn progress(&self, id: jobs::JobId, done: u64, total: u64) -> Result<(), jobs::JobError> {
        self.0.progress(id, done, total)
    }
    fn finish(&self, id: jobs::JobId) {
        self.0.finish(id);
    }
    fn is_cancelled(&self, id: jobs::JobId) -> bool {
        self.0.is_cancelled(id)
    }
    fn list(&self) -> Vec<jobs::Job> {
        self.0.list()
    }
    fn cancel(&self, id: jobs::JobId) -> Result<(), jobs::JobError> {
        self.0.cancel(id)
    }
}

#[test]
fn a_render_stopped_part_way_leaves_no_file_and_one_left_to_run_finishes_its_job() {
    let dir = tempfile::tempdir().unwrap();
    let stopping = Arc::new(StopAtOnce(jobs_fake::BoardJobs::new()));
    let engine = RenderEngine::new(song(dir.path())).with_jobs(stopping.clone());
    assert_eq!(engine.render(&request(Source::Master, Range::WholeSong)), Err(ListenError::Cancelled));
    let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().flat_map(|e| std::fs::read_dir(e.path()).into_iter().flatten().flatten()).collect();
    assert!(left.is_empty(), "nothing written, nothing half written: {left:?}");
    assert!(jobs::Jobs::list(&*stopping).is_empty(), "the job is off the board");
    let board = Arc::new(jobs_fake::BoardJobs::new());
    let engine = RenderEngine::new(song(dir.path())).with_jobs(board.clone());
    engine.render(&request(Source::Master, Range::WholeSong)).unwrap();
    assert!(jobs::Jobs::list(&*board).is_empty() && dir.path().join("Renders/Song.wav").exists());
}

fn listen(span: Span) -> Listen {
    Listen {
        points: vec![Point::post_fader(TrackId(1)), Point::post_fader(TrackId(2))],
        span,
        solo: Default::default(),
        fresh: false,
        exact: true,
        bands: Bands::Octave,
    }
}

#[test]
fn a_listen_is_kept_until_the_song_changes_and_the_same_render_twice_nulls() {
    let dir = tempfile::tempdir().unwrap();
    let tones = song(dir.path());
    let engine = RenderEngine::new(tones.clone());
    let first = engine.listen(listen(Span::new(0.0, 2.0))).unwrap();
    assert_eq!(first.rendered.answered, Answered::Rendered);
    let again = engine.listen(listen(Span::new(0.0, 2.0))).unwrap();
    assert_eq!(again.rendered.answered, Answered::Replayed, "nothing it hears changed");
    assert_eq!(again.points, first.points, "the same answer");
    tones.edit();
    let edited = engine.listen(listen(Span::new(0.0, 2.0))).unwrap();
    assert_eq!(edited.rendered.answered, Answered::Rendered, "an edit: what was kept can't be found");
    assert_eq!(engine.listen_cache().recordings, 4);
    assert_eq!(engine.forget_listen_cache().recordings, 0);
    // A null test: the same render twice, one minus the other, is silence.
    let render = |name: &str| {
        let files = engine
            .render(&RenderRequest {
                naming: Naming {
                    folder: "Null".into(),
                    pattern: name.into(),
                },
                ..request(Source::Master, Range::WholeSong)
            })
            .unwrap();
        read(&dir.path().join(&files[0].path)).1
    };
    let (a, b) = (render("a"), render("b"));
    assert!(a.iter().zip(&b).all(|(x, y)| x - y == 0.0) && a.iter().any(|s| *s != 0.0));
}
