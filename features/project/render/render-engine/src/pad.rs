//! The pad under a set: one sound played round and round beside the graph,
//! so the song it rose in may go and the next come in with nothing of it
//! changed. Read and joined into a round on the control side; the callback
//! only adds it in, and gives back what it's done with.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicU32, Ordering},
};

/// A pad's frames, ready to go round ([`round`]).
pub type Frames = Arc<Vec<[f32; 2]>>;

/// How long its end runs into its beginning, seconds, at most.
const SEAM: f64 = 2.0;
/// How long a new level takes, seconds.
const RAMP: f64 = 0.02;

enum Order {
    Play { frames: Frames, at: u64, fade: u64 },
    Stop { at: u64, fade: u64 },
}

impl Order {
    fn at(&self) -> u64 {
        match self {
            Order::Play { at, .. } | Order::Stop { at, .. } => *at,
        }
    }
}

/// The control side.
pub struct Pad {
    level: Arc<AtomicU32>,
    queue: Mutex<(rtrb::Producer<Order>, rtrb::Consumer<Frames>)>,
}

/// One pad sounding: `gain` on its way to `to`, `step` a frame.
struct Voice {
    frames: Frames,
    next: usize,
    gain: f32,
    to: f32,
    step: f32,
}

/// The callback's side.
pub struct Deck {
    level: Arc<AtomicU32>,
    heard: f32,
    ramp: f32,
    orders: rtrb::Consumer<Order>,
    done: rtrb::Producer<Frames>,
    /// The one sounding, and the one it took over from.
    voices: [Option<Voice>; 2],
}

/// A pad deck at `rate`.
#[must_use]
pub fn pad(rate: u32) -> (Pad, Deck) {
    let (send, orders) = rtrb::RingBuffer::new(16);
    // As many as are ever about: those in the queue and those sounding.
    let (done, back) = rtrb::RingBuffer::new(32);
    let level = Arc::new(AtomicU32::new(1.0_f32.to_bits()));
    (
        Pad {
            level: level.clone(),
            queue: Mutex::new((send, back)),
        },
        Deck {
            level,
            heard: 1.0,
            ramp: (1.0 / (RAMP * f64::from(rate))) as f32,
            orders,
            done,
            voices: [None, None],
        },
    )
}

/// A sound's `sides`, recorded at `from`, as a round at `rate`.
#[must_use]
pub fn round_of(sides: [Vec<f32>; 2], from: u32, rate: u32) -> Frames {
    let [left, right] = sides.map(|side| dsp_core::resample::resample(side, f64::from(from), f64::from(rate)));
    round(left.into_iter().zip(right).map(|(left, right)| [left, right]).collect(), rate)
}

/// `frames` as a round with no seam: its end faded into its beginning at
/// equal power, and as much shorter.
fn round(mut frames: Vec<[f32; 2]>, rate: u32) -> Frames {
    let seam = ((SEAM * f64::from(rate)) as usize).min(frames.len() / 4);
    let length = frames.len() - seam;
    for n in 0..seam {
        let way = (n as f32 + 0.5) / seam as f32 * std::f32::consts::FRAC_PI_2;
        let (rises, falls) = way.sin_cos();
        let end = frames[length + n];
        for side in 0..2 {
            frames[n][side] = frames[n][side] * rises + end[side] * falls;
        }
    }
    frames.truncate(length);
    Arc::new(frames)
}

impl Pad {
    /// Play `frames` from frame `at` of the engine's clock (or now), risen
    /// over `fade` frames, in place of the one sounding.
    ///
    /// # Errors
    ///
    /// Nothing in it, or the engine's callback isn't running.
    pub fn play(&self, frames: Frames, at: u64, fade: u64) -> Result<(), String> {
        if frames.is_empty() {
            return Err("the pad has no sound in it".into());
        }
        self.send(Order::Play { frames, at, fade })
    }

    /// Fade out over `fade` frames from frame `at` (or now).
    ///
    /// # Errors
    ///
    /// The engine's callback isn't running.
    pub fn stop(&self, at: u64, fade: u64) -> Result<(), String> {
        self.send(Order::Stop { at, fade })
    }

    pub fn set_level(&self, db: f64) {
        self.level.store((10f64.powf(db / 20.0) as f32).to_bits(), Ordering::Relaxed);
    }

    fn send(&self, order: Order) -> Result<(), String> {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        while queue.1.pop().is_ok() {}
        queue.0.push(order).map_err(|_| "the engine takes no more pads just now".into())
    }
}

impl Deck {
    /// Add the pad to the first pair of `out`, whose first frame is `start`
    /// of the engine's clock. Real-time safe.
    pub fn process(&mut self, out: &mut audio::AudioBuffer, start: u64, frames: usize) {
        let frames = frames.min(out.frames());
        let mut from = 0;
        while from < frames {
            // Room to give back all an order may let go.
            while self.done.slots() >= 2 && self.orders.peek().is_ok_and(|order| order.at() <= start + from as u64) {
                let Ok(order) = self.orders.pop() else { break };
                self.take(order);
            }
            let next = self.orders.peek().map_or(u64::MAX, Order::at);
            let until = next
                .checked_sub(start)
                .and_then(|at| usize::try_from(at).ok())
                .map_or(frames, |at| if at <= from { frames } else { at.min(frames) });
            self.add(out, from, until);
            from = until;
        }
    }

    fn take(&mut self, order: Order) {
        let step = |fade: u64| 1.0 / fade.max(1) as f32;
        let (frames, fade) = match order {
            Order::Play { frames, fade, .. } => (Some(frames), fade),
            Order::Stop { fade, .. } => (None, fade),
        };
        if let Some(sounding) = &mut self.voices[0] {
            sounding.to = 0.0;
            // From where it is, in as long.
            sounding.step = sounding.gain * step(fade);
        }
        let Some(frames) = frames else { return };
        let sounding = self.voices[0].take();
        if let Some(left) = std::mem::replace(&mut self.voices[1], sounding) {
            let _ = self.done.push(left.frames);
        }
        self.voices[0] = Some(Voice {
            frames,
            next: 0,
            gain: 0.0,
            to: 1.0,
            step: step(fade),
        });
    }

    fn add(&mut self, out: &mut audio::AudioBuffer, from: usize, until: usize) {
        let level = f32::from_bits(self.level.load(Ordering::Relaxed));
        if self.voices.iter().all(Option::is_none) {
            self.heard = level;
            return;
        }
        let mut channels = out.channels_mut();
        let Some(left) = channels.next() else { return };
        let mut right = channels.next();
        for frame in from..until {
            self.heard += (level - self.heard).clamp(-self.ramp, self.ramp);
            for voice in self.voices.iter_mut().flatten() {
                voice.gain += (voice.to - voice.gain).clamp(-voice.step, voice.step);
                let [l, r] = voice.frames[voice.next];
                let gain = voice.gain * self.heard;
                left[frame] += l * gain;
                if let Some(right) = &mut right {
                    right[frame] += r * gain;
                }
                voice.next = (voice.next + 1) % voice.frames.len();
            }
        }
        for voice in &mut self.voices {
            if voice.as_ref().is_some_and(|voice| voice.to == 0.0 && voice.gain <= 0.0)
                && !self.done.is_full()
                && let Some(gone) = voice.take()
            {
                let _ = self.done.push(gone.frames);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: usize = 64;

    fn heard(deck: &mut Deck, clock: &mut u64, blocks: usize) -> Vec<f32> {
        let mut all = Vec::new();
        for _ in 0..blocks {
            let mut out = audio::AudioBuffer::new(2, BLOCK as u32);
            architect::rt::assert_no_alloc(|| deck.process(&mut out, *clock, BLOCK));
            assert_eq!(out.channel(0), out.channel(1));
            all.extend_from_slice(out.channel(0));
            *clock += BLOCK as u64;
        }
        all
    }

    #[test]
    fn a_pad_rises_on_its_frame_goes_round_and_falls_on_its_frame_and_allocates_nothing() {
        let (pad, mut deck) = pad(48_000);
        let mut clock = 0;
        pad.play(Arc::new(vec![[0.5; 2]; 50]), 100, 100).unwrap();
        let rose = heard(&mut deck, &mut clock, 5);
        assert!(rose[..100].iter().all(|at| *at == 0.0) && rose[100] > 0.0);
        assert!((rose[149] - 0.25).abs() < 1e-4 && (rose[250] - 0.5).abs() < 1e-6, "round and round");
        pad.stop(400, 100).unwrap();
        let fell = heard(&mut deck, &mut clock, 4);
        assert!((fell[400 - 320 - 1] - 0.5).abs() < 1e-6);
        assert!((fell[449 - 320] - 0.25).abs() < 1e-4 && fell[500 - 320..].iter().all(|at| at.abs() < 1e-6));
        assert!(deck.voices.iter().all(Option::is_none), "given back");
    }

    #[test]
    fn another_pad_takes_over_as_the_first_falls_and_a_level_is_ramped() {
        let (pad, mut deck) = pad(48_000);
        let mut clock = 0;
        pad.play(Arc::new(vec![[0.5; 2]; 50]), 0, 1).unwrap();
        heard(&mut deck, &mut clock, 1);
        pad.play(Arc::new(vec![[0.5; 2]; 70]), 64, 128).unwrap();
        let both = heard(&mut deck, &mut clock, 3);
        assert!(both.iter().all(|at| (at - 0.5).abs() < 1e-3), "as much of one as the other lets go");
        pad.set_level(-20.0);
        let quieter = heard(&mut deck, &mut clock, 16);
        assert!(quieter.windows(2).all(|at| (at[1] - at[0]).abs() < 0.001), "no step");
        assert!((quieter.last().unwrap() - 0.05).abs() < 1e-4);
        assert!(pad.play(Arc::new(vec![]), 0, 0).is_err());
    }

    #[test]
    fn a_round_has_no_seam() {
        // Noise-free: a tone whose period doesn't fit.
        let tone: Vec<[f32; 2]> = (0..48_000).map(|n| [(n as f32 * 0.031).sin() * 0.5; 2]).collect();
        let round = round(tone, 48_000);
        assert_eq!(round.len(), 36_000);
        let steps = |n: usize| (round[(n + 1) % round.len()][0] - round[n][0]).abs();
        let most = (0..round.len()).map(steps).fold(0.0, f32::max);
        assert!(most < 0.03, "{most}");
    }
}
