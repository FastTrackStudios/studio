//! Hearing a lane: what a list of audio items sounds like over a stretch
//! of the timeline, mono, read through the `media` contract (never a file
//! path of its own). Each item plays its media from its offset at its
//! rate, through its stretch markers and backwards where it does
//! (`audio_item::warp`), scaled by its gain and faded (linearly) at its
//! ends; overlapping items (a crossfade) add.

use std::{borrow::Cow, ops::Range};

use audio_item::{AudioItem, ChannelMode, warp::Warp};
use editing::{RequestError, Song, service::source_of};
use item::{Item, KindValue};
use media::{MediaId, MediaStore as _, MediaStoreRef};

/// The rate a lane with nothing on it is heard at.
pub const SILENT_RATE: f64 = 48_000.0;

/// A stretch of a lane, heard.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    /// Frames per second.
    pub rate: f64,
    /// Where its first sample is, project seconds.
    pub from: f64,
    pub samples: Vec<f32>,
}

impl Heard {
    /// The sample at project time `t` (none outside it).
    #[must_use]
    pub fn index(&self, t: f64) -> Option<usize> {
        let i = ((t - self.from) * self.rate).round();
        (i >= 0.0 && (i as usize) < self.samples.len()).then_some(i as usize)
    }

    /// Project time of sample `i`.
    #[must_use]
    pub fn time(&self, i: usize) -> f64 {
        self.from + i as f64 / self.rate
    }
}

fn gain_of(item: &Item) -> f32 {
    match item.data.get("gain") {
        Some(KindValue::Number(gain)) => *gain as f32,
        _ => 1.0,
    }
}

/// `items` as they sound: each through the take or comp chosen in it.
#[must_use]
pub fn chosen(song: &Song, items: &[Item]) -> Vec<Item> {
    items
        .iter()
        .flat_map(|item| audio_item::comp::take_pieces(item, song.takes.get(&item.id)))
        .collect()
}

/// How loud an item plays at timeline time `t`, its fades considered.
fn faded(item: &Item, t: f64) -> f32 {
    let mut g = 1.0;
    let (fade_in, fade_out) = (item.fade_in.seconds, item.fade_out.seconds);
    if fade_in > 0.0 && t < item.position + fade_in {
        g *= ((t - item.position) / fade_in).clamp(0.0, 1.0);
    }
    if fade_out > 0.0 && t > item.end() - fade_out {
        g *= ((item.end() - t) / fade_out).clamp(0.0, 1.0);
    }
    g as f32
}

/// What `items` sound like from `from` to `to`, mono (the channels each
/// plays averaged), at the rate their media is held at.
///
/// # Errors
///
/// A media file that couldn't be loaded.
pub fn hear(media: &MediaStoreRef, items: &[Item], (from, to): (f64, f64)) -> Result<Heard, RequestError> {
    let mut decoded = Vec::new();
    for item in items.iter().filter(|i| i.end() > from && i.position < to && !i.muted) {
        let Some(source) = source_of(item) else { continue };
        let id = MediaId(source.to_string());
        media.load(id.clone()).map_err(|why| RequestError::Media { why: why.to_string() })?;
        let audio = media.audio(id).ok_or_else(|| RequestError::Media {
            why: format!("{source} was loaded and isn't there"),
        })?;
        decoded.push((item, audio));
    }
    let rate = decoded.first().map_or(SILENT_RATE, |(_, audio)| f64::from(audio.info.rate));
    mix(decoded.into_iter().map(|(i, a)| (i, Source::Loaded(a))), rate, (from, to))
}

/// Analyse unopened takes without putting whole recordings in playback's cache.
pub(super) fn read(media: &MediaStoreRef, items: &[Item], (from, to): (f64, f64), rate: f64) -> Result<Heard, RequestError> {
    let mut inputs = Vec::new();
    for item in items.iter().filter(|i| i.end() > from && i.position < to && !i.muted) {
        let Some(source) = source_of(item) else { continue };
        let file = media
            .read(MediaId(source.into()))
            .map_err(|why| RequestError::Media { why: why.to_string() })?;
        let buffer = vec![0.; 8192 * file.channels()];
        inputs.push((
            item,
            Source::Reader {
                file,
                buffer,
                first: u64::MAX,
                count: 0,
            },
        ));
    }
    mix(inputs, rate, (from, to))
}

enum Source {
    Loaded(std::sync::Arc<media::Decoded>),
    Reader {
        file: Box<dyn media::Frames>,
        buffer: Vec<f32>,
        first: u64,
        count: usize,
    },
}

impl Source {
    /// `frames` of `channels`, or as many as there are; of a recording
    /// that's all here, the whole of it.
    fn piece(&mut self, channels: Range<usize>, frames: Range<usize>) -> Result<Piece<'_>, RequestError> {
        match self {
            Self::Loaded(audio) => Ok(Piece {
                channels: channels.map(|channel| Cow::from(audio.channel(channel))).collect(),
                first: 0,
            }),
            Self::Reader { file, buffer, count, .. } => {
                *count = 0;
                let (each, end) = (file.channels(), frames.end.min(file.frames() as usize));
                let mut pieces = vec![Vec::with_capacity(end.saturating_sub(frames.start)); channels.len()];
                let mut at = frames.start;
                while at < end {
                    let read = file.read(at as u64, buffer).min(end - at);
                    if read == 0 {
                        return Err(short());
                    }
                    for (piece, channel) in pieces.iter_mut().zip(channels.clone()) {
                        piece.extend(buffer[..read * each].iter().skip(channel).step_by(each));
                    }
                    at += read;
                }
                Ok(Piece {
                    channels: pieces.into_iter().map(Cow::from).collect(),
                    first: frames.start,
                })
            }
        }
    }

    fn sample(&mut self, channel: usize, index: usize) -> Result<f32, RequestError> {
        match self {
            Self::Loaded(audio) => Ok(audio.channel(channel).get(index).copied().unwrap_or(0.)),
            Self::Reader {
                file,
                buffer,
                first,
                count,
            } => {
                let index = index as u64;
                if index >= file.frames() {
                    return Ok(0.);
                }
                if index < *first || index - *first >= *count as u64 {
                    *first = index.saturating_sub(1);
                    *count = file.read(*first, buffer);
                    if index - *first >= *count as u64 {
                        return Err(short());
                    }
                }
                Ok(buffer[(index - *first) as usize * file.channels() + channel])
            }
        }
    }
}

fn short() -> RequestError {
    RequestError::Media {
        why: "short audio read during detection".into(),
    }
}

fn mix<'a>(decoded: impl IntoIterator<Item = (&'a Item, Source)>, rate: f64, (from, to): (f64, f64)) -> Result<Heard, RequestError> {
    let frames = ((to - from) * rate).ceil().max(0.0) as usize;
    let mut samples = vec![0.0_f32; frames];
    let mut played = Vec::new();
    for (item, mut audio) in decoded {
        // Of the channels it plays; one that loops starts again.
        let (count, length, native) = match &audio {
            Source::Loaded(a) => (a.channel_count(), a.info.frames, f64::from(a.info.rate)),
            Source::Reader { file, .. } => (file.channels(), file.frames(), f64::from(file.rate())),
        };
        if count == 0 || length == 0 {
            continue;
        }
        let channels = match AudioItem::from_data(&item.data).map(|audio| audio.channels) {
            Some(ChannelMode::Left) => 0..1,
            Some(ChannelMode::Right) => count.min(2) - 1..count.min(2),
            _ => 0..count,
        };
        let looped = Some(length as usize).filter(|frames| item.loop_source && *frames > 0);
        let gain = if audio_item::inverted(&item.data) {
            -gain_of(item)
        } else {
            gain_of(item)
        };
        let first = (((item.position - from) * rate).ceil().max(0.0)) as usize;
        let last = (((item.end() - from) * rate).ceil().max(0.0) as usize).min(frames);
        if first >= last {
            continue;
        }
        if is_straight(item) {
            let (start, step) = (item.content_time(from + first as f64 / rate) * native, item.rate * native / rate);
            let ends = ((last - first) as f64).mul_add(step, start).max(0.0) as usize + 2;
            let recording = audio.piece(channels, start.max(0.0) as usize..ends)?;
            recording.straight((start, step), &mut played, last - first);
            let level = |i: usize| gain * faded(item, from + (first + i) as f64 / rate);
            add_faded(
                &mut samples[first..last],
                &played,
                gain,
                &level,
                whole(item, (from, rate), first..last),
            );
            continue;
        }
        // Only one that needs it: a plain item's frames are its content's.
        let warp = (item.reversed || !item.stretch_markers.is_empty()).then(|| Warp::of(item));
        for (i, out) in samples.iter_mut().enumerate().take(last).skip(first) {
            let t = from + i as f64 / rate;
            let at = match &warp {
                None => item.content_time(t) * native,
                Some(warp) => warp.at(t - item.position) * native,
            };
            let at = looped.map_or(at, |frames| at.rem_euclid(frames as f64));
            if at < 0.0 {
                continue;
            }
            let after = looped.map_or(at.floor() as usize + 1, |frames| (at.floor() as usize + 1) % frames);
            let (k, frac) = (at.floor() as usize, (at - at.floor()) as f32);
            let mut sum = 0.0_f32;
            for c in channels.clone() {
                let a = audio.sample(c, k)?;
                let b = audio.sample(c, after)?;
                sum += a + (b - a) * frac;
            }
            *out += sum / channels.len() as f32 * gain * faded(item, t);
        }
    }
    Ok(Heard { rate, from, samples })
}

/// Whether `item` plays its recording from one place on, evenly.
fn is_straight(item: &Item) -> bool {
    !item.loop_source && !item.reversed && item.stretch_markers.is_empty() && item.rate > 0.0
}

/// How near a frame its place must be to be that frame itself: a time in
/// seconds is no nearer.
const ON_A_FRAME: f64 = 1e-5;

/// What an item plays of a recording: its channels, from frame `first` on.
struct Piece<'a> {
    channels: Vec<Cow<'a, [f32]>>,
    first: usize,
}

impl Piece<'_> {
    /// `count` frames of the channels' mean into `played`, from the
    /// recording's frame `start` on, `step` frames each; silence before it
    /// begins and after it ends.
    fn straight(&self, (start, step): (f64, f64), played: &mut Vec<f32>, count: usize) {
        played.clear();
        let near = start.round();
        if step == 1.0 && near >= 0.0 && (start - near).abs() < ON_A_FRAME {
            played.resize(count, 0.0);
            for channel in &self.channels {
                let there = channel.get(near as usize - self.first..).unwrap_or_default();
                played.iter_mut().zip(there).for_each(|(out, sample)| *out += sample);
            }
        } else {
            let sample = |channel: &[f32], at: usize| channel.get(at - self.first).copied().unwrap_or(0.0);
            played.extend((0..count).map(|i| {
                let at = (i as f64).mul_add(step, start);
                if at < 0.0 {
                    return 0.0;
                }
                let (k, frac) = (at as usize, at.fract() as f32);
                let between = |channel: &Cow<'_, [f32]>| {
                    let a = sample(channel, k);
                    a + (sample(channel, k + 1) - a) * frac
                };
                self.channels.iter().map(between).sum()
            }));
        }
        if self.channels.len() > 1 {
            let count = self.channels.len() as f32;
            played.iter_mut().for_each(|sample| *sample /= count);
        }
    }
}

/// Which of the samples in `heard` are clear of `item`'s fades, counted from
/// the first of them; the first sample of all is at `from`.
fn whole(item: &Item, (from, rate): (f64, f64), heard: Range<usize>) -> Range<usize> {
    let index = |t: f64| (((t - from) * rate).max(0.0) as usize).clamp(heard.start, heard.end) - heard.start;
    // A sample to spare: a fade ends between two.
    let begins = index(item.position + item.fade_in.seconds + 2.0 / rate);
    let ends = index(item.end() - item.fade_out.seconds - 2.0 / rate);
    begins..ends.max(begins)
}

/// `played` added to `out`: at `gain` in `whole`, at each one's own `level`
/// outside it.
fn add_faded(out: &mut [f32], played: &[f32], gain: f32, level: &dyn Fn(usize) -> f32, whole: Range<usize>) {
    for i in (0..whole.start).chain(whole.end..out.len()) {
        out[i] += played[i] * level(i);
    }
    let middle = out[whole.clone()].iter_mut().zip(&played[whole]);
    middle.for_each(|(out, sample)| *out += sample * gain);
}

/// Peaks of `samples` in `points` even stretches, dBFS (−120 for silence).
#[must_use]
pub fn peaks_db(samples: &[f32], points: usize) -> Vec<f64> {
    if samples.is_empty() || points == 0 {
        return Vec::new();
    }
    let per = samples.len().div_ceil(points).max(1);
    samples
        .chunks(per)
        .map(|chunk| {
            let peak = chunk.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
            if peak > 0.0 { 20.0 * f64::from(peak).log10() } else { -120.0 }
        })
        .collect()
}
