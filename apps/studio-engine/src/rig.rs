//! A live rig: every patch of a profile built and prepared when it loads,
//! one of them playing, the instrument's input through it to the output.
//!
//! The rig is one processor on one armed, monitoring track (block
//! [`NAME`] in its chain, the profile's patches in its state). Each patch
//! is a row of the engine's own effects (`effects::make`, as a track's
//! chain makes them), run in order by hand ([`processor::Rig`]), their
//! buffers made here, on the control side.
//!
//! **A switch** ([`RigControl::play`]) is a swap with an equal-power fade
//! of [`FADE_MS`] (old Signal's): the input fades out of the patch that was
//! playing and into the new one, and the old one keeps running on silence
//! for up to [`TAIL_SECONDS`], so its delay and reverb ring on across the
//! switch (the cheap way: two patches run while one rings). Nothing is
//! built, allocated or locked on the audio thread: a switch is an atomic.
//!
//! **Its blocks' values** go to each effect's own controller from the
//! control side ([`RigControl::set`]), every value of the block at once (as
//! a slot sends them); bypass is an atomic the audio thread reads.
//!
//! The rig the engine runs is the last one built ([`current`]): tonight's
//! one-rig-per-process shortcut, so the screen reaches it without a path
//! through the project's slots.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed},
};

use audio::{Audio, AudioBuffer};
use processor::{Direction, Format, Inputs, Kind, Outputs, Port, Processor};
use signal::Chain;
use time::Block;

use crate::effects::{self, Made, Making, Values};

/// The block a rig is in a track's chain.
pub const NAME: &str = "rig";
/// Old Signal's patch fade.
pub const FADE_MS: f64 = 8.0;
/// The longest a patch rings on after it's left.
pub const TAIL_SECONDS: f64 = 4.0;
/// Below this a leaving patch is done ringing (about −100 dBFS).
const QUIET: f32 = 1e-5;

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

/// One block of a patch, ready to run.
struct Stage {
    processor: Box<dyn Processor>,
    buffers: processor::Rig,
    /// Its first audio input and output, among its inputs and its outputs.
    input: usize,
    output: usize,
    bypass: Arc<AtomicBool>,
}

/// A patch's blocks, in order.
struct Patch {
    stages: Vec<Stage>,
}

impl Patch {
    /// `work` through every block not bypassed. Real-time safe.
    fn run(&mut self, block: &Block, work: &mut AudioBuffer) {
        let frames = block.frames as usize;
        for stage in &mut self.stages {
            if stage.bypass.load(Relaxed) {
                continue;
            }
            if let Some(input) = stage.buffers.input::<Audio>(stage.input) {
                for (n, to) in input.channels_mut().enumerate() {
                    let from = work.channel(n.min(work.channels().saturating_sub(1)));
                    to[..frames].copy_from_slice(&from[..frames]);
                }
            }
            stage.buffers.run(stage.processor.as_mut(), block);
            if let Some(output) = stage.buffers.output::<Audio>(stage.output) {
                let last = output.channels().saturating_sub(1);
                for (n, to) in work.channels_mut().enumerate() {
                    to[..frames].copy_from_slice(&output.channel(n.min(last))[..frames]);
                }
            }
        }
    }
}

/// What the screen and the switches reach while the rig plays.
pub struct RigControl {
    /// The patch asked to play, by its place in [`RigControl::patches`].
    wanted: Arc<AtomicUsize>,
    /// Each patch's id (`stack/patch`) and its blocks' ids.
    patches: Vec<(String, Vec<String>)>,
    /// Each block's values, whole, and where they go.
    values: Mutex<Vec<Vec<(Values, effects::Parameters)>>>,
    bypass: Vec<Vec<Arc<AtomicBool>>>,
    /// The output's peak since it was last read, as `f32` bits.
    peak: Arc<AtomicU32>,
    /// Blocks the rig processed.
    blocks: Arc<AtomicU64>,
    collect: Vec<effects::Collect>,
    /// The instrument muted into the chain (the tuner's), tails ringing on.
    muted: Arc<AtomicBool>,
    /// What the instrument plays (its first channel, before the mute), and
    /// the latest [`TUNER_WINDOW`] frames of it read out.
    heard: Mutex<(rtrb::Consumer<f32>, Vec<f32>)>,
}

/// Frames of the input the tuner reads: enough for two periods of a
/// five-string's low B (31 Hz) at 96 kHz.
pub const TUNER_WINDOW: usize = 8192;

impl RigControl {
    /// The patches, as `stack/patch` ids, in the rig's order.
    pub fn patches(&self) -> Vec<String> {
        self.patches.iter().map(|(id, _)| id.clone()).collect()
    }

    /// Play patch `id` (`stack/patch`), with the fade. False: no such patch.
    pub fn play(&self, id: &str) -> bool {
        let Some(at) = self.patches.iter().position(|(patch, _)| patch == id) else { return false };
        self.wanted.store(at, Relaxed);
        true
    }

    /// The patch playing (or fading in).
    pub fn playing(&self) -> String {
        self.patches.get(self.wanted.load(Relaxed)).map(|(id, _)| id.clone()).unwrap_or_default()
    }

    /// Set `parameter` of block `block` of patch `patch` to `value` (plain,
    /// as the block's contract has it). False: no such block.
    pub fn set(&self, patch: &str, block: &str, parameter: &str, value: f64) -> bool {
        let Some((p, b)) = self.place(patch, block) else { return false };
        let mut values = self.values.lock().unwrap_or_else(PoisonError::into_inner);
        let (block_values, send) = &mut values[p][b];
        block_values.insert(parameter.to_owned(), value);
        send(block_values);
        if let Some(collect) = self.collect.get(p) {
            collect();
        }
        true
    }

    /// Bypass block `block` of patch `patch`, or put it back.
    pub fn bypass(&self, patch: &str, block: &str, bypass: bool) -> bool {
        let Some((p, b)) = self.place(patch, block) else { return false };
        self.bypass[p][b].store(bypass, Relaxed);
        true
    }

    /// Whether block `block` of patch `patch` is bypassed.
    pub fn bypassed(&self, patch: &str, block: &str) -> Option<bool> {
        let (p, b) = self.place(patch, block)?;
        Some(self.bypass[p][b].load(Relaxed))
    }

    /// The output's peak since the last read, linear.
    pub fn take_peak(&self) -> f32 {
        f32::from_bits(self.peak.swap(0, Relaxed))
    }

    /// Blocks processed so far.
    pub fn blocks(&self) -> u64 {
        self.blocks.load(Relaxed)
    }

    /// Mute the instrument into the chain, or bring it back (with the
    /// fade): the tuner's silence, under which delays and reverbs ring out
    /// (old Signal's `set_input_mute`).
    pub fn mute_input(&self, muted: bool) {
        self.muted.store(muted, Relaxed);
    }

    /// Whether the instrument is muted into the chain.
    pub fn input_muted(&self) -> bool {
        self.muted.load(Relaxed)
    }

    /// The latest [`TUNER_WINDOW`] frames the instrument played (fewer at
    /// first), oldest first, for the tuner to read. Control side.
    pub fn heard(&self) -> Vec<f32> {
        let mut heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        let (ring, window) = &mut *heard;
        let fresh = ring.slots();
        if let Ok(chunk) = ring.read_chunk(fresh) {
            window.extend(chunk);
        }
        let excess = window.len().saturating_sub(TUNER_WINDOW);
        window.drain(..excess);
        window.clone()
    }

    fn place(&self, patch: &str, block: &str) -> Option<(usize, usize)> {
        let p = self.patches.iter().position(|(id, _)| id == patch)?;
        let b = self.patches[p].1.iter().position(|id| id == block)?;
        Some((p, b))
    }
}

/// The rig's patches as its block's state: each `stack/patch` id with its
/// chain, and the one to play first.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Patches {
    pub patches: Vec<(String, Chain)>,
    pub playing: String,
}

static CURRENT: Mutex<Option<Arc<RigControl>>> = Mutex::new(None);

/// The rig built last: the one playing.
pub fn current() -> Option<Arc<RigControl>> {
    CURRENT.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Every patch of `patches` built for `making`: the rig's processor and its
/// control (also kept as [`current`]). A block that can't be built fails
/// the rig, naming it.
pub fn build(patches: &Patches, making: Making) -> Result<(Arc<RigControl>, RigProcessor), String> {
    let format = Format {
        max_frames: making.max_frames,
        channels: 2,
        events: 256,
    };
    let mut built = Vec::new();
    let mut ids = Vec::new();
    let mut values = Vec::new();
    let mut bypass = Vec::new();
    let mut collect = Vec::new();
    for (id, chain) in &patches.patches {
        let mut stages = Vec::new();
        let mut patch_values = Vec::new();
        let mut patch_bypass = Vec::new();
        let mut block_ids = Vec::new();
        let mut collects = Vec::new();
        for block in chain.lanes.iter().flat_map(|layer| &layer.blocks) {
            let Made { processor, parameters, collect, .. } =
                effects::make(block, None, making).map_err(|why| format!("{id}: block {}: {why:?}", block.id))?;
            let first = |direction| {
                processor
                    .ports()
                    .iter()
                    .filter(|port| port.direction == direction)
                    .position(|port| port.kind == Kind::of::<Audio>())
            };
            let (Some(input), Some(output)) = (first(Direction::Input), first(Direction::Output)) else {
                return Err(format!("{id}: block {} takes no sound", block.id));
            };
            let block_values: Values = block.params.clone();
            parameters(&block_values);
            let off = Arc::new(AtomicBool::new(block.bypass));
            stages.push(Stage {
                buffers: processor::Rig::new(processor.as_ref(), &format),
                processor,
                input,
                output,
                bypass: off.clone(),
            });
            patch_values.push((block_values, parameters));
            patch_bypass.push(off);
            block_ids.push(block.id.clone());
            collects.push(collect);
        }
        built.push(Patch { stages });
        ids.push((id.clone(), block_ids));
        values.push(patch_values);
        bypass.push(patch_bypass);
        collect.push(Box::new(move || collects.iter().for_each(|collect| collect())) as effects::Collect);
    }
    if built.is_empty() {
        return Err("a rig with no patches".into());
    }
    let first = ids.iter().position(|(id, _)| *id == patches.playing).unwrap_or(0);
    let wanted = Arc::new(AtomicUsize::new(first));
    let peak = Arc::new(AtomicU32::new(0));
    let blocks = Arc::new(AtomicU64::new(0));
    let muted = Arc::new(AtomicBool::new(false));
    // A second's room: a tuner reading a few times a second keeps up.
    let (taps, ring) = rtrb::RingBuffer::new(making.rate.hz() as usize);
    let control = Arc::new(RigControl {
        wanted: wanted.clone(),
        patches: ids,
        values: Mutex::new(values),
        bypass,
        peak: peak.clone(),
        blocks: blocks.clone(),
        collect,
        muted: muted.clone(),
        heard: Mutex::new((ring, Vec::with_capacity(2 * TUNER_WINDOW))),
    });
    let hz = f64::from(making.rate.hz());
    let processor = RigProcessor {
        patches: built,
        playing: first,
        leaving: None,
        faded: 0,
        rung: 0,
        fade: ((FADE_MS / 1000.0 * hz) as u32).max(1),
        tail: (TAIL_SECONDS * hz) as u32,
        wanted,
        peak,
        blocks,
        playing_work: AudioBuffer::new(2, making.max_frames),
        leaving_work: AudioBuffer::new(2, making.max_frames),
        muted,
        level: 1.0,
        taps,
    };
    *CURRENT.lock().unwrap_or_else(PoisonError::into_inner) = Some(control.clone());
    Ok((control, processor))
}

/// The rig on the audio thread.
pub struct RigProcessor {
    patches: Vec<Patch>,
    playing: usize,
    /// The patch it switched from, ringing on.
    leaving: Option<usize>,
    /// Frames of the fade done.
    faded: u32,
    /// Frames the leaving patch has rung since the fade ended.
    rung: u32,
    fade: u32,
    tail: u32,
    wanted: Arc<AtomicUsize>,
    peak: Arc<AtomicU32>,
    blocks: Arc<AtomicU64>,
    playing_work: AudioBuffer,
    leaving_work: AudioBuffer,
    muted: Arc<AtomicBool>,
    /// The instrument's level into the chain now, fading to 0 or 1.
    level: f32,
    /// The instrument's first channel, for the tuner (dropped when full).
    taps: rtrb::Producer<f32>,
}

impl RigProcessor {
    /// The input's gain into the playing patch and into the leaving one at
    /// fade frame `at` (equal power).
    fn gains(&self, at: u32) -> (f32, f32) {
        let t = (f64::from(at.min(self.fade)) / f64::from(self.fade)) * std::f64::consts::FRAC_PI_2;
        (t.sin() as f32, t.cos() as f32)
    }
}

impl Processor for RigProcessor {
    fn name(&self) -> &'static str {
        "rig"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn never_ahead(&self) -> bool {
        true
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let frames = block.frames as usize;
        self.blocks.fetch_add(1, Relaxed);
        let wanted = self.wanted.load(Relaxed).min(self.patches.len() - 1);
        if wanted != self.playing {
            // A switch mid-fade starts again from the patch now playing.
            self.leaving = Some(self.playing);
            self.playing = wanted;
            self.faded = 0;
            self.rung = 0;
        }
        let Some(input) = inputs.get::<Audio>(0) else { return };
        let fading = self.faded < self.fade && self.leaving.is_some();
        for (work, leaving) in [(&mut self.playing_work, false), (&mut self.leaving_work, true)] {
            for n in 0..work.channels() {
                let from = input.channel(n.min(input.channels().saturating_sub(1)));
                work.channel_mut(n)[..frames].copy_from_slice(&from[..frames]);
            }
            let _ = leaving;
        }
        // The instrument for the tuner; then muted into the chain (or
        // back), with the fade.
        for &sample in &input.channel(0)[..frames] {
            if self.taps.push(sample).is_err() {
                break;
            }
        }
        let target = if self.muted.load(Relaxed) { 0.0 } else { 1.0 };
        if self.level != target || target == 0.0 {
            let step = 1.0 / self.fade as f32;
            for k in 0..frames {
                self.level = if target > self.level { (self.level + step).min(1.0) } else { (self.level - step).max(0.0) };
                for n in 0..2 {
                    self.playing_work.channel_mut(n)[k] *= self.level;
                    self.leaving_work.channel_mut(n)[k] *= self.level;
                }
            }
        }
        if fading {
            let start = self.faded;
            for n in 0..2 {
                for k in 0..frames {
                    let (into, out_of) = self.gains(start + k as u32);
                    self.playing_work.channel_mut(n)[k] *= into;
                    self.leaving_work.channel_mut(n)[k] *= out_of;
                }
            }
            self.faded = (start + block.frames).min(self.fade);
        } else {
            for n in 0..2 {
                self.leaving_work.channel_mut(n)[..frames].fill(0.0);
            }
        }
        self.patches[self.playing].run(block, &mut self.playing_work);
        let mut peak = 0.0f32;
        if let Some(leaving) = self.leaving {
            if leaving != self.playing {
                self.patches[leaving].run(block, &mut self.leaving_work);
                let ringing = (0..2).flat_map(|n| self.leaving_work.channel(n)[..frames].iter()).fold(0.0f32, |m, s| m.max(s.abs()));
                if !fading {
                    self.rung += block.frames;
                }
                if !fading && (ringing < QUIET || self.rung >= self.tail) {
                    self.leaving = None;
                }
            } else {
                self.leaving = None;
            }
        }
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        let ringing = self.leaving.is_some() || fading;
        for n in 0..out.channels() {
            let to = &mut out.channel_mut(n)[..frames];
            let n = n.min(1);
            for k in 0..frames {
                let sample = self.playing_work.channel(n)[k] + if ringing { self.leaving_work.channel(n)[k] } else { 0.0 };
                to[k] = sample;
                peak = peak.max(sample.abs());
            }
        }
        let _ = self.peak.fetch_max(peak.to_bits(), Relaxed);
    }
}

/// The parameters block `block` has (its contract: ids, names, ranges,
/// defaults), for a face to draw and edit; none for one the engine has no
/// contract for.
pub fn parameters_of(block: &signal::Block) -> Option<Vec<parameters::Parameter>> {
    effects::parameters_of(block)
}

/// The rig's track.
pub const TRACK: track::TrackId = track::TrackId(1);

impl crate::Engine {
    /// The rig on this engine's session: one track, "Rig", hearing input
    /// `channel` (the engine's, from 0) always, armed to monitor only (it
    /// never records), its chain the rig of `patches`. Waits for the graph
    /// to build it, up to two seconds.
    ///
    /// # Errors
    ///
    /// The project refused it, or the rig didn't build (its message).
    pub fn start_rig(&self, patches: &Patches, channel: u32) -> Result<Arc<RigControl>, String> {
        use project::{Project as _, ProjectAction};
        // A project chain's blocks are numbered.
        let mut block = signal::Block::signal("1", NAME);
        block.name = "Rig".into();
        block.state = Some(serde_json::to_string(patches).map_err(|why| why.to_string())?);
        let built_before = current().map(|control| Arc::as_ptr(&control));
        let actions: Vec<ProjectAction> = vec![
            track::TrackAction::AddTrack { track: track::Track::new(TRACK, "Rig") }.into(),
            ProjectAction::Mixer(mixer::MixerAction::SetInput { id: TRACK, input: Some(mixer::Input::Audio { channel }) }),
            ProjectAction::Mixer(mixer::MixerAction::SetRecord { id: TRACK, record: mixer::Record::MonitorOnly }),
            ProjectAction::Mixer(mixer::MixerAction::SetRecordArm { id: TRACK, armed: true }),
            ProjectAction::Mixer(mixer::MixerAction::SetMonitoring { id: TRACK, monitoring: mixer::Monitoring::On }),
            ProjectAction::Effects(effect_chains::EffectsAction {
                owner: effect_chains::Owner::Track(TRACK),
                action: signal::ChainAction::ReplaceChain { chain: signal::Chain::serial("Rig", vec![block]) },
            }),
        ];
        self.project.execute_all(actions).map_err(|why| format!("{why:?}"))?;
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            if let Some(control) = current().filter(|control| Some(Arc::as_ptr(control)) != built_before) {
                return Ok(control);
            }
            if std::time::Instant::now() > until {
                return Err("the rig wasn't built (see the engine's faults)".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(blocks: &[(&str, &str)]) -> Chain {
        Chain {
            name: "patch".into(),
            inputs: 2,
            outputs: 2,
            lanes: vec![signal::Layer {
                name: "Main".into(),
                input: vec![0, 1],
                output: 0,
                blocks: blocks.iter().map(|(id, kind)| signal::Block::signal(*id, *kind)).collect(),
                ..signal::Layer::default()
            }],
            macros: Vec::new(),
            bypass: false,
        }
    }

    fn making() -> Making {
        Making {
            rate: time::SampleRate::constant(48_000),
            max_frames: 128,
        }
    }

    /// Two patches of gain at different levels; a switch fades between
    /// them with no step: no sample moves further than the fade allows.
    #[test]
    fn a_switch_fades_with_no_step_and_lands_on_the_new_patch() {
        let patches = Patches {
            patches: vec![("a/1".into(), chain(&[("g", "eq")])), ("b/1".into(), chain(&[("g", "comp")]))],
            playing: "a/1".into(),
        };
        let (control, mut rig) = build(&patches, making()).expect("the rig builds");
        let format = Format { max_frames: 128, channels: 2, events: 256 };
        let mut buffers = processor::Rig::new(&rig, &format);
        let mut heard = Vec::new();
        for n in 0..40u64 {
            if n == 10 {
                assert!(control.play("b/1"));
            }
            let block = Block::new(n * 128, 128, making().rate);
            if let Some(input) = buffers.input::<Audio>(0) {
                for channel in input.channels_mut() {
                    channel[..128].fill(0.5);
                }
            }
            buffers.run(&mut rig, &block);
            heard.extend_from_slice(&buffers.output::<Audio>(0).unwrap().channel(0)[..128]);
        }
        assert_eq!(control.playing(), "b/1");
        // A steady input: the output never jumps by more than a fade's step.
        let step = heard.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(step < 0.01, "a step of {step}");
        assert!(heard.iter().all(|s| s.is_finite() && s.abs() < 2.0));
        assert!(control.take_peak() > 0.1, "the rig sounds");
    }

    /// The tuner's mute fades the instrument out of the chain (no step) and
    /// back; the tuner hears the instrument all along.
    #[test]
    fn the_input_mutes_with_a_fade_and_the_tuner_still_hears_it() {
        let patches = Patches {
            patches: vec![("a/1".into(), chain(&[("g", "eq")]))],
            playing: "a/1".into(),
        };
        let (control, mut rig) = build(&patches, making()).expect("the rig builds");
        let format = Format { max_frames: 128, channels: 2, events: 256 };
        let mut buffers = processor::Rig::new(&rig, &format);
        let mut heard = Vec::new();
        for n in 0..40u64 {
            if n == 10 {
                control.mute_input(true);
            }
            if let Some(input) = buffers.input::<Audio>(0) {
                for channel in input.channels_mut() {
                    channel[..128].fill(0.5);
                }
            }
            buffers.run(&mut rig, &Block::new(n * 128, 128, making().rate));
            heard.extend_from_slice(&buffers.output::<Audio>(0).unwrap().channel(0)[..128]);
        }
        let step = heard.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(step < 0.01, "a step of {step}");
        assert!(heard[heard.len() - 1].abs() < 1e-4, "silent into the chain");
        let tuned = control.heard();
        assert_eq!(tuned.len(), super::TUNER_WINDOW.min(40 * 128));
        assert!(tuned.iter().all(|s| *s == 0.5), "the tuner hears the instrument, muted or not");
    }

    #[test]
    fn bypass_and_values_reach_the_named_block_only() {
        let patches = Patches {
            patches: vec![("a/1".into(), chain(&[("comp", "comp"), ("eq", "eq")]))],
            playing: "a/1".into(),
        };
        let (control, _rig) = build(&patches, making()).expect("the rig builds");
        assert!(control.bypass("a/1", "eq", true));
        assert_eq!(control.bypassed("a/1", "eq"), Some(true));
        assert_eq!(control.bypassed("a/1", "comp"), Some(false));
        assert!(!control.bypass("a/1", "nope", true));
        assert!(!control.play("x/9"));
    }
}
