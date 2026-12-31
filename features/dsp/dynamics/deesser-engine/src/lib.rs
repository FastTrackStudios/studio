//! Studio de-esser graph adapter, with the same key and meter ports as Comp.
use audio::Audio;
use deesser_dsp::{Band, Config, Mode, Monitor};
use dsp_core::audio::spectrum::{self, Levels, Ring};
use dynamics_dsp::comp::{OversampleFactor, StereoLinkMode};
use dynamics_dsp::history::{History, Pace, Point};
use dynamics_dsp::panel::{self, Tap};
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

/// Stereo signal peaks, not the level of the filtered detector. Only
/// the reader transforms the key spectrum, never the audio thread.
pub struct Meters {
    now: [AtomicU32; 5],
    history: History,
    key: Ring,
    levels: Levels,
}
impl Meters {
    fn new(rate: f64) -> Self {
        Self {
            now: [-120f32, -120., -120., -120., 0.].map(|v| AtomicU32::new(v.to_bits())),
            history: History::default(),
            key: Ring::new(spectrum::window(rate)),
            levels: Levels::new(rate),
        }
    }
    fn publish(&self, begun: usize, input: [f64; 2], output: [f64; 2], reduction: f64) {
        let db = |v: f64| 20. * v.max(1e-6).log10() as f32;
        let [il, ir] = input.map(db);
        let [ol, or] = output.map(db);
        for (target, value) in self.now.iter().zip([il, ir, ol, or, reduction as f32]) {
            target.store(value.to_bits(), Ordering::Relaxed);
        }
        self.history.play(
            begun,
            Point {
                input_db: il.max(ir),
                output_db: ol.max(or),
                reduction_db: reduction as f32,
            },
        );
    }
    fn spectrum(&self) -> Vec<f32> {
        self.levels.of(&self.key, 256)
    }
    pub fn readings(&self) -> comp::MeterReadings {
        let [il, ir, ol, or, gr_db] = self.now.each_ref().map(|a| f32::from_bits(a.load(Ordering::Relaxed)));
        comp::MeterReadings {
            band_gr_db: [0.; 6],
            spectrum_db: self.spectrum(),
            input_peak_db: [il, ir],
            output_peak_db: [ol, or],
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

/// Reads the de-esser for its panel, off the audio thread.
pub struct Reader {
    shown: panel::Reader,
    meters: Arc<Meters>,
}

impl Reader {
    /// What the panel's meters bind, by their feeds' names: what it holds
    /// down, and the spectrum it listens to.
    #[must_use]
    pub fn feeds(&self) -> Vec<(String, Vec<f64>)> {
        let mut feeds = self.shown.feeds();
        let spectrum = self.meters.spectrum().into_iter().map(f64::from).collect();
        feeds.push(("spectrum".into(), spectrum));
        feeds
    }
}

#[architect::processor(name = "de-esser")]
pub struct Deesser {
    #[value]
    #[init(defaults())]
    settings: [f64; deesser::COUNT],
    #[control]
    held: ([f64; deesser::COUNT], Vec<Parameter>),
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
    /// What its panel draws of the sound it listens for, while one is open:
    /// how loud that is, and how loud what it takes away leaves it.
    #[control]
    shown: panel::Reader,
    tap: Tap,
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
        let meters = Arc::new(Meters::new(hz));
        let (tap, shown) = panel::tap(hz);
        Self::pair(
            (defaults(), deesser::parameters()),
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
            shown,
            tap,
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
        if plain != held.0 {
            held.0 = plain;
            self.set_settings(plain);
        }
    }
    pub fn latency(&self) -> u32 {
        config(self.held.lock().0).prepare(*self.control_rate.lock()).latency() as u32
    }
    pub fn most_latency(&self) -> u32 {
        (*self.control_rate.lock() * 0.015).ceil() as u32 + OversampleFactor::X8.latency_samples() as u32
    }
    pub fn meters(&self) -> Arc<Meters> {
        self.control_meters.lock().clone()
    }
    /// What its panel reads while it is open.
    pub fn reader(&self) -> Reader {
        Reader {
            shown: self.shown.lock().clone(),
            meters: self.meters(),
        }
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
    fn restart_dynamics(&mut self, _rolling: bool) {
        self.dsp.reset();
    }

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
    fn automation(&self, _: u32) -> processor::Automation {
        processor::Automation::BlockStart
    }

    fn automate(&mut self, _at: u64, index: u32, value: f64) {
        self.automated.hold(index, value);
    }
    fn release_automation(&mut self) {
        self.automated.release();
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.settings.updated() | self.automated.moved() {
            self.plain = *self.settings.read();
            // One that moves the latency waits for the graph: not from an envelope.
            let latency = |plain: &[f64; deesser::COUNT]| config(*plain).prepare(self.rate).latency();
            let set = latency(&self.plain);
            self.automated.over(&mut self.plain, |next| latency(next) == set);
            self.wanted = config(self.plain);
            self.follow();
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let key = inputs.get::<Audio>(1);
        let (mut peaks, mut output, mut reduction) = ([0_f64; 2], [0_f64; 2], 0_f64);
        let frames = (block.frames as usize).min(input.frames()).min(out.frames());
        let source = if self.wanted.external { key } else { Some(input) };
        self.meters.key.keep((0..frames).map(|i| {
            let [l, r] = source.map_or([0.; 2], |a| frame(a, i));
            ((l + r) * 0.5) as f32
        }));
        let watched = self.tap.is_watched();
        let mut caught = 0_f64;
        for i in 0..frames {
            let x = frame(input, i);
            for c in 0..2 {
                peaks[c] = peaks[c].max(x[c].abs());
            }
            let y = self.dsp.process(x, key.map(|k| frame(k, i)));
            for (j, sample) in y.into_iter().take(out.channels()).enumerate() {
                out.channel_mut(j)[i] = sample as f32;
                output[j] = output[j].max(sample.abs());
            }
            reduction = reduction.max(self.dsp.reduction_db());
            if watched {
                caught = caught.max(self.dsp.detection_peak());
            }
        }
        self.meters.publish(self.pace.begun(frames), peaks, output, reduction);
        if watched {
            let (heard, reduction_db) = (panel::db(caught as f32), reduction as f32);
            let point = Point {
                input_db: heard,
                output_db: heard - reduction_db,
                reduction_db,
            };
            self.tap.play(frames, point);
        }
    }
}
#[cfg(test)]
mod tests;
