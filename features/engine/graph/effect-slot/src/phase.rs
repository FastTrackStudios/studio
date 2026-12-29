//! At the end of a phase the graph supplies its input, delay aligned,
//! beside the processed signal. Keep both paths running through bypass.

use super::{
    Arc, AtomicU32, AtomicU64, Audio, Block, FADE_SECONDS, Follow, GiveBack, IN_FLIGHT, Inputs, Lanes, LanesOut, Ordering, Outputs, Port,
    Processor, RUNS, Run, SampleRate, Timeline, rt,
};
use curve::Point;

#[derive(Default)]
struct Shared {
    gain: AtomicU32,
    off: std::sync::atomic::AtomicBool,
    input: AtomicU64,
    output: AtomicU64,
    frames: AtomicU64,
}

/// Control side of a single contiguous run. Envelope points are in seconds.
pub struct Controller {
    shared: Arc<Shared>,
    lanes: LanesOut,
    sent: [Vec<Point>; 2],
}

impl Controller {
    pub fn follow(&mut self, on: bool, db: f32, points: [Vec<Point>; 2]) {
        self.shared.off.store(!on, Ordering::Release);
        self.shared.gain.store(db.to_bits(), Ordering::Release);
        self.lanes.collector.collect();
        if points != self.sent {
            self.sent.clone_from(&points);
            let [enable, makeup] = points;
            self.lanes.waiting = Some(Box::new(Lanes::new([(0, enable), (1, makeup)])));
        }
        self.lanes.send();
    }

    /// Input and output RMS, in dBFS, before make-up, over the most recent block.
    #[must_use]
    pub fn levels(&self) -> [f64; 2] {
        let n = self.shared.frames.load(Ordering::Acquire).max(1) as f64;
        [&self.shared.input, &self.shared.output].map(|sum| {
            let energy = f64::from_bits(sum.load(Ordering::Relaxed)) / n;
            10.0 * energy.max(1e-20).log10()
        })
    }
}

pub struct PhaseMix {
    shared: Arc<Shared>,
    rate: f64,
    fade: u32,
    share: f32,
    gain: f32,
    target: f32,
    remaining: u32,
    started: bool,
    playing: Box<Lanes>,
    arriving: rtrb::Consumer<Box<Lanes>>,
    returns: GiveBack<Box<Lanes>>,
    follow: Follow,
    runs: Vec<Run>,
}

impl PhaseMix {
    #[must_use]
    pub fn new(rate: SampleRate) -> (Controller, Self) {
        let (sender, arriving) = rtrb::RingBuffer::new(IN_FLIGHT);
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        let shared = Arc::new(Shared::default());
        let control = Controller {
            shared: Arc::clone(&shared),
            lanes: LanesOut {
                sender,
                collector,
                waiting: None,
            },
            sent: Default::default(),
        };
        let rate = f64::from(rate.hz());
        (
            control,
            Self {
                shared,
                rate,
                fade: (rate * FADE_SECONDS).round().max(1.0) as u32,
                share: 1.0,
                gain: 1.0,
                target: 1.0,
                remaining: 0,
                started: false,
                playing: Box::default(),
                arriving,
                returns,
                follow: Follow::default(),
                runs: Vec::with_capacity(RUNS),
            },
        )
    }

    fn move_to(&mut self, on: bool, gain: f32) {
        let wanted = if on { 1. } else { 0. };
        if !self.started {
            self.share = wanted;
            self.gain = gain;
            self.target = gain;
            self.started = true;
            return;
        }
        let step = 1.0 / self.fade as f32;
        self.share += (wanted - self.share).clamp(-step, step);
        if gain != self.target {
            self.target = gain;
            self.remaining = self.fade;
        }
        if self.remaining > 0 {
            self.gain += (gain - self.gain) / self.remaining as f32;
            self.remaining -= 1;
        }
    }
}

impl Processor for PhaseMix {
    fn name(&self) -> &'static str {
        "phase make-up"
    }
    fn ports(&self) -> &[Port] {
        const PORTS: [Port; 4] = [
            Port::input::<Audio>("in"),
            Port::input::<Audio>("dry"),
            Port::input::<Timeline>("timeline"),
            Port::output::<Audio>("out"),
        ];
        &PORTS
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        while let Ok(lanes) = self.arriving.pop() {
            self.returns.give(std::mem::replace(&mut self.playing, lanes));
        }
        let Some(output) = outputs.get_mut::<Audio>(0) else { return };
        let wet = inputs.get::<Audio>(0);
        let dry = inputs.get::<Audio>(1);
        self.runs.clear();
        if let Some(timeline) = inputs.get::<Timeline>(2) {
            let runs = &mut self.runs;
            self.follow.block(timeline, block.frames, |run| {
                if runs.len() < RUNS {
                    runs.push(run);
                }
            });
        }
        let enabled = !self.shared.off.load(Ordering::Acquire);
        let db = f32::from_bits(self.shared.gain.load(Ordering::Acquire));
        let mut last = db;
        let mut gain = libm::powf(10., db / 20.);
        let mut run = 0;
        let mut energy = [0.0; 2];
        for k in 0..block.frames as usize {
            let mut automated = false;
            let (mut on, mut makeup) = (enabled, db);
            while run + 1 < self.runs.len() && self.runs[run + 1].offset as usize <= k {
                run += 1;
            }
            if let Some(at) = self.runs.get(run) {
                let position = at.position.0 + if at.playing { (k as i64 - i64::from(at.offset)).max(0) } else { 0 };
                for lane in &mut self.playing.lanes {
                    if let Some(value) = lane.cursor.value(&lane.points, position as f64 / self.rate) {
                        if lane.index == 0 {
                            on = value >= 0.5;
                        } else {
                            makeup = value as f32;
                            automated = true;
                        }
                    }
                }
            }
            if makeup != last {
                last = makeup;
                gain = libm::powf(10., makeup / 20.);
            }
            if automated {
                self.target = gain;
                self.gain = gain;
                self.remaining = 0;
            }
            self.move_to(on, gain);
            for ch in 0..output.channels() {
                let read = |audio: &audio::AudioBuffer| if ch < audio.channels() { audio.channel(ch)[k] } else { 0. };
                let before = dry.map_or(0., read);
                let raw = wet.map_or(0., read);
                let after = raw * self.gain;
                let sample = if self.share == 1. {
                    after
                } else if self.share == 0. {
                    before
                } else {
                    before + (after - before) * self.share
                };
                output.channel_mut(ch)[k] = sample;
                energy[0] += f64::from(before) * f64::from(before);
                energy[1] += f64::from(raw) * f64::from(raw);
            }
        }
        let frames = u64::from(block.frames) * output.channels() as u64;
        self.shared.input.store(energy[0].to_bits(), Ordering::Relaxed);
        self.shared.output.store(energy[1].to_bits(), Ordering::Relaxed);
        self.shared.frames.store(frames, Ordering::Release);
    }
}
