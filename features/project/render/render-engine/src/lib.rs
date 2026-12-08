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

pub mod analyze;
pub mod files;
pub mod hits;
pub mod measure;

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
    jobs: Option<&'a JobsRef>,
    id: Option<JobId>,
    total: u64,
    done: u64,
}

impl<'a> Work<'a> {
    fn start(jobs: Option<&'a JobsRef>, label: String) -> Work<'a> {
        Work {
            id: jobs.map(|jobs| jobs.start(label, 0, true)),
            jobs,
            total: 0,
            done: 0,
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
        let (Some(jobs), Some(id)) = (self.jobs, self.id) else {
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
    kept: BTreeMap<Key, (Arc<Vec<f32>>, u64)>,
    heard: u64,
    limit: u64,
    evicted: u64,
}

impl Cache {
    fn bytes(&self) -> u64 {
        self.kept.values().map(|(samples, _)| samples.len() as u64 * 4).sum()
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
            let Some(oldest) = self.kept.iter().min_by_key(|(_, (_, heard))| *heard).map(|(key, _)| key.clone()) else {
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
    /// song for the command line, as it always was).
    ///
    /// # Errors
    ///
    /// The plan's refusals; the mix failing.
    pub fn render_samples(&self, request: &render::RenderRequest) -> Result<Vec<(render::PlannedFile, Vec<f32>)>, ListenError> {
        render::check(request).map_err(ListenError::Render)?;
        let files = render::plan(request, self.mix.song().song()).map_err(ListenError::Render)?;
        let mut work = Work::start(self.jobs.as_ref(), "Rendering".into());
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
        let rate = self.mix.rate();
        let frames = ((span.seconds() * f64::from(rate)) + 0.5) as u64;
        let key: Key = (self.mix.song().key, format!("{hears:?}"), span.from.to_bits(), frames, rate);
        if !fresh {
            let mut inner = self.inner();
            inner.cache.heard += 1;
            let now = inner.cache.heard;
            if let Some((samples, heard)) = inner.cache.kept.get_mut(&key) {
                *heard = now;
                return Ok((samples.clone(), true));
            }
        }
        let planned = render::PlannedFile {
            path: String::new(),
            from: span.from,
            to: span.to,
            hears: hears.clone(),
        };
        let mut work = Work::start(None, String::new());
        let samples = Arc::new(files::rendered(&*self.mix, hears, &planned, 0.0, None, &mut work)?);
        let mut inner = self.inner();
        inner.cache.heard += 1;
        let now = inner.cache.heard;
        inner.cache.kept.insert(key, (samples.clone(), now));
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
            1 => stereo.chunks_exact(2).map(|f| (f[0] + f[1]) / 2.0).collect(),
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

    fn render_points(&self, request: RenderPoints) -> Result<Vec<PointFile>, ListenError> {
        render::ListenAction::RenderPoints(request.clone()).check()?;
        for point in &request.points {
            self.has(point.track)?;
        }
        let song = self.mix.song();
        let folder = request
            .folder
            .clone()
            .unwrap_or_else(|| files::on_disk(&song.folder, "Listen").display().to_string());
        let rate = LISTEN_FORMAT.sample_rate;
        let mut out = Vec::new();
        for (n, point) in request.points.iter().enumerate() {
            let frames = ((request.span.seconds() * f64::from(rate)) + 0.5) as usize;
            let (samples, _) = self.heard(&Hears::Point { point: point.clone() }, request.span, false)?;
            let samples = resampled(&samples, self.mix.rate(), rate, frames)?;
            let name = song
                .tracks
                .get(point.track)
                .map_or_else(|| format!("track {}", point.track.0), |t| t.name.clone());
            let path = std::path::Path::new(&folder).join(format!("{:02} {}.wav", n + 1, render::safe_name(&name)));
            files::write(&path, &samples, LISTEN_FORMAT)?;
            out.push(PointFile {
                point: point.clone(),
                path: path.display().to_string(),
                loudness: measure::loudness(&samples, rate),
                latency: 0,
            });
        }
        Ok(out)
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
