//! Renders made into files, and listens kept: on a song of two generated
//! tones and two regions.

use super::support;

use std::{path::Path, sync::Arc};

use crate::RenderEngine;
use marker::{MarkId, MarkerAction, Marks, Region};
use render::{
    Answered, Bands, Channels, FileType, Format, Listen, ListenError, Listening, Naming, Normalize, Point, Range, RenderRequest, Sample,
    Source, Span,
};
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
            let full = f32::from(1_u16 << (spec.bits_per_sample.min(16) - 1))
                * if spec.bits_per_sample > 16 {
                    (1 << (spec.bits_per_sample - 16)) as f32
                } else {
                    1.0
                };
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
        ..request(
            Source::Stems {
                tracks: [TrackId(1), TrackId(2)].into(),
            },
            Range::EachRegion,
        )
    };
    let files = engine.render(&stems).unwrap();
    let names: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        names,
        [
            "Renders/Verse 01 Bass.wav",
            "Renders/Verse 02 Keys.wav",
            "Renders/Chorus 01 Bass.wav",
            "Renders/Chorus 02 Keys.wav"
        ]
    );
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
        let worst = whole
            .iter()
            .zip(bass.iter().zip(&keys))
            .map(|(m, (b, k))| (m - (b + k)).abs())
            .fold(0.0_f32, f32::max);
        assert_eq!(
            worst, 0.0,
            "{region}: the stems sum to the master exactly (nothing nonlinear on it)"
        );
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
            normalize: Normalize::Loudness {
                lufs: -23.0,
                ceiling: None,
            },
            ..request(Source::Master, Range::WholeSong)
        })
        .unwrap();
    assert!((loud[0].loudness.integrated_lufs + 23.0).abs() < 0.05, "{:?}", loud[0]);
    let (_, written) = read(&dir.path().join(&loud[0].path));
    let measured = crate::measure::loudness(&written, RATE);
    assert!(
        (measured.integrated_lufs + 23.0).abs() < 0.05,
        "measured again from the file: {measured:?}"
    );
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
    assert_eq!(
        engine.render(&request(Source::Master, Range::WholeSong)),
        Err(ListenError::Cancelled)
    );
    let left: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .flat_map(|e| std::fs::read_dir(e.path()).into_iter().flatten().flatten())
        .collect();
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
    assert_eq!(
        edited.rendered.answered,
        Answered::Rendered,
        "an edit: what was kept can't be found"
    );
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

/// A sum (track 1) of two mics: track 3 hears track 2's strokes 24 samples
/// later, turned over.
fn piece(dir: &Path) -> (Arc<Tones>, Vec<f64>) {
    let hits: Vec<f64> = (0..8).map(|n| 0.5 + n as f64 * 0.25).collect();
    let mut close = vec![0.0_f32; 2 * 3 * RATE as usize];
    for (n, at) in hits.iter().enumerate() {
        let one = tone(180.0, 0.6, *at, 0.15, 3.0);
        close.iter_mut().zip(one).for_each(|(c, s)| *c += s);
        // A stick's click: a millisecond of noise on the attack.
        let start = 2 * (*at * f64::from(RATE)) as usize;
        let mut state = 0x9e37_79b9_u64 + n as u64;
        for k in 0..96 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            close[start + k] += ((state >> 40) as f32 / (1u64 << 23) as f32 - 1.0) * 0.5 * (1.0 - k as f32 / 96.0);
        }
    }
    let far: Vec<f32> = (0..close.len())
        .map(|i| i.checked_sub(48).map_or(0.0, |j| -close[j] * 0.7))
        .collect();
    let sum: Vec<f32> = close.iter().zip(&far).map(|(a, b)| a + b).collect();
    let mut folder = Track::new(TrackId(1), "Piece");
    folder.parent = None;
    let mut near = Track::new(TrackId(2), "Near");
    near.parent = Some(TrackId(1));
    let mut away = Track::new(TrackId(3), "Far");
    away.parent = Some(TrackId(1));
    (
        Tones::new(
            vec![(folder, sum), (near, close), (away, far)],
            Marks::default(),
            &dir.display().to_string(),
        ),
        hits,
    )
}

#[test]
fn a_piece_s_hits_say_each_mic_s_offset_and_its_alignment_puts_it_right() {
    let dir = tempfile::tempdir().unwrap();
    let (tones, hits) = piece(dir.path());
    let engine = RenderEngine::new(tones);
    let heard = engine
        .listen_hits(render::ListenHits {
            sum: TrackId(1),
            mics: Default::default(),
            reference: Some(TrackId(2)),
            hits: hits.clone(),
            of: None,
            others: Vec::new(),
            change: Vec::new(),
            at: render::Tap::PostFader,
            window_pre_ms: 10.0,
            window_ms: None,
            exact: true,
        })
        .unwrap();
    let far = heard.mics.iter().find(|m| m.track == TrackId(3)).unwrap();
    assert_eq!((far.offset_samples, far.inverted, far.offset_clear), (24, true, true), "{far:?}");
    assert!(far.against_rest < 0.0, "it pulls against the near mic");
    assert!(heard.coherence.2 < 0.0, "the two cancel in the sum");
    let aligned = engine
        .align_mics(render::AlignMics {
            sum: TrackId(1),
            mics: Default::default(),
            reference: Some(TrackId(2)),
            hits,
            max_ms: 1.0,
            invert: true,
            allpass: true,
            exact: true,
        })
        .unwrap();
    let fix = aligned.mics[0].chosen.clone().expect("a fix gains");
    // Moved back by about its 24 samples (within 0.1 dB of the best, the
    // smaller move wins: `choose_fix`), and turned over.
    assert_eq!((aligned.mics[0].track, fix.invert), (TrackId(3), true), "{fix:?}");
    assert!((-24..=-20).contains(&fix.delay_samples), "{fix:?}");
    assert!(aligned.predicted.level > 3.0, "the sum is fuller: {:?}", aligned.predicted);
}

/// Every progress a job reports, as (done, total).
struct Recorded(jobs_fake::BoardJobs, std::sync::Mutex<Vec<(u64, u64)>>);

impl jobs::Jobs for Recorded {
    fn start(&self, label: String, total: u64, cancellable: bool) -> jobs::JobId {
        self.0.start(label, total, cancellable)
    }
    fn progress(&self, id: jobs::JobId, done: u64, total: u64) -> Result<(), jobs::JobError> {
        self.1.lock().unwrap().push((done, total));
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

/// A render of samples (what `Engine::render_song_wav` asks for) says how
/// big it is: its job's progress counts up to a total that is the frames
/// it renders, not 0 of 0.
#[test]
fn rendering_samples_reports_its_progress_out_of_its_size() {
    let dir = tempfile::tempdir().unwrap();
    let board = Arc::new(Recorded(jobs_fake::BoardJobs::new(), std::sync::Mutex::default()));
    let engine = RenderEngine::new(song(dir.path())).with_jobs(board.clone());
    let files = engine
        .render_samples(&request(Source::Master, Range::WholeSong), Arc::default(), |_| {})
        .unwrap();
    let frames = (files[0].1.len() / 2) as u64;
    let seen = board.1.lock().unwrap().clone();
    assert!(!seen.is_empty(), "it reported progress");
    assert!(
        seen.iter().all(|(_, total)| *total == frames),
        "every report out of {frames}: {seen:?}"
    );
    assert_eq!(seen.last().map(|(done, _)| *done), Some(frames), "and it ends done");
}

/// Two renders at once have one name on the board: whoever waits for one is
/// told which job it is, and stops that one alone.
#[test]
fn rendering_samples_says_which_job_it_is_and_ends_by_its_own_stop() {
    use jobs::Jobs as _;
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let board = Arc::new(Recorded(jobs_fake::BoardJobs::new(), std::sync::Mutex::default()));
    let another = board.start("Rendering".into(), 0, true);
    let engine = RenderEngine::new(song(dir.path())).with_jobs(board.clone());
    let stop = Arc::new(AtomicBool::new(false));
    let mut ours = None;
    let ended = engine.render_samples(&request(Source::Master, Range::WholeSong), stop.clone(), |id| {
        ours = Some(id);
        stop.store(true, Ordering::Relaxed);
    });
    assert_eq!(ended, Err(ListenError::Cancelled));
    assert_eq!(ours, Some(jobs::JobId(another.0 + 1)));
    assert!(board.1.lock().unwrap().is_empty(), "it went no further");
    let left: Vec<_> = board.list().iter().map(|job| (job.id, job.cancelled)).collect();
    assert_eq!(left, [(another, false)], "the other goes on");
}

/// A stem named as its track, rendered into the folder its takes are in:
/// the take was replaced by its own render. The stems go beside it.
#[test]
fn a_file_the_song_plays_is_never_rendered_over() {
    let dir = tempfile::tempdir().unwrap();
    let song = song(dir.path());
    let media = dir.path().join("Media");
    std::fs::create_dir_all(&media).unwrap();
    std::fs::write(media.join("Bass.wav"), "the take").unwrap();
    let engine = RenderEngine::new(song.clone());
    let stems = RenderRequest {
        naming: Naming {
            folder: "Media".into(),
            pattern: "$track".into(),
        },
        ..request(
            Source::Stems {
                tracks: [TrackId(1), TrackId(2)].into(),
            },
            Range::WholeSong,
        )
    };
    for named in ["Media/Bass.wav".to_owned(), media.join("Bass.wav").display().to_string()] {
        song.plays(&[&named, "Media/Not here.wav"]);
        let made: Vec<_> = engine.render(&stems).unwrap().into_iter().map(|file| file.path).collect();
        assert_eq!(made, ["Media/Bass (2).wav", "Media/Keys (2).wav"], "named {named}");
        for path in made {
            std::fs::remove_file(dir.path().join(path)).unwrap();
        }
    }
    // Nor by a listen's files, or its master's.
    std::fs::write(media.join("01 Bass.wav"), "another take").unwrap();
    song.plays(&["Media/Bass.wav", "Media/01 Bass.wav"]);
    let points = |master: Option<&str>, track: u64| render::RenderPoints {
        points: vec![Point::post_fader(TrackId(track))],
        span: Span { from: 0.0, to: 0.5 },
        folder: Some(media.display().to_string()),
        exact: false,
        master: master.map(str::to_owned),
    };
    for request in [points(None, 1), points(Some("Bass"), 2)] {
        let refused = engine.render_points(request);
        assert!(
            matches!(refused, Err(ListenError::Render(render::RenderError::OverMedia { .. }))),
            "{refused:?}"
        );
    }
    assert_eq!(std::fs::read(media.join("01 Bass.wav")).unwrap(), b"another take");
    assert_eq!(std::fs::read(media.join("Bass.wav")).unwrap(), b"the take");
    assert!(!media.join("Keys.wav").exists(), "nothing is rendered when one can't be");
}

#[test]
fn passage_keeps_earlier_hits_and_modulation_phase() {
    use render::{Hears, Mixdown, Mixing, SongNow};
    struct Kit(Arc<Tones>);
    struct Playing {
        frame: u64,
        take: f32,
        phase: u32,
    }
    impl Mixdown for Kit {
        fn rate(&self) -> u32 {
            RATE
        }
        fn song(&self) -> SongNow {
            self.0.song()
        }
        fn start(&self, _: &Hears, from: f64, _: f64) -> Result<Box<dyn Mixing>, String> {
            Ok(Box::new(Playing {
                frame: (from * f64::from(RATE)).round() as u64,
                take: 0.25,
                phase: 0,
            }))
        }
    }
    impl Mixing for Playing {
        fn render(&mut self, frames: u64, out: &mut Vec<f32>) -> Result<(), String> {
            for _ in 0..frames {
                // A kit alternating two takes on the left, a free-running modulation on the right.
                let hit = if self.frame == 10 || self.frame == u64::from(RATE) * 2 + 7 {
                    self.take = -self.take;
                    self.take
                } else {
                    0.
                };
                out.extend([hit, self.phase as f32 / 193.]);
                self.phase = (self.phase + 1) % 193;
                self.frame += 1;
            }
            Ok(())
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let engine = RenderEngine::new(Arc::new(Kit(song(dir.path()))));
    let play = |range| {
        engine
            .render_samples(&request(Source::Master, range), Arc::default(), |_| {})
            .unwrap()
            .remove(0)
            .1
    };
    let whole = play(Range::WholeSong);
    let passage = play(Range::Span { from: 2., to: 3. });
    assert_eq!(passage[14], 0.25);
    assert!(passage == whole[4 * RATE as usize..]);
}

/// "Render the selected range of this track": the app fills in its time
/// selection, the render is a job on the board that counts to its size, and
/// its one file is that passage of that track, the sample the whole track's
/// file has there, nothing of the other track in it.
#[test]
fn a_track_s_selected_range_is_written_by_a_job() {
    use render::ListenAction;
    let dir = tempfile::tempdir().unwrap();
    let board = Arc::new(Recorded(jobs_fake::BoardJobs::new(), std::sync::Mutex::default()));
    let engine = RenderEngine::new(song(dir.path())).with_jobs(board.clone());
    let keys = |range, name: &str| RenderRequest {
        naming: Naming {
            folder: "Renders".into(),
            pattern: name.into(),
        },
        ..request(
            Source::Alone {
                tracks: [TrackId(2)].into(),
            },
            range,
        )
    };
    let whole = engine.render(&keys(Range::WholeSong, "Whole")).unwrap();
    board.1.lock().unwrap().clear();

    let asked = ListenAction::StartRender(render::RenderMix {
        request: keys(Range::TimeSelection, "Passage"),
        change: Vec::new(),
        bypass_signal: false,
        exact: true,
        full: false,
    })
    .with_time_selection(Some((0.75, 1.75)));
    let ListenAction::StartRender(mix) = asked else {
        panic!("still a render")
    };
    let started = engine.start_render(mix).unwrap();
    engine.wait_render(started.id);

    let done = engine.read_render(Some(started.id), false, None).unwrap();
    assert_eq!(
        done.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(),
        ["Renders/Passage.wav"]
    );
    let seen = board.1.lock().unwrap().clone();
    assert_eq!(seen.last(), Some(&(48_000, 48_000)), "a job, counted to its second of sound");
    let (_, whole) = read(&dir.path().join(&whole[0].path));
    let (_, passage) = read(&dir.path().join(&done.files[0].path));
    assert_eq!(passage[..], whole[2 * 36_000..2 * 84_000], "0.75 s to 1.75 s, sample for sample");
    assert!(passage[..2 * 12_000].iter().all(|s| *s == 0.0), "the bass there isn't in it");
}

/// A few tracks took as long as the whole song and nothing in the answer
/// said whether they were rendered together, or why not.
#[test]
fn rendered_points_say_how_they_were_rendered() {
    let dir = tempfile::tempdir().unwrap();
    let engine = RenderEngine::new(song(dir.path()));
    let points = |tracks: &[u64], master: Option<&str>| {
        let files = engine
            .render_points(render::RenderPoints {
                points: tracks.iter().map(|track| Point::post_fader(TrackId(*track))).collect(),
                span: Span { from: 0.0, to: 0.5 },
                folder: Some(dir.path().join("Listen").display().to_string()),
                exact: true,
                master: master.map(str::to_owned),
            })
            .unwrap();
        assert!(
            files.iter().all(|file| file.rendered == files[0].rendered),
            "one answer for them all"
        );
        files[0].rendered.clone()
    };
    // This mix taps nothing: each alone, and why.
    let both = points(&[1, 2], None);
    assert_eq!(both.answered, render::Answered::Rendered);
    assert_eq!((both.passes, both.tracks_rendered), (2, 2));
    assert_eq!(both.apart.as_deref(), Some("this mix taps nothing"));
    assert!(both.ms > 0.0 && both.realtime_factor > 0.0);
    // Nothing changed: heard again, not rendered; the master is new.
    let again = points(&[1, 2], Some("Mix"));
    assert_eq!(again.answered, render::Answered::Replayed);
    assert_eq!((again.passes, again.tracks_replayed), (1, 2));
    // One alone has nothing to be apart from.
    assert_eq!(points(&[1], None).apart, None);
}

/// Two renders asked for at once look at the same folder: neither says it
/// can't be written to for the other's having looked.
#[test]
fn a_folder_looked_at_by_several_renders_at_once_takes_files() {
    let dir = tempfile::tempdir().unwrap();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..500 {
                    crate::files::takes_files(dir.path()).expect("it takes files");
                }
            });
        }
    });
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "nothing left there");
}

/// Nothing showed a listen going on, and nothing could stop it or make it
/// wait.
#[test]
fn a_listen_and_rendered_points_are_jobs_that_stop_before_the_song_is_copied() {
    let dir = tempfile::tempdir().unwrap();
    let span = Span { from: 0.0, to: 0.5 };
    let points = render::RenderPoints {
        points: vec![Point::post_fader(TrackId(1))],
        span,
        folder: Some(dir.path().join("Listen").display().to_string()),
        exact: true,
        master: None,
    };
    let board = Arc::new(Recorded(jobs_fake::BoardJobs::new(), std::sync::Mutex::default()));
    let engine = RenderEngine::new(song(dir.path())).with_jobs(board.clone());
    engine.listen(listen(span)).unwrap();
    let seen = std::mem::take(&mut *board.1.lock().unwrap());
    assert_eq!(seen.last(), Some(&(24_000, 24_000)), "counted to the end: {seen:?}");
    assert!(jobs::Jobs::list(&*board).is_empty(), "off the board when it's done");
    let stopping = Arc::new(StopAtOnce(jobs_fake::BoardJobs::new()));
    let engine = RenderEngine::new(song(dir.path())).with_jobs(stopping);
    assert_eq!(engine.listen(listen(span)).unwrap_err(), ListenError::Cancelled);
    assert_eq!(engine.render_points(points).unwrap_err(), ListenError::Cancelled);
    assert!(!dir.path().join("Listen").exists(), "nothing written");
}
