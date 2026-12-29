//! Signal Live on this engine: a live rig is a track whose Signal fx
//! (`fts:signal`) holds the profile's patches (`signal::Patches`), run by
//! `signal-engine`'s patches, each patch's blocks made by this engine's
//! own registry (the effects a track's chain plays). The patches are the
//! app's Signal (`BuiltIns::patches`; `studio_assembly::signal` for
//! Studio); Signal's home and files are the app's too
//! (`studio_assembly::rig`). Nothing beside the
//! engine's fx: the same live path a track's input takes, in the same
//! graph, on the engine's one audio device.
//!
//! **The session holds the whole profile** on the track's Signal fx (its
//! state, as JSON): loaded from the library ([`crate::Engine::load_profile`],
//! a copy), it opens, plays, edits, undoes and syncs with no library there.
//! An edit of it is the block's state replaced; the engine follows it live
//! ([`follow_state`]): a value or a bypass goes to the running patch, a
//! patch whose blocks changed is built again and swapped in with the fade,
//! and nothing is made again. A state holding patches alone (written
//! before, or by `signal-live`) still plays.
//!
//! Each track's patches are kept on their effect node (no process-wide
//! rig), and a screen reaches them through the contract's services
//! (`signal_performance::LiveRig`, `FootController`, `RigFiles`). A switch
//! is the block's [`signal::PATCH`] value (automatable, a value moved live)
//! or the screen's direct call; either is an atomic.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering::Relaxed},
};

use effect_making::{LivePatches, MakeBlock};
use project::Project as _;
use signal::{Chain, Patches, PatchesError};
use signal_performance::{DeviceHealth, FootController, LiveRig, Profile, RigError};
use track::TrackId;

use crate::effects::{self, BuiltInsRef, Made, Making, Unmade, Values};

/// The block kind `signal-live`'s sessions saved a rig as (its state the
/// same patches): still made, as a Signal fx with patches.
pub const NAME: &str = "rig";

/// The rig's track in a session of its own (beside a session's tracks, the
/// next number after them: [`rig_track`]).
pub const TRACK: track::TrackId = track::TrackId(1);

const LAST_PATCH: f64 = signal::LAST_PATCH;

/// Whether `block` is a Signal fx (or a rig `signal-live` saved).
fn is_signal(block: &signal::Block) -> bool {
    matches!(&block.kind, signal::BlockKind::Signal(kind) if kind == "signal" || kind == NAME)
}

/// A Signal fx's state read as a whole profile, if it is one (valid).
fn profile_in(state: &str) -> Option<Profile> {
    let profile: Profile = serde_json::from_str(state).ok()?;
    profile.validate().ok().map(|()| profile)
}

/// The patches a Signal fx's state holds: a profile's, or patches alone.
fn patches_in(state: Option<&str>) -> Option<Patches> {
    let state = state?;
    profile_in(state)
        .map(|profile| profile.rig_patches())
        .or_else(|| serde_json::from_str(state).ok())
}

/// The profile `block` holds, if it's a Signal fx holding a whole one.
#[must_use]
pub fn profile_of(block: &signal::Block) -> Option<Profile> {
    is_signal(block).then(|| profile_in(block.state.as_deref()?)).flatten()
}

/// The patches `block` holds, if it's a Signal fx with patches (a profile,
/// patches alone, or a rig saved by `signal-live`).
pub(crate) fn patches_of(block: &signal::Block) -> Option<Patches> {
    is_signal(block).then(|| patches_in(block.state.as_deref())).flatten()
}

/// Whether a rig's state `new` keeps `old`'s patches (the same ids, in
/// order): then it's followed live, not made again.
pub(crate) fn same_patches(old: Option<&str>, new: Option<&str>) -> bool {
    let ids = |state| patches_in(state).map(|patches| patches.patches.into_iter().map(|(id, _)| id).collect::<Vec<_>>());
    matches!((ids(old), ids(new)), (Some(old), Some(new)) if old == new)
}

/// Two chains the same but for their blocks' values, bypass and views, the
/// macros' positions and which notes each layer plays: a change that goes to
/// the running patch as it is (a view changes nothing in it). Of the macros
/// only what something has to run for counts: one that writes its values has
/// written them, and another colour or place on the page is not heard.
fn same_but_values(a: &Chain, b: &Chain) -> bool {
    let bare = |chain: &Chain| {
        let mut chain = chain.clone().without_views().with_running_macros();
        for knob in &mut chain.macros {
            *knob = signal::Macro {
                name: std::mem::take(&mut knob.name),
                targets: std::mem::take(&mut knob.targets),
                ..signal::Macro::default()
            };
        }
        chain.lanes.iter_mut().for_each(|lane| lane.notes = signal::Notes::default());
        for block in chain.lanes.iter_mut().flat_map(|lane| lane.blocks.iter_mut()) {
            block.params.clear();
            block.bypass = false;
        }
        chain
    };
    bare(a) == bare(b)
}

/// Whether a block of `now` leaves unsaid a value `was` said.
fn takes_a_value_off(was: &Chain, now: &Chain) -> bool {
    let blocks = |chain: &Chain| chain.lanes.iter().flat_map(|lane| lane.blocks.clone()).collect::<Vec<_>>();
    blocks(was)
        .iter()
        .zip(&blocks(now))
        .any(|(was, now)| was.params.keys().any(|key| !now.params.contains_key(key)))
}

/// A rig's state edited from `old` to `new`, followed by its running
/// patches: each value or bypass that changed set on its block, the notes a
/// layer plays set on the layer (a held key goes on), a patch whose blocks changed built again and swapped in with the fade. False
/// when a swap waits for the audio side (follow again later). So is one
/// with a value taken off a block (an undo): the block's default is its
/// maker's to say.
pub(crate) fn follow_state(control: &dyn LivePatches, old: Option<&str>, new: Option<&str>) -> bool {
    let (Some(old), Some(new)) = (patches_in(old), patches_in(new)) else {
        return true;
    };
    let mut done = true;
    for ((id, was), (_, now)) in old.patches.iter().zip(&new.patches) {
        if was == now {
            continue;
        }
        if same_but_values(was, now) && !takes_a_value_off(was, now) {
            let blocks = |chain: &Chain| chain.lanes.iter().flat_map(|lane| lane.blocks.clone()).collect::<Vec<_>>();
            for (before, after) in blocks(was).iter().zip(blocks(now)) {
                for (key, value) in &after.params {
                    if before.params.get(key) != Some(value) {
                        control.set(id, &after.id, key, *value);
                    }
                }
                if before.bypass != after.bypass {
                    control.bypass(id, &after.id, after.bypass);
                }
            }
            for (_, after) in was
                .lanes
                .iter()
                .zip(&now.lanes)
                .filter(|(before, after)| before.notes != after.notes)
            {
                match control.set_notes(id, &after.name, &after.notes) {
                    Ok(()) => {}
                    Err(PatchesError::Busy) => done = false,
                    Err(why) => tracing::warn!(%id, layer = %after.name, %why, "a layer's notes weren't changed"),
                }
            }
            continue;
        }
        match control.replace_patch(id, now) {
            Ok(()) => {}
            Err(PatchesError::Busy) => done = false,
            Err(why) => tracing::warn!(%id, %why, "a patch edited couldn't be built: the one playing stays"),
        }
    }
    done
}

/// The longest a rig is waited for, frames: what its slot's dry sound has
/// room for (a third of a second at 48 kHz, as `signal-engine` lines up).
const MOST_HELD_BACK: u32 = 16_383;

/// Whether `block` is a Signal fx holding patches.
pub(crate) fn holds_patches(block: &signal::Block) -> bool {
    patches_of(block).is_some()
}

/// A patches block's one value: which patch plays, by place.
pub(crate) fn patch_parameter() -> parameters::Parameter {
    parameters::Parameter {
        steps: parameters::Steps::Count(LAST_PATCH as u32 + 1),
        ..parameters::Parameter::new(
            signal::PATCH,
            "Patch",
            parameters::Unit::Number { decimals: 0 },
            0.0,
            LAST_PATCH,
            0.0,
        )
    }
}

/// The track the rig plays on in `state`: the one whose chain holds
/// patches already (true), else a new one numbered after every track there.
fn rig_track(state: &project::ProjectState) -> (TrackId, bool) {
    let holds_rig = |id: track::TrackId| {
        state
            .effects
            .chain(effect_chains::Owner::Track(id))
            .is_some_and(|chain| chain.lanes.iter().flat_map(|lane| &lane.blocks).any(holds_patches))
    };
    match state.tracks.all().iter().map(|track| track.id).find(|id| holds_rig(*id)) {
        Some(id) => (id, true),
        None => (
            state
                .tracks
                .all()
                .iter()
                .map(|track| track.id)
                .max()
                .map_or(TRACK, |last| track::TrackId(last.0 + 1)),
            false,
        ),
    }
}

/// The engine's registry, as a patch makes its blocks: each block made
/// alone, as a track's chain makes it (`built_ins`: the app's).
#[must_use]
pub fn make_block(built_ins: BuiltInsRef) -> MakeBlock {
    Arc::new(move |block: &signal::Block, making: Making| {
        // The module and phase it's drawn in say nothing of how it sounds; a
        // track's chain reads them, and would make it another way.
        let block = &signal::Block {
            module: None,
            phase: None,
            ..block.clone()
        };
        let made = effects::make(block, &built_ins, None, making);
        // A capture not on this machine: the amp passes its input through,
        // so the rest of the rig still plays.
        if made.is_err() && missing_capture(block) {
            tracing::warn!(block = %block.id, capture = block.state.as_deref().unwrap_or(""), "the capture isn't on this machine; the block passes through");
            return Ok(Made {
                compressor_meters: None,
                feeds: None,
                processor: effects::unavailable(project_graph::Takes::Audio, false),
                parameters: Box::new(|_: &Values| None),
                most_latency: 0,
                collect: Box::new(|| {}),
                chords: None,
                state: None,
                strike: None,
                instance: None,
            });
        }
        made
    })
}

/// Whether `block` plays from a file that isn't here: a NAM capture, an
/// amp's capture or cabinet, a cabinet's or a reverb's impulse response.
fn missing_capture(block: &signal::Block) -> bool {
    let gone = |path: &str| !std::path::Path::new(path).exists();
    let state = block.state.as_deref();
    let state_gone = match &block.kind {
        signal::BlockKind::Signal(kind) if kind == "nam" => state.is_none_or(gone),
        signal::BlockKind::Signal(kind) if kind == "amp-sim" => state
            .and_then(|text| serde_json::from_str::<amp_sim::Rig>(text).ok())
            .is_some_and(|rig| gone(&rig.amp) || rig.cab.as_deref().is_some_and(gone)),
        _ => false,
    };
    state_gone || block.asset.as_ref().is_some_and(|asset| gone(&asset.path))
}

/// A rig's patches as its track plays them: those its recorded parts play
/// through, in time with the tracks beside it, and, while somebody plays
/// live over such a part, a copy they are heard through at once
/// (`parts::mix::monitor`). What is done to the rig is done to both; what it
/// says is what the person playing hears.
pub(crate) struct RigPatches {
    own: Arc<dyn LivePatches>,
    live: Mutex<Option<Arc<dyn LivePatches>>>,
    /// The instrument is muted into it (the tuner's): a copy starts so.
    muted: AtomicBool,
}

impl RigPatches {
    fn live(&self) -> Option<Arc<dyn LivePatches>> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Somebody plays live through a copy of their own, or no more.
    pub(crate) fn let_live_go(&self) {
        *self.live.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// The copy somebody plays live through, as the rig is now: never lined
    /// up, so never later than its patch.
    pub(crate) fn play_live(&self, block: &signal::Block, built_ins: &BuiltInsRef, making: Making) -> Result<Made, Unmade> {
        let patches = self.own.now().or_else(|| patches_of(block)).ok_or_else(no_patches)?;
        let (control, processor) = built_ins
            .patches(&patches, making, make_block(built_ins.clone()))
            .map_err(|why| unmade(why.to_string()))?;
        control.mute_input(self.muted.load(Relaxed));
        *self.live.lock().unwrap_or_else(PoisonError::into_inner) = Some(control);
        // Its patch is picked, and what it's done with freed, with the rig's own.
        Ok(Made {
            compressor_meters: None,
            feeds: None,
            processor,
            parameters: Box::new(|_: &Values| None),
            most_latency: 0,
            collect: Box::new(|| {}),
            chords: None,
            state: None,
            strike: None,
            instance: None,
        })
    }

    /// `act` on the rig's own patches, and on the live copy.
    fn both<T>(&self, act: impl Fn(&dyn LivePatches) -> T) -> (T, Option<T>) {
        (act(self.own.as_ref()), self.live().map(|live| act(live.as_ref())))
    }

    /// What the person playing hears says it: the live copy, if there's one.
    fn heard_through(&self) -> Arc<dyn LivePatches> {
        self.live().unwrap_or_else(|| self.own.clone())
    }
}

impl LivePatches for RigPatches {
    fn patches(&self) -> Vec<String> {
        self.own.patches()
    }
    fn play(&self, id: &str) -> bool {
        self.both(|rig| rig.play(id)).0
    }
    fn play_at(&self, at: usize) -> bool {
        self.both(|rig| rig.play_at(at)).0
    }
    fn playing(&self) -> String {
        self.heard_through().playing()
    }
    fn set(&self, patch: &str, block: &str, parameter: &str, value: f64) -> bool {
        self.both(|rig| rig.set(patch, block, parameter, value)).0
    }
    fn bypass(&self, patch: &str, block: &str, bypass: bool) -> bool {
        self.both(|rig| rig.bypass(patch, block, bypass)).0
    }
    fn bypassed(&self, patch: &str, block: &str) -> Option<bool> {
        self.own.bypassed(patch, block)
    }
    fn set_notes(&self, patch: &str, layer: &str, notes: &signal::Notes) -> Result<(), PatchesError> {
        let (own, live) = self.both(|rig| rig.set_notes(patch, layer, notes));
        own.and(live.unwrap_or(Ok(())))
    }
    fn take_peak(&self) -> f32 {
        let (own, live) = self.both(|rig| rig.take_peak());
        own.max(live.unwrap_or(0.0))
    }
    fn latency(&self) -> u32 {
        self.heard_through().latency()
    }
    fn holds_back(&self) -> u32 {
        self.own.holds_back()
    }
    fn line_up(&self, on: bool) {
        self.own.line_up(on);
    }
    fn now(&self) -> Option<Patches> {
        self.own.now()
    }
    fn blocks(&self) -> u64 {
        self.heard_through().blocks()
    }
    fn mute_input(&self, muted: bool) {
        self.muted.store(muted, Relaxed);
        self.both(|rig| rig.mute_input(muted));
    }
    fn heard(&self) -> Vec<f32> {
        self.heard_through().heard()
    }
    fn has_stale(&self) -> bool {
        let (own, live) = self.both(|rig| rig.has_stale());
        own || live == Some(true)
    }
    fn freshen(&self) {
        self.both(|rig| rig.freshen());
    }
    fn replace_patch(&self, id: &str, chain: &signal::Chain) -> Result<(), PatchesError> {
        let (own, live) = self.both(|rig| rig.replace_patch(id, chain));
        own.and(live.unwrap_or(Ok(())))
    }
    fn panic(&self, patches: &[(String, signal::Chain)]) -> Result<(), PatchesError> {
        let (own, live) = self.both(|rig| rig.panic(patches));
        own.and(live.unwrap_or(Ok(())))
    }
}

fn unmade(why: String) -> Unmade {
    Unmade::Failed {
        id: "fts:signal".into(),
        why,
    }
}

fn no_patches() -> Unmade {
    unmade("its state holds no patches".into())
}

/// The Signal fx with patches `block` made for `making`: its control, and
/// the effect for the graph, its [`signal::PATCH`] value (plain, or its
/// number 0 as a position) picking the patch. It is lined up
/// ([`LivePatches::line_up`]): how late it says it is, the graph waits.
pub(crate) fn make(block: &signal::Block, built_ins: &BuiltInsRef, making: Making) -> Result<(Arc<RigPatches>, Made), Unmade> {
    let patches = patches_of(block).ok_or_else(no_patches)?;
    let (own, processor) = built_ins
        .patches(&patches, making, make_block(built_ins.clone()))
        .map_err(|why| unmade(why.to_string()))?;
    own.line_up(true);
    let control = Arc::new(RigPatches {
        own,
        live: Mutex::new(None),
        muted: AtomicBool::new(false),
    });
    let picks = control.clone();
    let stale: Arc<dyn LivePatches> = control.clone();
    let parameter = patch_parameter();
    Ok((
        control,
        Made {
            compressor_meters: None,
            feeds: None,
            processor,
            parameters: Box::new(move |values: &Values| {
                let plain = values.get(signal::PATCH).copied().or_else(|| {
                    values
                        .get("0")
                        .map(|position| parameter.plain(parameters::Normalized::new(*position)))
                });
                if let Some(at) = plain.and_then(|value| patches.picked(value)) {
                    picks.play_at(at);
                }
                Some(picks.holds_back())
            }),
            most_latency: MOST_HELD_BACK,
            collect: Box::new(move || freshen(&stale)),
            chords: None,
            state: None,
            strike: None,
            instance: None,
        },
    ))
}

/// The patches cut off mid-tail built again, on a thread of their own (a
/// patch's captures take a while to read).
fn freshen(control: &Arc<dyn LivePatches>) {
    if !control.has_stale() {
        return;
    }
    let control = control.clone();
    if let Err(why) = std::thread::Builder::new()
        .name("rig-freshen".to_owned())
        .spawn(move || control.freshen())
    {
        tracing::warn!(%why, "patches cut off keep what rang in them");
    }
}

/// The parameters block `block` has (its contract: ids, names, ranges,
/// defaults), for a face to draw and edit; none for one the engine has no
/// contract for (`built_ins`: the app's built-in effects).
pub fn parameters_of(block: &signal::Block, built_ins: &BuiltInsRef) -> Option<Vec<parameters::Parameter>> {
    effects::parameters_of(block, built_ins)
}

/// The rig on a track as a screen reaches it: that track's patches (as the
/// graph has them now: an edit that rebuilt them is followed), and the
/// engine's device.
struct EngineRig {
    track: TrackId,
    engine: Arc<crate::Engine>,
    rate: u32,
}

impl EngineRig {
    fn control(&self) -> Option<Arc<dyn LivePatches>> {
        self.engine.rig_on(self.track)
    }
}

impl LiveRig for EngineRig {
    fn patches(&self) -> Vec<String> {
        self.control().map(|control| control.patches()).unwrap_or_default()
    }
    fn play(&self, id: &str) -> bool {
        self.control().is_some_and(|control| control.play(id))
    }
    fn playing(&self) -> String {
        self.control().map(|control| control.playing()).unwrap_or_default()
    }
    fn set(&self, patch: &str, block: &str, parameter: &str, value: f64) -> bool {
        self.control().is_some_and(|control| control.set(patch, block, parameter, value))
    }
    fn bypass(&self, patch: &str, block: &str, bypass: bool) -> bool {
        self.control().is_some_and(|control| control.bypass(patch, block, bypass))
    }
    fn bypassed(&self, patch: &str, block: &str) -> Option<bool> {
        self.control()?.bypassed(patch, block)
    }
    fn set_notes(&self, patch: &str, layer: &str, notes: &signal::Notes) -> Result<(), RigError> {
        self.control()
            .ok_or_else(|| RigError::NotStarted {
                why: "the track holds no patches".into(),
            })?
            .set_notes(patch, layer, notes)
            .map_err(RigError::from)
    }
    fn take_peak(&self) -> f32 {
        self.control().map_or(0.0, |control| control.take_peak())
    }
    fn mute_input(&self, muted: bool) {
        if let Some(control) = self.control() {
            control.mute_input(muted);
        }
    }
    fn heard(&self) -> Vec<f32> {
        self.control().map(|control| control.heard()).unwrap_or_default()
    }
    fn replace_patch(&self, id: &str, chain: &signal::Chain) -> Result<(), RigError> {
        self.control()
            .ok_or_else(|| RigError::NotStarted {
                why: "the track holds no patches".into(),
            })?
            .replace_patch(id, chain)
            .map_err(RigError::from)
    }
    fn panic(&self, patches: &[(String, signal::Chain)]) -> Result<(), RigError> {
        self.control()
            .ok_or_else(|| RigError::NotStarted {
                why: "the track holds no patches".into(),
            })?
            .panic(patches)
            .map_err(RigError::from)
    }
    fn parameters_of(&self, block: &signal::Block) -> Option<Vec<parameters::Parameter>> {
        parameters_of(block, &self.engine.built_ins())
    }
    fn health(&self) -> DeviceHealth {
        // Asked for every so often: when patches cut off mid-tail are made
        // fresh.
        let control = self.control();
        if let Some(control) = &control {
            freshen(control);
        }
        let status = self.engine.device_status();
        DeviceHealth {
            xruns: status.xruns,
            input_dropped: status.input_dropped,
            round_trip_frames: status.latency.input_frames + status.latency.output_frames + self.engine.monitored_late(self.track),
        }
    }
    fn rate(&self) -> u32 {
        self.rate
    }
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
        let state = serde_json::to_string(patches).map_err(|why| RigError::NotStarted { why: why.to_string() })?;
        self.place_rig(name, state, None, channel).map(|(_, rig)| rig)
    }

    /// `profile` loaded from the library onto `track` (none: the track that
    /// holds a rig already, else a new one named after the profile): copied
    /// whole into the track's Signal fx, so the session holds it from now
    /// on. The track hears input `channel` and monitors it, as
    /// [`Self::start_rig`] says.
    ///
    /// # Errors
    ///
    /// The project refused it, or a block of a patch couldn't be made.
    pub fn load_profile(
        self: &Arc<Self>,
        profile: &Profile,
        track: Option<TrackId>,
        channel: u32,
    ) -> Result<(TrackId, Arc<dyn LiveRig>), RigError> {
        let state = serde_json::to_string(profile).map_err(|why| RigError::NotStarted { why: why.to_string() })?;
        self.place_rig(&profile.name, state, track, channel)
    }

    fn place_rig(
        self: &Arc<Self>,
        name: &str,
        state: String,
        track: Option<TrackId>,
        channel: u32,
    ) -> Result<(TrackId, Arc<dyn LiveRig>), RigError> {
        use project::ProjectAction;
        let not_started = |why: String| RigError::NotStarted { why };
        let project = self.project.state();
        let (track, exists) = match track {
            Some(track) => (track, project.tracks.get(track).is_some()),
            None => rig_track(&project),
        };
        // A project chain's blocks are numbered, uniquely across the
        // project: the track's own rig keeps its number, a new one takes
        // the next.
        let own = project
            .effects
            .chain(effect_chains::Owner::Track(track))
            .and_then(|chain| {
                chain
                    .lanes
                    .iter()
                    .flat_map(|lane| &lane.blocks)
                    .find(|block| patches_of(block).is_some())
            })
            .map(|block| block.id.clone());
        let next = || {
            let last = project
                .effects
                .chains()
                .iter()
                .flat_map(|owned| owned.chain.lanes.iter().flat_map(|lane| &lane.blocks))
                .filter_map(|block| block.id.parse::<u64>().ok())
                .max();
            last.map_or(1, |last| last + 1).to_string()
        };
        let mut block = signal::Block::signal(own.unwrap_or_else(next), "signal");
        block.name = "Signal".into();
        block.state = Some(state);
        let built_before = self.rig_on(track).map(|control| Arc::as_ptr(&control).cast::<()>());
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).rig_unmade = None;
        let chain = signal::Chain::serial(name, vec![block]);
        let rate = self.mix.lock().unwrap_or_else(PoisonError::into_inner).rate.hz();
        let rig = |engine: &Arc<Self>| -> (TrackId, Arc<dyn LiveRig>) {
            (
                track,
                Arc::new(EngineRig {
                    track,
                    engine: engine.clone(),
                    rate,
                }),
            )
        };
        // The same rig again: nothing to build, the one playing is it.
        if exists && project.effects.chain(effect_chains::Owner::Track(track)) == Some(&chain) && built_before.is_some() {
            return Ok(rig(self));
        }
        let mut actions: Vec<ProjectAction> = Vec::new();
        if !exists {
            actions.push(
                track::TrackAction::AddTrack {
                    track: track::Track::new(track, name),
                }
                .into(),
            );
        }
        actions.extend([
            ProjectAction::Mixer(mixer::MixerAction::SetInput {
                id: track,
                input: Some(mixer::Input::Audio { channel }),
                port: None,
            }),
            ProjectAction::Mixer(mixer::MixerAction::SetRecord {
                id: track,
                record: mixer::Record::MonitorOnly,
            }),
            ProjectAction::Mixer(mixer::MixerAction::SetRecordArm { id: track, armed: true }),
            ProjectAction::Mixer(mixer::MixerAction::SetMonitoring {
                id: track,
                monitoring: mixer::Monitoring::On,
            }),
            ProjectAction::Effects(effect_chains::EffectsAction {
                owner: effect_chains::Owner::Track(track),
                action: signal::ChainAction::ReplaceChain { chain },
            }),
        ]);
        self.project.execute_all(actions).map_err(|why| not_started(format!("{why:?}")))?;
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            if self
                .rig_on(track)
                .is_some_and(|control| Some(Arc::as_ptr(&control).cast::<()>()) != built_before)
            {
                return Ok(rig(self));
            }
            // A block of a patch that couldn't be made fails the rig, named.
            if let Some(why) = self.mix.lock().unwrap_or_else(PoisonError::into_inner).rig_unmade.clone() {
                return Err(not_started(why));
            }
            if std::time::Instant::now() > until {
                return Err(not_started(
                    self.graph_fault()
                        .unwrap_or_else(|| "the graph didn't build it in two seconds".into()),
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// The patches the graph made for `track`'s Signal fx, if it holds some.
    pub fn rig_on(&self, track: TrackId) -> Option<Arc<dyn LivePatches>> {
        let project = self.project.state();
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.effects.iter().find_map(|(id, node)| {
            let control = node.patches.as_ref()?;
            let run = project_graph::effects::find(&project.effects, *id)?;
            (run.owner == effect_chains::Owner::Track(track)).then(|| control.clone() as Arc<dyn LivePatches>)
        })
    }

    /// The patches of the first track whose Signal fx holds some.
    pub fn rig(&self) -> Option<Arc<dyn LivePatches>> {
        let tracks: Vec<TrackId> = self.project.state().tracks.all().iter().map(|track| track.id).collect();
        tracks.into_iter().find_map(|track| self.rig_on(track))
    }

    /// The profile `track`'s Signal fx holds, as the session has it.
    pub fn profile_on(&self, track: TrackId) -> Option<Profile> {
        profile_on(&self.project.state(), track)
    }

    /// The edit that puts `profile` on `track`'s Signal fx (as a person's
    /// window runs it); none when the track holds no rig.
    pub fn profile_edit(&self, track: TrackId, profile: &Profile) -> Option<effect_chains::EffectsAction> {
        profile_edit(&self.project.state(), track, profile)
    }

    /// The rig on `track`, as a screen reaches it, when its Signal fx holds
    /// patches the graph has made.
    pub fn rig_handle(self: &Arc<Self>, track: TrackId) -> Option<Arc<dyn LiveRig>> {
        self.rig_on(track)?;
        let rate = self.mix.lock().unwrap_or_else(PoisonError::into_inner).rate.hz();
        Some(Arc::new(EngineRig {
            track,
            engine: self.clone(),
            rate,
        }))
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

/// The profile `track`'s Signal fx holds in `project`.
#[must_use]
pub fn profile_on(project: &project::ProjectState, track: TrackId) -> Option<Profile> {
    let chain = project.effects.chain(effect_chains::Owner::Track(track))?;
    chain.lanes.iter().flat_map(|lane| &lane.blocks).find_map(profile_of)
}

/// The edit that puts `profile` on `track`'s Signal fx in `project`: its
/// state replaced, one action. None when the track holds no rig.
#[must_use]
pub fn profile_edit(project: &project::ProjectState, track: TrackId, profile: &Profile) -> Option<effect_chains::EffectsAction> {
    let chain = project.effects.chain(effect_chains::Owner::Track(track))?;
    let (layer, block) = chain.lanes.iter().find_map(|lane| {
        lane.blocks
            .iter()
            .find(|block| patches_of(block).is_some())
            .map(|block| (lane.name.clone(), block.id.clone()))
    })?;
    let state = serde_json::to_string(profile).ok()?;
    Some(effect_chains::EffectsAction {
        owner: effect_chains::Owner::Track(track),
        action: signal::ChainAction::SetBlockState {
            layer,
            block,
            state: Some(state),
        },
    })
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
        buffer: 0,
    }));
    crate::Config {
        block_frames: if rig.buffer == 0 { 128 } else { rig.buffer },
        rate: time::SampleRate::constant(if rig.rate == 0 { 48_000 } else { rig.rate }),
        inputs: 2,
        sound_card: Some(choice),
        ..config
    }
}

#[cfg(test)]
mod missing_files {
    use super::missing_capture;

    #[test]
    fn a_block_whose_file_isnt_here_is_passed_by() {
        let mut amp = signal::Block::signal("amp", "amp-sim");
        assert!(!missing_capture(&amp), "it names none");
        amp.state = Some(format!(r#"{{"amp":"{}","cab":"/nowhere/gone.wav"}}"#, env!("CARGO_MANIFEST_DIR")));
        assert!(missing_capture(&amp));
        assert!(missing_capture(&signal::Block::signal("amp", "nam")), "no capture picked");
        assert!(!missing_capture(&signal::Block::signal("eq", "eq")));
    }
}

#[cfg(test)]
mod tests {
    use parameters::Normalized;
    use signal::{Block, Chain, Layer, Macro, MacroMode, MacroTarget, Middle};

    use super::same_but_values;

    fn chain(knob: Macro) -> Chain {
        Chain {
            lanes: vec![Layer {
                name: "a".into(),
                blocks: vec![Block::signal("1", "comp")],
                ..Layer::default()
            }],
            macros: vec![knob],
            ..Chain::serial("Rig", vec![])
        }
    }

    fn knob(mode: MacroMode) -> Macro {
        Macro {
            name: "Punch".into(),
            targets: vec![MacroTarget {
                lane: "a".into(),
                block: "1".into(),
                param: "ratio".into(),
                mode,
                min: 1.0,
                max: 8.0,
                middle: (mode == MacroMode::Set).then(|| Middle {
                    knob: Normalized::new(0.5),
                    value: 2.0,
                }),
                ..MacroTarget::default()
            }],
            ..Macro::default()
        }
    }

    /// Turning one writes its values and its middles, and nothing is built
    /// for it; one that something runs for is another chain with another
    /// target.
    #[test]
    fn a_macro_turned_goes_to_the_rig_that_runs() {
        let was = chain(knob(MacroMode::Set));
        let mut now = was.clone();
        now.lanes[0].blocks[0].params.insert("ratio".into(), 4.0);
        let turned = &mut now.macros[0];
        (turned.value, turned.family) = (Normalized::new(0.6), "dynamics".into());
        turned.targets[0].middle = Some(Middle {
            knob: Normalized::new(0.5),
            value: 3.0,
        });
        assert!(same_but_values(&was, &now));
        now.macros.push(Macro {
            name: "Even".into(),
            ..knob(MacroMode::Set)
        });
        assert!(same_but_values(&was, &now), "one put in writes values too");

        let was = chain(knob(MacroMode::Modulate));
        let mut now = was.clone();
        now.macros[0].value = Normalized::new(0.6);
        assert!(same_but_values(&was, &now));
        now.macros[0].targets[0].param = "attack".into();
        assert!(!same_but_values(&was, &now));
    }
}
