//! Final stereo pair, after browser and album auditions. The control
//! thread publishes one coherent mode and gain. The callback interpolates
//! the entire matrix so a mode switch ramps just as a fader move does.
use audio::AudioBuffer;
use audio_device::{ListenMode, Monitor};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
};

/// Its test sound: a tone on the left, a rest, then on the right.
const TEST_HZ: f32 = 440.;
const TEST_LEVEL: f32 = 0.1;
const TEST_SECONDS: f32 = 0.6;
const TEST_REST: f32 = 0.2;
const TEST_FADE: f32 = 0.02;

/// The gains, whether this room is quiet, and how many test sounds were
/// asked for.
#[derive(Clone)]
pub(crate) struct Control(Arc<AtomicU64>, Arc<AtomicBool>, Arc<AtomicU32>);
pub(crate) struct Pair {
    control: Control,
    rate: f32,
    /// The test sounds started, and how far the last one is, frames; none
    /// playing.
    tested: u32,
    testing: Option<u32>,
    current: [f32; 4],
    target: [f32; 4],
    left: usize,
    ramp: usize,
}
const UNITY: [f32; 4] = [1., 0., 0., 1.];
pub(crate) fn pair(rate: u32) -> (Control, Pair) {
    let control = Control(Arc::new(AtomicU64::new(0)), Arc::default(), Arc::default());
    control.set(Monitor::default());
    (
        control.clone(),
        Pair {
            control,
            rate: rate as f32,
            tested: 0,
            testing: None,
            current: UNITY,
            target: UNITY,
            left: 0,
            ramp: (rate as usize / 200).max(1),
        },
    )
}
impl Control {
    pub(crate) fn listening(&self, rate: u32) -> Pair {
        Pair {
            control: self.clone(),
            rate: rate as f32,
            tested: self.2.load(Ordering::Relaxed),
            testing: None,
            current: [0.; 4],
            target: [0.; 4],
            left: 0,
            ramp: (rate as usize / 200).max(1),
        }
    }

    pub fn set(&self, m: Monitor) {
        let db = i32::from(m.level_db.clamp(-90, 0)) + if m.dim { i32::from(m.dim_db.clamp(-60, -1)) } else { 0 };
        let gain = if m.cut { 0. } else { 10f32.powf(db as f32 / 20.) };
        self.0.store((u64::from(gain.to_bits()) << 8) | m.mode as u64, Ordering::Relaxed);
    }
    /// Play the test sound, from its start if it's playing.
    pub fn test(&self) {
        self.2.fetch_add(1, Ordering::Relaxed);
    }
    /// Nothing is heard in this room, whatever its level, until it is again.
    pub fn quiet(&self, quiet: bool) {
        self.1.store(quiet, Ordering::Relaxed);
    }
    fn matrix(&self) -> [f32; 4] {
        use ListenMode as M;
        if self.1.load(Ordering::Relaxed) {
            return [0.; 4];
        }
        let word = self.0.load(Ordering::Relaxed);
        let gain = f32::from_bits((word >> 8) as u32);
        let mono = gain * std::f32::consts::FRAC_1_SQRT_2;
        match word & 255 {
            n if n == M::Mono as u64 => [mono, mono, mono, mono],
            n if n == M::Difference as u64 => [mono, -mono, mono, -mono],
            n if n == M::Left as u64 => [gain, 0., gain, 0.],
            n if n == M::Right as u64 => [0., gain, 0., gain],
            _ => [gain, 0., 0., gain],
        }
    }
}
/// The test sound `frame` frames in: left, right; none past its end.
fn test_sound(frame: u32, rate: f32) -> Option<(f32, f32)> {
    let at = frame as f32 / rate;
    let step = TEST_SECONDS + TEST_REST;
    let (left, into) = if at < step { (true, at) } else { (false, at - step) };
    if into >= TEST_SECONDS {
        return left.then_some((0., 0.));
    }
    let shape = (into / TEST_FADE).min((TEST_SECONDS - into) / TEST_FADE).min(1.);
    let tone = TEST_LEVEL * shape * (std::f32::consts::TAU * TEST_HZ * into).sin();
    Some(if left { (tone, 0.) } else { (0., tone) })
}

impl Pair {
    /// The song's gains, then the test sound over them: heard as loud
    /// whatever the monitor's level and mode are, silent in a quiet room.
    pub fn process(&mut self, out: &mut AudioBuffer, frames: usize) {
        if out.channels() < 2 {
            return;
        }
        self.level(out, frames);
        let asked = self.control.2.load(Ordering::Relaxed);
        if asked != self.tested {
            self.tested = asked;
            self.testing = Some(0);
        }
        let Some(from) = self.testing else { return };
        let quiet = self.control.1.load(Ordering::Relaxed);
        let mut channels = out.channels_mut();
        let (Some(left), Some(right)) = (channels.next(), channels.next()) else {
            return;
        };
        let mut at = from;
        for (l, r) in left.iter_mut().zip(right).take(frames) {
            let Some((to_left, to_right)) = test_sound(at, self.rate) else {
                self.testing = None;
                return;
            };
            if !quiet {
                *l += to_left;
                *r += to_right;
            }
            at += 1;
        }
        self.testing = Some(at);
    }

    fn level(&mut self, out: &mut AudioBuffer, frames: usize) {
        let target = self.control.matrix();
        if self.target != target {
            self.target = target;
            self.left = self.ramp
        }
        if self.left == 0 && target == UNITY {
            return;
        }
        let mut channels = out.channels_mut();
        let (Some(left), Some(right)) = (channels.next(), channels.next()) else {
            return;
        };
        for (l, r) in left.iter_mut().zip(right).take(frames) {
            if self.left > 0 {
                for (x, to) in self.current.iter_mut().zip(target) {
                    *x += (to - *x) / self.left as f32
                }
                self.left -= 1;
            }
            let [a, b, c, d] = self.current;
            (*l, *r) = (*l * a + *r * b, *l * c + *r * d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_test_sound_is_heard_left_then_right_then_ends_and_allocates_nothing() {
        let (control, mut pair) = pair(48_000);
        let mut audio = AudioBuffer::new(2, 480);
        let mut heard = |pair: &mut Pair| {
            audio.channels_mut().for_each(|channel| channel.fill(0.));
            architect::rt::assert_no_alloc(|| pair.process(&mut audio, 480));
            [0, 1].map(|n| audio.channel(n).iter().fold(0_f32, |peak, s| peak.max(s.abs())))
        };
        assert_eq!(heard(&mut pair), [0., 0.], "none asked for");
        control.set(Monitor {
            cut: true,
            ..Monitor::default()
        });
        control.test();
        // Blocks of 10 ms: 0.6 s, 0.2 s of rest, 0.6 s.
        let blocks: Vec<[f32; 2]> = (0..145).map(|_| heard(&mut pair)).collect();
        let near = |level: f32| (level - TEST_LEVEL).abs() < 0.005;
        assert!(near(blocks[30][0]) && blocks[30][1] == 0., "{:?}", blocks[30]);
        assert_eq!(blocks[70], [0., 0.], "the rest between them");
        assert!(near(blocks[110][1]) && blocks[110][0] == 0., "{:?}", blocks[110]);
        assert_eq!(blocks[144], [0., 0.], "over");
        // A quiet room keeps quiet.
        control.quiet(true);
        control.test();
        assert_eq!(
            (0..40)
                .map(|_| heard(&mut pair))
                .fold([0., 0.], |a: [f32; 2], b| [a[0].max(b[0]), a[1].max(b[1])]),
            [0., 0.]
        );
    }

    #[test]
    fn monitor_laws_dim_cut_and_reference_ramp_only_on_the_first_pair_and_allocates_nothing() {
        let (control, mut pair) = pair(48000);
        let mut audio = AudioBuffer::new(4, 256);
        let mut hear = |m| {
            control.set(m);
            for (i, ch) in audio.channels_mut().enumerate() {
                ch.fill([0.5, 0.25, 0.1, 0.2][i])
            }
            architect::rt::assert_no_alloc(|| pair.process(&mut audio, 256));
            assert_eq!(audio.channel(2)[255], 0.1);
            assert_eq!(audio.channel(3)[255], 0.2);
            (audio.channel(0)[255], audio.channel(1)[255], audio.channel(0)[0])
        };
        let base = Monitor::default();
        let dim = hear(Monitor { dim: true, ..base });
        assert!((dim.0 - 0.05).abs() < 1e-6 && dim.2 > 0.49);
        assert_eq!(hear(Monitor { cut: true, ..base }).0, 0.);
        control.quiet(true);
        assert_eq!(hear(base).0, 0.);
        control.quiet(false);
        assert_eq!(hear(base).0, 0.5);
        for (mode, expected) in [
            (ListenMode::Mono, 0.75 / std::f32::consts::SQRT_2),
            (ListenMode::Difference, 0.25 / std::f32::consts::SQRT_2),
            (ListenMode::Left, 0.5),
            (ListenMode::Right, 0.25),
        ] {
            let (l, r, _) = hear(Monitor { mode, ..base });
            assert!((l - expected).abs() < 1e-6 && l == r)
        }
        let (l, r, _) = hear(base.toggled(audio_device::MonitorSwitch::Reference));
        assert!((20. * (l / 0.5).log10() + 18.).abs() < 1e-5 && l == 2. * r);
    }
}
