//! Studio de-esser graph adapter, with the same key and meter ports as Comp.
use audio::Audio;
use deesser_dsp::{Band, Config, Mode, Monitor};
use dynamics_dsp::comp::{OversampleFactor, StereoLinkMode};
use parameters::{Normalized, Parameter};
use processor::{Inputs, Outputs, Port, Processor};
use std::sync::{
    Arc,
    atomic::{AtomicU32, AtomicUsize, Ordering},
};
use time::{Block, SampleRate};

fn config(v: [f64; deesser::COUNT]) -> Config {
    let [
        threshold_db,
        range_db,
        high_pass_hz,
        low_pass_hz,
        split_hz,
        lookahead_ms,
        link,
        mode,
        band,
        channel,
        key,
        monitor,
        os,
        output_db,
    ] = v;
    Config {
        threshold_db,
        range_db,
        high_pass_hz,
        low_pass_hz,
        split_hz,
        lookahead_ms,
        link,
        output_db,
        mode: if mode < 0.5 { Mode::SingleVocal } else { Mode::Allround },
        band: if band < 0.5 {
            Band::Wide
        } else {
            Band::Split(OversampleFactor::from_id(os.round() as i32))
        },
        channel: StereoLinkMode::from_id(channel.round() as i32),
        external: key >= 0.5,
        monitor: match monitor.round() as i32 {
            1 => Monitor::Detection,
            2 => Monitor::Listen,
            _ => Monitor::Output,
        },
    }
}

const HISTORY: usize = 128;
/// Detection peak, output peak and maximum reduction per block.
pub struct Meters {
    points: [[AtomicU32; 3]; HISTORY],
    cursor: AtomicUsize,
}
impl Meters {
    fn new() -> Self {
        Self {
            points: std::array::from_fn(|_| [-120f32, -120., 0.].map(|v| AtomicU32::new(v.to_bits()))),
            cursor: AtomicUsize::new(0),
        }
    }
    fn publish(&self, detection: f64, output: f64, reduction: f64) {
        let db = |v: f64| 20. * v.max(1e-6).log10() as f32;
        let pos = self.cursor.load(Ordering::Relaxed);
        for (target, value) in self.points[pos].iter().zip([db(detection), db(output), reduction as f32]) {
            target.store(value.to_bits(), Ordering::Relaxed);
        }
        self.cursor.store((pos + 1) % HISTORY, Ordering::Release);
    }
    pub fn readings(&self) -> comp::MeterReadings {
        let pos = self.cursor.load(Ordering::Acquire);
        let history: Vec<_> = (0..HISTORY)
            .map(|i| {
                let [input_db, output_db, gr_db] = self.points[(pos + i) % HISTORY]
                    .each_ref()
                    .map(|a| f32::from_bits(a.load(Ordering::Relaxed)));
                comp::TracePoint {
                    input_db,
                    output_db,
                    gr_db,
                }
            })
            .collect();
        let last = history[HISTORY - 1];
        comp::MeterReadings {
            band_gr_db: [0.; 6],
            spectrum_db: Vec::new(),
            input_peak_db: [last.input_db; 2],
            output_peak_db: [last.output_db; 2],
            gr_db: last.gr_db,
            history,
        }
    }
}
#[architect::processor(name = "de-esser")]
pub struct Deesser {
    #[value]
    #[init(Config::default())]
    settings: Config,
    #[control]
    held: (Config, Vec<Parameter>),
    #[control]
    control_rate: f64,
    #[control]
    control_meters: Arc<Meters>,
    meters: Arc<Meters>,
    rate: f64,
    wanted: Config,
    playing: Config,
    granted: Option<u32>,
    dsp: Box<deesser_dsp::Processor>,
}
impl Deesser {
    #[expect(clippy::new_ret_no_self, reason = "architect returns a controller and processor")]
    pub fn new(rate: SampleRate) -> (DeesserController, DeesserProcessor) {
        let hz = f64::from(rate.hz());
        let c = Config::default();
        let meters = Arc::new(Meters::new());
        Self::pair(
            (c, deesser::parameters()),
            hz,
            meters.clone(),
            meters,
            hz,
            c,
            c,
            None,
            Box::new(c.prepare(hz).processor()),
        )
    }
}
impl DeesserController {
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) {
        let mut held = self.held.lock();
        let mut plain = std::array::from_fn(|i| held.1[i].default);
        for (i, value) in values {
            if let Some(p) = held.1.get(i as usize) {
                plain[i as usize] = p.plain(value);
            }
        }
        let next = config(plain);
        if next != held.0 {
            held.0 = next;
            self.set_settings(next);
        }
    }
    pub fn latency(&self) -> u32 {
        self.held.lock().0.prepare(*self.control_rate.lock()).latency() as u32
    }
    pub fn most_latency(&self) -> u32 {
        (*self.control_rate.lock() * 0.015).ceil() as u32 + OversampleFactor::X8.latency_samples() as u32
    }
    pub fn meters(&self) -> Arc<Meters> {
        self.control_meters.lock().clone()
    }
}
impl DeesserProcessor {
    fn follow(&mut self) {
        let mut next = self.wanted;
        if self.granted.is_some_and(|n| n != next.prepare(self.rate).latency() as u32) {
            next.lookahead_ms = self.playing.lookahead_ms;
            next.band = self.playing.band;
        }
        if self.playing != next {
            self.dsp.apply(next);
            self.playing = next;
        }
    }
}
const PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Audio>("key"),
    Port::output::<Audio>("out"),
];
fn frame(a: &audio::AudioBuffer, i: usize) -> [f64; 2] {
    if i >= a.frames() || a.channels() == 0 {
        return [0.; 2];
    }
    [a.channel(0)[i] as f64, a.channel(1.min(a.channels() - 1))[i] as f64]
}
impl Processor for DeesserProcessor {
    fn name(&self) -> &'static str {
        "de-esser"
    }
    fn ports(&self) -> &[Port] {
        PORTS
    }
    fn latency(&self) -> u32 {
        self.dsp.latency() as u32
    }
    fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
        self.follow();
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.settings.updated() {
            self.wanted = *self.settings.read();
            self.follow();
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let key = inputs.get::<Audio>(1);
        let (mut detection, mut output, mut reduction) = (0f64, 0f64, 0f64);
        for i in 0..(block.frames as usize).min(input.frames()).min(out.frames()) {
            let y = self.dsp.process(frame(input, i), key.map(|k| frame(k, i)));
            for (j, sample) in y.into_iter().take(out.channels()).enumerate() {
                out.channel_mut(j)[i] = sample as f32;
                output = output.max(sample.abs());
            }
            detection = detection.max(self.dsp.detection_peak());
            reduction = reduction.max(self.dsp.reduction_db());
        }
        self.meters.publish(detection, output, reduction);
    }
}
#[cfg(test)]
mod tests;
