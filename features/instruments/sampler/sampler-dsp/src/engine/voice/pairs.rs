// Two stereo voices share one vector, [aL, aR, bL, bR]. Keep the two
// additions to the destination in voice order even when both go to one mic.

use super::{FAST_PATH, FAST_STATS, Voice, VoiceFilter, VoiceState};
use sample_stream::cache::Span;
use wide::{CmpLt, f32x4};

fn stereo(a: f32, b: f32) -> f32x4 {
    f32x4::from([a, a, b, b])
}

struct Run<'a> {
    samples: &'a [f32],
    channels: usize,
    filter: Option<&'a mut VoiceFilter>,
}

impl<'a> Run<'a> {
    fn from_voice(v: &'a mut Voice, frames: usize) -> Option<Self> {
        let first = v.position as usize;
        let channels = v.data.channels as usize;
        let step = v.rate * v.bend;
        // Keep an extra neighbour for linear interpolation. The estimate
        // only bounds the slice. Playback advances by repeated f64 adds,
        // just like the single voice, even for a fractional start.
        let required = if step == 1.0 && v.position == first as f64 {
            frames
        } else {
            ((step * frames as f64).ceil() as usize).saturating_add(2)
        };
        if !v.steady()
            || v.state != VoiceState::Playing
            || v.gain_ramp_frames != 0
            || v.flex.is_some()
            || v.flex2.is_some()
            || v.amp_bp.is_some()
            || v.loop_range.is_some()
            || v.bloom_total != 0
            || !(0.0..=32.0).contains(&step)
            || first < v.start_frame
            || first.saturating_add(required) >= v.end_frame
            || !(1..=2).contains(&channels)
            || !matches!(v.interp, None | Some(super::super::resample::Interp::Linear))
        {
            return None;
        }
        v.stream_cursor.extend_attack((first + required) * channels);
        let (Span::F32(data), base) = v.data.span_cursored(first, &mut v.stream_cursor)? else {
            return None;
        };
        let start = (first - base) * channels;
        let end = start + required * channels;
        if end >= data.len() {
            return None;
        }
        Some(Self {
            samples: &data[start..],
            channels,
            filter: v.filter.as_mut(),
        })
    }

    #[inline]
    fn frame(&self, i: usize) -> [f32; 2] {
        let first = i * self.channels;
        [self.samples[first], self.samples[first + self.channels - 1]]
    }
}

fn finish(v: &mut Voice, frames: usize, position: f64, peak: f32) {
    v.position = position;
    v.stream_cursor.touch(v.position as usize * v.data.channels as usize);
    v.frames_out += frames as u64;
    v.gain = v.target_gain;
    v.update_decay_retire(peak, frames);
}

fn render(a: &mut Voice, b: &mut Voice, out: &mut [f32]) -> Option<()> {
    let frames = out.len() / 2;
    if frames == 0 || a.filter.is_some() != b.filter.is_some() {
        return None;
    }
    let amp = stereo(a.target_gain * a.ds_level, b.target_gain * b.ds_level);
    let pan = f32x4::from([a.pan_l, a.pan_r, b.pan_l, b.pan_r]);
    let (mut x, mut y) = (a.position, b.position);
    let (first, second) = (x as usize, y as usize);
    let (dx, dy) = (a.rate * a.bend, b.rate * b.bend);
    let tuned = dx != 1.0 || dy != 1.0 || x != first as f64 || y != second as f64;
    let mut left = Run::from_voice(a, frames)?;
    let mut right = Run::from_voice(b, frames)?;
    let mut peak = f32x4::ZERO;
    let filters = (left.filter.take(), right.filter.take());
    let input = |i: usize, j: usize| {
        let [al, ar] = left.frame(i);
        let [bl, br] = right.frame(j);
        f32x4::from([al, ar, bl, br])
    };
    let mut interpolate = || {
        let (i, j) = (x as usize, y as usize);
        let frac = stereo((x - i as f64) as f32, (y - j as f64) as f32);
        x += dx;
        y += dy;
        let here = input(i - first, j - second);
        let next = input(i - first + 1, j - second + 1);
        here + (next - here) * frac
    };
    let mut add = |frame: &mut [f32], samples: f32x4| {
        let x = samples * amp * pan;
        let y = x.abs().cmp_lt(f32x4::splat(1e-30)).blend(f32x4::ZERO, x);
        peak = peak.max(y.abs());
        let [al, ar, bl, br] = y.to_array();
        frame[0] += al;
        frame[1] += ar;
        frame[0] += bl;
        frame[1] += br;
    };
    if let (Some(l), Some(r)) = filters {
        let [(la, lb), (lc, ld)] = l.state;
        let [(ra, rb), (rc, rd)] = r.state;
        let mut ic1 = f32x4::from([la, lc, ra, rc]);
        let mut ic2 = f32x4::from([lb, ld, rb, rd]);
        for (i, frame) in out.chunks_exact_mut(2).enumerate() {
            let x = if tuned { interpolate() } else { input(i, i) };
            let (a, b, c) = l.coefficients();
            let (d, e, f) = r.coefficients();
            let v3 = x - ic2;
            let v1 = stereo(a, d) * ic1 + stereo(b, e) * v3;
            let v2 = ic2 + stereo(b, e) * ic1 + stereo(c, f) * v3;
            ic1 = v1 + v1 - ic1;
            ic2 = v2 + v2 - ic2;
            add(frame, v2);
        }
        let [la, lc, ra, rc] = ic1.to_array();
        let [lb, ld, rb, rd] = ic2.to_array();
        l.state = [(la, lb), (lc, ld)];
        r.state = [(ra, rb), (rc, rd)];
    } else if tuned {
        for frame in out.chunks_exact_mut(2) {
            add(frame, interpolate());
        }
    } else {
        for (i, frame) in out.chunks_exact_mut(2).enumerate() {
            add(frame, input(i, i));
        }
    }
    let [al, ar, bl, br] = peak.to_array();
    if !tuned {
        x += frames as f64;
        y += frames as f64;
    }
    finish(a, frames, x, al.max(ar));
    finish(b, frames, y, bl.max(br));
    Some(())
}

pub(super) fn mix(mut voices: &mut [Voice], out: &mut [f32]) {
    use std::sync::atomic::Ordering::Relaxed;
    let enabled = FAST_PATH.load(Relaxed) && !FAST_STATS.load(Relaxed);
    while let [first, rest @ ..] = voices {
        if enabled
            && let Some(second) = rest.first_mut()
            && render(first, second, out).is_some()
        {
            voices = &mut rest[1..];
        } else {
            first.render_block(out);
            voices = rest;
        }
    }
}

#[test]
fn pairs_match_individual_voices_through_filter_and_take_boundaries() {
    use super::{AdsrParams, SampleData, VoiceKind};
    use std::sync::Arc;
    for (filtered, tuned) in [(false, false), (true, false), (false, true), (true, true)] {
        let make = |channels: u16, gain: f32| {
            let pcm = (0..800 * channels as usize).map(|i| (i as f32 * 0.071).sin()).collect();
            let data = Arc::new(SampleData::from_f32(pcm, channels, 48000, 800));
            let mut v = Voice::new(data, 60, VoiceKind::SustainLo, 0, gain, 128).with_pan(gain - 0.5);
            if tuned {
                v.rate = if channels == 1 { 1.01 } else { 1.02 };
                v.position = 0.25;
            }
            if filtered {
                v.filter = Some(VoiceFilter::new(
                    48000.,
                    AdsrParams {
                        attack_s: 0.1,
                        decay_s: 0.1,
                        sustain: 0.5,
                        release_s: 0.2,
                    },
                    gain,
                    8000.,
                ));
            }
            v
        };
        let [mut a, mut b] = [make(1, 0.3), make(2, 0.9)];
        let [mut x, mut y] = [make(1, 0.3), make(2, 0.9)];
        for n in [255, 256, 257, 70] {
            let mut expected = vec![0.017; n * 2];
            let mut got = expected.clone();
            x.render_block(&mut expected);
            y.render_block(&mut expected);
            if n == 70 {
                assert!(render(&mut a, &mut b, &mut got).is_none());
                a.render_block(&mut got);
                b.render_block(&mut got);
            } else {
                render(&mut a, &mut b, &mut got).unwrap();
            }
            assert_eq!(got, expected);
            assert_eq!((a.position, b.frames_out), (x.position, y.frames_out));
        }
    }
}
