//! Builds the engine. The one crate that names implementations: it makes
//! each one, hands it what it needs, wraps every service in `Traced`, and
//! adds every processor to the graph, which times each on its own. No logic
//! lives here, so an implementation edit recompiles this crate and the apps.
//!
//! The graph today:
//!
//! ```text
//! transport ──timeline──▶ metronome ──audio──▶ outlet ──▶ the device
//! ```

use std::sync::{Arc, Mutex, PoisonError};

use architect::{Traced, rt::BlockStats};
use audio::{Audio, AudioBuffer};
use audio_device::{AudioDevice, DeviceError, Status};
use graph_engine::{GraphController, GraphError};
use metronome::Metronome;
use offline_device::OfflineDevice;
use processor::Format;
use serde::Serialize;
use sound_card::SoundCard;
use time::{Block, ClockRef, SampleRate};
use transport::{TransportRef, TransportState};

/// Where the engine's sound goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// The computer's default sound card, playing as time passes.
    SoundCard,
    /// Nowhere until asked: [`Engine::render_wav`] renders as fast as it can.
    Offline,
}

/// How to build the engine.
#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub output: Output,
    pub rate: SampleRate,
    /// The longest block: the device's buffer, and what the graph is sized for.
    pub block_frames: u32,
    pub channels: u16,
    pub bpm: f64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            output: Output::SoundCard,
            rate: SampleRate::constant(48_000),
            block_frames: 256,
            channels: 2,
            bpm: 120.0,
        }
    }
}

/// Everything the engine is made of, as the contracts' handles.
pub struct Engine {
    pub clock: ClockRef,
    pub transport: TransportRef,
    pub config: Config,
    graph: Mutex<GraphController>,
    device: Mutex<Device>,
}

enum Device {
    SoundCard(SoundCard),
    Offline(OfflineDevice),
}

impl Device {
    fn as_device(&self) -> &dyn AudioDevice {
        match self {
            Device::SoundCard(card) => card,
            Device::Offline(offline) => offline,
        }
    }
}

/// One processor's meter, as reported: which processor, and its numbers.
#[derive(Debug, Clone, Serialize)]
pub struct ProcessorMeter {
    /// "transport", "metronome", "outlet"; "graph" for the whole block and
    /// "wake-up lateness" for how late the device woke.
    pub name: &'static str,
    /// Which node in the graph, for names that repeat.
    pub node: Option<String>,
    pub latency_frames: u32,
    pub stats: BlockStats,
}

/// Why rendering didn't happen.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("rendering needs the offline output; this engine plays to the sound card")]
    NotOffline,
    #[error(transparent)]
    Device(#[from] DeviceError),
    #[error("writing the WAV: {0}")]
    Wav(#[from] hound::Error),
}

/// Build the engine and open its output.
pub fn start(config: Config) -> Result<Engine, DeviceError> {
    let format = Format {
        max_frames: config.block_frames,
        channels: config.channels,
        events: 64,
    };
    let (mut graph, mut player) = graph_engine::graph(format, 64);
    let (transport, transport_processor) = transport_engine::transport(TransportState::new(config.rate, config.bpm));
    let outlet = wire(&mut graph, transport_processor, Metronome::new(config.rate)).expect("the engine's own graph is a valid graph");

    let callback = move |block: &Block, late_nanos: u64, out: &mut AudioBuffer| {
        player.woke_late(late_nanos, block.budget_nanos());
        // Never too long: the device's blocks are at most the graph's longest.
        let _ = player.process_into::<Audio>(block, outlet, out);
    };
    let device_config = audio_device::Config {
        rate: config.rate,
        block_frames: config.block_frames,
        channels: config.channels,
    };
    let mut device = match config.output {
        Output::SoundCard => Device::SoundCard(SoundCard::new()),
        Output::Offline => Device::Offline(OfflineDevice::new()),
    };
    match &mut device {
        Device::SoundCard(card) => card.open(device_config, Box::new(callback))?,
        Device::Offline(offline) => offline.open(device_config, Box::new(callback))?,
    }

    Ok(Engine {
        clock: Arc::new(Traced(system_clock::SystemClock::new())),
        transport: Arc::new(Traced(transport)),
        config,
        graph: Mutex::new(graph),
        device: Mutex::new(device),
    })
}

/// Add every processor, through the graph's meters, and connect them.
/// Returns the outlet the device plays.
fn wire(
    graph: &mut GraphController,
    transport: transport_engine::TransportProcessor,
    metronome: Metronome,
) -> Result<graph_engine::NodeId, GraphError> {
    let transport = graph.add(transport)?;
    let metronome = graph.add(metronome)?;
    let outlet = graph.add_outlet::<Audio>()?;
    graph.connect(transport, "timeline", metronome, "timeline")?;
    graph.connect(metronome, "out", outlet, "in")?;
    graph.commit()?;
    Ok(outlet)
}

impl Engine {
    /// Every meter, in the order things run: the whole graph, each
    /// processor, how late the device woke.
    pub fn meters(&self) -> Vec<ProcessorMeter> {
        let graph = self.graph.lock().unwrap_or_else(PoisonError::into_inner);
        let meters = graph.meters().into_iter();
        meters
            .map(|meter| ProcessorMeter {
                name: meter.meter.name(),
                node: meter.node.map(|node| node.to_string()),
                latency_frames: meter.meter.latency_frames(),
                stats: meter.meter.stats(),
            })
            .collect()
    }

    /// Report every meter and the device's xruns as metrics, and free what
    /// the real-time side has finished with. Call it every few seconds.
    pub fn report(&self) {
        let mut graph = self.graph.lock().unwrap_or_else(PoisonError::into_inner);
        graph.collect();
        graph.report();
        let status = self.device_status();
        tracing::info!(
            { telemetry::metric::DEVICE_XRUNS } = status.xruns,
            frames = status.frames,
            "device report"
        );
    }

    /// What the output is called, and what it's doing.
    pub fn device_name(&self) -> String {
        self.device.lock().unwrap_or_else(PoisonError::into_inner).as_device().name()
    }

    pub fn device_status(&self) -> Status {
        self.device.lock().unwrap_or_else(PoisonError::into_inner).as_device().status()
    }

    /// Render the next `frames` frames as a 32-bit float WAV file, as fast
    /// as the machine can. Only the offline output renders.
    pub fn render_wav(&self, frames: u64) -> Result<Vec<u8>, RenderError> {
        let mut device = self.device.lock().unwrap_or_else(PoisonError::into_inner);
        let Device::Offline(offline) = &mut *device else {
            return Err(RenderError::NotOffline);
        };
        let rendered = offline.render(frames)?;
        let mut wav = std::io::Cursor::new(Vec::new());
        offline_device::write_wav(&rendered, &mut wav)?;
        Ok(wav.into_inner())
    }
}
