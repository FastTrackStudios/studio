//! A browser preview belongs only to the local monitor. Retire sample
//! buffers on the control side, including when Escape cancels a pending read.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

struct Clip {
    generation: u64,
    samples: Vec<[f32; 2]>,
}
pub struct Audition {
    pub rate: u32,
    generation: Arc<AtomicU64>,
    queue: Mutex<(rtrb::Producer<Clip>, rtrb::Consumer<Clip>)>,
}
pub struct Monitor {
    generation: Arc<AtomicU64>,
    queue: rtrb::Consumer<Clip>,
    retired: rtrb::Producer<Clip>,
    current: Option<Clip>,
    at: usize,
}
pub fn pair(rate: u32) -> (Audition, Monitor) {
    let generation = Arc::new(AtomicU64::new(0));
    let (send, queue) = rtrb::RingBuffer::new(8);
    let (retired, recv) = rtrb::RingBuffer::new(8);
    (
        Audition {
            rate,
            generation: generation.clone(),
            queue: Mutex::new((send, recv)),
        },
        Monitor {
            generation,
            queue,
            retired,
            current: None,
            at: 0,
        },
    )
}
impl Audition {
    pub fn stop(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
    }
    pub fn play(&self, generation: u64, samples: Vec<[f32; 2]>) -> Result<(), String> {
        let mut queue = self.queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        while queue.1.pop().is_ok() {}
        if generation != self.generation.load(Ordering::Relaxed) {
            return Ok(());
        }
        queue.0.push(Clip { generation, samples }).map_err(|_| "Preview queue full".into())
    }
}
impl Monitor {
    pub fn process(&mut self, out: &mut audio::AudioBuffer, frames: usize) {
        while !self.retired.is_full() {
            let Ok(next) = self.queue.pop() else { break };
            if let Some(old) = self.current.replace(next) {
                // Only this thread pushes and the loop checked the free slot.
                let _ = self.retired.push(old);
            }
            self.at = 0;
        }
        let Some(clip) = &self.current else { return };
        if clip.generation != self.generation.load(Ordering::Relaxed) {
            return;
        }
        let n = frames.min(out.frames()).min(clip.samples.len() - self.at);
        for (side, channel) in out.channels_mut().take(2).enumerate() {
            for (to, pair) in channel[..n].iter_mut().zip(&clip.samples[self.at..]) {
                *to += pair[side];
            }
        }
        self.at += n;
    }
}

#[test]
fn audition_escape_also_cancels_unfinished_reads() {
    let (play, mut monitor) = pair(48000);
    let old = play.stop();
    let new = play.stop();
    play.play(new, vec![[0.2, 0.4]; 4]).unwrap();
    play.play(old, vec![[1., 1.]; 2]).unwrap();
    let mut out = audio::AudioBuffer::new(2, 2);
    architect::rt::assert_no_alloc(|| monitor.process(&mut out, 2));
    assert_eq!(out.channel(0), &[0.2, 0.2]);
    play.stop();
    architect::rt::assert_no_alloc(|| monitor.process(&mut out, 2));
    assert_eq!(out.channel(1), &[0.4, 0.4]);
}
