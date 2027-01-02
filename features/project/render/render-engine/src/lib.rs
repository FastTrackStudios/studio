//! The render and listening engine: the `render` contract's [`Listening`]
//! service, rendering offline through a [`Mixdown`] (a fresh mix of the
//! song per file or point, apart from playback) and measuring what it
//! rendered. Only an assembly depends on it.
//!
//! - **Renders** ([`files`]): a [`RenderRequest`] planned by `render::plan`
//!   and made into files, written whole or not at all.
//! - **Measures** ([`measure`]): EBU R128 loudness, true peak and the rest
//!   of `Figures`.
//! - **Listens**: a point (or the master) rendered over a span and
//!   measured; a measure of tracks and the master; a point to a file; a
//!   track's own samples and peaks.
//! - **Live taps**: a point copied out of playback while the song plays,
//!   by the engine that plays it ([`LiveTapping`], given with
//!   [`RenderEngine::with_live_taps`]); opened and closed by the contract's
//!   rule ([`LiveTaps`]) and measured over its last seconds as a listen is.
//! - **The cache**: what a listen rendered, kept by everything that made
//!   it: the song's key (it changes with any edit), what was heard, where
//!   and how long. A stale answer can't be found; the oldest heard goes
//!   past the bound.
//!
//! Long work (a render) is a job when the engine is given a `Jobs`
//! service: its progress in frames, stopped between blocks.
//!
//! What it can't do yet is [`WAITING`], each with what it waits on.

pub mod album;
pub mod analyze;
pub mod audition;
pub mod bounce;
pub mod compare;
pub mod delivery;
pub mod files;
pub mod hits;
pub mod levels;
pub mod live;
pub mod measure;
pub mod pad;
pub mod sounds;
mod space;
pub mod stats;

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

use jobs::{JobId, Jobs as _, JobsRef};
use render::{
    AlignMics, Alignment, AnalyzeSong, Answered, Heard, Hears, HitsHeard, HowRendered, LISTEN_FORMAT, Listen, ListenCache, ListenError,
    ListenHits, Listening, LiveTapping, LiveTaps, MeasureMix, Measured, Mixdown, Peaks, Point, PointFile, PointHeard, ReadTaps, RenderMix,
    RenderPoints, RenderedFile, Samples, SectionsMeasured, SongAnalysis, Span, Tap, TapReading, TapState, TrackMeasured, TrackPeaks,
    TrackSamples, cache_limit_bytes,
};
use track::TrackId;

/// The listening names this engine doesn't answer yet, each with what it
/// waits on. Every other `listen.*` name is answered.
pub const WAITING: &[(&str, &str)] = &[];

/// Why a name in [`WAITING`] waits.
#[must_use]
pub fn waiting(name: &str) -> Option<&'static str> {
    WAITING.iter().find(|(n, _)| *n == name).map(|(_, why)| *why)
}

fn state_of(tap: render::LiveTap, heard: &render::TapHeard) -> TapState {
    TapState {
        tap,
        heard_s: heard.heard_s,
        receiving: heard.receiving,
        dropped_blocks: heard.dropped_blocks,
    }
}

/// One render's job: progress in frames, stopped between blocks.
pub struct Work<'a> {
    losses: Vec<String>,
    jobs: Option<&'a JobsRef>,
    id: Option<JobId>,
    total: u64,
    done: u64,
    /// Told what's rendered as it's rendered (the Render window's render).
    watch: Option<&'a mut dyn Watch>,
    /// Set to stop it between blocks (as a job's cancel does).
    stop: Option<Arc<std::sync::atomic::AtomicBool>>,
}

/// What follows a render as it goes: each file begun, every block heard
/// (interleaved stereo at the mix's rate, before it's resampled or
/// normalised), and each file as written.
pub trait Watch {
    fn losses(&mut self, _index: usize, _losses: &[String]) {}
    fn file_started(&mut self, index: usize);
    fn heard(&mut self, block: &[f32]);
    fn file_written(&mut self, index: usize, written: &[f32], channels: usize, rate: u32);
}

impl<'a> Work<'a> {
    fn start(jobs: Option<&'a JobsRef>, label: String) -> Work<'a> {
        Work {
            losses: vec![],
            id: jobs.map(|jobs| jobs.start(label, 0, true)),
            jobs,
            total: 0,
            done: 0,
            watch: None,
            stop: None,
        }
    }

    /// And told what's rendered, and stopped when `stop` is set.
    fn watched(mut self, watch: &'a mut dyn Watch, stop: Arc<std::sync::atomic::AtomicBool>) -> Work<'a> {
        self.watch = Some(watch);
        self.stop = Some(stop);
        self
    }

    /// A block heard, for whoever watches.
    pub fn heard(&mut self, block: &[f32]) {
        if let Some(watch) = self.watch.as_deref_mut() {
            watch.heard(block);
        }
    }

    /// File `index` begun, for whoever watches.
    pub fn file_started(&mut self, index: usize) {
        if let Some(watch) = self.watch.as_deref_mut() {
            watch.file_started(index);
        }
    }

    /// File `index` written as `written`, for whoever watches.
    pub fn file_written(&mut self, index: usize, written: &[f32], channels: usize, rate: u32) {
        if let Some(watch) = self.watch.as_deref_mut() {
            watch.losses(index, &self.losses);
            watch.file_written(index, written, channels, rate);
        }
    }

    /// How many frames the whole job renders.
    pub fn total(&mut self, frames: u64) {
        self.total = frames;
    }

    /// `frames` more rendered; refused when the job was asked to stop.
    ///
    /// # Errors
    ///
    /// [`ListenError::Cancelled`].
    pub fn advance(&mut self, frames: u64) -> Result<(), ListenError> {
        if self
            .stop
            .as_ref()
            .is_some_and(|stop| stop.load(std::sync::atomic::Ordering::Relaxed))
        {
            return Err(ListenError::Cancelled);
        }
        let (Some(jobs), Some(id)) = (self.jobs, self.id) else {
            self.done += frames;
            return Ok(());
        };
        if jobs.is_cancelled(id) {
            return Err(ListenError::Cancelled);
        }
        self.done += frames;
        let _ = jobs.progress(id, self.done, self.total);
        Ok(())
    }
}

impl Drop for Work<'_> {
    fn drop(&mut self) {
        if let (Some(jobs), Some(id)) = (self.jobs, self.id) {
            jobs.finish(id);
        }
    }
}

/// What made a recording: the song's key, what was heard, from where, how
/// many frames at what rate.
type Key = (u64, String, u64, u64, u32);

#[derive(Default)]
struct Cache {
    /// Each with when it was last heard, and what it was played without.
    kept: BTreeMap<Key, (Arc<Vec<f32>>, u64, Vec<String>)>,
    heard: u64,
    limit: u64,
    evicted: u64,
}

impl Cache {
    fn bytes(&self) -> u64 {
        self.kept.values().map(|(samples, ..)| samples.len() as u64 * 4).sum()
    }

    fn shown(&self) -> ListenCache {
        ListenCache {
            recordings: self.kept.len() as u32,
            bytes: self.bytes(),
            limit_bytes: self.limit,
            evicted: self.evicted,
            warm_copies: 0,
        }
    }

    /// Down to the bound: the one heard longest ago goes first.
    fn trim(&mut self) {
        while self.bytes() > self.limit {
            let Some(oldest) = self.kept.iter().min_by_key(|(_, (_, heard, _))| *heard).map(|(key, _)| key.clone()) else {
                break;
            };
            self.kept.remove(&oldest);
            self.evicted += 1;
        }
    }
}

struct Inner {
    cache: Cache,
    taps: LiveTaps,
    /// The last song analysed, by its key.
    analysed: Option<(u64, Arc<analyze::Analysed>)>,
}

/// The engine.
pub struct RenderEngine {
    mix: Arc<dyn Mixdown>,
    jobs: Option<JobsRef>,
    /// What feeds live taps; none: they open and close by the rule and hear nothing.
    live: Option<Arc<dyn LiveTapping>>,
    inner: Mutex<Inner>,
    /// The renders started in the background, as they go and as they went.
    renders: Arc<Mutex<live::Renders>>,
}

impl RenderEngine {
    /// Rendering through `mix`.
    pub fn new(mix: Arc<dyn Mixdown>) -> RenderEngine {
        RenderEngine {
            mix,
            jobs: None,
            live: None,
            inner: Mutex::new(Inner {
                cache: Cache {
                    limit: cache_limit_bytes(None),
                    ..Cache::default()
                },
                taps: LiveTaps::default(),
                analysed: None,
            }),
            renders: Arc::default(),
        }
    }

    fn renders(&self) -> MutexGuard<'_, live::Renders> {
        self.renders.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A kept report read from beside its files (`path`, from the song's
    /// folder).
    fn kept_report(&self, path: &str) -> Result<render::RenderReport, ListenError> {
        let on_disk = files::on_disk(&self.mix.song().folder, path);
        let text = std::fs::read_to_string(&on_disk).map_err(|why| ListenError::Failed {
            why: format!("{}: {why}", on_disk.display()),
        })?;
        let report: render::RenderReport = serde_json::from_str(&text).map_err(|why| ListenError::Failed {
            why: format!("{}: {why}", on_disk.display()),
        })?;
        // The song may have been moved since, or come from someone else: its
        // files are in the folder it is in now.
        Ok(render::RenderReport {
            folder: self.mix.song().folder.clone(),
            ..report
        })
    }

    /// The render on its own thread, its report told as it goes; kept
    /// beside its files once finished.
    fn run_render(
        &self,
        id: render::RenderId,
        request: render::RenderMix,
        (song, planned): (render::SongNow, Vec<render::PlannedFile>),
        stop: Arc<std::sync::atomic::AtomicBool>,
        total: u64,
    ) {
        let (mix, jobs, renders) = (self.mix.clone(), self.jobs.clone(), self.renders.clone());
        let started = std::thread::Builder::new().name(format!("render-{id}")).spawn(move || {
            let mut watcher = live::Watcher::new(renders.clone(), id, mix.rate(), total);
            let done = {
                let mut work = Work::start(jobs.as_ref(), "Rendering".into()).watched(&mut watcher, stop);
                files::render_planned(&*mix, &request.request, &song, &planned, &mut work)
            };
            let (elapsed_s, rendered_s) = (watcher.elapsed_s(), watcher.rendered_s());
            let mut renders = renders.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(kept) = renders.get_mut(Some(id)) else { return };
            let report = &mut kept.report;
            report.elapsed_s = elapsed_s;
            report.rendered_s = rendered_s;
            report.phase = match done {
                Ok(_) => render::Phase::Finished,
                Err(ListenError::Cancelled) => render::Phase::Cancelled,
                // The status says that it failed.
                Err(ListenError::Failed { why }) => render::Phase::Failed { why },
                Err(why) => render::Phase::Failed { why: why.to_string() },
            };
            if report.phase == render::Phase::Finished {
                report.progress = 1.0;
                report.saved = keep_beside(report);
            }
        });
        let mut renders = self.renders();
        if let Some(kept) = renders.get_mut(Some(id)) {
            match started {
                Ok(thread) => kept.thread = Some(thread),
                Err(why) => {
                    kept.report.phase = render::Phase::Failed {
                        why: format!("no thread to render on: {why}"),
                    }
                }
            }
        }
    }

    /// Wait for render `id` to stop (finished, failed or cancelled): for
    /// whatever must have its files before going on (a test, the command
    /// line).
    pub fn wait_render(&self, id: render::RenderId) {
        let thread = self.renders().get_mut(Some(id)).and_then(|kept| kept.thread.take());
        if let Some(thread) = thread {
            // A render's thread that panicked has left its report as it was:
            // nothing more to wait for.
            let _ = thread.join();
        }
    }

    /// And live taps fed by `live` (the engine playing the song).
    #[must_use]
    pub fn with_live_taps(self, live: Arc<dyn LiveTapping>) -> RenderEngine {
        RenderEngine { live: Some(live), ..self }
    }

    /// And each render a job, which can be stopped.
    #[must_use]
    pub fn with_jobs(self, jobs: JobsRef) -> RenderEngine {
        RenderEngine { jobs: Some(jobs), ..self }
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The files `request` makes, written beside the song: the render
    /// service's one way in.
    ///
    /// # Errors
    ///
    /// As [`files::render`].
    pub fn render(&self, request: &render::RenderRequest) -> Result<Vec<RenderedFile>, ListenError> {
        render::check(request).map_err(ListenError::Render)?;
        let mut work = Work::start(self.jobs.as_ref(), "Rendering".into());
        files::render(&*self.mix, request, &mut work)
    }

    /// What `request` renders, file by file, interleaved stereo at the
    /// mix's rate, not written: each planned file and its samples (a whole
    /// song for the command line, as it always was). `begun` is told which
    /// job it is, when it's one; `stop` set, it ends as that job cancelled does.
    ///
    /// # Errors
    ///
    /// The plan's refusals; the mix failing; [`ListenError::Cancelled`].
    pub fn render_samples(
        &self,
        request: &render::RenderRequest,
        stop: Arc<std::sync::atomic::AtomicBool>,
        begun: impl FnOnce(JobId),
    ) -> Result<Vec<(render::PlannedFile, Vec<f32>)>, ListenError> {
        render::check(request).map_err(ListenError::Render)?;
        let files = render::plan(request, self.mix.song().song()).map_err(ListenError::Render)?;
        let mut work = Work::start(self.jobs.as_ref(), "Rendering".into());
        work.stop = Some(stop);
        if let Some(id) = work.id {
            begun(id);
        }
        // The job's size, as `render` gives it (`files.rs`): without it the
        // board read 0 of 0 throughout (`Engine::render_song_wav`).
        work.total(files.iter().map(|file| file.frames(self.mix.rate())).sum());
        let tail_s = f64::from(request.tail_ms) / 1000.0;
        files
            .into_iter()
            .map(|file| {
                let samples = files::rendered(&*self.mix, &file.hears, &file, tail_s, request.tail_until_db, &mut work)?;
                Ok((file, samples))
            })
            .collect()
    }

    /// What `hears` sounds like over `span`, interleaved stereo at the
    /// mix's rate, from the cache when nothing it hears has changed: and
    /// whether it came from there.
    fn heard(&self, hears: &Hears, span: Span, fresh: bool) -> Result<(Arc<Vec<f32>>, bool), ListenError> {
        self.heard_at_work(hears, span, fresh, &mut Work::start(None, String::new()))
    }

    /// [`heard`](Self::heard), `work` told as it's rendered and, rendered
    /// now or before, what it was played without (its `losses`).
    fn heard_at_work(&self, hears: &Hears, span: Span, fresh: bool, work: &mut Work<'_>) -> Result<(Arc<Vec<f32>>, bool), ListenError> {
        let rate = self.mix.rate();
        let frames = ((span.seconds() * f64::from(rate)) + 0.5) as u64;
        let key: Key = (self.mix.song().key, format!("{hears:?}"), span.from.to_bits(), frames, rate);
        if !fresh {
            let mut inner = self.inner();
            inner.cache.heard += 1;
            let now = inner.cache.heard;
            if let Some((samples, heard, losses)) = inner.cache.kept.get_mut(&key) {
                *heard = now;
                work.losses.clone_from(losses);
                return Ok((samples.clone(), true));
            }
        }
        // Interactive listens keep their short run-up, even late in a song.
        let mut playing = self
            .mix
            .start(hears, span.from, span.to)
            .map_err(|why| ListenError::Failed { why })?;
        let mut samples = Vec::with_capacity(frames as usize * 2);
        files::pull(&mut *playing, frames, &mut samples, work)?;
        work.losses = files::said(&*playing);
        let samples = Arc::new(samples);
        let mut inner = self.inner();
        inner.cache.heard += 1;
        let now = inner.cache.heard;
        inner.cache.kept.insert(key, (samples.clone(), now, work.losses.clone()));
        inner.cache.trim();
        Ok((samples, false))
    }

    /// The song analysed from its items' files, from the cache when
    /// nothing in it changed; and whether it came from there.
    fn analysed(&self, fresh: bool) -> Result<(Arc<analyze::Analysed>, bool), ListenError> {
        let key = self.mix.content_key();
        if !fresh
            && let Some((kept, analysed)) = &self.inner().analysed
            && *kept == key
        {
            return Ok((analysed.clone(), true));
        }
        let song = self.mix.song();
        let file = analyze::file_of(&song.folder, &song.title);
        let keeps = self.mix.keeps_analysis();
        if keeps
            && !fresh
            && let Some(analysed) = analyze::load(&file, key)
        {
            let analysed = Arc::new(analysed);
            self.inner().analysed = Some((key, analysed.clone()));
            return Ok((analysed, true));
        }
        let stems = self.mix.stems(analyze::RATE).map_err(|why| ListenError::Failed { why })?;
        let analysed = Arc::new(analyze::analyse(&stems));
        // Kept beside the song for the next agent; a folder that can't be written only loses that.
        if keeps {
            let _ = analyze::save(&file, key, &analysed);
        }
        self.inner().analysed = Some((key, analysed.clone()));
        Ok((analysed, false))
    }

    fn has(&self, track: TrackId) -> Result<(), ListenError> {
        match self.mix.song().tracks.get(track) {
            Some(_) => Ok(()),
            None => Err(ListenError::NoSuchTrack { track }),
        }
    }

    /// A point heard over `span` at `rate` frames a second and `channels`
    /// (1: mixed to mono), interleaved.
    fn point_samples(&self, point: Point, span: Span, rate: u32, channels: u16) -> Result<Vec<f32>, ListenError> {
        let (stereo, _) = self.heard(&Hears::Point { point }, span, false)?;
        let frames = ((span.seconds() * f64::from(rate)).ceil()) as usize;
        let stereo = resampled(&stereo, self.mix.rate(), rate, frames)?;
        Ok(match channels {
            1 => stereo.as_chunks::<2>().0.iter().map(|f| (f[0] + f[1]) / 2.0).collect(),
            _ => stereo,
        })
    }
}

/// The stretch every hit's window lies in.
fn hits_span(hits: &[f64], pre: f64, post: f64) -> Span {
    let first = hits.iter().copied().fold(f64::INFINITY, f64::min);
    let last = hits.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    Span::new((first - pre - 0.01).max(0.0), last + post + 0.01)
}

fn averages_power(x: &[Vec<f64>]) -> f64 {
    x.iter().flatten().map(|s| s * s).sum::<f64>() / x.iter().map(Vec::len).sum::<usize>().max(1) as f64
}

fn db(power: f64) -> f64 {
    if power > 0.0 { 10.0 * power.log10() } else { render::SILENCE }
}

impl RenderEngine {
    /// A piece's mics: those asked, else every track in its sum's folder.
    fn mics(&self, sum: TrackId, asked: &std::collections::BTreeSet<TrackId>) -> Result<Vec<TrackId>, ListenError> {
        self.has(sum)?;
        let song = self.mix.song();
        let mics: Vec<TrackId> = if asked.is_empty() {
            song.tracks.all().iter().filter(|t| t.parent == Some(sum)).map(|t| t.id).collect()
        } else {
            asked.iter().copied().collect()
        };
        for mic in &mics {
            self.has(*mic)?;
        }
        if mics.is_empty() {
            return Err(ListenError::NoSuchTrack { track: sum });
        }
        Ok(mics)
    }

    /// One of two sounds compared, interleaved stereo at the mix's rate, and
    /// where in the song it begins. The song is heard as an export of it is.
    fn sound(&self, sound: &render::Sound, span: Option<Span>, work: &mut Work<'_>) -> Result<(Arc<Vec<f32>>, f64), ListenError> {
        let rate = self.mix.rate();
        match sound {
            render::Sound::File { path, from } => {
                let samples = self.mix.sound_file(path, rate).map_err(|why| ListenError::Failed { why })?;
                Ok((Arc::new(samples), *from))
            }
            render::Sound::Song => {
                let whole = render::plan(&render::RenderRequest::default(), self.mix.song().song()).map_err(ListenError::Render)?;
                let whole = whole.first().ok_or(ListenError::Render(render::RenderError::NothingToRender))?;
                let span = span.unwrap_or(Span::new(whole.from, whole.to));
                work.total((span.seconds() * f64::from(rate) + 0.5) as u64);
                let (samples, _) = self.heard_at_work(&Hears::Master, span, false, work)?;
                Ok((samples, span.from))
            }
        }
    }

    /// `point` heard over `span`, cut into a window around each hit.
    fn windows(&self, point: Point, span: Span, at: &[f64], pre: f64, post: f64) -> Result<hits::Windows, ListenError> {
        let (stereo, _) = self.heard(&Hears::Point { point }, span, false)?;
        Ok(hits::windows(&stereo, self.mix.rate(), span.from, at, pre, post))
    }
}

/// Interleaved stereo at `from` frames a second as `to`, `frames` long.
fn resampled(samples: &[f32], from: u32, to: u32, frames: usize) -> Result<Vec<f32>, ListenError> {
    if from == to {
        let mut same = samples.to_vec();
        same.resize(frames * 2, 0.0);
        return Ok(same);
    }
    // Plain linear interpolation: a track's samples are a picture, not a file.
    let at = |i: usize, side: usize| samples.get(i * 2 + side).copied().unwrap_or(0.0);
    Ok((0..frames)
        .flat_map(|n| {
            let t = n as f64 * f64::from(from) / f64::from(to);
            let (i, frac) = (t as usize, (t - t.floor()) as f32);
            [
                at(i, 0) + (at(i + 1, 0) - at(i, 0)) * frac,
                at(i, 1) + (at(i + 1, 1) - at(i, 1)) * frac,
            ]
        })
        .collect())
}

fn how(answered: Answered, rendered: u32, replayed: u32, seconds: f64, started: Instant) -> HowRendered {
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    HowRendered {
        answered,
        tracks_rendered: rendered,
        tracks_replayed: replayed,
        plugin_failures: Vec::new(),
        realtime_factor: if ms > 0.0 { seconds / (ms / 1000.0) } else { 0.0 },
        ms,
        passes: rendered,
        apart: None,
    }
}

fn answered(rendered: u32, replayed: u32) -> Answered {
    match (rendered, replayed) {
        (0, _) => Answered::Replayed,
        (_, 0) => Answered::Rendered,
        _ => Answered::Partly,
    }
}

impl Listening for RenderEngine {
    fn listen(&self, request: Listen) -> Result<Heard, ListenError> {
        request.check()?;
        for point in &request.points {
            self.has(point.track)?;
        }
        if !request.solo.is_empty() {
            return Err(ListenError::NotYet {
                why: "a point heard with tracks soloed inside it isn't rendered yet: listen to each point alone".into(),
            });
        }
        let started = Instant::now();
        let rate = self.mix.rate();
        let (mut rendered, mut replayed) = (0, 0);
        let mut points = Vec::new();
        for point in &request.points {
            let (samples, kept) = self.heard(&Hears::Point { point: point.clone() }, request.span, request.fresh)?;
            if kept {
                replayed += 1
            } else {
                rendered += 1
            }
            points.push(PointHeard {
                point: point.clone(),
                figures: measure::figures(&samples, rate, request.bands),
                dynamics: Vec::new(),
                latency: 0,
            });
        }
        Ok(Heard {
            span: request.span,
            bands_hz: request.bands.centres(),
            points,
            rendered: how(answered(rendered, replayed), rendered, replayed, request.span.seconds(), started),
        })
    }

    fn listen_hits(&self, request: ListenHits) -> Result<HitsHeard, ListenError> {
        request.check()?;
        let started = Instant::now();
        let (pre, post) = (hits::pre_s(&request), hits::post_s(&request.hits, request.window_ms));
        let mics = self.mics(request.sum, &request.mics)?;
        let span = hits_span(&request.hits, pre, post);
        let sum = self.windows(
            Point {
                track: request.sum,
                at: Tap::PreFx,
            },
            span,
            &request.hits,
            pre,
            post,
        )?;
        let windows: Vec<hits::Windows> = mics
            .iter()
            .map(|mic| {
                self.windows(
                    Point {
                        track: *mic,
                        at: request.at.clone(),
                    },
                    span,
                    &request.hits,
                    pre,
                    post,
                )
            })
            .collect::<Result<_, _>>()?;
        let averages: Vec<Vec<f64>> = windows.iter().map(hits::Windows::average).collect();
        let reference = request.reference.and_then(|r| mics.iter().position(|m| *m == r)).unwrap_or(0);
        let rate = self.mix.rate();
        let figures = hits::mic_figures(&averages, reference, rate, sum.pre);
        let sum_power = averages_power(&[sum.average()]);
        let mics_power: f64 = averages.iter().map(|a| averages_power(std::slice::from_ref(a))).sum();
        let ms = |samples: i32| f64::from(samples) * 1000.0 / f64::from(rate);
        Ok(HitsHeard {
            bands_hz: render::Bands::Octave.centres(),
            sum: hits::averaged(&sum),
            coherence: (db(sum_power), db(mics_power), db(sum_power) - db(mics_power)),
            mics: mics
                .iter()
                .zip(&windows)
                .zip(figures)
                .map(
                    |((track, windows), (lag, clear, inverted, correlation, against_rest, without_db, share))| render::MicHit {
                        track: *track,
                        hit: hits::averaged(windows),
                        offset_samples: lag,
                        offset_ms: ms(lag),
                        offset_clear: clear,
                        inverted,
                        correlation,
                        against_rest,
                        without_db,
                        share,
                    },
                )
                .collect(),
            rendered: how(Answered::Rendered, mics.len() as u32 + 1, 0, span.seconds(), started),
        })
    }

    fn compare_sounds(&self, request: render::CompareSounds) -> Result<render::SoundsCompared, ListenError> {
        request.check()?;
        let started = Instant::now();
        let song = self.mix.song();
        let mut work = Work::start(self.jobs.as_ref(), "Compare sounds".into());
        let (a, a_from) = self.sound(&request.a, request.span, &mut work)?;
        let (b, b_from) = self.sound(&request.b, request.span, &mut work)?;
        let of_song = [&request.a, &request.b].contains(&&render::Sound::Song);
        // Two files: the stretch is cut from `a`, and found in `b`.
        let (a, a_from) = match request.span.filter(|_| !of_song) {
            Some(span) => sounds::cut(&a, a_from, self.mix.rate(), span).ok_or(ListenError::EmptySpan {
                from: span.from,
                to: span.to,
            })?,
            None => (a, a_from),
        };
        let from = match request.b {
            render::Sound::Song => sounds::From::B(b_from),
            render::Sound::File { .. } => sounds::From::A(a_from),
        };
        let regions = request.sections.then(|| song.marks.regions());
        let mut compared = sounds::compared(&a, &b, self.mix.rate(), from, regions);
        if of_song && self.mix.soloed() {
            compared.notes.push("something is soloed: the song was heard as soloed".into());
        }
        if !of_song && !compared.sections.is_empty() {
            compared
                .notes
                .push("the sections are this song's, with a beginning where its `from` says".into());
        }
        compared
            .notes
            .extend(work.losses.iter().map(|without| format!("the song played without: {without}")));
        compared.ms = started.elapsed().as_secs_f64() * 1000.0;
        Ok(compared)
    }

    fn align_mics(&self, request: AlignMics) -> Result<Alignment, ListenError> {
        request.check()?;
        let started = Instant::now();
        let mics = self.mics(request.sum, &request.mics)?;
        let (pre, post) = (render::HIT_PRE_MS / 1000.0, hits::post_s(&request.hits, None));
        let span = hits_span(&request.hits, pre, post);
        let averages: Vec<Vec<f64>> = mics
            .iter()
            .map(|mic| {
                self.windows(Point::post_fader(*mic), span, &request.hits, pre, post)
                    .map(|w| w.average())
            })
            .collect::<Result<_, _>>()?;
        let reference = request.reference.and_then(|r| mics.iter().position(|m| *m == r)).unwrap_or(0);
        let rate = self.mix.rate();
        // The most of the sum first, the reference left where it is.
        let mut order: Vec<usize> = (0..mics.len()).filter(|k| *k != reference).collect();
        order.sort_by(|a, b| {
            averages_power(std::slice::from_ref(&averages[*b])).total_cmp(&averages_power(std::slice::from_ref(&averages[*a])))
        });
        let pre_samples = (pre * f64::from(rate)) as usize;
        let (fixes, predicted) = hits::align(&averages, &order, rate, pre_samples, &request);
        Ok(Alignment {
            mics: fixes
                .into_iter()
                .map(|(k, now, candidates, chosen)| render::MicAlignment {
                    track: mics[k],
                    now,
                    candidates,
                    chosen,
                })
                .collect(),
            predicted,
            rendered: how(Answered::Rendered, mics.len() as u32, 0, span.seconds(), started),
        })
    }

    fn measure_mix(&self, request: MeasureMix) -> Result<Measured, ListenError> {
        request.check()?;
        for track in &request.tracks {
            self.has(*track)?;
        }
        if request.bypass_signal {
            return Err(ListenError::NotYet {
                why: "a measure with Signal bypassed waits on signal chains in the project".into(),
            });
        }
        let started = Instant::now();
        let rate = self.mix.rate();
        let at = if request.post_fader { Tap::PostFader } else { Tap::PostFx };
        let mut hears: Vec<(Option<TrackId>, Hears)> = request
            .tracks
            .iter()
            .map(|track| {
                (
                    Some(*track),
                    Hears::Point {
                        point: Point {
                            track: *track,
                            at: at.clone(),
                        },
                    },
                )
            })
            .collect();
        if request.master {
            hears.insert(0, (None, Hears::Master));
        }
        let (mut rendered, mut replayed) = (0, 0);
        let mut rows = Vec::new();
        for (track, hears) in hears {
            let (samples, kept) = self.heard(&hears, request.span, request.full)?;
            if kept {
                replayed += 1
            } else {
                rendered += 1
            }
            rows.push(TrackMeasured {
                track,
                figures: measure::figures(&samples, rate, request.bands),
                share_db: None,
                raw: None,
                latency: 0,
            });
        }
        Ok(Measured {
            span: request.span,
            post_fader: request.post_fader,
            bands_hz: request.bands.centres(),
            rows,
            latency: 0,
            rendered: how(answered(rendered, replayed), rendered, replayed, request.span.seconds(), started),
        })
    }

    fn trace_sound(&self, request: render::TraceSound) -> Result<render::SoundTraced, ListenError> {
        self.mix.trace(&request)
    }

    fn measure_sections(&self) -> Result<SectionsMeasured, ListenError> {
        let (analysed, _) = self.analysed(false)?;
        Ok(analyze::sections_measured(&analysed, self.mix.song().marks.regions()))
    }

    fn analyze_song(&self, request: AnalyzeSong) -> Result<SongAnalysis, ListenError> {
        request.check()?;
        let started = Instant::now();
        let (analysed, cached) = self.analysed(request.fresh)?;
        let mut answer = analyze::answer(&analysed, self.mix.song().marks.regions(), &request);
        answer.cached = cached;
        answer.ms = started.elapsed().as_millis() as u32;
        Ok(answer)
    }

    fn start_render(&self, request: render::RenderMix) -> Result<render::RenderReport, ListenError> {
        render::ListenAction::StartRender(request.clone()).check()?;
        if request.bypass_signal {
            return Err(ListenError::NotYet {
                why: "a render with Signal bypassed waits on signal chains in the project".into(),
            });
        }
        let song = self.mix.song();
        let files = files::planned(&song, &request.request)?;
        files::places(&song, &request.request, &files)?;
        let total = files.iter().map(|file| file.frames(self.mix.rate())).sum();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let report = {
            let mut renders = self.renders();
            if renders.running() {
                return Err(ListenError::RenderRunning);
            }
            let id = renders.next_id();
            let report = live::report_for(id, request.clone(), &song, &files);
            renders.keep(report.clone(), stop.clone());
            report
        };
        self.run_render(report.id, request, (song, files), stop, total);
        Ok(report.without_series())
    }

    fn read_render(&self, id: Option<render::RenderId>, series: bool, file: Option<usize>) -> Result<render::RenderReport, ListenError> {
        let mut renders = self.renders();
        let kept = renders.get_mut(id).ok_or(ListenError::NoSuchRender { id: id.unwrap_or(0) })?;
        let report = kept.report.clone();
        Ok(match (series, file) {
            (false, _) => report.without_series(),
            (true, None) => report,
            (true, Some(file)) => report.with_series_of(Some(file)),
        })
    }

    fn cancel_render(&self, id: render::RenderId) -> bool {
        let mut renders = self.renders();
        match renders.get_mut(Some(id)) {
            Some(kept) if kept.report.phase.running() => {
                kept.stop.store(true, std::sync::atomic::Ordering::Relaxed);
                true
            }
            Some(_) | None => false,
        }
    }

    fn list_renders(&self) -> Vec<render::RenderReport> {
        let made: Vec<render::RenderReport> = self
            .renders()
            .kept
            .iter()
            .rev()
            .map(|kept| kept.report.clone().without_series())
            .collect();
        let folder = self.mix.song().folder;
        let before = kept_beside(std::path::Path::new(&folder))
            .into_iter()
            .filter(|path| !made.iter().any(|report| report.saved.as_deref() == Some(path.as_str())));
        let before: Vec<render::RenderReport> = before
            .filter_map(|path| self.kept_report(&path).ok())
            .map(render::RenderReport::without_series)
            .collect();
        made.into_iter().chain(before).collect()
    }

    fn open_render(&self, path: String) -> Result<render::RenderReport, ListenError> {
        self.kept_report(&path)
    }

    fn export_render_page(&self, id: Option<render::RenderId>, path: Option<String>) -> Result<String, ListenError> {
        let report = match path {
            Some(path) => self.kept_report(&path)?,
            None => self.read_render(id, true, None)?,
        };
        let page_path = live::saved_path(&report, "html").ok_or(ListenError::NoSuchRender { id: report.id })?;
        let on_disk = files::on_disk(&report.folder, &page_path);
        let song = std::path::Path::new(&report.folder)
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        std::fs::write(&on_disk, render_page::page(&report, &song)).map_err(|why| ListenError::Failed {
            why: format!("{}: {why}", on_disk.display()),
        })?;
        Ok(page_path)
    }

    fn render_points(&self, request: RenderPoints) -> Result<Vec<PointFile>, ListenError> {
        render::ListenAction::RenderPoints(request.clone()).check()?;
        let started = Instant::now();
        for point in &request.points {
            self.has(point.track)?;
        }
        let song = self.mix.song();
        let folder = request
            .folder
            .clone()
            .unwrap_or_else(|| files::on_disk(&song.folder, "Listen").display().to_string());
        let rate = LISTEN_FORMAT.sample_rate;
        let path_of = |n: usize, point: &render::Point| {
            let name = song
                .tracks
                .get(point.track)
                .map_or_else(|| format!("track {}", point.track.0), |t| t.name.clone());
            std::path::Path::new(&folder).join(format!("{:02} {}.wav", n + 1, render::safe_name(&name)))
        };
        // Every point in one pass of the mix, as REAPER renders stems, when
        // the mix plays at the files' rate and can tap them all.
        let frames = ((request.span.seconds() * f64::from(rate)) + 0.5) as u64;
        let paths: Vec<std::path::PathBuf> = request.points.iter().enumerate().map(|(n, point)| path_of(n, point)).collect();
        let master = request
            .master
            .as_deref()
            .map(|name| std::path::Path::new(&folder).join(format!("{}.wav", render::safe_name(name))));
        files::over_no_media(&song, paths.iter().chain(&master).map(std::path::PathBuf::as_path))?;
        // The master is what is heard, so it has the solo; a point hasn't.
        let together = if master.is_some() && self.mix.soloed() {
            files::OnePass::Cant {
                why: "something is soloed, which the master has and a point hasn't".into(),
            }
        } else if self.mix.rate() != rate {
            files::OnePass::Cant {
                why: format!("the song plays at {} Hz and the files are {rate} Hz", self.mix.rate()),
            }
        } else {
            files::tapped(&*self.mix, &request.points, request.span.from, frames, &paths, master.as_deref())?
        };
        let count = request.points.len() as u32;
        let seconds = request.span.seconds();
        let mut loudness = Vec::with_capacity(paths.len());
        let rendered = match together {
            files::OnePass::Written => {
                for path in &paths {
                    loudness.push(measure::loudness(&files::read_float(path)?, rate));
                }
                HowRendered {
                    passes: 1,
                    ..how(Answered::Rendered, count, 0, seconds, started)
                }
            }
            files::OnePass::Cant { why } => {
                // One at a time: the master too, alone, when it's asked for.
                let (mut passes, mut replayed) = (0, 0);
                let mut alone = |hears: &Hears, path: &std::path::Path| -> Result<(Vec<f32>, bool), ListenError> {
                    let (samples, kept) = self.heard(hears, request.span, false)?;
                    passes += u32::from(!kept);
                    let samples = resampled(&samples, self.mix.rate(), rate, frames as usize)?;
                    files::write(path, &samples, LISTEN_FORMAT)?;
                    Ok((samples, kept))
                };
                if let Some(master) = &master {
                    alone(&Hears::Master, master)?;
                }
                for (point, path) in request.points.iter().zip(&paths) {
                    let (samples, kept) = alone(&Hears::Point { point: point.clone() }, path)?;
                    replayed += u32::from(kept);
                    loudness.push(measure::loudness(&samples, rate));
                }
                HowRendered {
                    passes,
                    apart: (paths.len() + usize::from(master.is_some()) > 1).then_some(why),
                    ..how(answered(count - replayed, replayed), count - replayed, replayed, seconds, started)
                }
            }
        };
        Ok(request
            .points
            .iter()
            .zip(&paths)
            .zip(loudness)
            .map(|((point, path), loudness)| PointFile {
                point: point.clone(),
                path: path.display().to_string(),
                loudness,
                latency: 0,
                rendered: rendered.clone(),
            })
            .collect())
    }

    fn render_mix(&self, request: RenderMix) -> Result<Vec<RenderedFile>, ListenError> {
        if request.bypass_signal {
            return Err(ListenError::NotYet {
                why: "a render with Signal bypassed waits on signal chains in the project".into(),
            });
        }
        self.render(&request.request)
    }

    fn open_live_tap(&self, point: Point, keep_s: Option<f64>) -> Result<TapState, ListenError> {
        let mut inner = self.inner();
        let next = inner.taps.open(point.clone(), keep_s)?;
        let tap = next.tap(&point).cloned().expect("just opened");
        if inner.taps.tap(&point).is_none()
            && let Some(live) = &self.live
        {
            live.open(&point, tap.keep_s).map_err(|why| ListenError::Failed { why })?;
        }
        inner.taps = next;
        let heard = self.live.as_ref().and_then(|live| live.heard(&point, 0.0)).unwrap_or_default();
        Ok(state_of(tap, &heard))
    }

    fn close_live_tap(&self, point: Point) -> bool {
        let mut inner = self.inner();
        let was = inner.taps.tap(&point).is_some();
        inner.taps = inner.taps.close(&point);
        if was && let Some(live) = &self.live {
            live.close(&point);
        }
        was
    }

    /// Each open tap (or the one asked), measured over its last seconds as
    /// a listen is ([`measure::figures`], octave bands); nothing measured
    /// before it has heard anything.
    fn read_live_taps(&self, request: ReadTaps) -> Vec<TapReading> {
        let taps: Vec<render::LiveTap> = self
            .inner()
            .taps
            .taps()
            .iter()
            .filter(|tap| request.point.as_ref().is_none_or(|point| *point == tap.point))
            .cloned()
            .collect();
        taps.into_iter()
            .map(|tap| {
                let seconds = request.seconds_of(&tap);
                let heard = self
                    .live
                    .as_ref()
                    .and_then(|live| live.heard(&tap.point, seconds))
                    .unwrap_or_default();
                let figures = (heard.heard_s > 0.0 && !heard.samples.is_empty())
                    .then(|| measure::figures(&heard.samples, heard.rate, render::Bands::default()));
                TapReading {
                    seconds,
                    state: state_of(tap, &heard),
                    figures,
                }
            })
            .collect()
    }

    fn listen_cache(&self) -> ListenCache {
        self.inner().cache.shown()
    }

    fn set_listen_cache_limit(&self, limit_mb: Option<u64>) -> ListenCache {
        let mut inner = self.inner();
        inner.cache.limit = cache_limit_bytes(limit_mb);
        inner.cache.trim();
        inner.cache.shown()
    }

    fn forget_listen_cache(&self) -> ListenCache {
        let mut inner = self.inner();
        inner.cache.kept.clear();
        inner.cache.shown()
    }

    fn track_samples(&self, request: TrackSamples) -> Result<Samples, ListenError> {
        request.check()?;
        self.has(request.track)?;
        let point = Point {
            track: request.track,
            at: Tap::Input,
        };
        Ok(Samples {
            from: request.span.from,
            rate: request.rate,
            channels: request.channels,
            samples: self.point_samples(point, request.span, request.rate, request.channels)?,
        })
    }

    fn track_peaks(&self, request: TrackPeaks) -> Result<Peaks, ListenError> {
        request.span.check()?;
        self.has(request.track)?;
        let point = Point {
            track: request.track,
            at: Tap::Input,
        };
        let rate = self.mix.rate();
        let samples = self.point_samples(point, request.span, rate, 2)?;
        let count = request.count();
        let peaks = render::peaks_of(&samples, count)
            .into_iter()
            .map(|peak| {
                if request.db {
                    if peak > 0.0 { 20.0 * peak.log10() } else { render::SILENCE as f32 }
                } else {
                    peak
                }
            })
            .collect();
        Ok(Peaks {
            from: request.span.from,
            step: request.span.seconds() / f64::from(count),
            peaks,
        })
    }
}

/// The reports kept beside a song's files (`*.render.json` in its folder
/// and the folders in it, one deep), from the song's folder, newest first.
fn kept_beside(folder: &std::path::Path) -> Vec<String> {
    let reports_in = |dir: &std::path::Path| -> Vec<(std::time::SystemTime, std::path::PathBuf)> {
        std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .filter(|path| path.to_string_lossy().ends_with(".render.json"))
                    .map(|path| {
                        (
                            std::fs::metadata(&path)
                                .and_then(|meta| meta.modified())
                                .unwrap_or(std::time::UNIX_EPOCH),
                            path,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let inside: Vec<std::path::PathBuf> = std::fs::read_dir(folder)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect()
        })
        .unwrap_or_default();
    let mut found: Vec<(std::time::SystemTime, std::path::PathBuf)> = reports_in(folder)
        .into_iter()
        .chain(inside.iter().flat_map(|dir| reports_in(dir)))
        .collect();
    found.sort_by_key(|(when, _)| std::cmp::Reverse(*when));
    found
        .into_iter()
        .filter_map(|(_, path)| path.strip_prefix(folder).ok().map(|path| path.to_string_lossy().into_owned()))
        .collect()
}

/// A finished render's report written where the song finds it again
/// ([`live::kept_path`]), with its series (what opening it again draws):
/// where, from the song's folder. None when it couldn't be written: the
/// render is no less done, and the report's `saved` says it wasn't kept.
fn keep_beside(report: &render::RenderReport) -> Option<String> {
    let path = live::kept_path(report)?;
    let on_disk = files::on_disk(&report.folder, &path);
    // `Renders` alone: a song's folder that has gone isn't made again.
    if let Some(folder) = on_disk.parent()
        && !folder.is_dir()
    {
        std::fs::create_dir(folder).ok()?;
    }
    let kept = render::RenderReport {
        saved: Some(path.clone()),
        ..report.clone()
    };
    let text = serde_json::to_string(&kept).expect("our own values serialize");
    std::fs::write(&on_disk, text).ok().map(|()| path)
}

#[cfg(test)]
mod tests;
