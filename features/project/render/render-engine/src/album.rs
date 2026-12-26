//! Render the running order once. The monitor and file writer use the
//! same frames, down to the gap following each entry.
use crate::{files, measure};
use render::{AlbumMeasurement, AlbumReport, Hears, Mixdown, Span};
use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

pub struct Source {
    pub key: String,
    pub unchanged: Arc<dyn Fn() -> bool + Send + Sync>,
    pub crossfade_ms: u32,
    pub trim_tenths_db: i16,
    pub entry: u64,
    pub title: String,
    pub artist: String,
    pub isrc: String,
    pub gap_ms: u32,
    pub fade_in_ms: u32,
    pub fade_out_ms: u32,
    pub span: Option<Span>,
    pub load: Box<dyn FnOnce() -> Result<(Arc<dyn Mixdown>, Vec<String>), String> + Send>,
}

#[derive(Clone)]
struct Cached {
    key: String,
    unchanged: Arc<dyn Fn() -> bool + Send + Sync>,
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

impl Prepared {
    /// Project sample rate in Hz.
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

    fn append(&mut self, source: Source, rate: u32, cache: &mut Vec<Cached>) -> Result<(), String> {
        self.rate = rate;
        let ms = |n| frames(f64::from(n) / 1000.0, rate);
        let key = format!(
            "{:?}",
            (
                &source.key,
                source.entry,
                source.span,
                source.fade_in_ms,
                source.fade_out_ms,
                source.trim_tenths_db
            )
        );
        let mut song = if let Some(index) = cache.iter().position(|c| c.key == key && (c.unchanged)()) {
            let mut old = cache.swap_remove(index);
            old.stats.reused = true;
            old
        } else {
            let (mix, chain) = (source.load)()?;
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
            while left > 0 {
                let n = left.min(8192);
                block.clear();
                playing.render(n as u64, &mut block)?;
                if block.len() != n * 2 || block.iter().any(|s| !s.is_finite()) {
                    return Err("invalid stereo render".into());
                }
                samples.extend_from_slice(&block);
                left -= n;
            }
            let last_sound = last_sound(&samples, span.from, rate);
            fade(&mut samples, head, tail);
            let gain = 10_f32.powf(f32::from(source.trim_tenths_db) / 200.0);
            if gain != 1.0 {
                for sample in &mut samples {
                    *sample *= gain;
                }
            }
            let waveform = samples
                .chunks(length.div_ceil(640) * 2)
                .map(|part| {
                    let peak = part.iter().fold(0_f32, |p, s| p.max(s.abs()));
                    (peak.sqrt() * 255.0).ceil() as u8
                })
                .collect();
            let stats = AlbumMeasurement {
                entry: Some(source.entry),
                title: String::new(),
                artist: String::new(),
                isrc: String::new(),
                chain,
                from: span.from,
                to: span.to,
                loudness: measure::loudness(&samples, rate),
                waveform,
                last_sound,
                reused: false,
            };
            Cached {
                key,
                unchanged: source.unchanged,
                samples: Arc::new(samples),
                stats,
            }
        };
        song.stats.title = source.title;
        song.stats.artist = source.artist;
        song.stats.isrc = source.isrc;
        let start = self.album_end - self.overlap;
        let length = song.samples.len() / 2;
        let next = ms(source.crossfade_ms);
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
        self.album_end = start + length + ms(source.gap_ms);
        self.audio.resize(self.album_end * 2, 0.0);
        // Replace the prior revision by entry ID. swap_remove can reorder
        // the cache, so position cannot tell us which revision is newer.
        cache.retain(|old| old.stats.entry != song.stats.entry);
        cache.push(song);
        Ok(())
    }

    fn reference(&mut self, path: &Path, rate: u32) -> Result<(), String> {
        let mut wav = hound::WavReader::open(path).map_err(|e| e.to_string())?;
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
                entry: None,
                waveform: vec![],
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
        if offset >= track.end - track.start {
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
            if let Some(old) = std::mem::replace(&mut self.current, next) {
                // This is the only producer and a free slot was checked above.
                let _ = self.retired.push(old);
            }
        }
        let Some(cue) = &mut self.current else { return };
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
        cue.at += heard;
    }
}

#[derive(Default)]
struct State {
    cache: Vec<Cached>,
    revision: u64,
    report: AlbumReport,
    prepared: Option<Arc<Prepared>>,
}

pub struct Album {
    state: Arc<Mutex<State>>,
    requests: Mutex<rtrb::Producer<Option<Cue>>>,
    retired: Mutex<rtrb::Consumer<Cue>>,
    rate: u32,
}

pub fn album(rate: u32) -> (Album, Monitor) {
    let (send, requests) = rtrb::RingBuffer::new(16);
    let (retired, receive) = rtrb::RingBuffer::new(32);
    (
        Album {
            state: Arc::default(),
            requests: Mutex::new(send),
            retired: Mutex::new(receive),
            rate,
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
        if self.prepared.is_some() && self.cache.iter().any(|c| !(c.unchanged)()) {
            self.report.stale = true;
            self.prepared = None;
        }
    }
}

impl Album {
    /// Hold this exact preparation across a new audition or render.
    pub fn prepared(&self) -> Option<Arc<Prepared>> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.check();
        state.prepared.clone()
    }

    /// A set edit must not leave yesterday's running order available to export.
    pub fn invalidate(&self, setlist: &str) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.report.setlist == setlist {
            state.revision = state.revision.wrapping_add(1);
            state.report.stale = true;
            state.report.error = None;
            state.report.preparing = false;
            state.prepared = None;
            let _ = self.stop();
        }
    }

    pub fn read(&self) -> AlbumReport {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.check();
        state.report.clone()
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
        self.send(None)
    }

    pub fn play(&self, entry: Option<u64>, offset: f64, matched: bool) -> Result<(), String> {
        if !offset.is_finite() || offset < 0.0 {
            return Err("invalid audition time".into());
        }
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.check();
        self.send(Some(state.prepared.as_ref().ok_or("prepare the album first")?.cue(
            entry,
            frames(offset, self.rate),
            matched,
        )?))
    }

    pub fn prepare(&self, setlist: String, sources: Vec<Source>, reference: Option<String>) -> Result<(), String> {
        if sources.is_empty() {
            return Err("the set has no songs".into());
        }
        let mut held = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if held.report.preparing {
            return Err("an album is already being prepared".into());
        }
        self.stop()?;
        let revision = held.revision;
        let mut cache = if held.report.setlist == setlist {
            held.cache.clone()
        } else {
            Vec::new()
        };
        let entries = sources.iter().map(|s| s.entry).collect::<std::collections::BTreeSet<_>>();
        *held = State {
            cache: Vec::new(),
            revision,
            report: AlbumReport {
                setlist,
                preparing: true,
                ..Default::default()
            },
            prepared: None,
        };
        let state = self.state.clone();
        let rate = self.rate;
        let worker = std::thread::Builder::new().name("album".into()).spawn(move || {
            let publish = |prepared: &Prepared| -> Result<(), String> {
                let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                if state.revision != revision {
                    return Err("set changed".into());
                }
                state.report.measured.push(prepared.tracks.last().unwrap().stats.clone());
                Ok(())
            };
            let render = || -> Result<Prepared, String> {
                let mut prepared = Prepared::default();
                for song in sources {
                    let title = song.title.clone();
                    prepared.append(song, rate, &mut cache).map_err(|e| format!("{title}: {e}"))?;
                    publish(&prepared)?;
                }
                if prepared.overlap != 0 {
                    return Err("the final song cannot crossfade into another song".into());
                }
                if let Some(path) = reference {
                    prepared.reference(Path::new(&path), rate)?;
                    publish(&prepared)?;
                }
                Ok(prepared)
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(render))
                .unwrap_or_else(|_| Err("album render stopped unexpectedly".into()));
            let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.revision != revision {
                return;
            }
            // A refused master must not evict the songs later in the list.
            cache.retain(|c| c.stats.entry.is_some_and(|id| entries.contains(&id)));
            state.cache = cache;
            state.report.preparing = false;
            match result {
                Ok(prepared) => state.prepared = Some(Arc::new(prepared)),
                Err(why) => state.report.error = Some(why),
            }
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
            key: id.to_string(),
            unchanged: Arc::new(|| true),
            trim_tenths_db: 0,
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
                Ok((Tones::new(vec![track], Default::default(), "."), vec![]))
            }),
        }
    }

    #[test]
    fn album_monitor_crosses_the_exact_gap_and_compares_at_the_quieter_level() {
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
        album.stop().unwrap();
        architect::rt::assert_no_alloc(|| monitor.process(&mut out, 6000));
        assert!(monitor.current.is_none());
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
        track.trim_tenths_db = -60;
        third.append(track, RATE, &mut cache).unwrap();
        assert!(!third.tracks[0].stats.reused);
        assert!((third.tracks[0].stats.loudness.integrated_lufs - first.tracks[0].stats.loudness.integrated_lufs + 6.).abs() < 0.1);
    }
}
