//! Studio de-esser graph adapter, with the same key and meter ports as Comp.
use audio::Audio;
use deesser_dsp::{Band, Config, Mode, Monitor};
use dynamics_dsp::comp::{OversampleFactor, StereoLinkMode};
use dynamics_dsp::history::{History, Pace, Point};
use parameters::{Automated, Normalized, Parameter};
use processor::{Inputs, Outputs, Port, Processor};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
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

/// The last block's detection peak, output peak and largest reduction, and
/// their history.
pub struct Meters {
    now: [AtomicU32; 3],
    history: History,
}
impl Meters {
    fn new() -> Self {
        Self {
            now: [-120f32, -120., 0.].map(|v| AtomicU32::new(v.to_bits())),
            history: History::default(),
        }
    }
    /// A block, which began `begun` points of the history.
    fn publish(&self, begun: usize, detection: f64, output: f64, reduction: f64) {
        let db = |v: f64| 20. * v.max(1e-6).log10() as f32;
        let block = [db(detection), db(output), reduction as f32];
        for (target, value) in self.now.iter().zip(block) {
            target.store(value.to_bits(), Ordering::Relaxed);
        }
        let [input_db, output_db, reduction_db] = block;
        self.history.play(
            begun,
            Point {
                input_db,
                output_db,
                reduction_db,
            },
        );
    }
    pub fn readings(&self) -> comp::MeterReadings {
        let [input, output, gr_db] = self.now.each_ref().map(|a| f32::from_bits(a.load(Ordering::Relaxed)));
        comp::MeterReadings {
            band_gr_db: [0.; 6],
            spectrum_db: Vec::new(),
            input_peak_db: [input; 2],
            output_peak_db: [output; 2],
            gr_db,
            history: self
                .history
                .read()
                .into_iter()
                .map(|p| comp::TracePoint {
                    input_db: p.input_db,
                    output_db: p.output_db,
                    gr_db: p.reduction_db,
                })
                .collect(),
        }
    }
}
#[architect::processor(name = "de-esser")]
pub struct Deesser {
    #[value]
    #[init(defaults())]
    settings: [f64; deesser::COUNT],
    #[control]
    held: (Config, Vec<Parameter>),
    #[control]
    control_rate: f64,
    #[control]
    control_meters: Arc<Meters>,
    meters: Arc<Meters>,
    pace: Pace,
    rate: f64,
    wanted: Config,
    playing: Config,
    granted: Option<u32>,
    dsp: Box<deesser_dsp::Processor>,
    /// The settings with what its envelopes hold.
    plain: [f64; deesser::COUNT],
    automated: Automated,
}

/// Every parameter at its default.
fn defaults() -> [f64; deesser::COUNT] {
    let mut plain = [0.0; deesser::COUNT];
    for (value, parameter) in plain.iter_mut().zip(deesser::parameters()) {
        *value = parameter.default;
    }
    plain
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
            Pace::new(hz),
            hz,
            c,
            c,
            None,
            Box::new(c.prepare(hz).processor()),
            defaults(),
            Automated::new(deesser::parameters()),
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
            self.set_settings(plain);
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
    fn automate(&mut self, _at: u64, index: u32, value: f64) {
        // One that moves the latency waits for the graph: not from an envelope.
        let Some(value) = self.automated.plain(index, value) else { return };
        let mut next = self.plain;
        next[index as usize] = value;
        if config(next).prepare(self.rate).latency() == self.dsp.latency() {
            self.automated.hold(index, value);
        }
    }
    fn release_automation(&mut self) {
        self.automated.release();
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.settings.updated() | self.automated.moved() {
            self.plain = *self.settings.read();
            self.automated.over(&mut self.plain);
            self.wanted = config(self.plain);
            self.follow();
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let key = inputs.get::<Audio>(1);
        let (mut detection, mut output, mut reduction) = (0f64, 0f64, 0f64);
        let frames = (block.frames as usize).min(input.frames()).min(out.frames());
        for i in 0..frames {
            let y = self.dsp.process(frame(input, i), key.map(|k| frame(k, i)));
            for (j, sample) in y.into_iter().take(out.channels()).enumerate() {
                out.channel_mut(j)[i] = sample as f32;
                output = output.max(sample.abs());
            }
            detection = detection.max(self.dsp.detection_peak());
            reduction = reduction.max(self.dsp.reduction_db());
        }
        self.meters.publish(self.pace.begun(frames), detection, output, reduction);
    }
}
#[cfg(test)]
mod tests;
