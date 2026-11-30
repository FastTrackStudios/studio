//! A sample-instrument rig on the control side: a shared [`SamplerBank`]
//! with the whole load / MIDI / drum-mixer / preload / stats surface, and
//! offline and document renders.
//!
//! Moved from today's `sampler` (`sampler_rig.rs`) as it was, without its
//! live half. That ran the bank on the old engine (`daw::standalone`): it
//! opened a device, made a one-track daw project carrying a `BankInstrument`
//! that `try_lock`ed this bank on the audio thread, and hosted kit tracks,
//! per-instrument tracks and hardware MIDI input. In the new engine a
//! processor owns its state outright and the app owns devices and tracks: a
//! rig configured here is handed to `sampler-engine`'s processor with
//! [`SamplerRig::take_bank`].

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use sample_stream::cache::{EvictStats, PreloadStats};

use crate::bank::{PreloadProfile, SamplerBank};

/// Stable identifier for a loaded instrument within the rig (e.g. a piece id
/// like `"kick"`, or `"kick:Overhead"` for a per-mic instrument).
pub type InstrumentId = String;

// The old midi crate's event, as plugin-instance carries it.
use plugin_instance::midi_event::MidiEvent;

/// Forward one daw MIDI message into the bank. Channel is honoured via the
/// bank's `midi_message` routing (so `set_midi_channel` works); plain
/// note/cc with no channel routing fall through to the bank's default id.
fn apply_midi(bank: &mut SamplerBank, message: &MidiEvent) {
    match message {
        MidiEvent::NoteOn {
            channel,
            key,
            velocity,
        } => bank.midi_message(channel.index(), 0x90, key.get(), velocity.get()),
        MidiEvent::NoteOff {
            channel,
            key,
            velocity,
        } => bank.midi_message(channel.index(), 0x80, key.get(), velocity.get()),
        MidiEvent::ControlChange {
            channel,
            controller,
            value,
        } => bank.midi_message(channel.index(), 0xB0, controller.get(), value.get()),
        MidiEvent::ChannelPressure { channel, pressure } => {
            bank.midi_message(channel.index(), 0xD0, pressure.get(), 0);
        }
        MidiEvent::PolyAftertouch {
            channel,
            key,
            pressure,
        } => bank.midi_message(channel.index(), 0xA0, key.get(), pressure.get()),
        _ => {}
    }
}

/// Build a `MidiEvent::NoteOn` from raw channel/note/velocity bytes.
fn ev_note_on(ch: u8, note: u8, vel: u8) -> MidiEvent {
    use plugin_instance::midi_number::{Channel, KeyNumber, Velocity};
    MidiEvent::NoteOn {
        channel: Channel::new(ch),
        key: KeyNumber::new(note),
        velocity: Velocity::new(vel),
    }
}

/// Build a `MidiEvent::NoteOff` from raw channel/note/velocity bytes.
fn ev_note_off(ch: u8, note: u8, vel: u8) -> MidiEvent {
    use plugin_instance::midi_number::{Channel, KeyNumber, Velocity};
    MidiEvent::NoteOff {
        channel: Channel::new(ch),
        key: KeyNumber::new(note),
        velocity: Velocity::new(vel),
    }
}

/// Build a `MidiEvent::ControlChange` from raw channel/controller/value bytes.
fn ev_cc(ch: u8, controller: u8, value: u8) -> MidiEvent {
    use plugin_instance::midi_number::{Channel, ControllerNumber, ControllerValue};
    MidiEvent::ControlChange {
        channel: Channel::new(ch),
        controller: ControllerNumber::new(controller),
        value: ControllerValue::new(value),
    }
}

// ── Per-instrument-track routing tables (alternate per-track API) ────────────



// ── SamplerRig ───────────────────────────────────────────────────────────────


struct Inner {

    /// The signal-domain engine/preset/drum-mixer/preload/stats machinery,
    /// shared with the bank track's `BankInstrument` (live) or driven
    /// directly (offline). This is the bank-backed surface's home.
    bank: Arc<Mutex<SamplerBank>>,




    /// Stem routing: articulation class → output bus id for
    /// [`SamplerRig::render_offline_document_buses`]. Default: every class →
    /// `"main"` (single bus, bit-identical to the plain document render).
    class_routing: Mutex<std::collections::BTreeMap<sampler_dsp::engine::ArticClass, String>>,

    pub sample_rate: u32,
}

fn default_class_routing() -> std::collections::BTreeMap<sampler_dsp::engine::ArticClass, String> {
    use sampler_dsp::engine::ArticClass;
    [
        (ArticClass::Longs, "main".to_string()),
        (ArticClass::Shorts, "main".to_string()),
    ]
    .into_iter()
    .collect()
}


/// A sample-instrument rig: a shared [`SamplerBank`] and everything done to it
/// from the control side.
///
/// Cheap to clone; all clones share one bank.
#[derive(Clone)]
pub struct SamplerRig {
    inner: Arc<Inner>,
}

impl SamplerRig {
    // ── Constructors ──────────────────────────────────────────────────────

    /// Create an offline rig (no device, no daw engine). Use the normal load /
    /// MIDI APIs, then [`render_offline`](Self::render_offline) /
    /// [`render_offline_buses`](Self::render_offline_buses) to pull blocks.
    /// Replaces the retired `SamplerPlayer::new_offline`.
    #[must_use]
    pub fn new_offline(sample_rate: u32) -> Self {
        Self::new_offline_with_cache_budget(sample_rate, None)
    }

    #[must_use]
    pub fn new_offline_with_cache_budget(
        sample_rate: u32,
        cache_budget_bytes: Option<usize>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                bank: Arc::new(Mutex::new(SamplerBank::with_cache_budget(
                    sample_rate,
                    cache_budget_bytes,
                ))),
                class_routing: Mutex::new(default_class_routing()),
                sample_rate,
            }),
        }
    }

    /// True: a rig here never has a device (its live half is
    /// `sampler-engine`'s processor). Kept so callers read as before.
    #[must_use]
    pub fn is_offline(&self) -> bool {
        true
    }

    fn bank(&self) -> &Arc<Mutex<SamplerBank>> {
        &self.inner.bank
    }

    /// The bank as configured here, for whatever plays it live
    /// (`sampler-engine`'s processor). The rig keeps an empty bank at the
    /// same rate and cache budget, so it can be configured again.
    #[must_use]
    pub fn take_bank(&self) -> SamplerBank {
        let mut bank = self.bank().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let budget = bank.cache_budget_bytes();
        std::mem::replace(&mut *bank, SamplerBank::with_cache_budget(self.inner.sample_rate, budget))
    }

    // ── Instrument loading (bank-backed; SamplerPlayer-equivalent) ────────────

    /// # Errors
    ///
    /// Returns an error if the instrument cannot be loaded or if the bank is poisoned.
    pub fn load_instrument(
        &self,
        id: impl Into<InstrumentId>,
        spec_path: &Path,
        samples_root: Option<&Path>,
        section: impl Into<String>,
        mic: impl Into<String>,
    ) -> eyre::Result<()> {
        self.bank()
            .lock()
            .map_err(|_| eyre::eyre!("sampler bank lock poisoned"))?
            .load_instrument(id, spec_path, samples_root, section, mic)
    }

    /// Load an instrument whose samples come from `zones_path` and whose engine
    /// config (articulations / keyswitch / CC58 / legato / dynamics) comes from
    /// a separate descriptive spec — required for articulation + keyswitch
    /// switching on Cinematic Studio libraries (zone specs carry no config).
    ///
    /// # Errors
    ///
    /// Returns an error if the instrument cannot be loaded or if the bank is poisoned.
    pub fn load_instrument_with_config(
        &self,
        id: impl Into<InstrumentId>,
        config_path: &Path,
        zones_path: &Path,
        samples_root: &Path,
        section: impl Into<String>,
        mic: impl Into<String>,
    ) -> eyre::Result<()> {
        self.bank()
            .lock()
            .map_err(|_| eyre::eyre!("sampler bank lock poisoned"))?
            .load_instrument_with_config(id, config_path, zones_path, samples_root, section, mic)
    }

    /// Install an already-loaded [`PlayerPatch`](sampler_dsp::PlayerPatch) — the
    /// spec parsed once, cloned into many rigs (with a
    /// [`shared_cache`](sampler_dsp::PlayerPatch::shared_cache), every rig reads the
    /// same decoded samples): an offline renderer running many takes of one
    /// instrument.
    ///
    /// # Errors
    ///
    /// Returns an error if the bank is poisoned.
    pub fn load_patch(
        &self,
        id: impl Into<InstrumentId>,
        patch: sampler_dsp::PlayerPatch,
        name: impl Into<String>,
        section: impl Into<String>,
        mic: impl Into<String>,
    ) -> eyre::Result<()> {
        self.bank()
            .lock()
            .map_err(|_| eyre::eyre!("sampler bank lock poisoned"))?
            .load_patch(id, patch, name, section, mic);
        Ok(())
    }

    /// Load a `.signalpack`.
    ///
    /// # Errors
    ///
    /// Returns an error if the pack cannot be loaded or if the bank is poisoned.
    pub fn load_pack(&self, id: impl Into<InstrumentId>, pack_path: &Path) -> eyre::Result<()> {
        self.bank()
            .lock()
            .map_err(|_| eyre::eyre!("sampler bank lock poisoned"))?
            .load_pack(id, pack_path)
    }

    /// Load a `.signalblock`.
    ///
    /// # Errors
    ///
    /// Returns an error if the block cannot be loaded or if the bank is poisoned.
    pub fn load_block(&self, id: impl Into<InstrumentId>, block_path: &Path) -> eyre::Result<()> {
        self.bank()
            .lock()
            .map_err(|_| eyre::eyre!("sampler bank lock poisoned"))?
            .load_block(id, block_path)
    }

    /// Load a `.signalengine`.
    ///
    /// # Errors
    ///
    /// Returns an error if the engine cannot be loaded or if the bank is poisoned.
    pub fn load_engine(&self, id: impl Into<InstrumentId>, engine_path: &Path) -> eyre::Result<()> {
        let spec = crate::engine_spec::EngineSpec::from_file(engine_path)?;
        let dir = engine_path.parent().unwrap_or(std::path::Path::new(""));
        self.bank()
            .lock()
            .map_err(|_| eyre::eyre!("sampler bank lock poisoned"))?
            .load_engine_spec(id, &spec, dir)
    }

    /// Load a `.signalpreset` — returns the per-engine ids registered under
    /// `<id_prefix>:<engine_id>`.
    ///
    /// # Errors
    ///
    /// Returns an error if the preset cannot be loaded or if the bank is poisoned.
    pub fn load_preset(
        &self,
        id_prefix: &str,
        preset_path: &Path,
    ) -> eyre::Result<Vec<InstrumentId>> {
        let preset = crate::preset_spec::PresetSpec::from_file(preset_path)?;
        let dir = preset_path.parent().unwrap_or(std::path::Path::new(""));
        self.bank()
            .lock()
            .map_err(|_| eyre::eyre!("sampler bank lock poisoned"))?
            .load_preset_spec(id_prefix, &preset, dir)
    }

    /// Load a preset from an in-memory `PresetSpec` (engine paths resolve
    /// against `preset_dir`; absolute paths pass through). Lets callers swap a
    /// single engine ref and reload — the kit-designer's per-piece swap.
    ///
    /// # Errors
    ///
    /// Returns an error if the preset cannot be loaded or if the bank is poisoned.
    pub fn load_preset_spec(
        &self,
        id_prefix: &str,
        preset: &crate::preset_spec::PresetSpec,
        preset_dir: &Path,
    ) -> eyre::Result<Vec<InstrumentId>> {
        self.bank()
            .lock()
            .map_err(|_| eyre::eyre!("sampler bank lock poisoned"))?
            .load_preset_spec(id_prefix, preset, preset_dir)
    }

    pub fn unload_instrument(&self, id: &str) {
        match self.bank().lock() {
            Ok(mut bank) => {
                bank.unload_instrument(id);
            }
            _ => {
                tracing::warn!("signal-sampler: sampler bank lock poisoned; unload skipped");
            }
        }
    }

    pub fn set_midi_channel(&self, id: impl Into<InstrumentId>, channel: u8) {
        match self.bank().lock() {
            Ok(mut bank) => bank.set_midi_channel(id, channel),
            Err(_) => {
                tracing::warn!("signal-sampler: sampler bank lock poisoned; MIDI channel skipped");
            }
        }
    }

    /// Route live MIDI on any unmapped channel to `id` — makes a single kit /
    /// instrument react to all MIDI without per-channel setup.
    pub fn set_default_instrument(&self, id: impl Into<InstrumentId>) {
        match self.bank().lock() {
            Ok(mut bank) => bank.set_default_instrument(id),
            Err(_) => {
                tracing::warn!("signal-sampler: sampler bank lock poisoned; default instr skipped");
            }
        }
    }

    pub fn set_muted(&self, id: &str, muted: bool) {
        match self.bank().lock() {
            Ok(mut bank) => {
                bank.set_muted(id, muted);
            }
            _ => {
                tracing::warn!("signal-sampler: sampler bank lock poisoned; mute skipped");
            }
        }
    }

    /// Pin an instrument to a single articulation (e.g. `"Leg"` legato);
    /// `None` clears the pin. Without a pin, a multi-articulation zone set fires
    /// every articulation matching the note — pin one to play just sustains.
    pub fn pin_articulation(&self, id: &str, artic: Option<String>) {
        match self.bank().lock() {
            Ok(mut bank) => {
                bank.pin_articulation(id, artic);
            }
            _ => {
                tracing::warn!("signal-sampler: bank lock poisoned; pin skipped");
            }
        }
    }

    /// Select an instrument's live articulation (the keyswitch / CC58
    /// equivalent) — only zones of this articulation fire. Unlike
    /// [`pin_articulation`](Self::pin_articulation) this is the normal melodic
    /// selection (key range still applies); pinning is for percussion / routing.
    pub fn set_articulation(&self, id: &str, artic: impl Into<String>) {
        match self.bank().lock() {
            Ok(mut bank) => bank.set_articulation(id, artic),
            Err(_) => {
                tracing::warn!("signal-sampler: bank lock poisoned; set_articulation skipped");
            }
        }
    }

    /// An instrument's current live articulation — reflects keyswitch / CC58
    /// changes coming from the keyboard, so a UI can display what's selected.
    #[must_use]
    pub fn articulation(&self, id: &str) -> Option<String> {
        self.bank().lock().ok().and_then(|b| b.articulation(id))
    }

    /// Set an instrument's sustain attack envelope in ms (CSS attack
    /// parameter). 0 = the sample's natural attack.
    pub fn set_attack_ms(&self, id: &str, ms: u32) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.set_attack_ms(id, ms);
        }
    }

    /// Set an instrument's sustain release fade in ms (CSS release parameter);
    /// the recorded release sample plays underneath on note-off.
    pub fn set_release_ms(&self, id: &str, ms: u32) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.set_release_ms(id, ms);
        }
    }

    /// Pin an instrument's RR-bearing triggers (shorts, legato, releases) to a
    /// specific round-robin slot; `None` restores normal CC59 / cycle / random.
    /// The A/B null harness sweeps this to align our RR ordering with a
    /// deterministic CSS render (CC59 cycle, per the v1.7 manual).
    pub fn set_forced_rr(&self, id: &str, slot: Option<u32>) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.set_forced_rr(id, slot);
        }
    }

    /// Clone an instrument's loaded [`LibrarySpec`](sampler_dsp::spec::LibrarySpec).
    #[must_use]
    pub fn instrument_spec(&self, id: &str) -> Option<sampler_dsp::spec::LibrarySpec> {
        self.bank().lock().ok().and_then(|b| b.instrument_spec(id))
    }

    /// Explicitly set an instrument's legato mode (`enabled`, `expressive`).
    pub fn set_legato_mode(&self, id: &str, enabled: bool, expressive: bool) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.set_legato_mode(id, enabled, expressive);
        }
    }

    /// Explicitly set an instrument's play-mode policy — see
    /// [`PlayMode`](sampler_dsp::engine::PlayMode). Mode selection is normally
    /// automatic (`StrictLive` everywhere; the document renderer forces
    /// Lookahead for its duration); this is the explicit override.
    pub fn set_play_mode(&self, id: &str, mode: sampler_dsp::engine::PlayMode) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.set_play_mode(id, mode);
        }
    }

    /// An instrument's current play-mode policy.
    #[must_use]
    pub fn play_mode(&self, id: &str) -> Option<sampler_dsp::engine::PlayMode> {
        self.bank().lock().ok().and_then(|b| b.play_mode(id))
    }

    /// Enable/disable an instrument's legato transition fire log (tests /
    /// offline analysis).
    pub fn set_legato_fire_log_enabled(&self, id: &str, enabled: bool) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.set_legato_fire_log_enabled(id, enabled);
        }
    }

    /// Recorded legato transition firings for an instrument.
    #[must_use]
    pub fn legato_fire_log(&self, id: &str) -> Vec<sampler_dsp::engine::LegatoFireEvent> {
        self.bank()
            .lock()
            .map(|b| b.legato_fire_log(id))
            .unwrap_or_default()
    }

    /// Enable/disable an instrument's structured render trace — which files
    /// play, when, loop points, gains, transitions. Enable BEFORE the render;
    /// read back with [`render_trace`](Self::render_trace) after.
    pub fn set_trace_enabled(&self, id: &str, enabled: bool) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.set_trace_enabled(id, enabled);
        }
    }

    /// Replay a reference render's loud first-note attack draws (an index
    /// into the zone's attack velocity range).
    pub fn force_random_attacks(&self, id: &str, v: &[u8]) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.force_random_attacks(id, v);
        }
    }

    /// Replay a reference render's random marcato body-offset draws (ms).
    pub fn force_random_offsets(&self, id: &str, v: &[u16]) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.force_random_offsets(id, v);
        }
    }

    /// Replay a reference render's legato zone-2 body-variant draws.
    pub fn force_random_variants(&self, id: &str, v: &[u8]) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.force_random_variants(id, v);
        }
    }

    /// The host's tempo — see
    /// [`sampler_dsp::engine::SampleEngine::set_host_tempo`].
    pub fn set_host_tempo(&self, id: &str, bpm: f64) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.set_host_tempo(id, bpm);
        }
    }

    /// Discard script draws — see
    /// [`sampler_dsp::engine::SampleEngine::skip_script_draws`].
    pub fn skip_script_draws(&self, id: &str, n: u32) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.skip_script_draws(id, n);
        }
    }

    /// Set an ensemble's humanize tables — see
    /// [`sampler_dsp::engine::SampleEngine::force_humanize`].
    pub fn force_humanize(&self, id: &str, v: &[i32]) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.force_humanize(id, v);
        }
    }

    /// Draw the script's random numbers from a KSP seed — see
    /// [`sampler_dsp::engine::SampleEngine::set_script_seed`].
    pub fn set_script_seed(&self, id: &str, seed: u32) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.set_script_seed(id, seed);
        }
    }

    /// Replay a reference render's random short RR draws (0-based, in order)
    /// — see [`sampler_dsp::engine::SampleEngine::force_random_rrs`].
    pub fn force_random_rrs(&self, id: &str, draws: &[u8]) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.force_random_rrs(id, draws);
        }
    }

    /// Replay a reference render's random-tune draws (cents, in order) —
    /// see [`sampler_dsp::engine::SampleEngine::force_random_tunes`].
    pub fn force_random_tunes(&self, id: &str, cents: &[i8]) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.force_random_tunes(id, cents);
        }
    }

    /// Seed the instrument's KSP `random()` (see
    /// [`sampler_dsp::engine::SampleEngine::set_ksp_seed`]).
    pub fn set_ksp_seed(&self, id: &str, seed: u32) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.set_ksp_seed(id, seed);
        }
    }

    /// Replay a reference render's random pitch-envelope draws `(cents,
    /// decay_ms)`, in order — see
    /// [`sampler_dsp::engine::SampleEngine::force_random_pitch_envs`].
    pub fn force_random_pitch_envs(&self, id: &str, draws: &[(f32, f32)]) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.force_random_pitch_envs(id, draws);
        }
    }

    /// Per-note solo filter (offline analysis) — only the given notes are
    /// audible; muted voices still advance so legato timing is unchanged.
    /// `None` = full mix.
    pub fn set_solo_notes(&self, id: &str, notes: Option<std::collections::BTreeSet<u8>>) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.set_solo_notes(id, notes);
        }
    }

    /// Pure sample-playback mode: one looped sample per note at a straight
    /// gain — no CC1 layer crossfade, `ENV_FLEX`, or legato trim/bloom. A clean
    /// Kontakt-CSS baseline for validating raw sample playback.
    pub fn set_pure_playback(&self, id: &str, on: bool) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.set_pure_playback(id, on);
        }
    }

    /// The structured render trace for an instrument (frames are engine-local).
    #[must_use]
    pub fn render_trace(&self, id: &str) -> sampler_dsp::engine::RenderTrace {
        self.bank()
            .lock()
            .map(|b| b.render_trace(id))
            .unwrap_or_default()
    }

    /// Document-mode legato prefire, addressed by instrument id — see
    /// [`SampleEngine::legato_prefire`](sampler_dsp::engine::SampleEngine::legato_prefire).
    pub fn legato_prefire(&self, id: &str, note: u8, velocity: u8) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.legato_prefire(id, note, velocity);
        }
    }

    /// Line-addressed legato prefire — see
    /// [`SampleEngine::legato_prefire_line`](sampler_dsp::engine::SampleEngine::legato_prefire_line).
    pub fn legato_prefire_line(
        &self,
        id: &str,
        line: sampler_dsp::engine::LineId,
        note: u8,
        velocity: u8,
    ) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.legato_prefire_line(id, line, note, velocity);
        }
    }

    /// Engine frames rendered so far by an instrument — the clock the fire
    /// log's `frame` field is measured on (tests / offline analysis).
    #[must_use]
    pub fn engine_frames_rendered(&self, id: &str) -> Option<u64> {
        self.bank()
            .lock()
            .ok()
            .and_then(|b| b.engine_frames_rendered(id))
    }

    /// REACTIVE legato-path trigger count since an instrument's fire log was
    /// last enabled — see
    /// [`SampleEngine::reactive_legato_fires`](sampler_dsp::engine::SampleEngine::reactive_legato_fires).
    #[must_use]
    pub fn reactive_legato_fires(&self, id: &str) -> u64 {
        self.bank()
            .lock()
            .map(|b| b.reactive_legato_fires(id))
            .unwrap_or(0)
    }

    // ── Document mode (offline; see docs/plan/document-mode.md) ───────────────

    /// Render a [`TrackDocument`](crate::document::TrackDocument) offline
    /// through instrument `id`: annotate against the instrument's spec (legato
    /// prefires land transition arrivals ON the grid; shorts pre-roll), then
    /// walk the schedule sample-accurately. Deterministic: same document +
    /// seed + sample rate ⇒ byte-identical audio (round-robin is pinned per
    /// note from a stable hash of the seed — see `document::stable_rr_slot`).
    /// Only available on an offline rig.
    ///
    /// # Errors
    ///
    /// Returns an error if the rig is not offline, the instrument is not loaded, or rendering fails.
    pub fn render_offline_document(
        &self,
        id: &str,
        doc: &crate::document::TrackDocument,
        opts: &crate::document::DocumentRenderOptions,
    ) -> eyre::Result<crate::document::DocumentRenderResult> {
        if !self.is_offline() {
            return Err(eyre::eyre!(
                "render_offline_document is only available on SamplerRig::new_offline"
            ));
        }
        let mut bank = self
            .bank()
            .lock()
            .map_err(|_| eyre::eyre!("sampler bank lock poisoned"))?;
        let spec = bank
            .instrument_spec(id)
            .ok_or_else(|| eyre::eyre!("no instrument loaded under '{id}'"))?;
        let schedule = crate::document::annotate(doc, &spec, self.inner.sample_rate);
        warm_document(&mut bank, id, doc, &spec);
        Ok(crate::document::render_schedule(
            &mut bank, id, &schedule, opts,
        ))
    }

    /// Route an articulation class (stem) to an output bus for
    /// [`render_offline_document_buses`](Self::render_offline_document_buses).
    /// Default: every class → `"main"`. Routing never perturbs voice order,
    /// round-robin, or timing — it only decides which bus each voice's audio
    /// lands in, so split buses sum back to the main render.
    pub fn set_class_bus(&self, class: sampler_dsp::engine::ArticClass, bus: impl Into<String>) {
        if let Ok(mut map) = self.inner.class_routing.lock() {
            map.insert(class, bus.into());
        }
    }

    /// Current stem routing (class → bus id).
    #[must_use]
    pub fn class_routing(&self) -> std::collections::BTreeMap<sampler_dsp::engine::ArticClass, String> {
        self.inner
            .class_routing
            .lock()
            .map_or_else(|_| default_class_routing(), |m| m.clone())
    }

    /// [`render_offline_document`](Self::render_offline_document), split into
    /// articulation-class output buses per the routing set with
    ///
    /// # Errors
    ///
    /// Returns an error if the rig is not offline, the instrument is not loaded, or rendering fails.
    /// [`set_class_bus`](Self::set_class_bus) (stem export: Longs / Shorts).
    /// With the default routing the single `"main"` bus is bit-identical to
    /// the plain document render. Only available on an offline rig.
    pub fn render_offline_document_buses(
        &self,
        id: &str,
        doc: &crate::document::TrackDocument,
        opts: &crate::document::DocumentRenderOptions,
    ) -> eyre::Result<crate::document::DocumentBusRenderResult> {
        if !self.is_offline() {
            return Err(eyre::eyre!(
                "render_offline_document_buses is only available on SamplerRig::new_offline"
            ));
        }
        let routing = self.class_routing();
        let mut bank = self
            .bank()
            .lock()
            .map_err(|_| eyre::eyre!("sampler bank lock poisoned"))?;
        let spec = bank
            .instrument_spec(id)
            .ok_or_else(|| eyre::eyre!("no instrument loaded under '{id}'"))?;
        let schedule = crate::document::annotate(doc, &spec, self.inner.sample_rate);
        warm_document(&mut bank, id, doc, &spec);
        Ok(crate::document::render_schedule_buses(
            &mut bank, id, &schedule, opts, &routing,
        ))
    }

    /// Switch an instrument's active microphone position (e.g. `"Mix"`).
    pub fn set_mic(&self, id: &str, mic_id: impl Into<String>) {
        match self.bank().lock() {
            Ok(mut bank) => {
                bank.set_mic(id, mic_id);
            }
            _ => {
                tracing::warn!("signal-sampler: bank lock poisoned; set_mic skipped");
            }
        }
    }

    /// Restrict an instrument's zoned playback to a single mic; `None` plays
    /// all. Needed for multi-mic libraries (CSS ships Main + Mix in one zone
    /// set with no `mics` block, so all mics otherwise sound at once).
    pub fn set_solo_mic(&self, id: &str, mic_id: Option<String>) {
        match self.bank().lock() {
            Ok(mut bank) => {
                bank.set_solo_mic(id, mic_id);
            }
            _ => {
                tracing::warn!("signal-sampler: bank lock poisoned; set_solo_mic skipped");
            }
        }
    }

    /// Warm (decode into cache) the samples `note` would trigger for `id` under
    /// its current articulation pin + solo mic, so the first hit isn't silent.
    /// Background-warm a playable range at startup, like the guitar rig prewarms
    /// its NAM models. Returns how many samples were decoded.
    #[must_use]
    pub fn warm_note(&self, id: &str, note: u8) -> PreloadStats {
        match self.bank().lock() {
            Ok(bank) => bank.warm_note(id, note),
            Err(_) => PreloadStats::default(),
        }
    }

    /// # Errors
    ///
    /// Returns an error if the bank is poisoned or the instrument is not loaded.
    pub fn preload_instrument(&self, id: &str) -> eyre::Result<PreloadStats> {
        self.bank()
            .lock()
            .map_err(|_| eyre::eyre!("sampler bank lock poisoned"))?
            .preload_instrument(id)
    }

    pub fn set_preload_profile(&self, profile: PreloadProfile) {
        match self.bank().lock() {
            Ok(mut bank) => bank.set_preload_profile(profile),
            Err(_) => {
                tracing::warn!(
                    "signal-sampler: sampler bank lock poisoned; preload profile skipped"
                );
            }
        }
    }

    // ── MIDI driving — ONE path for live and offline ─────────────────────────
    //
    // Every note/CC funnels through [`dispatch`](Self::dispatch). Live: pushed
    // full-fidelity into daw's live-MIDI ring, drained by the renderer →
    // `BankInstrument::process_block` → `apply_midi` → `bank.midi_message`.
    // Offline: the SAME `apply_midi` directly on the bank. So both modes hit the
    // identical bank routing + engine code — no behaviour can differ between
    // "tested offline" and "played live". The `id` args are kept for API
    // compatibility; the bank-track rig is monotimbral and routes by channel /
    // its default instrument (per-instrument addressing uses the per-track API).

    /// The single MIDI entry point shared by live + offline.
    fn dispatch(&self, msg: MidiEvent) {
        match self.bank().lock() {
            Ok(mut bank) => {
                apply_midi(&mut bank, &msg);
            }
            _ => {}
        }
    }

    pub fn note_on(&self, _id: &str, note: u8, velocity: u8) {
        self.dispatch(ev_note_on(0, note, velocity));
    }

    /// Note-on addressed at ONE instrument by id, bypassing channel routing.
    ///
    /// [`note_on`](Self::note_on) ignores its `id` and dispatches on channel
    /// 0, and `midi_channels` maps a channel to exactly one instrument — so
    /// neither can drive a bank of many instruments that must each answer
    /// independently (a pad grid, where every pad is its own instrument).
    pub fn note_on_instrument(&self, id: &str, note: u8, velocity: u8) {
        match self.bank().lock() {
            Ok(mut bank) => {
                bank.note_on(id, note, velocity);
            }
            _ => {
                tracing::warn!("signal-sampler: bank lock poisoned; note_on skipped");
            }
        }
    }

    /// The [`note_on_instrument`](Self::note_on_instrument) counterpart.
    pub fn note_off_instrument(&self, id: &str, note: u8, velocity: u8) {
        match self.bank().lock() {
            Ok(mut bank) => {
                bank.note_off_with_velocity(id, note, velocity);
            }
            _ => {
                tracing::warn!("signal-sampler: bank lock poisoned; note_off skipped");
            }
        }
    }

    pub fn note_off(&self, _id: &str, note: u8) {
        self.dispatch(ev_note_off(0, note, 0));
    }

    pub fn note_off_with_velocity(&self, _id: &str, note: u8, velocity: u8) {
        self.dispatch(ev_note_off(0, note, velocity));
    }

    pub fn cc(&self, _id: &str, controller: u8, value: u8) {
        self.dispatch(ev_cc(0, controller, value));
    }

    /// All Notes Off (CC 123) — release every held note.
    pub fn all_notes_off(&self, _id: &str) {
        self.dispatch(ev_cc(0, 123, 0));
    }

    /// Panic — All Sound Off (CC 120): immediate silence.
    pub fn panic(&self, _id: &str) {
        self.dispatch(ev_cc(0, 120, 0));
    }

    /// Dispatch a raw MIDI message (status + 2 data bytes) — same path as
    /// hardware MIDI. Channel is preserved (full fidelity).
    pub fn midi_message(&self, channel: u8, status: u8, data1: u8, data2: u8) {
        use plugin_instance::midi_number::{Channel, PitchBend, ProgramNumber, U7};
        let msg = match status & 0xF0 {
            0x90 if data2 > 0 => ev_note_on(channel, data1, data2),
            0x90 | 0x80 => ev_note_off(channel, data1, data2),
            0xB0 => ev_cc(channel, data1, data2),
            0xC0 => MidiEvent::ProgramChange {
                channel: Channel::new(channel),
                program: ProgramNumber::new(data1),
            },
            0xE0 => MidiEvent::PitchBend {
                channel: Channel::new(channel),
                bend: PitchBend::from_halves(U7::new(data1), U7::new(data2)),
            },
            _ => return,
        };
        self.dispatch(msg);
    }


    // ── Hardware MIDI input (daw-owned primitive) ─────────────────────────────





    // ── Hosted FX plugins (CLAP / VST3) on a preset's master chain ───────────

    /// # Errors
    ///
    /// Returns an error if the plugin cannot be loaded or if the bank is poisoned.
    pub fn load_preset_master_plugin(
        &self,
        id: &str,
        path: impl AsRef<std::path::Path>,
    ) -> Result<Option<usize>, plugin_instance::PluginError> {
        let Some(plugin) = plugin_instance::HostedPlugin::load(path)? else {
            return Ok(None);
        };
        let mut bank = self.bank().lock().map_err(|_| {
            plugin_instance::PluginError::LoadFailed("bank mutex poisoned".into())
        })?;
        let slot = bank.install_preset_master_plugin(id, plugin)?;
        Ok(Some(slot))
    }

    pub fn remove_preset_master_plugin(&self, id: &str, slot_idx: usize) {
        if let Ok(mut bank) = self.bank().lock() {
            bank.remove_preset_master_plugin(id, slot_idx);
        }
    }

    /// # Errors
    ///
    /// Returns an error if the NAM model cannot be loaded or if the bank is poisoned.
    pub fn load_preset_master_nam(
        &self,
        id: &str,
        path: impl AsRef<std::path::Path>,
    ) -> Result<usize, String> {
        let path = path.as_ref().to_path_buf();
        let mut bank = self
            .bank()
            .lock()
            .map_err(|_| String::from("bank mutex poisoned"))?;
        bank.install_preset_master_nam(id, &path)
    }

    // ── Stats / introspection (bank-backed; SamplerPlayer-equivalent) ─────────

    /// `(loaded, total)` background-preload progress for an instrument.
    #[must_use]
    pub fn preload_progress(&self, id: &str) -> (usize, usize) {
        self.bank()
            .try_lock()
            .map(|bank| bank.preload_progress(id))
            .unwrap_or((0, 0))
    }

    #[must_use]
    pub fn active_voices(&self, id: &str) -> usize {
        self.bank()
            .try_lock()
            .map(|bank| bank.active_voices(id))
            .unwrap_or(0)
    }

    #[must_use]
    pub fn stolen_voices(&self, id: &str) -> usize {
        self.bank()
            .try_lock()
            .map(|bank| bank.stolen_voices(id))
            .unwrap_or(0)
    }

    #[must_use]
    pub fn evict_cache_over_budget(&self) -> EvictStats {
        self.bank()
            .try_lock()
            .map(|bank| bank.evict_cache_over_budget())
            .unwrap_or_default()
    }



    // ── Offline rendering (bank-backed; SamplerPlayer-equivalent) ─────────────

    /// Render one offline stereo block. `output` is interleaved L/R and is
    /// cleared before rendering. Only available on an offline rig.
    ///
    /// # Errors
    ///
    /// Returns an error if the rig is not offline or if the bank is poisoned.
    pub fn render_offline(&self, output: &mut [f32]) -> eyre::Result<()> {
        if !self.is_offline() {
            return Err(eyre::eyre!(
                "render_offline is only available on SamplerRig::new_offline"
            ));
        }
        let mut bank = self
            .bank()
            .lock()
            .map_err(|_| eyre::eyre!("sampler bank lock poisoned"))?;
        output.fill(0.0);
        bank.render(output);
        Ok(())
    }

    /// Offline render of a loaded preset into per-mic buses, keyed by mic id.
    /// Only available on an offline rig.
    ///
    /// # Errors
    ///
    /// Returns an error if the rig is not offline, if the bank is poisoned, or if no preset is loaded.
    pub fn render_offline_buses(
        &self,
        prefix: &str,
        block_frames: usize,
    ) -> eyre::Result<std::collections::BTreeMap<String, Vec<f32>>> {
        if !self.is_offline() {
            return Err(eyre::eyre!(
                "render_offline_buses is only available on SamplerRig::new_offline"
            ));
        }
        let mut bank = self
            .bank()
            .lock()
            .map_err(|_| eyre::eyre!("sampler bank lock poisoned"))?;
        bank.render_preset_buses(prefix, block_frames)
            .ok_or_else(|| eyre::eyre!("no preset loaded under '{prefix}'"))
    }

    // ── Per-instrument-track API (alternate "one engine = one daw track") ─────









    // ── Per-track kit hosting (the fully daw-based drum mixer) ───────────────
















    // ── Introspection / metering ──────────────────────────────────────────────

    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.inner.sample_rate
    }







}

/// Warm every pitch a document plays under EVERY articulation state the
/// document passes through — its CC58 keyswitch values and, when the spec
/// configures a latched-CC selector (UACC), the selector's values too.
///
/// Warming resolves zones from the engine's CURRENT articulation, so a
/// document that keyswitches (e.g. CC58 → staccato) would otherwise
/// cache-miss the switched-to zones into silence during the offline walk
/// (the walker never decodes on the render path). States are applied
/// in REVERSE chronological order so the engine is left in the document's
/// FIRST keyswitch state — the state any pre-keyswitch notes render under.
fn warm_document(
    bank: &mut crate::bank::SamplerBank,
    id: &str,
    doc: &crate::document::TrackDocument,
    spec: &sampler_dsp::spec::LibrarySpec,
) {
    let mut pitches: Vec<u8> = doc.notes.iter().map(|n| n.pitch).collect();
    pitches.sort_unstable();
    pitches.dedup();

    let mut ks_ccs = vec![58u8];
    if let Some(sel) = spec.latched_cc_selector() {
        ks_ccs.push(sel.cc);
    }
    // Chronological keyswitch states, deduped by (cc, val).
    let mut states: Vec<(u8, u8, u8)> = doc
        .ccs
        .iter()
        .filter(|c| ks_ccs.contains(&c.cc))
        .map(|c| (c.chan, c.cc, c.val))
        .collect();
    let mut seen = std::collections::BTreeSet::new();
    states.retain(|s| seen.insert((s.1, s.2)));

    if states.is_empty() {
        for &p in &pitches {
            let _ = bank.warm_note(id, p);
        }
        return;
    }
    // Every keyswitch state the document visits, each warmed under the
    // engine as it will be then — and the engine put back afterwards. The
    // render starts from the state the engine is in NOW, before the
    // document's first keyswitch; leaving the warm-up's last state applied
    // started a document that switches to Staccato at bar 9 in Staccato.
    let before = bank.keyswitch_state(id);
    for &(chan, cc, val) in &states {
        bank.cc_instrument_line(id, crate::document::line_for_chan(chan), cc, val);
        for &p in &pitches {
            let _ = bank.warm_note(id, p);
        }
    }
    // The unswitched state too: the notes before the first keyswitch.
    if let Some(state) = before {
        bank.restore_keyswitch_state(id, state);
        for &p in &pitches {
            let _ = bank.warm_note(id, p);
        }
    }
}
