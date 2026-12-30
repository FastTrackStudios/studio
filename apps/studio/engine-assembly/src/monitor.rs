//! Final stereo pair, after browser and album auditions. The control
//! thread publishes one coherent mode and gain. The callback interpolates
//! the entire matrix so a mode switch ramps just as a fader move does.
use audio::AudioBuffer;
use audio_device::{ListenMode, Monitor};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

#[derive(Clone)]
pub(crate) struct Control(Arc<AtomicU64>, Arc<AtomicBool>);
pub(crate) struct Pair {
    control: Control,
    current: [f32; 4],
    target: [f32; 4],
    left: usize,
    ramp: usize,
}
const UNITY: [f32; 4] = [1., 0., 0., 1.];
pub(crate) fn pair(rate: u32) -> (Control, Pair) {
    let control = Control(Arc::new(AtomicU64::new(0)), Arc::default());
    control.set(Monitor::default());
    (
        control.clone(),
        Pair {
            control,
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
impl Pair {
    pub fn process(&mut self, out: &mut AudioBuffer, frames: usize) {
        if out.channels() < 2 {
            return;
        }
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
    fn monitor_laws_dim_cut_and_reference_ramp_only_on_the_first_pair() {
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
