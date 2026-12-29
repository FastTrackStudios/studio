//! Sampler-block runtime — Phase 1 of the Block → Module → Layer → Engine
//! hierarchy described in the project docs.
//!
//! A [`SamplerBlock`] is the unit-of-loading for a single `.signalpack`. It
//! wraps a [`SampleEngine`] (the existing voice-allocation + render core)
//! and adds block-level parameters (gain, pan, transpose) that apply to the
//! engine's output. Future block types (`OscillatorBlock`, `FilterBlock`, …)
//! will live alongside this module and share a common `Block` trait.
//!
//! Loading paths:
//! - **`SamplerBlock::from_spec`** — given a parsed [`BlockSpec`] (a
//!   `.signalblock` file), opens its referenced `.signalpack` and applies
//!   the spec's params.
//! - **`SamplerBlock::from_pack`** — bare-pack convenience: creates a
//!   default-params block from a `.signalpack` directly. Used when the TUI
//!   loads a pack without an accompanying `.signalblock`.

use std::path::{Path, PathBuf};

use facet::Facet;

use sample_stream::SamplerError;
use sample_stream::cache::{EvictStats, SampleCache};
use sampler_dsp::{PlayerPatch, SampleEngine, VoiceConfig};

// ── Persisted form ──────────────────────────────────────────────────────────

/// One block-parameter override — a `(name, value)` pair with raw f32
/// (unlike `signal_proto::ParameterValue` which is normalized 0..1).
///
/// Used in two places:
/// - **Module slots** carry `Vec<ParamOverride>` to tweak a block's params
///   on a per-slot basis without authoring a separate `.signalblock`.
/// - **Layer/Engine modulation targets** will eventually drive these too,
///   reusing the same name-keyed dispatch in [`SamplerBlock::apply_override`].
#[derive(Debug, Clone, Facet)]
pub struct ParamOverride {
    pub param: String,
    pub value: f32,
}

impl ParamOverride {
    pub fn new(param: impl Into<String>, value: f32) -> Self {
        Self {
            param: param.into(),
            value,
        }
    }
}

/// Block-level audio params applied at the `SamplerBlock`'s output.
///
/// All defaults are no-ops: `gain_db=0`, `pan=0`, `transpose=0`,
/// `tune_cents=0`. Loading a `.signalpack` with no `.signalblock` file
/// produces a block with default params — same audio you'd get today.
#[derive(Debug, Clone, Default, Facet)]
pub struct BlockParams {
    /// Linear gain in decibels. Default 0 dB.
    #[facet(default)]
    pub gain_db: f32,
    /// Stereo pan. -1.0 = full left, 0 = centre, 1.0 = full right.
    #[facet(default)]
    pub pan: f32,
    /// Transpose incoming MIDI notes by this many semitones before
    /// dispatching to the engine. Useful for octave-shifted drum kits or
    /// pitched samplers.
    #[facet(default)]
    pub transpose: i8,
    /// Fine-tune every mic in cents without changing the triggering key.
    #[facet(default)]
    pub tune_cents: i16,
}

/// Parsed `.signalblock` file. References ONE `.signalpack` plus its
/// block-level parameters.
#[derive(Debug, Clone, Facet)]
pub struct BlockSpec {
    pub name: String,
    /// Discriminator for future block types. `"sampler"` is the only
    /// currently-supported value; others (`"oscillator"`, `"filter"`, …)
    /// will be added as Block trait grows.
    #[facet(default)]
    pub block_type: String,
    /// Path to the referenced `.signalpack`. Relative paths resolve from
    /// the directory containing the `.signalblock` file; absolute paths
    /// are used as-is.
    pub pack: String,
    #[facet(default)]
    pub params: BlockParams,
}

impl BlockSpec {
    /// # Errors
    ///
    /// Returns `SamplerError` if the file cannot be read or parsed as a valid spec.
    pub fn from_file(path: &Path) -> Result<Self, SamplerError> {
        let text = std::fs::read_to_string(path)?;
        facet_styx::from_str(&text).map_err(|e| SamplerError::SpecParse(e.to_string()))
    }
}

// ── Runtime ────────────────────────────────────────────────────────────────

/// Runtime sampler block: one `.signalpack` + block-level params + the
/// engine that voices it.
pub struct SamplerBlock {
    pub name: String,
    engine: SampleEngine,
    params: BlockParams,
    /// Linear gain derived from `params.gain_db` — cached so the audio
    /// callback doesn't recompute it every block.
    gain_lin: f32,
    /// Equal-power pan multipliers for L/R — cached.
    pan_l: f32,
    pan_r: f32,
    /// Scratch buffer used when block params demand post-processing
    /// (gain != 1.0 or pan != 0.0). Pre-allocated; never resized inside
    /// the audio callback.
    scratch: Vec<f32>,
    resize_events: u64,
}

impl SamplerBlock {
    /// Create a `SamplerBlock` from a parsed `BlockSpec`. `spec_dir` is the
    /// directory of the `.signalblock` file, used to resolve a relative
    /// `pack` path.
    ///
    /// # Errors
    ///
    /// Returns `SamplerError` if the pack cannot be loaded or if initialization fails.
    pub fn from_spec(spec: BlockSpec, spec_dir: &Path, sample_rate: u32) -> Result<Self, SamplerError> {
        let pack_buf = PathBuf::from(&spec.pack);
        let pack_path = if pack_buf.is_absolute() {
            pack_buf
        } else {
            spec_dir.join(pack_buf)
        };
        Self::build(spec.name, &pack_path, spec.params, sample_rate)
    }

    /// Construct a `SamplerBlock` from an already-built `SampleEngine`.
    /// Used by code paths that need to supply a non-default section/mic
    /// at load time (e.g. legacy `load_instrument`); for new code prefer
    /// `from_pack` or `from_spec`.
    pub fn from_engine(name: String, mut engine: SampleEngine, params: BlockParams) -> Self {
        if params.tune_cents != 0 {
            engine.set_tune(0.0, f32::from(params.tune_cents));
        }
        let gain_lin = db_to_lin(params.gain_db);
        let (pan_l, pan_r) = pan_gains(params.pan);
        Self {
            name,
            engine,
            params,
            gain_lin,
            pan_l: pan_l * gain_lin,
            pan_r: pan_r * gain_lin,
            scratch: Vec::new(),
            resize_events: 0,
        }
    }

    /// Give every voice started from now on `shape`: its level, where in
    /// the recording it begins, how long it lasts. Real-time safe.
    pub fn shape_strikes(&mut self, shape: Option<sampler_dsp::engine::voice::StrikeShape>) {
        self.engine.shape_strikes(shape);
    }

    /// Everything still sounding goes to silence over `frames`. Real-time safe.
    pub fn fade_sounding(&mut self, frames: usize) {
        self.engine.fade_sounding(frames);
    }

    /// Keep up to `capacity` finished voices for
    /// [`take_finished_voices`](Self::take_finished_voices) instead of
    /// freeing them where they end. Control side.
    pub fn keep_finished_voices(&mut self, capacity: usize) {
        self.engine.keep_finished_voices(capacity);
    }

    /// Hand the finished voices kept since the last call to `give`, to be
    /// freed on another thread. Real-time safe.
    pub fn take_finished_voices(&mut self, give: &mut impl FnMut(sampler_dsp::engine::voice::Voice)) {
        self.engine.take_finished_voices(give);
    }

    /// Pre-size the optional gain/pan render scratch for the expected audio
    /// callback size. No-op for default-gain/default-pan blocks at render time,
    /// but avoids a first-callback allocation when block params need scratch.
    pub fn preallocate_render_scratch(&mut self, block_frames: usize) {
        let len = block_frames.saturating_mul(2);
        if self.scratch.len() != len {
            self.scratch.resize(len, 0.0);
        }
    }

    /// Create a `SamplerBlock` from a bare `.signalpack` with default params.
    /// Convenience for callers that don't have a `.signalblock` file.
    ///
    /// # Errors
    ///
    /// Returns `SamplerError` if the pack cannot be loaded or if initialization fails.
    pub fn from_pack(pack_path: &Path, sample_rate: u32) -> Result<Self, SamplerError> {
        let name = pack_path.file_stem().and_then(|s| s.to_str()).unwrap_or("block").to_string();
        Self::build(name, pack_path, BlockParams::default(), sample_rate)
    }

    fn build(name: String, pack_path: &Path, params: BlockParams, sample_rate: u32) -> Result<Self, SamplerError> {
        // In-memory packs (see `sampler_dsp::pack_registry`) win over the
        // filesystem; on wasm they are the only source.
        let patch = match sampler_dsp::pack_registry::get(&pack_path.to_string_lossy()) {
            Some(pack) => PlayerPatch::from_opened_pack(pack)?,
            None => {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    PlayerPatch::from_pack(pack_path)?
                }
                #[cfg(target_arch = "wasm32")]
                {
                    return Err(SamplerError::SpecParse(format!(
                        "no in-memory pack installed for {} — attach its bytes first (pack_registry::install)",
                        pack_path.display()
                    )));
                }
            }
        };
        let section = patch.spec.sections.first().map(|s| s.id.clone()).unwrap_or_default();
        let mic = patch.spec.mics.first().map(|m| m.id.clone()).unwrap_or_default();
        let mut engine = SampleEngine::new(patch, sample_rate, section, mic);
        engine.set_tune(0.0, f32::from(params.tune_cents));
        let gain_lin = db_to_lin(params.gain_db);
        let (pan_l, pan_r) = pan_gains(params.pan);
        Ok(Self {
            name,
            engine,
            params,
            gain_lin,
            pan_l,
            pan_r,
            scratch: Vec::new(),
            resize_events: 0,
        })
    }

    // ── MIDI / playback ────────────────────────────────────────────────────

    /// Note-on with a per-trigger articulation override (percussion routing).
    /// See [`SampleEngine::note_on_articulated`].
    pub fn note_on_articulated(&mut self, note: u8, velocity: u8, articulation: Option<&str>) {
        let n = transposed(note, self.params.transpose);
        self.engine.note_on_articulated(n, velocity, articulation);
    }

    /// As [`note_on_articulated`](Self::note_on_articulated), with an articulation made
    /// beforehand: lent for the call, so nothing is allocated. Real-time safe.
    pub fn note_on_routed(&mut self, note: u8, velocity: u8, articulation: &mut Option<String>) {
        self.engine
            .note_on_routed(transposed(note, self.params.transpose), velocity, articulation);
    }

    pub fn note_on(&mut self, note: u8, velocity: u8) {
        let n = transposed(note, self.params.transpose);
        self.engine.note_on(n, velocity);
    }

    /// Whose turn the next note-on is: [`SampleEngine::give_turn`].
    pub fn give_turn(&mut self, turn: Option<midi::Turn>) {
        self.engine.give_turn(turn);
    }

    pub fn warm_note_samples(&self, note: u8, velocity: u8) -> sample_stream::cache::PreloadStats {
        let n = transposed(note, self.params.transpose);
        self.engine.warm_note_samples(n, velocity)
    }

    /// Its samples, to decode from beside it: [`SampleEngine::note_samples`].
    #[must_use]
    pub fn note_samples(&self) -> Option<sampler_dsp::engine::NoteSamples> {
        self.engine.note_samples()
    }

    pub fn note_off(&mut self, note: u8) {
        let n = transposed(note, self.params.transpose);
        self.engine.note_off(n);
    }

    /// Document-mode legato prefire — see [`SampleEngine::legato_prefire`].
    pub fn legato_prefire(&mut self, note: u8, velocity: u8) {
        let n = transposed(note, self.params.transpose);
        self.engine.legato_prefire(n, velocity);
    }

    // ── Line-addressed dispatch (document scheduler / divisi allocators) ────

    /// Line-addressed note-on — see [`SampleEngine::note_on_line`].
    pub fn note_on_line(&mut self, line: sampler_dsp::engine::LineId, note: u8, velocity: u8) {
        let n = transposed(note, self.params.transpose);
        self.engine.note_on_line(line, n, velocity);
    }

    /// Line-addressed note-on with the document scheduler's pre-roll lead
    /// (per-zone arrival alignment) — see [`SampleEngine::note_on_line_lead`].
    pub fn note_on_line_lead(&mut self, line: sampler_dsp::engine::LineId, note: u8, velocity: u8, lead: u64) {
        let n = transposed(note, self.params.transpose);
        self.engine.note_on_line_lead(line, n, velocity, lead);
    }

    /// Line-addressed note-off — see [`SampleEngine::note_off_line`].
    pub fn note_off_line(&mut self, line: sampler_dsp::engine::LineId, note: u8) {
        let n = transposed(note, self.params.transpose);
        self.engine.note_off_line(line, n);
    }

    /// Line-addressed CC — see [`SampleEngine::cc_line`].
    /// See [`SampleEngine::keyswitch_state`].
    #[must_use]
    pub fn keyswitch_state(&self) -> sampler_dsp::engine::KeyswitchState {
        self.engine.keyswitch_state()
    }

    /// See [`SampleEngine::restore_keyswitch_state`].
    pub fn restore_keyswitch_state(&mut self, state: sampler_dsp::engine::KeyswitchState) {
        self.engine.restore_keyswitch_state(state);
    }

    pub fn cc_line(&mut self, line: sampler_dsp::engine::LineId, controller: u8, value: u8) {
        self.engine.cc_line(line, controller, value);
    }

    /// Line-addressed legato prefire — see [`SampleEngine::legato_prefire_line`].
    pub fn legato_prefire_line(&mut self, line: sampler_dsp::engine::LineId, note: u8, velocity: u8) {
        let n = transposed(note, self.params.transpose);
        self.engine.legato_prefire_line(line, n, velocity);
    }

    /// Line-addressed legato prefire with the schedule's lead — see
    /// [`SampleEngine::legato_prefire_line_lead`].
    pub fn legato_prefire_line_lead(&mut self, line: sampler_dsp::engine::LineId, note: u8, velocity: u8, lead: u64) {
        let n = transposed(note, self.params.transpose);
        self.engine.legato_prefire_line_lead(line, n, velocity, Some(lead));
    }

    /// Reactive legato-path trigger count — see
    /// [`SampleEngine::reactive_legato_fires`].
    pub fn reactive_legato_fires(&self) -> u64 {
        self.engine.reactive_legato_fires()
    }

    /// Render into a flat (bus × mic) scratch matrix routed by articulation
    /// class — see [`SampleEngine::render_matrix`]. Like
    /// [`render_multi`](Self::render_multi), block gain/pan are NOT applied
    /// here (they live at the Layer level in the multi-mic runtime).
    pub fn render_matrix(&mut self, outputs: &mut [Vec<f32>], nmics: usize, route_longs: usize, route_shorts: usize) {
        self.engine.render_matrix(outputs, nmics, route_longs, route_shorts);
    }

    /// Explicitly set the legato mode — see [`SampleEngine::set_legato_mode`].
    pub fn set_legato_mode(&mut self, enabled: bool, expressive: bool) {
        self.engine.set_legato_mode(enabled, expressive);
    }

    /// Explicitly set the play-mode policy — see [`SampleEngine::set_play_mode`].
    pub fn set_play_mode(&mut self, mode: sampler_dsp::engine::PlayMode) {
        self.engine.set_play_mode(mode);
    }

    /// Play live input with the patch's live version — see
    /// [`SampleEngine::set_live_profile`].
    pub fn set_live_profile(&mut self, on: bool) {
        self.engine.set_live_profile(on);
    }

    /// The instance's own word on the live version — see
    /// [`SampleEngine::set_live_override`].
    pub fn set_live_override(&mut self, over: sampler_dsp::LiveOverride) {
        self.engine.set_live_override(over);
    }

    /// Offline: decode a missing sample where a note needs it — see
    /// [`SampleEngine::set_decode_on_miss`].
    pub fn set_decode_on_miss(&mut self, on: bool) {
        self.engine.set_decode_on_miss(on);
    }

    /// Current play-mode policy — see [`SampleEngine::play_mode`].
    pub fn play_mode(&self) -> sampler_dsp::engine::PlayMode {
        self.engine.play_mode()
    }

    /// Enable/disable the legato transition fire log —
    /// see [`SampleEngine::set_legato_fire_log_enabled`].
    pub fn set_legato_fire_log_enabled(&mut self, enabled: bool) {
        self.engine.set_legato_fire_log_enabled(enabled);
    }

    /// Recorded legato transition firings —
    /// see [`SampleEngine::legato_fire_log`].
    pub fn legato_fire_log(&self) -> &[sampler_dsp::engine::LegatoFireEvent] {
        self.engine.legato_fire_log()
    }

    /// see [`SampleEngine::set_emitted_marker_log_enabled`].
    pub fn set_emitted_marker_log_enabled(&mut self, enabled: bool) {
        self.engine.set_emitted_marker_log_enabled(enabled);
    }

    /// see [`SampleEngine::emitted_markers`].
    pub fn emitted_markers(&self) -> &[sampler_dsp::engine::EmittedMarker] {
        self.engine.emitted_markers()
    }

    /// Enable/disable the structured render trace —
    /// see [`SampleEngine::set_trace_enabled`].
    pub fn set_trace_enabled(&mut self, enabled: bool) {
        self.engine.set_trace_enabled(enabled);
    }

    pub fn set_solo_notes(&mut self, notes: Option<std::collections::BTreeSet<u8>>) {
        self.engine.set_solo_notes(notes);
    }

    /// See [`SampleEngine::force_random_attacks`].
    pub fn force_random_attacks(&mut self, v: &[u8]) {
        self.engine.force_random_attacks(v);
    }

    /// See [`SampleEngine::force_random_offsets`].
    pub fn force_random_offsets(&mut self, v: &[u16]) {
        self.engine.force_random_offsets(v);
    }

    /// See [`SampleEngine::force_random_variants`].
    pub fn force_random_variants(&mut self, v: &[u8]) {
        self.engine.force_random_variants(v);
    }

    /// See [`SampleEngine::set_host_tempo`].
    pub fn set_host_tempo(&mut self, bpm: f64) {
        self.engine.set_host_tempo(bpm);
    }

    /// See [`SampleEngine::skip_script_draws`].
    pub fn skip_script_draws(&mut self, n: u32) {
        self.engine.skip_script_draws(n);
    }

    /// See [`SampleEngine::force_humanize`].
    pub fn force_humanize(&mut self, v: &[i32]) {
        self.engine.force_humanize(v);
    }

    /// See [`SampleEngine::set_script_seed`].
    pub fn set_script_seed(&mut self, seed: u32) {
        self.engine.set_script_seed(seed);
    }

    /// See [`SampleEngine::force_random_rrs`].
    pub fn force_random_rrs(&mut self, v: &[u8]) {
        self.engine.force_random_rrs(v);
    }

    /// See [`SampleEngine::force_random_tunes`].
    pub fn force_random_tunes(&mut self, cents: &[i8]) {
        self.engine.force_random_tunes(cents);
    }

    /// See [`SampleEngine::set_ksp_seed`].
    pub fn set_ksp_seed(&mut self, seed: u32) {
        self.engine.set_ksp_seed(seed);
    }

    pub fn force_random_pitch_envs(&mut self, draws: &[(f32, f32)]) {
        self.engine.force_random_pitch_envs(draws);
    }

    pub fn set_pure_playback(&mut self, on: bool) {
        self.engine.set_pure_playback(on);
    }

    /// The structured render trace — see [`SampleEngine::render_trace`].
    pub fn render_trace(&self) -> sampler_dsp::engine::RenderTrace {
        self.engine.render_trace()
    }

    /// Running engine render position in frames —
    /// see [`SampleEngine::frames_rendered`].
    pub fn frames_rendered(&self) -> u64 {
        self.engine.frames_rendered()
    }

    pub fn note_off_with_velocity(&mut self, note: u8, velocity: u8) {
        let n = transposed(note, self.params.transpose);
        self.engine.note_off_with_velocity(n, velocity);
    }

    pub fn all_notes_off(&mut self) {
        self.engine.all_notes_off();
    }

    pub fn panic(&mut self) {
        self.engine.panic();
    }

    /// As loaded: voices gone, round robins and random draws at their first.
    pub fn restart(&mut self) {
        self.engine.restart();
    }

    /// Where a controller is already: as [`cc`](Self::cc), with no sound of
    /// its own.
    pub fn told_cc(&mut self, controller: u8, value: u8) {
        self.engine.told_cc(controller, value);
    }

    pub fn cc(&mut self, controller: u8, value: u8) {
        self.engine.cc(controller, value);
    }

    /// The pitch wheel: 0 to 16 383, 8 192 at rest.
    pub fn pitch_bend(&mut self, raw: u16) {
        self.engine.pitch_bend(raw);
    }

    pub fn channel_aftertouch(&mut self, value: u8) {
        self.engine.channel_aftertouch(value);
    }

    pub fn poly_aftertouch(&mut self, note: u8, value: u8) {
        let n = transposed(note, self.params.transpose);
        self.engine.poly_aftertouch(n, value);
    }

    /// Mic ids exposed by the underlying engine, in declaration order.
    /// Multi-output renderers index per-mic buffers against this list.
    pub fn mics(&self) -> &[String] {
        self.engine.mic_ids()
    }

    /// Render the block's voices into N per-mic stereo buffers.
    /// `outputs.len()` should equal `self.mics().len().max(1)`. The block's
    /// `gain_db`/`pan` are NOT applied here — those live at the Layer level
    /// in the multi-mic runtime. No allocation.
    pub fn render_multi(&mut self, outputs: &mut [Vec<f32>]) {
        self.engine.render_multi(outputs);
    }

    /// Mix the block's audio into `output` (interleaved stereo).
    ///
    /// If gain/pan are at defaults the engine renders straight into
    /// `output` (zero-overhead path). Otherwise we render to a scratch
    /// buffer and mix in with gain + pan applied.
    pub fn render(&mut self, output: &mut [f32]) {
        if self.gain_lin == 1.0 && self.params.pan == 0.0 {
            self.engine.render(output);
            return;
        }

        // Render the engine's contribution to scratch (cleared first), then
        // accumulate with per-channel gain into `output`.
        if self.scratch.len() != output.len() {
            self.scratch.resize(output.len(), 0.0);
            self.resize_events = self.resize_events.saturating_add(1);
            tracing::warn!(
                block = %self.name,
                frames = output.len() / 2,
                "SamplerBlock: resized render scratch"
            );
        }
        self.scratch.fill(0.0);
        self.engine.render(&mut self.scratch);
        for (out_pair, in_pair) in output.as_chunks_mut::<2>().0.iter_mut().zip(self.scratch.as_chunks::<2>().0) {
            out_pair[0] += in_pair[0] * self.pan_l;
            out_pair[1] += in_pair[1] * self.pan_r;
        }
    }

    // ── Params ─────────────────────────────────────────────────────────────

    pub fn params(&self) -> &BlockParams {
        &self.params
    }

    pub fn set_gain_db(&mut self, db: f32) {
        self.params.gain_db = db;
        self.gain_lin = db_to_lin(db);
        let (l, r) = pan_gains(self.params.pan);
        self.pan_l = l * self.gain_lin;
        self.pan_r = r * self.gain_lin;
    }

    pub fn set_pan(&mut self, pan: f32) {
        self.params.pan = pan.clamp(-1.0, 1.0);
        let (l, r) = pan_gains(self.params.pan);
        self.pan_l = l * self.gain_lin;
        self.pan_r = r * self.gain_lin;
    }

    pub fn set_transpose(&mut self, semitones: i8) {
        self.params.transpose = semitones;
    }

    /// Pitch every voice, sounding and new, by `semitones` plus `cents`
    /// (`SampleEngine::set_tune`).
    pub fn set_tune(&mut self, semitones: f32, cents: f32) {
        self.engine.set_tune(semitones, cents);
    }

    pub fn set_tune_cents(&mut self, cents: i16) {
        self.params.tune_cents = cents;
        self.engine.set_tune(0.0, f32::from(cents));
    }

    /// Pin this block's engine to a single articulation (percussion kits) —
    /// only zones with the matching `articulation` fire, on any routed note.
    /// `None`/empty clears the pin. See [`SampleEngine::pin_articulation`].
    pub fn pin_articulation(&mut self, artic: Option<String>) {
        self.engine.pin_articulation(artic);
    }

    /// Select this block's live articulation (keyswitch / CC58 equivalent).
    /// See [`SampleEngine::set_articulation`].
    pub fn set_articulation(&mut self, artic: impl Into<String>) {
        self.engine.set_articulation(artic);
    }

    /// The block's current live articulation (reflects keyswitch / CC58).
    pub fn articulation(&self) -> &str {
        self.engine.articulation()
    }

    /// Sustain attack envelope in milliseconds (CSS attack parameter).
    pub fn set_attack_ms(&mut self, ms: u32) {
        let sr = self.engine.sample_rate();
        self.engine.set_attack_frames(sampler_dsp::engine::ms_to_frames(ms, sr));
    }

    /// Sustain release fade in milliseconds (CSS release parameter).
    pub fn set_release_ms(&mut self, ms: u32) {
        let sr = self.engine.sample_rate();
        self.engine.set_release_frames(sampler_dsp::engine::ms_to_frames(ms, sr));
    }

    /// Whether the release set is the player's own, over the pack's.
    pub fn set_own_release(&mut self, own: bool) {
        self.engine.set_own_release(own);
    }

    /// Test/render override: pin RR-bearing triggers to a specific round-robin
    /// slot (`None` restores normal CC59 / cycle / random). See
    /// [`SampleEngine::set_forced_rr`].
    pub fn set_forced_rr(&mut self, slot: Option<u32>) {
        self.engine.set_forced_rr(slot);
    }

    /// Switch this block's engine to a microphone position (e.g. `"Mix"`).
    /// See [`SampleEngine::set_mic`].
    pub fn set_mic(&mut self, mic_id: impl Into<String>) {
        self.engine.set_mic(mic_id);
    }

    /// Restrict zoned playback to a single mic. See
    /// [`SampleEngine::set_solo_mic`].
    pub fn set_solo_mic(&mut self, mic_id: Option<String>) {
        self.engine.set_solo_mic(mic_id);
    }

    /// Warm the samples a note would trigger under the current pin + solo mic.
    /// See [`SampleEngine::warm_note`].
    pub fn warm_note(&self, note: u8) -> sample_stream::cache::PreloadStats {
        self.engine.warm_note(note)
    }

    /// Set an engine-wide choke group + the articulations that trigger it.
    /// See [`SampleEngine::set_choke_group`].
    pub fn set_choke_group(&mut self, group: Option<&str>, choke_on: &[String]) {
        self.engine.set_choke_group(group, choke_on);
    }

    pub fn apply_voice_config(&mut self, config: &VoiceConfig) {
        self.engine.set_voice_config(config);
    }

    /// Apply a single [`ParamOverride`]. Recognized parameter ids:
    ///
    /// - `gain_db` / `gain` — block gain in dB (typical -60 … +12)
    /// - `pan` — stereo pan in [-1.0, 1.0]
    /// - `transpose` — semitone offset (rounded to nearest i8)
    /// - `tune_cents` — fine tune in cents (rounded to nearest i16)
    ///
    /// Unknown ids are logged and skipped — forward-compat lets a future
    /// block type add parameters without breaking older callers.
    pub fn apply_override(&mut self, ov: &ParamOverride) {
        match ov.param.as_str() {
            "gain_db" | "gain" => self.set_gain_db(ov.value),
            "pan" => self.set_pan(ov.value),
            "transpose" => self.set_transpose(ov.value.round() as i8),
            "tune_cents" => self.set_tune_cents(ov.value.round() as i16),
            other => {
                tracing::warn!(
                    block = %self.name,
                    param = other,
                    value = ov.value,
                    "SamplerBlock: ignoring unknown parameter override"
                );
            }
        }
    }

    /// Apply a slice of overrides in order. Used by Module loading to
    /// apply per-slot tweaks on top of a freshly built block.
    pub fn apply_overrides(&mut self, overrides: &[ParamOverride]) {
        for ov in overrides {
            self.apply_override(ov);
        }
    }

    // ── Engine pass-throughs ───────────────────────────────────────────────

    pub fn cache_handle(&self) -> SampleCache {
        self.engine.cache_handle()
    }

    pub fn sample_paths_centered(&self, center: u8) -> Vec<PathBuf> {
        self.engine.sample_paths_centered(center)
    }

    pub fn sample_paths_owned(&self) -> Vec<PathBuf> {
        self.engine.sample_paths_owned()
    }

    pub fn loaded_sample_count(&self) -> usize {
        self.engine.loaded_sample_count()
    }

    pub fn loaded_sample_bytes(&self) -> usize {
        self.engine.loaded_sample_bytes()
    }

    pub fn evict_cache_until_under_budget(&self, budget_bytes: usize) -> EvictStats {
        self.engine.evict_cache_until_under_budget(budget_bytes)
    }

    pub fn total_sample_count(&self) -> usize {
        self.engine.total_sample_count()
    }

    pub fn patch(&self) -> &PlayerPatch {
        self.engine.patch()
    }

    pub fn active_voices(&self) -> usize {
        self.engine.active_voices()
    }

    pub fn max_voices(&self) -> usize {
        self.engine.max_voices()
    }

    pub fn stolen_voices(&self) -> usize {
        self.engine.stolen_voices()
    }

    pub fn cache_misses(&self) -> usize {
        self.engine.cache_misses()
    }

    pub fn sample_misses(&self) -> usize {
        self.engine.sample_misses()
    }

    pub fn resize_events(&self) -> u64 {
        self.resize_events
    }

    pub fn recent_cache_misses(&self) -> Vec<String> {
        self.engine.recent_cache_misses()
    }

    pub fn recent_sample_misses(&self) -> Vec<String> {
        self.engine.recent_sample_misses()
    }

    /// Synchronously preload all referenced samples. Used by tests; the
    /// production path is the bank's background coordinator thread.
    pub fn preload_samples(&mut self) -> sample_stream::cache::PreloadStats {
        self.engine.preload_samples()
    }
}

// ── Helpers ────────────────────────────────────────────────────────────────

fn transposed(note: u8, semitones: i8) -> u8 {
    ((note as i16) + (semitones as i16)).clamp(0, 127) as u8
}

pub(crate) fn db_to_lin(db: f32) -> f32 {
    if db == 0.0 { 1.0 } else { 10f32.powf(db / 20.0) }
}

/// Stereo BALANCE law: unity at centre, only the far side attenuated as the
/// pan moves off it — what Kontakt and REAPER do to a stereo source, and what
/// `Voice::with_pan` uses for stereo samples. The old equal-power law put a
/// centred stereo layer at 0.7071 (−3 dB) on BOTH channels, so declaring a
/// layer at its defaults played 3 dB quieter than the implicit default layer
/// (null-tested against Kontakt: the whole CSS render sat exactly −3.0 dB).
pub(crate) fn pan_gains(pan: f32) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    ((1.0 - p).min(1.0), (1.0 + p).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_no_ops() {
        let p = BlockParams::default();
        assert_eq!(p.gain_db, 0.0);
        assert_eq!(p.pan, 0.0);
        assert_eq!(p.transpose, 0);
        assert_eq!(db_to_lin(0.0), 1.0);
    }

    /// The balance law old Studio played (`6985ad98f`,
    /// `signal/sampler/src/block.rs`, since 6019839d0's Kontakt null test):
    /// unity on both sides at centre, only the far side going down as the
    /// pan moves, linearly, to silence at the end. (This test held the
    /// equal-power law from before, 0.7071 at centre: cut with the tests in
    /// b79cf3475, it came back with the port against the law that had
    /// replaced it.)
    #[test]
    fn pan_is_a_balance_unity_at_centre() {
        assert_eq!(pan_gains(0.0), (1.0, 1.0));
        assert_eq!(pan_gains(0.5), (0.5, 1.0));
        assert_eq!(pan_gains(-0.25), (1.0, 0.75));
        assert_eq!(pan_gains(1.0), (0.0, 1.0));
        assert_eq!(pan_gains(-1.0), (1.0, 0.0));
        assert_eq!(pan_gains(3.0), pan_gains(1.0), "beyond the end is the end");
    }

    #[test]
    fn transpose_clamps() {
        assert_eq!(transposed(60, 12), 72);
        assert_eq!(transposed(60, -12), 48);
        assert_eq!(transposed(120, 12), 127);
        assert_eq!(transposed(5, -10), 0);
    }
}
