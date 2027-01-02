//! Bounces ([`render::BounceRequest`]): each song's mix and stems made in
//! one pass of its mix ([`Mixdown::start_tapped`]), its master and each bus
//! tapped in time with it, so every file of a song starts together and is
//! exactly as long. A mix that can't tap a bus has each file played alone,
//! as long as the first.
//!
//! What a pass plays goes to a folder of parts beside the files (32-bit
//! float, at the mix's rate), so a long song's stems aren't all held in
//! memory; then each part is brought to the format's rate, measured and
//! written under its name. A song stopped or failed part way leaves no file.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::{Duration, Instant},
};

use jobs::{JobId, Jobs as _, JobsRef};
use render::{
    BounceId, BouncePhase, BounceReport, BounceRequest, BouncedFile, BouncedSong, Hears, Holds, ListenError, Mixdown, Point, TAIL_QUIET_MS,
};
use track::TrackId;

use crate::{files, measure};

/// A bus never heard over this (−120 dBFS) is silent: no file.
const SILENT: f32 = 1e-6;

/// How many of a song's files are measured and written at once.
const WRITERS: usize = 4;

/// One song to bounce.
pub struct SongToBounce {
    pub title: String,
    /// Its place among the songs asked for, from 1, when there are several.
    pub place: Option<usize>,
    /// Which version of it, and the edits that make it: in what `load`
    /// gives already, said in the report.
    pub version: render::BounceVersion,
    /// Reads it, on the bounce's own thread when its turn comes: a set's
    /// songs aren't all held at once. Or why it can't be played.
    pub load: Load,
}

/// How a song is read when its turn comes.
pub type Load = Box<dyn FnOnce() -> Result<Loaded, String> + Send>;

/// A song as it will be bounced: nothing done to it since changes it.
pub struct Loaded {
    pub mix: Arc<dyn Mixdown>,
    /// A set entry can name a specific stretch of its session.
    pub span: Option<render::Span>,
    /// Its stems, in order, when stems are asked for.
    pub buses: Vec<TrackId>,
    /// The buses asked for that it doesn't have.
    pub missing: Vec<String>,
    /// Those of a name several of its tracks have ([`render::Buses::shared`]).
    pub shared: Vec<String>,
    /// The step of its history it's as, and whether it was edited since
    /// ([`BouncedSong::revision`]).
    pub revision: Option<u64>,
    pub edited_since: bool,
}

#[derive(Default)]
struct Kept {
    reports: BTreeMap<BounceId, BounceReport>,
    thread: Option<JoinHandle<()>>,
}

/// The bounces an engine makes, one at a time, on a thread of its own.
#[derive(Clone)]
pub struct Bounces {
    kept: Arc<Mutex<Kept>>,
    /// Told when one is over.
    over: Arc<Condvar>,
    jobs: JobsRef,
}

impl Bounces {
    #[must_use]
    pub fn new(jobs: JobsRef) -> Bounces {
        Bounces {
            kept: Arc::default(),
            over: Arc::default(),
            jobs,
        }
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Bounce `songs`, in order, into `folder`: the report as it starts.
    ///
    /// # Errors
    ///
    /// One is running; there is no song; the folder's drive isn't connected;
    /// no thread to run it on.
    pub fn start(&self, songs: Vec<SongToBounce>, request: BounceRequest, folder: PathBuf) -> Result<BounceReport, ListenError> {
        request.check().map_err(ListenError::Render)?;
        if songs.is_empty() {
            return Err(ListenError::Render(render::RenderError::NothingToRender));
        }
        if let Some(why) = connected_drives::away_for_files(&folder) {
            return Err(ListenError::Failed { why });
        }
        let mut kept = self.kept();
        if kept.reports.values().any(BounceReport::running) {
            return Err(ListenError::RenderRunning);
        }
        let id = kept.reports.keys().next_back().map_or(1, |last| last + 1);
        let label = match songs.as_slice() {
            [one] => format!("Bouncing {}", one.title),
            _ => format!("Bouncing {} songs", songs.len()),
        };
        let job = self.jobs.start(label, 1_000, true);
        let report = BounceReport {
            id,
            job: Some(job.0),
            folder: folder.display().to_string(),
            phase: BouncePhase::Running,
            songs: songs
                .iter()
                .map(|song| BouncedSong {
                    title: song.title.clone(),
                    version: song.version.name.clone(),
                    change: song.version.change.clone(),
                    mastering: song.version.mastering.unwrap_or(request.mastering),
                    ..BouncedSong::default()
                })
                .collect(),
            ..BounceReport::default()
        };
        kept.reports.insert(id, report.clone());
        let run = Run {
            plugin_stopped_export: false,
            bounces: self.clone(),
            id,
            job,
            started: Instant::now(),
            placed: false,
            songs: songs.len(),
            song: 0,
            song_s: 0.0,
            done_s: 0.0,
        };
        // Let go first: refused a thread, `run` is dropped here, and says so
        // in the report.
        drop(kept);
        let thread = std::thread::Builder::new()
            .name(format!("bounce-{id}"))
            .spawn(move || {
                realtime_thread::give_way();
                run.songs(songs, &request, &folder);
            })
            .map_err(|why| {
                self.kept().reports.remove(&id);
                ListenError::Failed {
                    why: format!("no thread to bounce on: {why}"),
                }
            })?;
        self.kept().thread = Some(thread);
        Ok(report)
    }

    /// Whether one is under way.
    #[must_use]
    pub fn running(&self) -> bool {
        self.kept().reports.values().any(BounceReport::running)
    }

    /// The latest bounce's report, or bounce `id`'s.
    ///
    /// # Errors
    ///
    /// None has been made (with that number).
    pub fn read(&self, id: Option<BounceId>) -> Result<BounceReport, ListenError> {
        let kept = self.kept();
        let found = match id {
            Some(id) => kept.reports.get(&id),
            None => kept.reports.values().next_back(),
        };
        found.cloned().ok_or(ListenError::NoSuchRender { id: id.unwrap_or(1) })
    }

    /// The same once it's over, or as it is when `most` has passed.
    ///
    /// # Errors
    ///
    /// As [`read`](Self::read).
    pub fn read_when_over(&self, id: Option<BounceId>, most: Duration) -> Result<BounceReport, ListenError> {
        let id = self.read(id)?.id;
        let is_running = |kept: &mut Kept| kept.reports.get(&id).is_some_and(BounceReport::running);
        drop(self.over.wait_timeout_while(self.kept(), most, is_running));
        self.read(Some(id))
    }

    /// Wait for the bounce under way to stop, for whatever must have its
    /// files before going on (a test, the command line).
    pub fn wait(&self) {
        let thread = self.kept().thread.take();
        if let Some(thread) = thread {
            // One that panicked has said so in its report (`Run`'s drop).
            let _ = thread.join();
        }
    }
}

/// One bounce under way: what tells its report and its job.
struct Run {
    plugin_stopped_export: bool,
    bounces: Bounces,
    id: BounceId,
    job: JobId,
    started: Instant,
    /// How many songs there are, and which this is.
    /// Whether the folder has been there: gone since, it isn't made again.
    placed: bool,
    songs: usize,
    song: usize,
    /// Seconds of this song to render at most, and rendered.
    song_s: f64,
    done_s: f64,
}

impl Drop for Run {
    /// However it ended (a panic too), it is over: nothing waits on it.
    fn drop(&mut self) {
        self.tell(|report| {
            if report.running() {
                let why = "the bounce stopped unexpectedly".to_string();
                report.phase = BouncePhase::Failed { why };
            }
        });
        self.bounces.jobs.finish(self.job);
        self.bounces.over.notify_all();
    }
}

impl Run {
    fn tell(&self, change: impl FnOnce(&mut BounceReport)) {
        let mut kept = self.bounces.kept();
        if let Some(report) = kept.reports.get_mut(&self.id) {
            report.elapsed_s = self.started.elapsed().as_secs_f64();
            change(report);
        }
    }

    /// `seconds` more rendered; refused when it was asked to stop.
    fn advance(&mut self, seconds: f64) -> Result<(), ListenError> {
        if self.bounces.jobs.is_cancelled(self.job) {
            return Err(ListenError::Cancelled);
        }
        self.done_s += seconds;
        let of_song = if self.song_s > 0.0 {
            (self.done_s / self.song_s).min(1.0)
        } else {
            0.0
        };
        let progress = (self.song as f64 + of_song) / self.songs.max(1) as f64;
        let _ = self.bounces.jobs.progress(self.job, (progress * 1_000.0) as u64, 1_000);
        self.tell(|report| {
            report.progress = progress;
            report.rendered_s += seconds;
        });
        Ok(())
    }

    fn songs(mut self, songs: Vec<SongToBounce>, request: &BounceRequest, folder: &Path) {
        for (n, song) in songs.into_iter().enumerate() {
            (self.song, self.song_s, self.done_s) = (n, 0.0, 0.0);
            self.tell(|report| report.songs[n].phase = BouncePhase::Running);
            let name = render::song_name(&song.title, song.place, &song.version.name);
            // Stopped between songs, the next isn't read.
            let made = self.advance(0.0).and_then(|()| {
                let loaded = (song.load)().map_err(|why| ListenError::Failed { why })?;
                self.tell(|report| {
                    report.songs[n].missing.clone_from(&loaded.missing);
                    report.songs[n].shared.clone_from(&loaded.shared);
                    report.songs[n].revision = loaded.revision;
                    report.songs[n].edited_since = loaded.edited_since;
                });
                self.song(&loaded, request, folder, &name)
            });
            let made = made.map_err(|why| if self.placed { files::unwritten(folder, why) } else { why });
            // One that fails doesn't keep the others from being made.
            let stop = self.plugin_stopped_export || made == Err(ListenError::Cancelled);
            self.tell(|report| {
                let told = &mut report.songs[n];
                told.phase = match made {
                    Ok((files, silent)) => {
                        (told.files, told.silent) = (files, silent);
                        BouncePhase::Finished
                    }
                    Err(ListenError::Cancelled) => BouncePhase::Cancelled,
                    Err(ListenError::Failed { why }) => BouncePhase::Failed { why },
                    Err(why) => BouncePhase::Failed { why: why.to_string() },
                };
            });
            if stop {
                break;
            }
            let versions = request.versions.len();
            if request.matched && (n + 1) % versions == 0 {
                self.match_versions(n + 1 - versions..n + 1, request, folder);
            }
        }
        self.tell(|report| {
            report.phase = report.outcome();
            if report.phase == BouncePhase::Finished {
                report.progress = 1.0;
            }
        });
    }

    /// The mixes of one song's versions, `these` in the report, written
    /// again at the loudness of the quietest. One that can't be is said by
    /// its version, whose own files stay.
    fn match_versions(&self, these: std::ops::Range<usize>, request: &BounceRequest, folder: &Path) {
        let Ok(report) = self.bounces.read(Some(self.id)) else { return };
        let mixes: Vec<Option<&BouncedFile>> = report.songs[these.clone()]
            .iter()
            .map(|song| song.files.iter().find(|file| file.holds == Holds::Mix))
            .collect();
        let loudnesses: Vec<Option<f64>> = mixes.iter().map(|mix| mix.map(|mix| mix.loudness.integrated_lufs)).collect();
        for ((n, mix), gain) in these.zip(mixes).zip(render::matched_gains(&loudnesses)) {
            let Some((mix, gain_db)) = mix.zip(gain) else { continue };
            let made = if self.bounces.jobs.is_cancelled(self.job) {
                Err(ListenError::Cancelled)
            } else {
                turned(mix, gain_db, request.format(mix.sample_rate), folder)
            };
            self.tell(|report| match made {
                Ok(matched) => report.songs[n].matched = Some(matched),
                Err(why) => {
                    let why = format!("its files are made, but not its copy at one loudness: {why}");
                    report.songs[n].phase = BouncePhase::Failed { why };
                }
            });
        }
    }

    /// One song's files, and the buses nothing was heard of.
    fn song(
        &mut self,
        song: &Loaded,
        request: &BounceRequest,
        folder: &Path,
        name: &str,
    ) -> Result<(Vec<BouncedFile>, Vec<String>), ListenError> {
        let mix = &*song.mix;
        let now = mix.song();
        let buses: Vec<(TrackId, String)> = song
            .buses
            .iter()
            .filter(|_| request.stems)
            .filter_map(|id| now.tracks.get(*id).map(|track| (*id, track.name.clone())))
            .collect();
        if !request.mix && buses.is_empty() {
            return Err(ListenError::Render(render::RenderError::NoTracks));
        }
        if !self.placed {
            connected_drives::make_for_files(folder).map_err(|why| ListenError::Failed { why })?;
            self.placed = true;
        }
        let parts = Parts::in_folder(folder)?;
        let span = song
            .span
            .unwrap_or_else(|| render::Span::new(render::song_start(&now.marks), render::song_end(now.items_end, &now.marks)));
        let passed = self.play(mix, &buses, request, &parts.path, span)?;
        let name = free_name(folder, name);
        let mut wanted: Vec<(PathBuf, PathBuf, Holds)> = Vec::new();
        let mut silent = Vec::new();
        let mut losses = Vec::new();
        if request.mix {
            losses.push(&passed.losses);
            wanted.push((parts.path.join("mix.wav"), folder.join(format!("{name}.wav")), Holds::Mix));
        }
        let mut taken: Vec<String> = Vec::new();
        for (n, (_, bus)) in buses.iter().enumerate() {
            if passed.peaks[n] < SILENT {
                silent.push(bus.clone());
                continue;
            }
            // Two buses of one name (on a disk that ignores case, too).
            let safe = render::safe_name(bus);
            let mut file = safe.clone();
            let mut again = 2;
            while taken.contains(&file.to_lowercase()) {
                file = format!("{safe} {again}");
                again += 1;
            }
            taken.push(file.to_lowercase());
            let path = folder.join(format!("{name}{STEMS}")).join(format!("{file}.wav"));
            losses.push(passed.stem_losses.get(n).unwrap_or(&passed.losses));
            wanted.push((parts.path.join(format!("{n}.wav")), path, Holds::Stem { bus: bus.clone() }));
        }
        let format = request.format(mix.rate());
        let mut written = Vec::with_capacity(wanted.len());
        for some in wanted.chunks(WRITERS) {
            // Stopping still leaves nothing of the song behind.
            let done: Vec<Result<BouncedFile, ListenError>> = if self.bounces.jobs.is_cancelled(self.job) {
                vec![Err(ListenError::Cancelled)]
            } else {
                std::thread::scope(|scope| {
                    let each: Vec<_> = some
                        .iter()
                        .map(|(part, path, holds)| scope.spawn(|| finish(part, path, holds.clone(), mix.rate(), format)))
                        .collect();
                    each.into_iter()
                        .map(|thread| {
                            thread.join().unwrap_or_else(|_| {
                                Err(ListenError::Failed {
                                    why: "a file's writer stopped unexpectedly".into(),
                                })
                            })
                        })
                        .collect()
                })
            };
            let mut refused = None;
            for one in done {
                match one {
                    Ok(mut file) => {
                        file.losses = losses[written.len()].clone();
                        written.push(file)
                    }
                    Err(why) => refused = Some(why),
                }
            }
            if let Some(why) = refused {
                for file in &written {
                    let _ = std::fs::remove_file(&file.path);
                }
                let _ = std::fs::remove_dir(folder.join(format!("{name}{STEMS}")));
                return Err(why);
            }
        }
        Ok((written, silent))
    }

    /// The song played through once: its master into `mix.wav` and each bus
    /// into its number, in `parts`. Where the mix can't tap them, once each.
    fn play(
        &mut self,
        mix: &dyn Mixdown,
        buses: &[(TrackId, String)],
        request: &BounceRequest,
        parts: &Path,
        render::Span { from, to }: render::Span,
    ) -> Result<Passed, ListenError> {
        let rate = mix.rate();
        if !from.is_finite() || !to.is_finite() || to <= from {
            return Err(ListenError::Render(render::RenderError::EmptyRange { from, to }));
        }
        let length = Length {
            range: ((to - from) * f64::from(rate) + 0.5) as u64,
            tail: u64::from(request.tail_ms) * u64::from(rate) / 1000,
            quiet: request.tail_until_db.map(|db| 10_f32.powf(db as f32 / 20.0)),
            step: (u64::from(rate) * u64::from(TAIL_QUIET_MS) / 1000).max(1),
        };
        // All float parts stay on disk while the final mixes and stems are written.
        let frames = length.range.saturating_add(length.tail);
        let format = request.format(rate);
        let output = frames.saturating_mul(u64::from(format.sample_rate)).div_ceil(u64::from(rate));
        let stems = buses.len() as u64;
        let scratch = frames.saturating_mul(8).saturating_add(4096).saturating_mul(stems + 1);
        let finished = crate::space::wav(output, format).saturating_mul(stems + u64::from(request.mix));
        crate::space::require(parts, scratch.saturating_add(finished)).map_err(|why| ListenError::Failed { why })?;
        // A mix that taps nothing plays the song once for each file.
        self.song_s = (length.range + length.tail) as f64 / f64::from(rate);
        let upto = from + (length.range + length.tail) as f64 / f64::from(rate);
        let points: Vec<Point> = buses.iter().map(|(id, _)| Point::post_fader(*id)).collect();
        let stem = |n: usize| parts.join(format!("{n}.wav"));
        let master = parts.join("mix.wav");
        if !points.is_empty()
            && let Ok(mut playing) = mix.start_tapped(&points, true, from.min(0.), upto, files::TAPPED_CHUNK)
        {
            files::advance_to(&mut *playing, from, rate, || self.advance(0.))?;
            let paths: Vec<PathBuf> = std::iter::once(master).chain((0..points.len()).map(stem)).collect();
            let mut heard = |frames: u64| -> Result<Vec<Vec<f32>>, String> {
                let mut played = Vec::with_capacity(frames as usize * 2);
                playing.render(frames, &mut played)?;
                let mut all = vec![played];
                all.extend(playing.tapped(frames as usize));
                Ok(all)
            };
            let result = self.pass(&mut heard, &paths, length, rate);
            self.plugin_stopped_export = result.is_err() && !playing.losses().is_empty();
            let mut passed = result?;
            passed.losses = files::said(&*playing);
            passed.stem_losses = (0..points.len())
                .map(|point| [playing.losses().to_vec(), playing.tapped_warnings(point)].concat())
                .collect();
            passed.peaks.remove(0);
            return Ok(passed);
        }
        self.song_s *= (points.len() + 1) as f64;
        let alone = |run: &mut Run, hears: &Hears, path: PathBuf, length: Length| {
            let mut playing = mix.start(hears, from.min(0.), upto).map_err(|why| ListenError::Failed { why })?;
            files::advance_to(&mut *playing, from, rate, || run.advance(0.))?;
            let mut heard = |frames: u64| -> Result<Vec<Vec<f32>>, String> {
                let mut played = Vec::with_capacity(frames as usize * 2);
                playing.render(frames, &mut played)?;
                Ok(vec![played])
            };
            let result = run.pass(&mut heard, &[path], length, rate);
            run.plugin_stopped_export = result.is_err() && !playing.losses().is_empty();
            let mut passed = result?;
            passed.losses = files::said(&*playing);
            Ok::<_, ListenError>(passed)
        };
        // The master's tail says how long they all are.
        let mut passed = alone(self, &Hears::Master, master, length)?;
        passed.peaks.clear();
        let as_long = Length {
            range: passed.frames,
            tail: 0,
            ..length
        };
        for (n, point) in points.into_iter().enumerate() {
            let one = alone(self, &Hears::Point { point }, stem(n), as_long)?;
            passed.stem_losses.push(one.losses);
            passed.peaks.extend(one.peaks);
        }
        Ok(passed)
    }

    /// One pass: what `heard` gives for each stretch, into `paths` in the
    /// same order, over the range and its tail.
    fn pass(
        &mut self,
        heard: &mut dyn FnMut(u64) -> Result<Vec<Vec<f32>>, String>,
        paths: &[PathBuf],
        length: Length,
        rate: u32,
    ) -> Result<Passed, ListenError> {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writers = Vec::with_capacity(paths.len());
        for path in paths {
            writers.push(audio_files::wave::Writer::create(path, spec).map_err(|why| failed(path, why))?);
        }
        let mut peaks = vec![0.0_f32; paths.len()];
        let mut frames = 0;
        let whole = length.range + length.tail;
        while frames < whole {
            let in_tail = frames >= length.range;
            let left = if in_tail { whole - frames } else { length.range - frames };
            let most = if in_tail && length.quiet.is_some() {
                length.step
            } else {
                files::TAPPED_CHUNK as u64
            };
            let now = left.min(most);
            let all = heard(now).map_err(|why| ListenError::Failed { why })?;
            let mut loudest = 0.0_f32;
            for (((writer, samples), path), peak) in writers.iter_mut().zip(all).zip(paths).zip(&mut peaks) {
                // A tap that heard less (it came in late) is silence before.
                let missing = (now as usize * 2).saturating_sub(samples.len());
                for sample in std::iter::repeat_n(0.0, missing).chain(samples) {
                    loudest = loudest.max(sample.abs());
                    *peak = peak.max(sample.abs());
                    writer.write_sample(sample).map_err(|why| failed(path, why))?;
                }
            }
            frames += now;
            self.advance(now as f64 / f64::from(rate))?;
            if in_tail && length.quiet.is_some_and(|quiet| loudest < quiet) {
                break;
            }
        }
        for (writer, path) in writers.into_iter().zip(paths) {
            writer.finalize().map_err(|why| failed(path, why))?;
        }
        Ok(Passed {
            stem_losses: Vec::new(),
            frames,
            peaks,
            losses: Vec::new(),
        })
    }
}

/// How long a pass is, in frames at the mix's rate.
#[derive(Clone, Copy)]
struct Length {
    range: u64,
    /// Past the range, at most.
    tail: u64,
    /// The tail ends once everything stays under this for a `step`.
    quiet: Option<f32>,
    step: u64,
}

/// What a pass came to: its length, and each bus's highest sample.
struct Passed {
    /// What each stem plays without; what stopped on the way is all of theirs
    /// in a tapped pass, one shared timeline.
    stem_losses: Vec<Vec<String>>,
    losses: Vec<String>,
    frames: u64,
    peaks: Vec<f32>,
}

/// What a song's stems' folder is called, after the song's name.
const STEMS: &str = " - Stems";

/// `name`, or the first of `name (2)`, `name (3)`… that neither a mix nor a
/// stems' folder has in `folder`: a bounce never writes over another.
fn free_name(folder: &Path, name: &str) -> String {
    let taken = |name: &str| folder.join(format!("{name}.wav")).exists() || folder.join(format!("{name}{STEMS}")).exists();
    std::iter::once(name.to_owned())
        .chain((2..).map(|n| format!("{name} ({n})")))
        .find(|name| !taken(name))
        .expect("some number is free")
}

/// What a parts' folder is called, before its process and number.
const PARTS: &str = ".bouncing-";

/// The parts' folder, gone when the song is done.
struct Parts {
    path: PathBuf,
    /// Locked while the song is bounced: the app closed or crashed part way
    /// leaves the folder and lets go of this, which says it's nobody's.
    lock: Option<std::fs::File>,
}

impl Parts {
    fn in_folder(folder: &Path) -> Result<Parts, ListenError> {
        remove_left_parts(folder);
        let path = (1..)
            .map(|n| folder.join(format!("{PARTS}{}-{n}", std::process::id())))
            .find(|path| !path.exists())
            .expect("some number is free");
        std::fs::create_dir(&path).map_err(|why| failed(&path, why))?;
        // A disk that can't lock: never taken for one left behind.
        let lock = std::fs::File::create(path.join("lock")).ok().filter(|file| file.try_lock().is_ok());
        Ok(Parts { path, lock })
    }
}

impl Drop for Parts {
    fn drop(&mut self) {
        drop(self.lock.take());
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// The parts bounces before left in `folder` when their app went, taken
/// away: only a folder of our own whose lock nobody holds.
fn remove_left_parts(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some((pid, number)) = name.to_str().and_then(|s| s.strip_prefix(PARTS)?.split_once('-')) else {
            continue;
        };
        if pid.parse::<u32>().is_err() || number.parse::<u64>().is_err() || !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let lock_path = entry.path().join("lock");
        let Ok(lock) = std::fs::File::options().read(true).write(true).open(&lock_path) else {
            continue;
        };
        if lock.try_lock().is_err() {
            continue;
        }
        let Ok(files) = std::fs::read_dir(entry.path()) else { continue };
        let files = files.collect::<Result<Vec<_>, _>>();
        let Ok(files) = files else { continue };
        if !files.iter().all(|file| {
            let name = file.file_name();
            let name = name.to_string_lossy();
            let stem = name.trim_end_matches(".part").strip_suffix(".wav");
            file.file_type().is_ok_and(|t| t.is_file())
                && (name == "lock" || stem.is_some_and(|s| s == "mix" || s.parse::<usize>().is_ok()))
        }) {
            continue;
        }
        for file in files {
            if file.path() != lock_path {
                let _ = std::fs::remove_file(file.path());
            }
        }
        let _ = std::fs::remove_file(lock_path);
        let _ = std::fs::remove_dir(entry.path());
    }
}

/// A part brought to `format`'s rate, measured, and written as `path`.
fn finish(part: &Path, path: &Path, holds: Holds, from: u32, format: render::Format) -> Result<BouncedFile, ListenError> {
    let played = files::read_float(part)?;
    let frames = ((played.len() / 2) as f64 * f64::from(format.sample_rate) / f64::from(from) + 0.5) as usize;
    let samples = files::resample(&played, from, format.sample_rate, frames)?;
    drop(played);
    let loudness = measure::loudness(&samples, format.sample_rate);
    let clips = samples.iter().filter(|sample| sample.abs() > 1.0).count() as u64;
    let silent_end_s = matches!(holds, Holds::Mix)
        .then(|| late_end(&samples, format.sample_rate))
        .flatten();
    files::write_new(path, &samples, format)?;
    Ok(BouncedFile {
        losses: vec![],
        path: path.display().to_string(),
        holds,
        frames: frames as u64,
        sample_rate: format.sample_rate,
        loudness,
        clips,
        silent_end_s,
    })
}

/// `mix` once more beside it, turned by `gain_db`, named for its loudness.
fn turned(mix: &BouncedFile, gain_db: f64, format: render::Format, folder: &Path) -> Result<render::MatchedFile, ListenError> {
    let real = Path::new(&mix.path);
    crate::space::require(folder, crate::space::wav(mix.frames, format)).map_err(|why| ListenError::Failed { why })?;
    let scale = 10_f32.powf(gain_db as f32 / 20.0);
    let samples: Vec<f32> = files::read_wave(real)?.into_iter().map(|sample| sample * scale).collect();
    let integrated_lufs = mix.loudness.integrated_lufs + gain_db;
    let name = real.file_stem().unwrap_or_default().to_string_lossy();
    let path = folder.join(format!(
        "{}.wav",
        free_name(folder, &format!("{name} at {integrated_lufs:.1} LUFS"))
    ));
    files::write_new(&path, &samples, format)?;
    Ok(render::MatchedFile {
        path: path.display().to_string(),
        gain_db,
        integrated_lufs,
    })
}

/// How long stereo `samples` are silent at their end, seconds, when that is
/// long enough to say. None for silence all through.
fn late_end(samples: &[f32], rate: u32) -> Option<f64> {
    let last = samples.iter().rposition(|sample| sample.abs() > render::SILENT_END)?;
    let silent_s = (samples.len() / 2 - last / 2 - 1) as f64 / f64::from(rate);
    (silent_s >= render::LATE_END_S).then_some(silent_s)
}

fn failed(path: &Path, why: impl std::fmt::Display) -> ListenError {
    ListenError::Failed {
        why: format!("{}: {why}", path.display()),
    }
}
