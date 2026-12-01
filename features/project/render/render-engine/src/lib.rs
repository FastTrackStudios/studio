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
//! - **The cache**: what a listen rendered, kept by everything that made
//!   it: the song's key (it changes with any edit), what was heard, where
//!   and how long. A stale answer can't be found; the oldest heard goes
//!   past the bound.
//!
//! Long work (a render) is a job when the engine is given a `Jobs`
//! service: its progress in frames, stopped between blocks.
//!
//! What it can't do yet is [`WAITING`], each with what it waits on.

pub mod files;
pub mod measure;

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

use jobs::{JobId, Jobs as _, JobsRef};
use render::{
    AlignMics, Alignment, Answered, Hears, Heard, HitsHeard, HowRendered, LISTEN_FORMAT, Listen, ListenCache, ListenError, ListenHits, Listening,
    LiveTaps, MeasureMix, Measured, Mixdown, Peaks, Point, PointFile, PointHeard, ReadTaps, RenderMix, RenderPoints, RenderedFile, Samples,
    SectionContent, Span, Tap, TapReading, TapState, TrackMeasured, TrackPeaks, TrackSamples, cache_limit_bytes,
};
use track::TrackId;

/// The listening names this engine doesn't answer yet, each with what it
/// waits on. Every other `listen.*` name is answered.
pub const WAITING: &[(&str, &str)] = &[
    (
        "listen.listen_hits",
        "a drum piece's averaged hits and mic offsets (old engine-listen listen.rs) aren't ported: they wait on the editing engine's events as the piece's hits and the analysis libraries' hit windows",
    ),
    ("listen.align_mics", "the alignment search (delay, polarity, all-pass sections over the hits) isn't ported, and waits on listen_hits"),
    ("listen.measure_sections", "how much of a section is sung needs to know which tracks are sung, which the song doesn't say yet"),
    ("listen.open_live_tap", "a live tap copies a point out of the audio thread while the song plays; the graph has no tap points yet"),
    ("listen.close_live_tap", "a live tap copies a point out of the audio thread while the song plays; the graph has no tap points yet"),
    ("listen.read_live_taps", "a live tap copies a point out of the audio thread while the song plays; the graph has no tap points yet"),
];

/// Why a name in [`WAITING`] waits.
#[must_use]
pub fn waiting(name: &str) -> Option<&'static str> {
    WAITING.iter().find(|(n, _)| *n == name).map(|(_, why)| *why)
}

fn not_yet(name: &str) -> ListenError {
    ListenError::NotYet {
        why: waiting(name).unwrap_or("not built").to_string(),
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
        let (Some(jobs), Some(id)) = (self.jobs, self.id) else { return Ok(()) };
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
            let Some(oldest) = self.kept.iter().min_by_key(|(_, (_, heard))| *heard).map(|(key, _)| key.clone()) else { break };
            self.kept.remove(&oldest);
            self.evicted += 1;
        }
    }
}

struct Inner {
    cache: Cache,
    taps: LiveTaps,
}

/// The engine.
pub struct RenderEngine {
    mix: Arc<dyn Mixdown>,
    jobs: Option<JobsRef>,
    inner: Mutex<Inner>,
}

impl RenderEngine {
    /// Rendering through `mix`.
    pub fn new(mix: Arc<dyn Mixdown>) -> RenderEngine {
        RenderEngine {
            mix,
            jobs: None,
            inner: Mutex::new(Inner {
                cache: Cache {
                    limit: cache_limit_bytes(None),
                    ..Cache::default()
                },
                taps: LiveTaps::default(),
            }),
        }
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
            [at(i, 0) + (at(i + 1, 0) - at(i, 0)) * frac, at(i, 1) + (at(i + 1, 1) - at(i, 1)) * frac]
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
            if kept { replayed += 1 } else { rendered += 1 }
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
        Err(not_yet("listen.listen_hits"))
    }

    fn align_mics(&self, request: AlignMics) -> Result<Alignment, ListenError> {
        request.check()?;
        Err(not_yet("listen.align_mics"))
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
                (Some(*track), Hears::Point {
                    point: Point { track: *track, at: at.clone() },
                })
            })
            .collect();
        if request.master {
            hears.insert(0, (None, Hears::Master));
        }
        let (mut rendered, mut replayed) = (0, 0);
        let mut rows = Vec::new();
        for (track, hears) in hears {
            let (samples, kept) = self.heard(&hears, request.span, request.full)?;
            if kept { replayed += 1 } else { rendered += 1 }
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

    fn measure_sections(&self) -> Result<Vec<SectionContent>, ListenError> {
        Err(not_yet("listen.measure_sections"))
    }

    fn render_points(&self, request: RenderPoints) -> Result<Vec<PointFile>, ListenError> {
        render::ListenAction::RenderPoints(request.clone()).check()?;
        for point in &request.points {
            self.has(point.track)?;
        }
        let song = self.mix.song();
        let folder = request.folder.clone().unwrap_or_else(|| files::on_disk(&song.folder, "Listen").display().to_string());
        let rate = LISTEN_FORMAT.sample_rate;
        let mut out = Vec::new();
        for (n, point) in request.points.iter().enumerate() {
            let frames = ((request.span.seconds() * f64::from(rate)) + 0.5) as usize;
            let (samples, _) = self.heard(&Hears::Point { point: point.clone() }, request.span, false)?;
            let samples = resampled(&samples, self.mix.rate(), rate, frames)?;
            let name = song.tracks.get(point.track).map_or_else(|| format!("track {}", point.track.0), |t| t.name.clone());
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
        inner.taps = inner.taps.open(point.clone(), keep_s)?;
        let tap = inner.taps.tap(&point).cloned().expect("just opened");
        Ok(TapState {
            tap,
            heard_s: 0.0,
            receiving: false,
            dropped_blocks: 0,
        })
    }

    fn close_live_tap(&self, point: Point) -> bool {
        let mut inner = self.inner();
        let was = inner.taps.tap(&point).is_some();
        inner.taps = inner.taps.close(&point);
        was
    }

    /// The open taps by the rule; nothing heard (no tap is fed yet).
    fn read_live_taps(&self, request: ReadTaps) -> Vec<TapReading> {
        self.inner()
            .taps
            .taps()
            .iter()
            .filter(|tap| request.point.as_ref().is_none_or(|point| *point == tap.point))
            .map(|tap| TapReading {
                seconds: request.seconds_of(tap),
                state: TapState {
                    tap: tap.clone(),
                    heard_s: 0.0,
                    receiving: false,
                    dropped_blocks: 0,
                },
                figures: None,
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
            .map(|peak| if request.db { if peak > 0.0 { 20.0 * peak.log10() } else { render::SILENCE as f32 } } else { peak })
            .collect();
        Ok(Peaks {
            from: request.span.from,
            step: request.span.seconds() / f64::from(count),
            peaks,
        })
    }
}
