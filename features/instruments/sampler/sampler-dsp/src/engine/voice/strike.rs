//! What a caller asks of the voices one strike starts, on top of what the
//! library says: how a layer of a kit is trimmed, shortened and faded
//! against the others without a second copy of its samples.

use super::{Voice, VoicePool};

/// How every voice started from now on differs from what the library starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrikeShape {
    /// Times the voice's level.
    pub gain: f32,
    /// How much of the sample's beginning is left out, in seconds of the
    /// recording.
    pub skip_seconds: f64,
    /// In full for this many output frames, then to silence over this many.
    /// A voice that ends sooner by itself does.
    pub end: Option<(usize, usize)>,
}

/// The ramp in that keeps a sample begun in its middle from clicking,
/// in output frames.
const SKIP_RAMP: usize = 24;

impl StrikeShape {
    /// `voice`, before its first frame, made to this shape.
    fn give(self, voice: &mut Voice) {
        voice.gain *= self.gain;
        voice.target_gain *= self.gain;
        voice.level *= self.gain;
        let skip = (self.skip_seconds * f64::from(voice.data.sample_rate)).round().max(0.0);
        if skip >= 1.0 {
            voice.position = if voice.reverse {
                (voice.position - skip).max(voice.start_frame as f64)
            } else {
                (voice.position + skip).min(voice.end_frame as f64)
            };
            // Past a streamed sample's head: fetched before the voice gets there.
            voice.data.prefetch_at(voice.position as usize);
            if voice.gain_ramp_frames == 0 {
                voice.gain = 0.0;
                voice.gain_ramp_frames = SKIP_RAMP;
            }
        }
        if let Some((full, fade)) = self.end
            && (voice.release_hold == 0 || voice.release_hold > full)
        {
            voice.release_hold = full.max(1);
            voice.pending_fade = fade.max(1);
            voice.release_k_active = 0.0;
            voice.script_faded = true;
        }
    }
}

impl VoicePool {
    /// Give every voice started from now on `shape`; `None`, as it is until
    /// this is called: exactly what the library says.
    pub fn shape_strikes(&mut self, shape: Option<StrikeShape>) {
        self.shape = shape;
    }

    /// `voice` as the strike it belongs to shapes it.
    pub(super) fn shaped(&self, voice: &mut Voice) {
        if let Some(shape) = self.shape {
            shape.give(voice);
        }
    }

    /// Everything still sounding goes to silence over `frames`.
    pub fn fade_sounding(&mut self, frames: usize) {
        for voice in &mut self.voices {
            voice.leave(frames);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::{SampleData, VoiceKind};
    use super::*;

    const LENGTH: usize = 400;

    /// A sample whose every frame says where it is: frame n is n + 1.
    fn counting() -> Arc<SampleData> {
        let frames = (0..LENGTH).map(|n| (n + 1) as f32).collect();
        Arc::new(SampleData::from_f32(frames, 1, 48_000, LENGTH))
    }

    fn voice(gain: f32) -> Voice {
        Voice::new(counting(), 38, VoiceKind::Short, 0, gain, 10)
    }

    /// The left side of `frames` frames of a pool playing `voice`.
    fn played(shape: Option<StrikeShape>, voice: Voice, frames: usize) -> Vec<f32> {
        let mut pool = VoicePool::new();
        pool.shape_strikes(shape);
        pool.spawn(voice);
        let mut out = vec![vec![0.0; frames * 2]];
        pool.render_multi(&mut out);
        out[0].iter().step_by(2).copied().collect()
    }

    const PLAIN: StrikeShape = StrikeShape {
        gain: 1.0,
        skip_seconds: 0.0,
        end: None,
    };

    #[test]
    fn a_shape_that_asks_for_nothing_changes_no_bit() {
        let bits = |shape| {
            played(shape, voice(0.7), LENGTH + 8)
                .iter()
                .map(|s| s.to_bits())
                .collect::<Vec<_>>()
        };
        assert!(bits(None).iter().any(|&bits| bits != 0));
        assert_eq!(bits(Some(PLAIN)), bits(None));
    }

    #[test]
    fn a_gain_is_the_voices_and_stays_when_its_level_is_set_again() {
        let half = StrikeShape { gain: 0.5, ..PLAIN };
        let (whole, halved) = (played(None, voice(0.8), 100), played(Some(half), voice(0.8), 100));
        assert!(whole.iter().zip(&halved).all(|(a, b)| (a * 0.5 - b).abs() < 1e-4));
        let mut voice = voice(0.8);
        let level = voice.level;
        half.give(&mut voice);
        assert_eq!(voice.level, level * 0.5);
    }

    #[test]
    fn a_skip_starts_so_far_into_the_recording_and_ramps_in() {
        let skip = Some(StrikeShape {
            skip_seconds: 100.0 / 48_000.0,
            ..PLAIN
        });
        let (whole, skipped) = (played(None, voice(1.0), LENGTH), played(skip, voice(1.0), LENGTH));
        assert!(skipped[0].abs() < whole[100].abs() / 10.0);
        assert_eq!(skipped[SKIP_RAMP..300], whole[100 + SKIP_RAMP..]);
        assert!(skipped[300..].iter().all(|s| *s == 0.0));
        let past = Some(StrikeShape {
            skip_seconds: 1.0,
            ..PLAIN
        });
        assert!(played(past, voice(1.0), 50).iter().all(|s| *s == 0.0));
    }

    #[test]
    fn a_reversed_sample_skips_its_end() {
        let skip = Some(StrikeShape {
            skip_seconds: 100.0 / 48_000.0,
            ..PLAIN
        });
        let whole = played(None, voice(1.0).reversed(), LENGTH);
        let skipped = played(skip, voice(1.0).reversed(), LENGTH);
        assert_eq!(skipped[SKIP_RAMP..250], whole[100 + SKIP_RAMP..350]);
    }

    #[test]
    fn an_end_holds_it_in_full_and_then_fades_it_to_silence() {
        let end = Some(StrikeShape {
            end: Some((100, 50)),
            ..PLAIN
        });
        let (whole, ended) = (played(None, voice(1.0), 300), played(end, voice(1.0), 300));
        assert_eq!(ended[..99], whole[..99]);
        let middle = ended[125] / whole[125];
        assert!((middle - 0.5).abs() < 0.05, "half gone in the middle of the fade, {middle}");
        assert!(ended[151..].iter().all(|s| *s == 0.0));
    }

    #[test]
    fn a_voice_that_ends_sooner_by_itself_still_does() {
        let short = || {
            let mut voice = voice(1.0);
            voice.release_hold = 60;
            voice.pending_fade = 10;
            voice
        };
        let end = Some(StrikeShape {
            end: Some((200, 50)),
            ..PLAIN
        });
        let alone = played(None, short(), 300);
        assert!(alone[50] != 0.0 && alone[80..].iter().all(|s| *s == 0.0));
        assert_eq!(played(end, short(), 300), alone);
    }

    #[test]
    fn a_strike_is_shaped_as_it_starts_and_the_ones_before_are_left_alone() {
        let mut pool = VoicePool::new();
        pool.spawn(voice(1.0));
        pool.shape_strikes(Some(StrikeShape { gain: 0.0, ..PLAIN }));
        pool.spawn(voice(1.0));
        let mut out = vec![vec![0.0; 200]];
        pool.render_multi(&mut out);
        let alone = played(None, voice(1.0), 100);
        assert!(out[0].iter().step_by(2).zip(&alone).all(|(a, b)| a == b));
    }

    #[test]
    fn what_sounds_fades_and_what_starts_after_does_not() {
        let mut pool = VoicePool::new();
        pool.spawn(voice(1.0));
        pool.fade_sounding(20);
        let mut out = vec![vec![0.0; 200]];
        pool.render_multi(&mut out);
        assert!(out[0][0] != 0.0 && out[0][42..].iter().all(|s| *s == 0.0));
        pool.spawn(voice(1.0));
        out[0].fill(0.0);
        pool.render_multi(&mut out);
        assert!(out[0][150] != 0.0);
    }
}
