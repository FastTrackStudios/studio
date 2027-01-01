//! Render the running order once. The monitor and file writer use the
//! same frames, down to the gap following each entry.
use crate::{files, measure};
use jobs::{JobId, Jobs as _, JobsRef};
use render::{AlbumMeasurement, AlbumReport, Hears, Mixdown, Span};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

pub mod master;
pub mod measurements;
mod meters;
mod revise;
use master::{Factory, Live, Master, Settings};

/// A saved or unsaved edit can leave the source of the inserts intact.
pub enum MixChange {
    Current,
    Master(Factory),
    Mix,
}
pub struct Source {
    pub settings: Settings,
    pub key: String,
    pub inspect: Arc<dyn Fn() -> MixChange + Send + Sync>,
    pub crossfade_ms: u32,
    pub entry: u64,
    pub title: String,
    pub artist: String,
    pub isrc: String,
    pub gap_ms: u32,
    pub fade_in_ms: u32,
    pub fade_out_ms: u32,
    pub span: Option<Span>,
    pub load: Box<dyn FnOnce() -> Result<(Arc<dyn Mixdown>, Factory, Option<String>), String> + Send>,
}

#[derive(Clone)]
struct Cached {
    alternate: Option<(Settings, f64)>,
    master: Master,
    spacing: (u32, u32),
    key: String,
    inspect: Arc<dyn Fn() -> MixChange + Send + Sync>,
    samples: Arc<Vec<f32>>,
    stats: AlbumMeasurement,
}

struct Track {
    original: Option<Arc<Vec<f32>>>,
    stats: AlbumMeasurement,
    start: usize,
    end: usize,
}

#[derive(Default)]
pub struct Prepared {
    rate: u32,
    audio: Vec<f32>,
    tracks: Vec<Track>,
    album_end: usize,
    overlap: usize,
    ceiling: Option<f64>,
    attenuation: Option<f32>,
}

fn frames(seconds: f64, rate: u32) -> usize {
    (seconds * f64::from(rate)).round() as usize
}

/// As in the 24-bit WAV writer, without dither. Ignore filter tails
/// that would quantize to digital zero. Never change the actual span.
fn last_sound(samples: &[f32], from: f64, rate: u32) -> Option<f64> {
    const FULL: f64 = 8_388_607.0;
    samples
        .iter()
        .rposition(|s| (f64::from(*s) * FULL).round() != 0.)
        .map(|i| from + (i / 2 + 1) as f64 / f64::from(rate))
}

fn fade(samples: &mut [f32], head: usize, tail: usize) {
    let frames = samples.len() / 2;
    for (i, pair) in samples.chunks_exact_mut(2).enumerate() {
        let ramp = |n: usize, length: usize| {
            if n >= length {
                1.0
            } else {
                n as f32 / length.saturating_sub(1).max(1) as f32
            }
        };
        let gain = ramp(i, head) * ramp(frames - 1 - i, tail);
        pair[0] *= gain;
        pair[1] *= gain;
    }
}

fn waveform(samples: &[f32], length: usize) -> Vec<u8> {
    samples
        .chunks(length.div_ceil(1200).max(1) * 2)
        .map(|part| {
            let peak = part.iter().fold(0_f32, |p, s| p.max(s.abs()));
            (peak.sqrt() * 255.0).ceil() as u8
        })
        .collect()
}
impl Prepared {
    fn finish(&mut self, cancel: impl Fn() -> bool) -> Result<render::Loudness, String> {
        let level = measure::measure_until(self.samples(), self.rate, &cancel)?.0;
        if let Some(gain) = master::guard(level, self.ceiling) {
            self.attenuation = Some(gain);
            master::scale(&mut self.audio[..self.album_end * 2], gain);
            return Ok(measure::measure_until(self.samples(), self.rate, cancel)?.0);
        }
        Ok(level)
    }

    /// Project sample rate in Hz.
    pub fn ceiling(&self) -> Option<f64> {
        self.ceiling
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Interleaved stereo, including gaps and fades, excluding the reference.
    pub fn samples(&self) -> &[f32] {
        &self.audio[..self.album_end * 2]
    }

    /// In set order, each entry and its stereo frame range in samples().
    /// Gaps belong to neither song. A crossfade belongs to the incoming
    /// song, so concatenating adjacent ranges never repeats the overlap.
    pub fn songs(&self) -> impl Iterator<Item = (&AlbumMeasurement, std::ops::Range<usize>)> {
        self.tracks
            .iter()
            .enumerate()
            .filter(|(_, track)| track.stats.entry.is_some())
            .map(|(i, track)| {
                let end = self.tracks.get(i + 1).map_or(track.end, |next| track.end.min(next.start));
                (&track.stats, track.start..end)
            })
    }

    fn render(source: Source, rate: u32, cache: &[Cached], mut progress: impl FnMut(u8) -> Result<(), String>) -> Result<Cached, String> {
        let ms = |n| frames(f64::from(n) / 1000.0, rate);
        let key = format!(
            "{:?}",
            (&source.key, source.entry, source.span, source.fade_in_ms, source.fade_out_ms,)
        );
        let mut song = if let Some(item) = cache
            .iter()
            .find(|c| c.stats.losses.is_empty() && c.key == key && matches!((c.inspect)(), MixChange::Current))
        {
            let mut old = item.clone();
            old.stats.reused = old.master.settings == source.settings;
            if !old.stats.reused {
                old.master.settings = source.settings;
                old.samples = old.master.print(rate, &mut old.stats, || false)?;
            }
            old
        } else {
            let (mix, make, printed) = (source.load)()?;
            let song = mix.song();
            let span = source
                .span
                .unwrap_or_else(|| Span::new(render::song_start(&song.marks), render::song_end(song.items_end, &song.marks)));
            span.check().map_err(|e| e.to_string())?;
            if mix.rate() != rate || span.from < 0.0 {
                return Err("invalid album start or project rate".into());
            }
            let length = frames(span.seconds(), rate);
            let (head, tail) = (ms(source.fade_in_ms), ms(source.fade_out_ms));
            if length == 0 || head + tail > length {
                return Err("the fades exceed the song's duration".into());
            }
            let mut playing = mix.start(&Hears::Master, span.from, span.to)?;
            let mut samples = Vec::new();
            samples
                .try_reserve_exact(length.checked_mul(2).ok_or("song too long")?)
                .map_err(|e| e.to_string())?;
            let mut block = Vec::with_capacity(16384);
            let mut left = length;
            let mut percent = 0;
            while left > 0 {
                let next = ((length - left) * 99 / length) as u8;
                if next != percent {
                    percent = next;
                    progress(percent)?;
                }
                let n = left.min(8192);
                block.clear();
                playing.render(n as u64, &mut block)?;
                if block.len() != n * 2 || block.iter().any(|s| !s.is_finite()) {
                    return Err("invalid stereo render".into());
                }
                samples.extend_from_slice(&block);
                left -= n;
            }
            let unavailable = playing.unavailable();
            let losses = playing.losses().to_vec();
            drop(playing);
            drop(mix);
            let mut master = Master {
                trace: Arc::default(),
                dry: Arc::new(samples),
                make,
                settings: source.settings.clone(),
                head,
                tail,
                ceiling: None,
                guard: 1.,
            };
            let mut stats = AlbumMeasurement {
                losses,
                entry: Some(source.entry),
                title: String::new(),
                artist: String::new(),
                isrc: String::new(),
                chain: vec![],
                rack: String::new(),
                unavailable,
                printed,
                spectrum: vec![],
                from: span.from,
                to: span.to,
                loudness: measure::loudness(&[], rate),
                waveform: vec![],
                last_sound: None,
                reused: false,
            };
            let samples = master.print(rate, &mut stats, || false)?;
            Cached {
                alternate: None,
                master,
                spacing: (source.gap_ms, source.crossfade_ms),
                key,
                inspect: source.inspect,
                samples,
                stats,
            }
        };
        song.spacing = (source.gap_ms, source.crossfade_ms);
        song.stats.title = source.title;
        song.stats.artist = source.artist;
        song.stats.isrc = source.isrc;
        Ok(song)
    }

    #[cfg(test)]
    fn append(&mut self, source: Source, rate: u32, cache: &mut Vec<Cached>) -> Result<(), String> {
        let spacing = (source.gap_ms, source.crossfade_ms);
        let song = Self::render(source, rate, cache, |_| Ok(()))?;
        self.join(&song, rate, spacing)?;
        cache.retain(|old| old.stats.entry != song.stats.entry);
        cache.push(song);
        Ok(())
    }

    fn join(&mut self, song: &Cached, rate: u32, (gap, crossfade): (u32, u32)) -> Result<(), String> {
        self.rate = rate;
        let ms = |n| frames(f64::from(n) / 1000.0, rate);
        if let Some(ceiling) = song.master.ceiling {
            self.ceiling = Some(self.ceiling.map_or(ceiling, |old| old.min(ceiling)));
        }
        let start = self.album_end - self.overlap;
        let length = song.samples.len() / 2;
        let next = ms(crossfade);
        if self.overlap + next > length {
            return Err("crossfades exceed the song's duration".into());
        }
        // A complementary linear pair also preserves unity for correlated material.
        for (i, (old, new)) in self.audio[start * 2..].iter_mut().zip(song.samples.iter()).enumerate() {
            let amount = (i / 2 + 1) as f32 / (self.overlap + 1) as f32;
            *old += (*new - *old) * amount;
        }
        self.audio.extend_from_slice(&song.samples[self.overlap * 2..]);
        self.tracks.push(Track {
            start,
            end: start + length,
            stats: song.stats.clone(),
            original: Some(song.samples.clone()),
        });
        self.overlap = next;
        self.album_end = start + length + ms(gap);
        self.audio.resize(self.album_end * 2, 0.0);
        Ok(())
    }

    fn reference(&mut self, path: &Path, rate: u32) -> Result<(), String> {
        let mut wav = audio_files::wave::Reader::open(path).map_err(|e| e.to_string())?;
        let spec = wav.spec();
        if !(1..=2).contains(&spec.channels) || spec.sample_rate == 0 || wav.duration() == 0 {
            return Err("choose a mono or stereo reference WAV".into());
        }
        let mut samples = match spec.sample_format {
            hound::SampleFormat::Float => wav.samples::<f32>().collect::<Result<Vec<_>, _>>(),
            hound::SampleFormat::Int => {
                let full = 2_f32.powi(i32::from(spec.bits_per_sample) - 1);
                wav.samples::<i32>().map(|s| s.map(|v| v as f32 / full)).collect()
            }
        }
        .map_err(|e| e.to_string())?;
        if samples.iter().any(|x| !x.is_finite()) {
            return Err("the reference contains invalid samples".into());
        }
        if spec.channels == 1 {
            samples = samples.into_iter().flat_map(|s| [s, s]).collect();
        }
        let length = frames((samples.len() / 2) as f64 / f64::from(spec.sample_rate), rate);
        let stereo = files::resample(&samples, spec.sample_rate, rate, length).map_err(|e| e.to_string())?;
        self.tracks.push(Track {
            original: None,
            start: self.album_end,
            end: self.album_end + length,
            stats: AlbumMeasurement {
                losses: vec![],
                entry: None,
                spectrum: measure::spectrum(&stereo, rate),
                rack: String::new(),
                unavailable: vec![],
                printed: None,
                waveform: waveform(&stereo, length),
                last_sound: None,
                reused: false,
                title: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                artist: String::new(),
                isrc: String::new(),
                chain: vec![],
                from: 0.0,
                to: length as f64 / f64::from(rate),
                loudness: measure::loudness(&stereo, rate),
            },
        });
        self.audio.extend(stereo);
        Ok(())
    }

    fn cue(self: &Arc<Self>, entry: Option<u64>, offset: usize, matched: bool) -> Result<Cue, String> {
        let track = self
            .tracks
            .iter()
            .find(|t| t.stats.entry == entry)
            .ok_or("prepare the album and reference first")?;
        let stop = if matched || entry.is_none() {
            track.end
        } else {
            self.tracks
                .iter()
                .find(|t| t.start > track.start)
                .map_or(self.album_end, |next| next.start.max(track.end))
        };
        if offset >= stop - track.start {
            return Err("the audition starts beyond the song".into());
        }
        let mut gain = 1.0;
        if matched {
            let level = track.stats.loudness.integrated_lufs;
            let quiet = self
                .tracks
                .iter()
                .map(|t| t.stats.loudness.integrated_lufs)
                .filter(|l| *l > render::SILENCE)
                .fold(level, f64::min);
            gain = 10_f32.powf((quiet - level) as f32 / 20.0);
        }
        Ok(Cue {
            trace: vec![],
            meter: None,
            live: vec![],
            position: Arc::new(AtomicUsize::new(track.start + offset)),
            isolated: if matched {
                track.original.clone().map(|s| (s, track.start))
            } else {
                None
            },
            audio: self.clone(),
            at: track.start + offset,
            end: if matched || entry.is_none() { track.end } else { self.album_end },
            gain,
        })
    }
}

struct Cue {
    meter: Option<meters::Meter>,
    trace: meters::Trace,
    live: Vec<Live>,
    position: Arc<AtomicUsize>,
    isolated: Option<(Arc<Vec<f32>>, usize)>,
    audio: Arc<Prepared>,
    at: usize,
    end: usize,
    gain: f32,
}

/// Old buffers return to the control side. No file IO, allocation, locks
/// or destruction of the last audio buffer in the device callback.
pub struct Monitor {
    requests: rtrb::Consumer<Option<Cue>>,
    retired: rtrb::Producer<Cue>,
    current: Option<Cue>,
}

impl Monitor {
    pub fn process(&mut self, output: &mut audio::AudioBuffer, frames: usize) {
        while !self.retired.is_full() {
            let Ok(next) = self.requests.pop() else { break };
            let mut next = next;
            if let (Some(new), Some(old)) = (&mut next, &mut self.current)
                && Arc::ptr_eq(&new.position, &old.position)
            {
                new.meter = old.meter.take();
            }
            if let Some(old) = std::mem::replace(&mut self.current, next) {
                // This is the only producer and a free slot was checked above.
                let _ = self.retired.push(old);
            }
        }
        let Some(cue) = &mut self.current else { return };
        cue.at = cue.position.load(Ordering::Relaxed);
        if cue.at >= cue.end {
            return;
        }
        let n = frames.min(output.frames());
        let heard = n.min(cue.end - cue.at);
        let (audio, at) = match &cue.isolated {
            Some((song, start)) => (song.as_slice(), cue.at - start),
            None => (cue.audio.audio.as_slice(), cue.at),
        };
        let samples = &audio[at * 2..(at + heard) * 2];
        for (side, channel) in output.channels_mut().enumerate() {
            channel[..n].fill(0.0);
            if side < 2 {
                for (to, pair) in channel.iter_mut().zip(samples.chunks_exact(2)) {
                    *to = pair[side] * cue.gain;
                }
            }
        }
        for live in &mut cue.live {
            live.apply(output, cue.at, heard, cue.gain);
        }
        if let Some(meter) = &mut cue.meter {
            meter.feed(output, heard, cue.at, &cue.live, &cue.trace);
        }
        cue.at += heard;
        cue.position.store(cue.at, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct State {
    pending: Vec<(u64, Settings)>,
    cursor: Option<Cursor>,
    cache: Vec<Cached>,
    revision: u64,
    report: AlbumReport,
    prepared: Option<Arc<Prepared>>,
}

struct Cursor {
    readings: rtrb::Consumer<meters::Reading>,
    matched: bool,
    position: Arc<AtomicUsize>,
    end: usize,
    entries: Vec<(Option<u64>, usize)>,
}

/// Why an album isn't prepared when somebody stopped it.
const STOPPED: &str = "Stopped before it was ready";

#[derive(Clone)]
pub struct Album {
    state: Arc<Mutex<State>>,
    requests: Arc<Mutex<rtrb::Producer<Option<Cue>>>>,
    retired: Arc<Mutex<rtrb::Consumer<Cue>>>,
    rate: u32,
    jobs: Option<JobsRef>,
}

/// An album being prepared, told as one job, each song a hundredth at a
/// time. Dropped, it's off the board, however the preparing ended.
struct Told {
    jobs: JobsRef,
    id: JobId,
}

impl Told {
    fn stopped(&self) -> bool {
        self.jobs.is_cancelled(self.id)
    }

    fn progress(&self, songs: &[(u64, u8)]) {
        let done = songs.iter().map(|(_, percent)| u64::from(*percent)).sum();
        // One that is no longer on the board is stopping.
        let _ = self.jobs.progress(self.id, done, 100 * songs.len() as u64);
    }

    fn finish(&self) {
        self.jobs.finish(self.id);
    }
}

impl Drop for Told {
    fn drop(&mut self) {
        self.finish();
    }
}

pub fn album(rate: u32) -> (Album, Monitor) {
    let (send, requests) = rtrb::RingBuffer::new(16);
    let (retired, receive) = rtrb::RingBuffer::new(32);
    (
        Album {
            state: Arc::default(),
            requests: Arc::new(Mutex::new(send)),
            retired: Arc::new(Mutex::new(receive)),
            rate,
            jobs: None,
        },
        Monitor {
            requests,
            retired,
            current: None,
        },
    )
}

impl State {
    fn check(&mut self) {
        if self.report.preparing {
            return;
        }
        for c in &mut self.cache {
            let Some(id) = c.stats.entry else { continue };
            if self.report.outdated.contains(&id) {
                continue;
            }
            match (c.inspect)() {
                MixChange::Current => {}
                MixChange::Master(make) => {
                    c.master.make = make;
                    if self.prepared.is_some() && c.master.settings.rack.is_empty() && !self.pending.iter().any(|(entry, _)| *entry == id) {
                        self.pending.push((id, c.master.settings.clone()));
                    }
                    self.revision = self.revision.wrapping_add(1);
                }
                MixChange::Mix => {
                    self.report.outdated.push(id);
                    self.report.stale = true;
                }
            }
        }
    }
}

/// The most songs of an album that render at the same time.
const SONGS_AT_ONCE: usize = 3;
/// What one song's render needs beside the open song, MiB: its offline
/// engine, its decoders and its finished stereo samples (1.8 GB measured for
/// a song of four minutes with a full mix).
const SONG_MIB: usize = 2048;

/// The computer's memory, MiB.
#[derive(Clone, Copy)]
struct Memory {
    /// All of it.
    total: usize,
    /// What programs can still have without the system swapping.
    available: usize,
}

impl Memory {
    /// From what Linux tells in `/proc/meminfo`.
    fn of(meminfo: &str) -> Option<Memory> {
        let mib = |name: &str| {
            let line = meminfo.lines().find_map(|line| line.strip_prefix(name))?;
            Some(line.split_whitespace().next()?.parse::<usize>().ok()? / 1024)
        };
        Some(Memory {
            total: mib("MemTotal:")?,
            available: mib("MemAvailable:")?,
        })
    }

    /// What stays free for everything else: an eighth of the memory, from
    /// 2 GB on a small computer to 8 GB on a large one.
    fn reserve(self) -> usize {
        (self.total / 8).clamp(2048, 8192)
    }
}

/// How many songs render at the same time: what the cores carry (fewer when
/// the computer is busy already), as long as the memory left over holds them.
/// It isn't asked how much Session holds itself: with a big song open that is
/// gigabytes, and the album rendered one song at a time beside 100 GB free.
fn songs_at_once(cpus: usize, load: f32, memory: Option<Memory>) -> usize {
    let cores = if load > cpus as f32 * 0.75 { cpus / 16 } else { cpus / 6 };
    let room = memory.map_or(SONGS_AT_ONCE, |memory| memory.available.saturating_sub(memory.reserve()) / SONG_MIB);
    cores.min(room).clamp(1, SONGS_AT_ONCE)
}

/// Whether one more song may render beside how many do. How busy the computer
/// is with other things is read now, before any does; the memory left, each
/// time it's asked. A song that's rendering has taken its part of that and
/// counts again, so where memory is short fewer render, never too many.
fn places() -> impl Fn(usize) -> bool {
    let cpus = std::thread::available_parallelism().map_or(1, usize::from);
    let load = std::fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f32>().ok())
        .unwrap_or(0.);
    move |rendering| {
        let memory = std::fs::read_to_string("/proc/meminfo").ok().and_then(|text| Memory::of(&text));
        rendering < songs_at_once(cpus, load, memory)
    }
}

/// Each of `songs` through `render`, on a thread of its own, as long as `room`
/// lets one more begin beside those rendering (one always may). A song that's
/// done leaves its place to the next at once, however long another takes.
/// After a refusal none begins, and it's the answer once the others are done.
fn in_free_places<S: Send>(
    songs: impl IntoIterator<Item = S>,
    room: impl Fn(usize) -> bool,
    render: impl Fn(S) -> Result<(), String> + Sync,
) -> Result<(), String> {
    let mut songs = songs.into_iter().peekable();
    let (tell, done) = std::sync::mpsc::channel();
    let render = &render;
    std::thread::scope(|scope| {
        let (mut rendering, mut result) = (0, Ok(()));
        loop {
            while result.is_ok()
                && (rendering == 0 || (songs.peek().is_some() && room(rendering)))
                && let Some(song) = songs.next()
            {
                rendering += 1;
                let tell = tell.clone();
                scope.spawn(move || {
                    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(song)));
                    // Heard till the last has told.
                    let _ = tell.send(ended.unwrap_or_else(|_| Err("album worker stopped".into())));
                });
            }
            if rendering == 0 {
                return result;
            }
            let ended = done.recv().expect("one that renders tells when it's done");
            rendering -= 1;
            result = result.and(ended);
            // Full offline engines leave large free pages in glibc's
            // thread arenas. Return them before the next song is sized up
            // or the contiguous delivery buffer is allocated.
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            // SAFETY: malloc_trim is thread-safe and takes only a
            // padding size. No pointers or ownership cross the FFI.
            unsafe {
                libc::malloc_trim(0);
            }
        }
    })
}

impl Album {
    /// Hold this exact preparation across a new audition or render.
    pub fn prepared(&self) -> Option<Arc<Prepared>> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        self.check_sources(&mut state);
        if state.report.stale || state.report.measuring || state.report.error.is_some() {
            return None;
        }
        state.prepared.clone()
    }

    /// A set edit must not leave yesterday's running order available to export.
    pub fn invalidate(&self, setlist: &str, changed: impl Iterator<Item = u64>) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.report.setlist == setlist {
            state.pending.clear();
            state.report.outdated.extend(changed);
            state.revision = state.revision.wrapping_add(1);
            state.report.measuring = false;
            state.report.stale = true;
            state.report.error = None;
            state.report.preparing = false;
            state.prepared = None;
            state.cursor = None;
            let _ = self.send(None);
        }
    }

    pub fn read(&self) -> AlbumReport {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        self.check_sources(&mut state);
        state.read_meters();
        let mut report = state.report.clone();
        if let Some(c) = &state.cursor {
            let at = c.position.load(Ordering::Relaxed);
            if let Some(&(id, start)) = c.entries.iter().rev().find(|(_, start)| *start <= at) {
                report.cursor = Some((id, (at - start) as f64 / f64::from(self.rate), at < c.end));
            }
        }
        report
    }

    fn send(&self, cue: Option<Cue>) -> Result<(), String> {
        let mut retired = self.retired.lock().unwrap_or_else(PoisonError::into_inner);
        while retired.pop().is_ok() {}
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(cue)
            .map_err(|_| "album monitor queue full".into())
    }

    pub fn stop(&self) -> Result<(), String> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).cursor = None;
        self.send(None)
    }

    pub fn play(&self, entry: Option<u64>, offset: f64, matched: bool) -> Result<(), String> {
        if !offset.is_finite() || offset < 0.0 {
            return Err("invalid audition time".into());
        }
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        self.check_sources(&mut state);
        let offset = frames(offset, self.rate);
        if entry.is_some_and(|id| state.report.outdated.contains(&id)) {
            return Err("refresh this song first".into());
        }
        let solo = matched || state.report.stale;
        let mut cue = if let Some(ready) = &state.prepared {
            let mut cue = ready.cue(entry, offset, solo)?;
            if !matched {
                cue.gain = 1.;
            }
            cue
        } else {
            entry.ok_or("prepare the reference first")?;

            let song = state
                .cache
                .iter()
                .find(|c| c.stats.entry == entry)
                .ok_or("song is still preparing")?;
            if offset >= song.samples.len() / 2 {
                return Err("the audition starts beyond the song".into());
            }
            let level = song.stats.loudness.integrated_lufs;
            let quiet = state
                .report
                .measured
                .iter()
                .filter(|m| !m.entry.is_some_and(|i| state.report.outdated.contains(&i)))
                .map(|m| m.loudness.integrated_lufs)
                .filter(|l| *l > render::SILENCE)
                .fold(level, f64::min);
            Cue {
                trace: vec![],
                meter: None,
                live: vec![],
                audio: Arc::default(),
                isolated: Some((song.samples.clone(), 0)),
                at: offset,
                end: song.samples.len() / 2,
                position: Arc::new(AtomicUsize::new(offset)),
                gain: if matched { 10_f32.powf((quiet - level) as f32 / 20.) } else { 1. },
            }
        };
        let entries = if solo || entry.is_none() || state.prepared.is_none() {
            vec![(entry, cue.at - offset)]
        } else {
            cue.audio
                .tracks
                .iter()
                .filter(|t| t.stats.entry.is_some())
                .map(|t| (t.stats.entry, t.start))
                .collect()
        };
        let target = state.preview(&mut cue)?;
        let (meter, readings) = meters::Meter::new(self.rate);
        cue.meter = Some(meter);
        cue.trace = state.traces(&cue, entry);
        state.report.history.clear();
        state.report.held_gr = 0.;
        state.report.live_lufs = None;
        state.report.matched_lufs = if matched {
            target.or_else(|| {
                state
                    .report
                    .measured
                    .iter()
                    .find(|m| m.entry == entry)
                    .map(|m| m.loudness.integrated_lufs + 20. * f64::from(cue.gain).log10())
            })
        } else {
            None
        };
        let cursor = Cursor {
            readings,
            matched,
            position: cue.position.clone(),
            end: cue.end,
            entries,
        };
        self.send(Some(cue))?;
        state.cursor = Some(cursor);
        Ok(())
    }

    /// Preparing is then a job of `jobs`: seen from anywhere in the app,
    /// and stopped there.
    #[must_use]
    pub fn with_jobs(mut self, jobs: JobsRef) -> Album {
        self.jobs = Some(jobs);
        self
    }

    pub fn prepare(&self, setlist: String, sources: Vec<Source>, reference: Option<String>) -> Result<(), String> {
        self.prepare_remembering(setlist, sources, reference, None)
    }
    pub fn prepare_remembering(
        &self,
        setlist: String,
        sources: Vec<Source>,
        reference: Option<String>,
        remember: Option<measurements::Lookup>,
    ) -> Result<(), String> {
        if sources.is_empty() {
            return Err("the set has no songs".into());
        }
        let mut held = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if held.report.preparing {
            return Err("an album is already being prepared".into());
        }
        self.send(None)?;
        held.check();
        let revision = held.revision.wrapping_add(1);
        let cache = if held.report.setlist == setlist {
            held.cache.clone()
        } else {
            Vec::new()
        };

        *held = State {
            pending: vec![],
            cache: Vec::new(),
            cursor: None,
            revision,
            report: AlbumReport {
                setlist,
                preparing: true,
                progress: sources.iter().map(|s| (s.entry, 0)).collect(),
                ..Default::default()
            },
            prepared: None,
        };
        let state = self.state.clone();
        let rate = self.rate;
        let told = self.jobs.clone().map(|jobs| Told {
            id: jobs.start("Preparing the album".into(), 100 * sources.len() as u64, true),
            jobs,
        });
        let worker = std::thread::Builder::new().name("album".into()).spawn(move || {
            let told = told;
            let stopped = || told.as_ref().is_some_and(Told::stopped);
            let render = || -> Result<_, String> {
                let order = sources.iter().map(|s| (s.entry, (s.gap_ms, s.crossfade_ms))).collect::<Vec<_>>();
                let worker = |source: Source| -> Result<(), String> {
                    if stopped() {
                        return Err(STOPPED.into());
                    }
                    let title = source.title.clone();
                    let id = source.entry;
                    let song = Prepared::render(source, rate, &cache, |percent| {
                        let mut held = state.lock().unwrap();
                        if held.revision != revision {
                            return Err("set changed".into());
                        }
                        if stopped() {
                            return Err(STOPPED.into());
                        }
                        if let Some(p) = held.report.progress.iter_mut().find(|p| p.0 == id) {
                            p.1 = percent;
                        }
                        if let Some(told) = &told {
                            told.progress(&held.report.progress);
                        }
                        Ok(())
                    })
                    .map_err(|e| if e == STOPPED { e } else { format!("{title}: {e}") })?;
                    let mut held = state.lock().unwrap();
                    if held.revision != revision {
                        return Err("set changed".into());
                    }
                    if let Some(p) = held.report.progress.iter_mut().find(|p| p.0 == id) {
                        p.1 = 100;
                    }
                    held.report.measured.push(song.stats.clone());
                    held.cache.push(song);
                    Ok(())
                };
                in_free_places(sources, places(), worker)?;
                let finished = state.lock().unwrap().cache.clone();
                let mut prepared = Prepared::default();
                let total = finished.iter().map(|c| c.samples.len()).sum::<usize>()
                    + order
                        .iter()
                        .map(|(_, (gap, _))| frames(f64::from(*gap) / 1000., rate) * 2)
                        .sum::<usize>();
                prepared.audio.try_reserve_exact(total).map_err(|e| e.to_string())?;
                for (id, spacing) in order {
                    let song = finished.iter().find(|c| c.stats.entry == Some(id)).ok_or("set changed")?;
                    prepared.join(song, rate, spacing)?;
                }
                if prepared.overlap != 0 {
                    return Err("the final song cannot crossfade into another song".into());
                }
                if let Some(path) = reference {
                    prepared.reference(Path::new(&path), rate)?;
                }
                let loudness = prepared.finish(|| false)?;
                Ok((prepared, loudness))
            };
            // Where its readings are kept is told by every recording's
            // contents, minutes of reading: beside the render, not before it.
            std::thread::scope(|scope| {
                let looking = scope.spawn(move || (remember.as_ref().and_then(|lookup| lookup()), remember));
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(render))
                    .unwrap_or_else(|_| Err("album render stopped unexpectedly".into()));
                // Ready now, however long the recordings are still read.
                if let Some(told) = &told {
                    told.finish();
                }
                let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                if state.revision != revision {
                    return;
                }
                state.report.progress.clear();
                state.report.preparing = false;
                match result {
                    Ok((prepared, loudness)) => {
                        state.report.album = Some(loudness);
                        state.report.duration = prepared.album_end as f64 / f64::from(rate);
                        state.report.measured = prepared.tracks.iter().map(|t| t.stats.clone()).collect();
                        state.prepared = Some(Arc::new(prepared));
                        state.check();
                        if !state.report.stale {
                            let report = state.report.clone();
                            drop(state);
                            if let Ok((Some(location), Some(lookup))) = looking.join()
                                && lookup().as_ref() == Some(&location)
                            {
                                measurements::save(&location, &report);
                            }
                        }
                    }
                    Err(why) => {
                        for old in &cache {
                            if !state.cache.iter().any(|c| c.stats.entry == old.stats.entry) {
                                if let Some(id) = old.stats.entry {
                                    state.report.outdated.push(id);
                                }
                                state.cache.push(old.clone());
                            }
                        }
                        state.report.error = Some(why);
                    }
                }
            });
        });
        if let Err(e) = worker {
            held.report.preparing = false;
            return Err(e.to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::support::{RATE, Tones, tone};
    use track::{Track as Strip, TrackId};

    architect::rt::count_allocations!();

    fn source(id: u64, peak: f64) -> Source {
        Source {
            settings: Settings::default(),
            key: id.to_string(),
            inspect: Arc::new(|| MixChange::Current),
            crossfade_ms: 0,
            entry: id,
            title: format!("Song {id}"),
            artist: String::new(),
            isrc: String::new(),
            fade_in_ms: 10,
            fade_out_ms: 10,
            gap_ms: 100,
            span: Some(Span::new(0.25, 1.25)),
            load: Box::new(move || {
                let track = (Strip::new(TrackId(1), "Tone"), tone(440.0, peak, 0.0, 2.0, 2.0));
                Ok((
                    Tones::new(vec![track], Default::default(), "."),
                    Arc::new(|_| Ok(master::Chain::empty())),
                    None,
                ))
            }),
        }
    }

    #[test]
    fn album_monitor_crosses_the_exact_gap_and_compares_at_the_quieter_level_and_allocates_nothing() {
        let mut ready = Prepared::default();
        ready.append(source(1, 0.6), RATE, &mut vec![]).unwrap();
        ready.append(source(2, 0.3), RATE, &mut vec![]).unwrap();
        let rate = RATE as usize;
        let next = rate + rate / 10;
        assert_eq!(ready.tracks[1].start, next);
        assert!(ready.audio[(rate - 1) * 2..(next + 1) * 2].iter().all(|s| *s == 0.0));
        assert!(ready.audio[2 * next + 1000].abs() > 0.01);
        let reference = Track {
            original: None,
            start: ready.album_end,
            end: ready.album_end + 1,
            stats: AlbumMeasurement {
                losses: vec![],
                entry: None,
                ..ready.tracks[0].stats.clone()
            },
        };
        ready.tracks.push(reference);
        ready.audio.extend([0.8, -0.8]);
        assert_eq!(ready.rate(), RATE);
        assert_eq!(ready.samples().len(), next * 4);
        assert_eq!(
            ready.songs().map(|(_, range)| range).collect::<Vec<_>>(),
            [0..rate, next..next + rate]
        );
        let ready = Arc::new(ready);
        assert!((ready.cue(Some(1), 0, true).unwrap().gain - 0.5).abs() < 0.005);
        assert_eq!(ready.cue(Some(2), 0, true).unwrap().gain, 1.0);
        assert!(ready.cue(Some(1), rate, true).is_err());
        let (album, mut monitor) = album(RATE);
        album.state.lock().unwrap().prepared = Some(ready.clone());
        album.play(Some(1), 0.99, false).unwrap();
        let mut out = audio::AudioBuffer::new(2, 6000);
        architect::rt::assert_no_alloc(|| monitor.process(&mut out, 6000));
        for (i, frame) in ready.audio[(rate - 480) * 2..].chunks_exact(2).take(6000).enumerate() {
            assert_eq!([out.channel(0)[i], out.channel(1)[i]], frame);
        }
        album.play(Some(2), 0.0, true).unwrap();
        architect::rt::assert_no_alloc(|| monitor.process(&mut out, 6000));
        assert_eq!(out.channel(0)[500], ready.audio[next * 2 + 1000]);
        let report = album.read();
        assert_eq!(report.history.len(), 1);
        assert!(report.history[0][0] > -20.);
        assert!(report.live_lufs.unwrap().iter().all(|v| v.is_finite()));
        album.stop().unwrap();
        architect::rt::assert_no_alloc(|| monitor.process(&mut out, 6000));
        assert!(monitor.current.is_none());
    }

    #[test]
    fn an_album_is_prepared_and_said_while_its_recordings_are_still_compared() {
        let (album, _monitor) = album(RATE);
        let (go, held) = std::sync::mpsc::channel::<()>();
        let held = Mutex::new(held);
        let looks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let looked = looks.clone();
        let remember: measurements::Lookup = Box::new(move || {
            // The test's end lets go of it.
            let _ = held.lock().unwrap().recv();
            looked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            None
        });
        album
            .prepare_remembering("set".into(), vec![source(1, 0.6), source(2, 0.3)], None, Some(remember))
            .unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while album.read().preparing {
            assert!(std::time::Instant::now() < until, "it waits for the recordings to be compared");
            std::thread::park_timeout(std::time::Duration::from_millis(1));
        }
        let report = album.read();
        assert_eq!((report.error, report.measured.len()), (None, 2));
        assert_eq!(looks.load(std::sync::atomic::Ordering::SeqCst), 0, "not compared yet");
        drop(go);
    }

    #[test]
    fn preparing_an_album_is_a_job_that_can_be_stopped_from_anywhere() {
        let board = Arc::new(jobs_fake::BoardJobs::new());
        let (album, _monitor) = album(RATE);
        let album = album.with_jobs(board.clone());
        let ended = |album: &Album| {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
            while album.read().preparing {
                assert!(std::time::Instant::now() < until, "it is never done");
                std::thread::park_timeout(std::time::Duration::from_millis(1));
            }
            while !board.list().is_empty() {
                assert!(std::time::Instant::now() < until, "the job is left on the board");
                std::thread::park_timeout(std::time::Duration::from_millis(1));
            }
            album.read()
        };

        // The first song waits to be read, so it's stopped while it's going on.
        let (go, held) = std::sync::mpsc::channel::<()>();
        let mut first = source(1, 0.6);
        let load = first.load;
        first.load = Box::new(move || {
            let _ = held.recv();
            load()
        });
        album.prepare("set".into(), vec![first, source(2, 0.3)], None).unwrap();
        let jobs = board.list();
        assert_eq!(jobs.len(), 1);
        assert_eq!(
            (jobs[0].label.as_str(), jobs[0].total, jobs[0].cancellable),
            ("Preparing the album", 200, true)
        );
        board.cancel(jobs[0].id).unwrap();
        drop(go);
        let report = ended(&album);
        assert_eq!(report.error.as_deref(), Some(STOPPED), "and no song is blamed for it");

        album.prepare("set".into(), vec![source(1, 0.6), source(2, 0.3)], None).unwrap();
        let report = ended(&album);
        assert_eq!((report.error, report.measured.len()), (None, 2), "it can be started again");
    }

    #[test]
    fn album_last_sound_follows_both_channels_at_24_bits() {
        let mut samples = vec![0.0; 48000 * 2];
        samples[21] = -0.00000007;
        samples[88000] = 1e-12;
        assert_eq!(last_sound(&samples, 2., 48000), Some(2. + 11. / 48000.));
        samples[21] = 0.;
        assert_eq!(last_sound(&samples, 2., 48000), None);
        assert_eq!(samples.len(), 96000);
    }

    #[test]
    fn album_rejects_fades_longer_than_the_chosen_span() {
        let mut song = source(1, 0.5);
        song.fade_out_ms = 999;
        assert!(Prepared::default().append(song, RATE, &mut vec![]).is_err());
    }

    #[test]
    fn album_crossfade_reuses_both_masters_and_preserves_solo_audio() {
        let mut cache = vec![];
        let mut first = Prepared::default();
        first.append(source(1, 0.6), RATE, &mut cache).unwrap();
        first.append(source(2, 0.3), RATE, &mut cache).unwrap();
        let mut changed = Prepared::default();
        for id in [2, 1] {
            let mut track = source(id, 0.0);
            track.gap_ms = 0;
            track.crossfade_ms = if id == 2 { 100 } else { 0 };
            track.load = Box::new(|| panic!("order and spacing cannot require a new mix"));
            changed.append(track, RATE, &mut cache).unwrap();
        }
        assert!(changed.tracks.iter().all(|t| t.stats.reused));
        assert_eq!(changed.samples().len(), 2 * 91200);
        assert_eq!(changed.songs().map(|(_, r)| r).collect::<Vec<_>>(), [0..43200, 43200..91200]);
        let index = 2301;
        let a = first.samples()[2 * (52800 + 43200 + index)];
        let b = first.samples()[2 * index];
        let expected = a + (b - a) * ((index + 1) as f32 / 4801.);
        assert_eq!(changed.samples()[2 * (43200 + index)], expected);
        let ready = Arc::new(changed);
        assert_eq!(ready.cue(Some(1), 0, true).unwrap().isolated.unwrap().0[2 * index], b);
        let mut third = Prepared::default();
        let mut track = source(1, 0.6);
        track.settings.trim = -60;
        track.load = Box::new(|| panic!("a trim reuses the mix"));
        third.append(track, RATE, &mut cache).unwrap();
        assert!(!third.tracks[0].stats.reused);
        assert!((third.tracks[0].stats.loudness.integrated_lufs - first.tracks[0].stats.loudness.integrated_lufs + 6.).abs() < 0.1);
    }

    #[test]
    fn as_many_songs_render_at_once_as_the_computer_has_cores_and_memory_for() {
        let gb = |total: usize, available: usize| {
            Some(Memory {
                total: total * 1024,
                available: available * 1024,
            })
        };
        // A big computer with a big song open: nothing says "one at a time".
        assert_eq!(songs_at_once(32, 2., gb(186, 138)), 3);
        assert_eq!(songs_at_once(32, 80., gb(186, 138)), 2, "busy already");
        // Not much left: what fits beside the reserve, and one always.
        assert_eq!(songs_at_once(32, 2., gb(186, 12)), 2);
        assert_eq!(songs_at_once(32, 2., gb(186, 3)), 1);
        // A laptop: its cores decide first, then its memory.
        assert_eq!(songs_at_once(8, 1., gb(16, 12)), 1);
        assert_eq!(songs_at_once(12, 1., gb(16, 10)), 2);
        assert_eq!(songs_at_once(12, 1., gb(8, 4)), 1);
        // Where the memory can't be read (a Mac), the cores alone.
        assert_eq!(songs_at_once(12, 0., None), 2);

        let read = Memory::of("MemTotal:       195948544 kB\nMemFree: 1 kB\nMemAvailable:   144703488 kB\n").expect("both lines");
        assert_eq!((read.total, read.available), (191356, 141312));
        assert!(Memory::of("MemTotal: 1 kB").is_none());
    }

    /// Songs rendered in batches: a place stood free until the longest song of
    /// its batch was done, 40 s of a two minute preparation.
    #[test]
    fn a_song_that_is_done_leaves_its_place_to_the_next_at_once() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let (third_begins, third) = std::sync::mpsc::channel();
        let third = Mutex::new(third);
        let (rendering, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let render = |song: u32| {
            most.fetch_max(rendering.fetch_add(1, SeqCst) + 1, SeqCst);
            match song {
                // The long one: it goes on until the third has begun.
                1 => third
                    .lock()
                    .unwrap()
                    .recv_timeout(std::time::Duration::from_secs(20))
                    .map_err(|_| "the third waits for the first".to_string())?,
                3 => third_begins.send(()).unwrap(),
                _ => {}
            }
            rendering.fetch_sub(1, SeqCst);
            Ok(())
        };
        assert_eq!(in_free_places(1..=5, |rendering| rendering < 2, render), Ok(()));
        assert_eq!(most.load(SeqCst), 2, "never more than there's room for");

        // Without room for a second they go one by one, and after a refusal
        // none begins.
        let begun = Mutex::new(Vec::new());
        let refused = in_free_places(
            1..=4,
            |_| false,
            |song| {
                begun.lock().unwrap().push(song);
                if song == 2 { Err("no".into()) } else { Ok(()) }
            },
        );
        assert_eq!((refused, begun.into_inner().unwrap()), (Err("no".into()), vec![1, 2]));
        let panics = in_free_places([()], |_| true, |()| panic!("a song that can't be read"));
        assert_eq!(panics, Err("album worker stopped".into()));
    }

    #[test]
    fn album_parallel_renders_match_serial_samples_and_allow_early_cues_and_allocates_nothing() {
        let make = |id| {
            let mut s = source(id, id as f64 * 0.1);
            if id == 1 {
                s.gap_ms = 0;
                s.crossfade_ms = 100;
            }
            s
        };
        let mut serial = Prepared::default();
        for id in 1..=3 {
            serial.append(make(id), RATE, &mut vec![]).unwrap();
        }
        let mut concurrent = Prepared::default();
        let (album, mut output) = album(RATE);
        std::thread::scope(|scope| {
            let tasks = (1..=3)
                .map(|id| scope.spawn(move || Prepared::render(make(id), RATE, &[], |_| Ok(())).unwrap()))
                .collect::<Vec<_>>();
            for task in tasks {
                let song = task.join().unwrap();
                let id = song.stats.entry.unwrap();
                let source = make(id);
                concurrent.join(&song, RATE, (source.gap_ms, source.crossfade_ms)).unwrap();
                let mut state = album.state.lock().unwrap();
                state.report.preparing = true;
                state.report.measured.push(song.stats.clone());
                state.cache.push(song);
                drop(state);
                album.play(Some(id), 0., true).unwrap();
                let mut out = audio::AudioBuffer::new(2, 480);
                architect::rt::assert_no_alloc(|| output.process(&mut out, 480));
                assert_eq!(album.read().cursor, Some((Some(id), 0.01, true)));
            }
        });
        assert!(
            serial
                .samples()
                .iter()
                .map(|x| x.to_bits())
                .eq(concurrent.samples().iter().map(|x| x.to_bits()))
        );
        album.invalidate("", [2].into_iter());
        assert!(album.play(Some(2), 0., false).is_err());
        album.play(Some(3), 0., false).unwrap();
        album.play(Some(1), 0., true).unwrap();
        assert_eq!(album.read().outdated, [2]);
        assert!(album.prepared().is_none());
    }
}
