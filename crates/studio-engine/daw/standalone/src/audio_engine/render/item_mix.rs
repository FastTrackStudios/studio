//! Item playback: mix one item's source audio into its track bus,
//! honoring fades, take envelopes, play-rate/pitch resampling and
//! REAPER channel modes.

use super::StereoBuffer;
use super::envelope::EnvelopeCursor;
use super::snapshot::ItemSnapshot;
use super::warp;
use crate::audio_engine::source::AudioSource;

/// Returns `true` if any sample was mixed into the bus (drives the
/// caller's dirty-bus tracking).
pub(crate) fn mix_item_into_bus(
    bus: &mut StereoBuffer,
    audio: &AudioSource,
    item: &ItemSnapshot,
    block_start_seconds: f64,
    block_end_seconds: f64,
    output_rate: u32,
    playrate: f64,
) -> bool {
    let item_start = item.position_seconds;
    let item_end = item_start + item.length_seconds;

    // Quick out: item doesn't overlap this block.
    if item_end <= block_start_seconds || item_start >= block_end_seconds {
        return false;
    }

    let Some(mut shape) = Shape::new(item) else {
        return false;
    };
    let mut c_pitch = item.take_pitch_env.as_ref().map(|p| EnvelopeCursor::new(p));

    let audio_rate = audio.sample_rate().max(1) as f64;
    let output_rate_f = output_rate as f64;

    // Pitch → rate multiplier. `powf` costs ~an entire frame's mixing
    // work, so fold the static case out of the loop; per-frame powf
    // only happens while a pitch envelope is actually present.
    let static_pitch_mult = if item.take_pitch_semitones == 0.0 {
        1.0
    } else {
        2f64.powf(item.take_pitch_semitones / 12.0)
    };
    let source_len = audio.frame_count() as f64;
    let last_frame = audio.frame_count().saturating_sub(1);

    let mut wrote = false;
    // A streamed source decodes where it is read: say so once a block.
    let mut told = !matches!(audio, AudioSource::Streamed(_));
    for frame in 0..bus.frames {
        let block_time = block_start_seconds + (frame as f64 * playrate / output_rate_f);
        if block_time < item_start || block_time >= item_end {
            continue;
        }
        let item_time = block_time - item_start;

        // Mute env first — early-out before paying for source lookup.
        if shape.muted(item_time) {
            continue;
        }

        // Pitch: static + envelope semitones → rate multiplier.
        let pitch_mult = match c_pitch.as_mut() {
            Some(c) => {
                let st = c.eval_at(item_time).unwrap_or(0.0);
                2f64.powf((item.take_pitch_semitones + st) / 12.0)
            }
            None => static_pitch_mult,
        };

        // r[impl drums.open.playback-warped]
        // Take playback time → source time through the take's stretch
        // markers (the same map the accessor and peaks use), falling
        // back to offset + rate when the take is unwarped. Pitch
        // scales the played position either way.
        let played = item_time * item.play_rate * pitch_mult;
        let source_time =
            match daw_proto::StretchMarker::source_position_at(&item.stretch_markers, played) {
                Some(s) => s,
                None => item.start_offset_seconds + played,
            };
        if source_time < 0.0 {
            continue;
        }
        let mut source_frame_f = source_time * audio_rate;
        if source_frame_f >= source_len {
            if item.loop_source && source_len > 0.0 {
                // `LOOP 1`: the source tiles across the item.
                source_frame_f %= source_len;
            } else {
                continue;
            }
        }

        // Linear interpolation between two source frames.
        // (`as usize` truncates toward zero == floor for the
        // non-negative values guaranteed above.)
        let i0 = source_frame_f as usize;
        if !told {
            audio.prefetch(i0, bus.frames);
            told = true;
        }
        let frac = (source_frame_f - i0 as f64) as f32;
        let i1 = (i0 + 1).min(last_frame);
        let (l, r) = channel_frame(audio, item.channel_mode, i0, i1, frac);

        let (gl, gr) = shape.gains(item_time, item_end - block_time);
        bus.samples[frame * 2] += l * gl;
        bus.samples[frame * 2 + 1] += r * gr;
        wrote = true;
    }
    wrote
}

/// [`mix_item_into_bus`] through a warp voice: the item at its speed —
/// its play rate, the stretch between its markers, the transport's
/// `playrate` — with its pitch kept, moved by the take's pitch (and
/// pitch envelope) alone. The voice keeps its place from block to block.
///
/// A varispeed voice ([`warp::Voice::is_varispeed`]) plays the same map with
/// the pitch in it, as [`mix_item_into_bus`] does — the pitch moving the
/// speed — through the sinc resampler instead of linear interpolation.
pub(crate) fn mix_item_warped(
    bus: &mut StereoBuffer,
    audio: &AudioSource,
    item: &ItemSnapshot,
    voice: &mut warp::Voice,
    block_start_seconds: f64,
    output_rate: u32,
    playrate: f64,
) -> bool {
    let item_start = item.position_seconds;
    let item_end = item_start + item.length_seconds;
    let Some(mut shape) = Shape::new(item) else {
        return false;
    };
    let audio_rate = audio.sample_rate().max(1) as f64;
    let output_rate_f = output_rate.max(1) as f64;
    // Timeline seconds per output frame.
    let step = playrate / output_rate_f;
    let frames = bus.frames;
    // The block's frames inside the item: [first, past).
    let frame_at = |t: f64| ((t - block_start_seconds) / step).ceil().max(0.0) as usize;
    let first = frame_at(item_start).min(frames);
    let past = frame_at(item_end).min(frames);
    if first >= past {
        return false;
    }
    let time_of = |frame: usize| block_start_seconds + frame as f64 * step;
    let varispeed = voice.is_varispeed();
    // The source frame the item plays at item time `t`, its pitch there
    // `semitones` (which moves the position only in varispeed).
    let source_at = |t: f64, semitones: f64| -> f64 {
        let pitch = if varispeed && semitones != 0.0 {
            2f64.powf(semitones / 12.0)
        } else {
            1.0
        };
        let played = t * item.play_rate * pitch;
        let s = daw_proto::StretchMarker::source_position_at(&item.stretch_markers, played)
            .unwrap_or(item.start_offset_seconds + played);
        s * audio_rate
    };
    let mut c_pitch = item.take_pitch_env.as_ref().map(|p| EnvelopeCursor::new(p));
    // Frequencies are kept in Hz across a source and an output of
    // different rates.
    let rate_fix = audio_rate / output_rate_f;
    let mut read = Read {
        audio,
        mode: item.channel_mode,
        looped: item.loop_source,
    };
    let far = warp::SEEK_AFTER * audio_rate;
    audio.prefetch(
        source_at(time_of(first) - item_start, item.take_pitch_semitones).max(0.0) as usize,
        frames,
    );
    let mut semitones_at = |t: f64| {
        item.take_pitch_semitones + c_pitch.as_mut().and_then(|c| c.eval_at(t)).unwrap_or(0.0)
    };

    let mut wrote = false;
    let mut at = first;
    while at < past {
        let n = (past - at).min(warp::CHUNK);
        let (t0, t1) = (time_of(at) - item_start, time_of(at + n) - item_start);
        let (s0, s1) = (semitones_at(t0), semitones_at(t1));
        let transpose = (2f64.powf(s0 / 12.0) * rate_fix) as f32;
        let (from, to) = (source_at(t0, s0), source_at(t1, s1));
        voice.play(n, from, to, transpose, far, &mut read);
        for k in 0..n {
            let frame = at + k;
            let block_time = time_of(frame);
            let item_time = block_time - item_start;
            if shape.muted(item_time) {
                continue;
            }
            let (gl, gr) = shape.gains(item_time, item_end - block_time);
            bus.samples[frame * 2] += voice.left[k] * gl;
            bus.samples[frame * 2 + 1] += voice.right[k] * gr;
            wrote = true;
        }
        at += n;
    }
    wrote
}

/// A source as a warp voice reads it: by frame, its channels as the
/// take's channel mode maps them, tiled when the item loops it, zeros
/// outside.
struct Read<'a> {
    audio: &'a AudioSource,
    mode: u32,
    looped: bool,
}

impl warp::Source for Read<'_> {
    fn read(&mut self, start: i64, left: &mut [f32], right: &mut [f32]) {
        let len = self.audio.frame_count();
        let len_i = i64::try_from(len).unwrap_or(i64::MAX);
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let at = start.saturating_add(i as i64);
            let frame = if at < 0 || len == 0 {
                None
            } else if at < len_i {
                Some(at as usize)
            } else if self.looped {
                Some((at % len_i) as usize)
            } else {
                None
            };
            (*l, *r) = match frame {
                Some(f) => channel_frame(self.audio, self.mode, f, f, 0.0),
                None => (0.0, 0.0),
            };
        }
    }
}

/// The stereo item signal at a source position: REAPER channel mode
/// `mode` mapping the source's channels onto it.
#[inline]
fn channel_frame(audio: &AudioSource, mode: u32, i0: usize, i1: usize, frac: f32) -> (f32, f32) {
    match mode {
        0 => audio.stereo_interp(i0, i1, frac),
        1 => {
            // Reverse stereo.
            let (l, r) = audio.stereo_interp(i0, i1, frac);
            (r, l)
        }
        2 => {
            // Mono downmix.
            let (l, r) = audio.stereo_interp(i0, i1, frac);
            let m = (l + r) * 0.5;
            (m, m)
        }
        m @ 3..=66 => {
            // Mono of source channel (3 = left/ch1, 4 = right/ch2,
            // 5+ = channel m−2, all 1-based).
            let v = audio.channel_interp(i0, i1, frac, (m - 3) as usize);
            (v, v)
        }
        m => {
            // Stereo pair starting at channel m−67 (0-based).
            let c = (m - 67) as usize;
            (
                audio.channel_interp(i0, i1, frac, c),
                audio.channel_interp(i0, i1, frac, c + 1),
            )
        }
    }
}

/// An item's gain frame by frame: its volumes, its take's volume, pan and
/// mute envelopes, its fades. Envelopes are read in item time, which only
/// moves forward.
struct Shape<'a> {
    item: &'a ItemSnapshot,
    base_gain: f32,
    vol: Option<EnvelopeCursor<'a>>,
    pan: Option<EnvelopeCursor<'a>>,
    mute: Option<EnvelopeCursor<'a>>,
    fade_in: f64,
    fade_out: f64,
}

impl<'a> Shape<'a> {
    /// `None` for an item at zero gain: nothing to mix.
    fn new(item: &'a ItemSnapshot) -> Option<Self> {
        let base_gain = (item.item_volume * item.take_volume) as f32;
        if base_gain == 0.0 {
            return None;
        }
        Some(Self {
            item,
            base_gain,
            vol: item
                .take_volume_env
                .as_ref()
                .map(|p| EnvelopeCursor::new(p)),
            pan: item.take_pan_env.as_ref().map(|p| EnvelopeCursor::new(p)),
            mute: item.take_mute_env.as_ref().map(|p| EnvelopeCursor::new(p)),
            fade_in: item.fade_in_seconds.max(0.0),
            fade_out: item.fade_out_seconds.max(0.0),
        })
    }

    /// Whether the take's mute envelope mutes item time `t`.
    fn muted(&mut self, t: f64) -> bool {
        self.mute
            .as_mut()
            .and_then(|c| c.eval_at(t))
            .is_some_and(|v| v > 0.5)
    }

    /// Left and right gain at item time `t`, `to_end` seconds before the
    /// item ends.
    fn gains(&mut self, t: f64, to_end: f64) -> (f32, f32) {
        let env_vol = self.vol.as_mut().and_then(|c| c.eval_at(t)).unwrap_or(1.0) as f32;
        let (pan_l, pan_r) = match self.pan.as_mut() {
            Some(c) => {
                let v = c.eval_at(t).unwrap_or(0.5);
                let (l, r) = super::balance((v - 0.5) * 2.0);
                (l as f32, r as f32)
            }
            None => (1.0, 1.0),
        };
        // Fade in / out, shaped per the item's REAPER curve type.
        let mut fade = 1.0f32;
        if self.fade_in > 0.0 && t < self.fade_in {
            fade *= fade_curve(self.item.fade_in_shape, t / self.fade_in) as f32;
        }
        if self.fade_out > 0.0 && to_end < self.fade_out {
            fade *= fade_curve(self.item.fade_out_shape, (to_end / self.fade_out).max(0.0)) as f32;
        }
        let g = self.base_gain * env_vol * fade;
        (g * pan_l, g * pan_r)
    }
}

/// Fade gain at normalized position `t` (0 = silent end, 1 = full)
/// for a REAPER fade curve type. Polynomial approximations of
/// REAPER's curve family: fast-* are quadratic/quartic, slow-*
/// are smoothstep/smootherstep S-curves.
fn fade_curve(shape: daw_proto::item::FadeShape, t: f64) -> f64 {
    use daw_proto::item::FadeShape as FS;
    let t = t.clamp(0.0, 1.0);
    match shape {
        FS::Linear => t,
        FS::FastStart => 1.0 - (1.0 - t) * (1.0 - t),
        FS::FastEnd => t * t,
        FS::FastStartSteep => {
            let u = 1.0 - t;
            1.0 - u * u * u * u
        }
        FS::FastEndSteep => t * t * t * t,
        FS::SlowStartEnd => t * t * (3.0 - 2.0 * t),
        FS::SlowStartEndSteep => t * t * t * (t * (t * 6.0 - 15.0) + 10.0),
    }
}
