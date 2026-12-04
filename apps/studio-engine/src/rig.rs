//! Signal Live on this engine: a live rig is a track whose Signal fx
//! (`fts:signal`) holds the profile's patches (`signal::Patches`), run by
//! `signal-engine`'s patches, each patch's blocks made by this engine's
//! own registry (the effects a track's chain plays). Nothing beside the
//! engine's fx: the same live path a track's input takes, in the same
//! graph, on the engine's one audio device.
//!
//! The patches' control is kept by the engine that made them (no
//! process-wide rig), and a screen reaches it through the contract's
//! services (`signal_performance::LiveRig`, `FootController`, `RigFiles`).
//! A switch is the block's [`signal::PATCH`] value (automatable, a value
//! moved live) or the screen's direct call; either is an atomic.

use std::sync::{Arc, PoisonError};

use signal::Patches;
use signal_engine::patches::{MadeBlock, MakeBlock, PatchesControl};
use signal_performance::{DeviceHealth, FootController, LiveRig, RigError, RigFiles};

use crate::effects::{self, Made, Making, Unmade, Values};

/// The block kind `signal-live`'s sessions saved a rig as (its state the
/// same patches): still made, as a Signal fx with patches.
pub const NAME: &str = "rig";

/// The rig's track in a session of its own (beside a session's tracks, the
/// next number after them: [`rig_track`]).
pub const TRACK: track::TrackId = track::TrackId(1);

/// The highest [`signal::PATCH`] value: a MIDI value's range, so a patch
/// can be picked by a controller's message.
const LAST_PATCH: f64 = 127.0;

/// The patches `block` holds, if it's a Signal fx with patches (or a rig
/// saved by `signal-live`).
fn patches_of(block: &signal::Block) -> Option<Patches> {
    let signal = matches!(&block.kind, signal::BlockKind::Signal(kind) if kind == "signal" || kind == NAME);
    signal.then_some(())?;
    serde_json::from_str(block.state.as_deref()?).ok()
}

/// Whether `block` is a Signal fx holding patches.
pub(crate) fn holds_patches(block: &signal::Block) -> bool {
    patches_of(block).is_some()
}

/// A patches block's one value: which patch plays, by place.
pub(crate) fn patch_parameter() -> parameters::Parameter {
    parameters::Parameter { steps: parameters::Steps::Count(LAST_PATCH as u32 + 1), ..parameters::Parameter::new(signal::PATCH, "Patch", parameters::Unit::Number { decimals: 0 }, 0.0, LAST_PATCH, 0.0) }
}

/// The track the rig plays on in `state`: the one whose chain holds
/// patches already (true), else a new one numbered after every track there.
fn rig_track(state: &project::ProjectState) -> (track::TrackId, bool) {
    let holds_rig = |id: track::TrackId| {
        state
            .effects
            .chain(effect_chains::Owner::Track(id))
            .is_some_and(|chain| chain.lanes.iter().flat_map(|lane| &lane.blocks).any(holds_patches))
    };
    match state.tracks.all().iter().map(|track| track.id).find(|id| holds_rig(*id)) {
        Some(id) => (id, true),
        None => (state.tracks.all().iter().map(|track| track.id).max().map_or(TRACK, |last| track::TrackId(last.0 + 1)), false),
    }
}

/// The engine's registry, as a patch makes its blocks: each block made
/// alone, as a track's chain makes it.
fn make_block() -> MakeBlock {
    Arc::new(|block: &signal::Block, making: signal_engine::patches::Making| {
        let Made { processor, parameters, collect, .. } =
            effects::make(block, None, Making { rate: making.rate, max_frames: making.max_frames }).map_err(|why| why.to_string())?;
        Ok(MadeBlock {
            processor,
            // The latency a value asks for isn't compensated inside a patch.
            parameters: Box::new(move |values: &Values| {
                let _ = parameters(values);
            }),
            collect,
        })
    })
}

fn making_of(making: Making) -> signal_engine::patches::Making {
    signal_engine::patches::Making {
        rate: making.rate,
        max_frames: making.max_frames,
    }
}

/// The Signal fx with patches `block` made for `making`: its control, and
/// the effect for the graph, its [`signal::PATCH`] value (plain, or its
/// number 0 as a position) picking the patch.
pub(crate) fn make(block: &signal::Block, making: Making) -> Result<(Arc<PatchesControl>, Made), Unmade> {
    let failed = |why: String| Unmade::Failed { id: "fts:signal".into(), why };
    let patches = patches_of(block).ok_or_else(|| failed("its state holds no patches".into()))?;
    let (control, processor) = signal_engine::patches::build(&patches, making_of(making), make_block()).map_err(|why| failed(why.to_string()))?;
    let picks = control.clone();
    let parameter = patch_parameter();
    Ok((control, Made {
        processor: Box::new(processor),
        parameters: Box::new(move |values: &Values| {
            let plain = values
                .get(signal::PATCH)
                .copied()
                .or_else(|| values.get("0").map(|position| parameter.plain(parameters::Normalized::new(*position))));
            if let Some(at) = plain.and_then(|value| patches.picked(value)) {
                picks.play_at(at);
            }
            None
        }),
        most_latency: 0,
        collect: Box::new(|| {}),
        instance: None,
    }))
}

/// The patches of `patches` built for `making` as the engine builds them,
/// alone (for a test that drives them by hand).
///
/// # Errors
///
/// No patches, or a block that couldn't be built.
pub fn build(patches: &Patches, making: Making) -> Result<(Arc<PatchesControl>, signal_engine::patches::PatchesProcessor), RigError> {
    signal_engine::patches::build(patches, making_of(making), make_block()).map_err(RigError::from)
}

/// The parameters block `block` has (its contract: ids, names, ranges,
/// defaults), for a face to draw and edit; none for one the engine has no
/// contract for.
pub fn parameters_of(block: &signal::Block) -> Option<Vec<parameters::Parameter>> {
    effects::parameters_of(block)
}

/// The rig as a screen reaches it: its control, and the engine's device.
struct EngineRig {
    control: Arc<PatchesControl>,
    engine: std::sync::Weak<crate::Engine>,
    rate: u32,
}

impl LiveRig for EngineRig {
    fn patches(&self) -> Vec<String> {
        self.control.patches()
    }
    fn play(&self, id: &str) -> bool {
        self.control.play(id)
    }
    fn playing(&self) -> String {
        self.control.playing()
    }
    fn set(&self, patch: &str, block: &str, parameter: &str, value: f64) -> bool {
        self.control.set(patch, block, parameter, value)
    }
    fn bypass(&self, patch: &str, block: &str, bypass: bool) -> bool {
        self.control.bypass(patch, block, bypass)
    }
    fn bypassed(&self, patch: &str, block: &str) -> Option<bool> {
        self.control.bypassed(patch, block)
    }
    fn take_peak(&self) -> f32 {
        self.control.take_peak()
    }
    fn mute_input(&self, muted: bool) {
        self.control.mute_input(muted);
    }
    fn heard(&self) -> Vec<f32> {
        self.control.heard()
    }
    fn replace_patch(&self, id: &str, chain: &signal::Chain) -> Result<(), RigError> {
        self.control.replace_patch(id, chain).map_err(RigError::from)
    }
    fn parameters_of(&self, block: &signal::Block) -> Option<Vec<parameters::Parameter>> {
        parameters_of(block)
    }
    fn health(&self) -> DeviceHealth {
        let Some(engine) = self.engine.upgrade() else { return DeviceHealth::default() };
        let status = engine.device_status();
        DeviceHealth {
            xruns: status.xruns,
            input_dropped: status.input_dropped,
            round_trip_frames: status.latency.input_frames + status.latency.output_frames,
        }
    }
    fn rate(&self) -> u32 {
        self.rate
    }
}

/// The rig's files under Signal's home `home`, the profile saved to
/// `profile` (`signal-performance-store`).
#[must_use]
pub fn files(home: &std::path::Path, profile: std::path::PathBuf) -> Arc<dyn RigFiles> {
    Arc::new(signal_performance_store::Files::under(home.to_owned(), profile))
}

/// Profile `name` from Signal's home `home`, as `signal-live` opened it:
/// its path, and the profile (the starter saved there when there's none;
/// one that doesn't read kept aside, never overwritten).
#[must_use]
pub fn open_profile(home: &std::path::Path, name: &str) -> (std::path::PathBuf, signal_performance::Profile) {
    let path = signal_performance_store::profile_path_in(home, name);
    let profile = signal_performance_store::open_profile(&path, signal_performance_store::starter_in(home));
    (path, profile)
}

/// The machine's rig setup from Signal's home `home` (saved once when there
/// was none).
#[must_use]
pub fn open_setup(home: &std::path::Path) -> signal_performance::setup::Setup {
    signal_performance_store::open_setup(&signal_performance_store::setup_path_in(home))
}

/// The starter profile, its captures under Signal's home.
#[must_use]
pub fn starter() -> signal_performance::Profile {
    signal_performance_store::starter()
}

/// The starter profile, its captures under Signal's home `home`.
#[must_use]
pub fn starter_in(home: &std::path::Path) -> signal_performance::Profile {
    signal_performance_store::starter_in(home)
}

impl crate::Engine {
    /// The rig on this engine's session: a track called `name` ([`TRACK`] in
    /// a session of its own, else after the session's tracks; the one whose
    /// Signal fx holds patches already, when there is one), hearing input
    /// `channel` (the engine's, from 0) always, armed to monitor only (it
    /// never records), its fx one Signal block holding `patches`. Waits for
    /// the graph to make it, up to two seconds.
    ///
    /// # Errors
    ///
    /// The project refused it, or the rig didn't build.
    pub fn start_rig(self: &Arc<Self>, name: &str, patches: &Patches, channel: u32) -> Result<Arc<dyn LiveRig>, RigError> {
        use project::{Project as _, ProjectAction};
        let not_started = |why: String| RigError::NotStarted { why };
        // A project chain's blocks are numbered.
        let mut block = signal::Block::signal("1", "signal");
        block.name = "Signal".into();
        block.state = Some(serde_json::to_string(patches).map_err(|why| not_started(why.to_string()))?);
        let built_before = self.rig().map(|control| Arc::as_ptr(&control));
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).rig_unmade = None;
        let state = self.project.state();
        let (track, exists) = rig_track(&state);
        let chain = signal::Chain::serial(name, vec![block]);
        let rate = self.mix.lock().unwrap_or_else(PoisonError::into_inner).rate.hz();
        // The same rig again: nothing to build, the one playing is it.
        if exists
            && state.effects.chain(effect_chains::Owner::Track(track)) == Some(&chain)
            && let Some(control) = self.rig()
        {
            return Ok(Arc::new(EngineRig { control, engine: Arc::downgrade(self), rate }));
        }
        let mut actions: Vec<ProjectAction> = Vec::new();
        if !exists {
            actions.push(track::TrackAction::AddTrack { track: track::Track::new(track, name) }.into());
        }
        actions.extend([
            ProjectAction::Mixer(mixer::MixerAction::SetInput { id: track, input: Some(mixer::Input::Audio { channel }) }),
            ProjectAction::Mixer(mixer::MixerAction::SetRecord { id: track, record: mixer::Record::MonitorOnly }),
            ProjectAction::Mixer(mixer::MixerAction::SetRecordArm { id: track, armed: true }),
            ProjectAction::Mixer(mixer::MixerAction::SetMonitoring { id: track, monitoring: mixer::Monitoring::On }),
            ProjectAction::Effects(effect_chains::EffectsAction {
                owner: effect_chains::Owner::Track(track),
                action: signal::ChainAction::ReplaceChain { chain },
            }),
        ]);
        self.project.execute_all(actions).map_err(|why| not_started(format!("{why:?}")))?;
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            if let Some(control) = self.rig().filter(|control| Some(Arc::as_ptr(control)) != built_before) {
                return Ok(Arc::new(EngineRig { control, engine: Arc::downgrade(self), rate }));
            }
            // A block of a patch that couldn't be made fails the rig, named.
            if let Some(why) = self.mix.lock().unwrap_or_else(PoisonError::into_inner).rig_unmade.clone() {
                return Err(not_started(why));
            }
            if std::time::Instant::now() > until {
                return Err(not_started(self.graph_fault().unwrap_or_else(|| "the graph didn't build it in two seconds".into())));
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// The patches this engine's graph made last, if it has some.
    pub fn rig(&self) -> Option<Arc<PatchesControl>> {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).rig.clone()
    }

    /// The foot controller `controller` listened for through this engine's
    /// MIDI ports (opened now if they aren't). `None`: the computer's MIDI
    /// wouldn't open.
    pub fn listen_footswitch(&self, controller: signal_performance::setup::Controller) -> Option<Arc<dyn FootController>> {
        if self.midi_ports().is_none()
            && let Err(why) = self.open_system_midi()
        {
            tracing::warn!(%why, "the foot controller can't be heard: MIDI didn't open");
            return None;
        }
        let ports = self.midi_ports()?;
        crate::parts::footswitch::listen(ports, controller).map(|footswitch| Arc::new(footswitch) as Arc<dyn FootController>)
    }
}

/// Signal's home: where the profiles, the setup, the captures and the
/// presets are (`~/Library/Application Support/Signal/Studio`).
#[must_use]
pub fn home() -> std::path::PathBuf {
    signal_performance_store::home()
}

/// The rig setup to play through: the saved one when its interface is
/// plugged in, else the first saved one whose interface is, else the saved
/// one anyway (as `signal-live` chose). A device's name matches by part,
/// any case.
#[must_use]
pub fn choose_interface(setup: &signal_performance::setup::Setup) -> signal_performance::setup::RigSetup {
    let (outputs, _) = sound_card::device_names();
    let present = |rig: &&signal_performance::setup::RigSetup| {
        let part = rig.device.to_lowercase();
        outputs.iter().any(|name| name.to_lowercase().contains(&part))
    };
    setup
        .rigs
        .get(setup.rig_index)
        .filter(present)
        .or_else(|| setup.rigs.iter().find(present))
        .or_else(|| setup.rigs.get(setup.rig_index))
        .cloned()
        .unwrap_or_default()
}

/// `config` playing through `rig`'s interface: its device, its input
/// channel as the engine's first input, its outputs, block and rate (a
/// block or rate of 0 is 128 frames, 48 kHz). The device chosen is held for
/// the process, as the engine's sound card choice is.
#[must_use]
pub fn on_interface(config: crate::Config, rig: &signal_performance::setup::RigSetup) -> crate::Config {
    let choice: &'static sound_card::Choice = Box::leak(Box::new(sound_card::Choice {
        output: rig.device.clone(),
        input: String::new(),
        input_from: rig.input_channel,
        output_at: rig.output_channels.0,
    }));
    crate::Config {
        block_frames: if rig.buffer == 0 { 128 } else { rig.buffer },
        rate: time::SampleRate::constant(if rig.rate == 0 { 48_000 } else { rig.rate }),
        inputs: 2,
        sound_card: Some(choice),
        ..config
    }
}
