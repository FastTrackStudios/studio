//! Sample library playback engine for Signal.
//!
//! Loads and plays any sample library described by a `.styx` spec file:
//! orchestral strings, brass, winds, drums, piano — anything.
//!
//! # Architecture
//!
//! ```text
//! LibrarySpec  (loaded from a .styx spec file via facet-styx)
//!   + SampleMap  (scanned from extracted WAV root directory)
//!   = PlayerPatch  (combined playback context)
//!       → SampleEngine  (MIDI-driven voice engine, one per section/instrument)
//!           → SamplerBank  (N engines, MIDI channel routing, stereo mix)
//!               → SamplerRig  (daw-backed: SamplerBank on daw's AudioEngine)
//! ```
//!
//! # Memory model
//!
//! A sampled piano is tens of gigabytes; keeping it playable is a question of
//! never holding it. Four mechanisms, in the order they save you:
//!
//! 0. **Streaming** ([`engine::stream`]) is the default for FLAC pack
//!    entries: a 0.25 s head stays resident as 16-bit PCM and the rest is
//!    decoded a chunk at a time, straight out of the mapped pack, by a
//!    background thread. The library stays compressed on disk — no
//!    conversion, no second copy — and a whole Keyscape instrument costs
//!    ~17 MB instead of 744 MB. `FTS_STREAM=off` decodes whole instead
//!    (offline renders, analysis).
//! 1. **Raw-PCM packs** (`.signalpack` kinds `pcm-i16` / `pcm-i24`) are read
//!    straight out of the file mapping — no decode, no allocation, and
//!    residency is page cache the kernel evicts under pressure. Build one
//!    with `fts signal pack transcode <in> <out> --codec pcm16`. A full
//!    Keyscape instrument costs ~1 MB of process memory this way, against
//!    ~750 MB decoded.
//! 2. **The stream cache** does the same for FLAC/Ogg packs: the first load
//!    writes the decoded audio out as raw i16 and maps it back, and every
//!    load after that (this run and later runs) skips the decoder entirely.
//!    Opt in with `FTS_STREAM_CACHE_DIR=<dir>` — see [`engine::stream_cache`].
//! 3. **The preload budget** ([`engine::budget`]) is the backstop: one
//!    process-wide ceiling on decoded bytes, past which preloads stop and
//!    samples stream on demand. Default 15% of RAM, capped at 4 GB.
//!
//! Mapped samples are warmed on preload — head faulted in, tail read ahead —
//! so the audio thread never takes a disk read inside the callback.
//!
//! # Library specs
//!
//! A library spec is a `.styx` file that describes:
//! - Instrument sections (1v, 2v, Va, Ce, Ba for strings; etc.)
//! - Articulations (Vibsus, Staccato, Leg, etc.)
//! - Dynamics (CC1 layers, velocity ranges)
//! - Legato engine (pre-delay zones, portamento threshold)
//! - Keyswitch/CC58 mapping
//!
//! Third-party libraries can be added by writing a new `.styx` spec file —
//! no code changes required.
//!
//! # Quick start
//!
//! ```ignore
//! use sampler::SamplerRig;
//! use std::path::Path;
//!
//! let rig = SamplerRig::new()?;
//! rig.load_instrument(
//!     "strings_1v",
//!     Path::new("specs/cinematic-strings.styx"),
//!     Some(Path::new("/path/to/wavs")),
//!     "1v", "Mix",
//! )?;
//! rig.note_on("strings_1v", 60, 100);
//! rig.cc("strings_1v", 1, 80);
//! # Ok::<(), eyre::Error>(())
//! ```
//!
//! This crate is the sampler's pure half, moved from today's `sampler`: the
//! voice engine, the library spec, the sample map and the piano laws. The
//! hosting (bank, rigs, document mode, the plug-in host) stays behind until
//! the sampler processor is built; `SamplerRig` above is part of it.

// Moved as it was. The old workspace denied clippy pedantic and nursery, so
// its `#[expect]`s for those lints have nothing to meet here.
#![allow(unfulfilled_lint_expectations)]
// The old code's remaining lints, allowed rather than rewritten:
// literals that are Kontakt's (or the script's) own rounding of TAU and LOG2_E;
// changing them would change the sound.
#![allow(clippy::approx_constant)]
// The engine's long signatures and nested types, as they were.
#![allow(clippy::too_many_arguments, clippy::type_complexity)]
// Style lints on moved code: a hand-written clamp, a `match` that could be
// `matches!`, `chunks_exact(N)` that could be `as_chunks`, doc lists.
#![allow(clippy::manual_clamp, clippy::match_like_matches_macro, clippy::chunks_exact_to_as_chunks)]
#![allow(clippy::doc_lazy_continuation)]
// `PitchEnvelope::shape`/`level_at` were used by the hosting, which stays behind.
#![allow(dead_code)]

pub mod assets;
pub mod city_grand_params;
pub mod document;
// The voice engine runs on the audio thread: the locks, env reads and sleeps
// in clippy.toml's disallowed-methods list are real bugs in it.
#[deny(clippy::disallowed_methods)]
pub mod engine;
pub mod engine_spec;
pub mod lane_health;
pub mod midi;
pub mod native;
pub mod piano_note_law;
pub mod piano_release;
pub mod piano_voice;
pub mod ref_match;
pub mod sample_map;
pub mod spec;

pub(crate) use crate::engine::cache::SignalPcmPack;
pub use crate::engine::trace::{RenderTrace, TraceEvent, TraceKind, VoiceSpawn};
pub use crate::engine::{ArticClass, EmittedMarker, LegatoFireEvent, LineId, PlayMode, SampleEngine};
pub use engine_spec::VoiceConfig;
pub use sample_map::{SampleKey, SampleMap, SampleQuery};
pub use spec::{LibrarySpec, LiveOverride};

use std::path::Path;

pub mod pack {
    //! `.signalpack` reader utilities.
    //!
    //! Cheap header-only inspection without decoding any audio.

    use super::{LibrarySpec, SamplerError, SignalPcmPack};
    #[cfg(not(target_arch = "wasm32"))]
    use std::path::Path;

    /// Result of [`read_pack_header`] — parsed library spec plus pack stats.
    /// No audio data is loaded.
    #[derive(Debug, Clone)]
    pub struct PackHeader {
        pub spec: LibrarySpec,
        pub sample_count: usize,
        pub size_bytes: u64,
    }

    /// Cheap header-only read from a `.signalpack`.
    ///
    /// Returns the embedded `LibrarySpec` plus pack statistics. No audio is
    /// decoded — suitable for browse/list panels.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be read or the pack is malformed.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_pack_header(pack_path: &Path) -> Result<PackHeader, SamplerError> {
        let pack = SignalPcmPack::open(pack_path)?;
        let spec = parse_embedded_spec(&pack)?;
        let size_bytes = std::fs::metadata(pack_path).map(|m| m.len()).unwrap_or(0);
        Ok(PackHeader {
            spec,
            sample_count: pack.entry_count(),
            size_bytes,
        })
    }

    pub(crate) fn parse_embedded_spec(pack: &SignalPcmPack) -> Result<LibrarySpec, SamplerError> {
        let text = pack
            .embedded_spec()
            .ok_or_else(|| SamplerError::SpecParse("pack carries no embedded spec".into()))?;
        let mut spec = match pack.embedded_spec_format() {
            Some("toml") => LibrarySpec::from_toml(text),
            _ => LibrarySpec::from_styx(text),
        }?;
        in_tune(&mut spec);
        Ok(spec)
    }

    /// A piano's middle C put back in tune. The Salamander Grand's packs
    /// made until 2026-12-24 say the samples of C4 (on B3, C4 and C#4) are of
    /// B3, so those three keys sounded a semitone sharp; the samples are
    /// right, and the table that names their keys is mended here, whichever
    /// way the pack came. No C is key 59 by any naming, so only such a pack
    /// is changed.
    pub(crate) fn in_tune(spec: &mut LibrarySpec) {
        const SAID: u8 = 59;
        let middle_c = spec
            .zones
            .iter_mut()
            .filter(|zone| zone.root_key == SAID && zone.file.contains("/C4v"));
        for zone in middle_c {
            zone.root_key = 60;
        }
    }
}

pub use pack::PackHeader;
#[cfg(not(target_arch = "wasm32"))]
pub use pack::read_pack_header;

pub mod pack_registry {
    //! In-memory `.signalpack`s, keyed by the spec-path string lanes reference (`RigBlock.sample`).
    //!
    //! This is the browser seam: packs arrive as fetched bytes, not files, so `build_sample_source`
    //! consults this registry before touching disk. Native callers may use it too (tests,
    //! network-fed rigs); an installed entry always wins over the filesystem.
    //!
    //! Bytes are parsed once at [`install`] (surfacing a bad pack at the
    //! transfer boundary, not at note-on) and stored as an opened
    //! [`SignalPcmPack`](super::SignalPcmPack); handing one out clones the
    //! parsed index over the shared `Arc`'d bytes — no audio is copied.

    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    use super::{SamplerError, SignalPcmPack};

    // layout:allow(static) the installed in-memory packs, one registry per process; ported as it was, to be handed in when the sampler processor lands
    static PACKS: OnceLock<Mutex<HashMap<String, SignalPcmPack>>> = OnceLock::new();

    fn packs() -> &'static Mutex<HashMap<String, SignalPcmPack>> {
        PACKS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    /// Parse `bytes` as a `.signalpack` and install it under `key` (the
    /// spec-path string lanes reference). Replaces any previous entry.
    ///
    /// # Errors
    ///
    /// Returns an error if the bytes do not represent a valid `.signalpack`.
    pub fn install(key: &str, bytes: Vec<u8>) -> Result<(), SamplerError> {
        let pack = SignalPcmPack::open_bytes(bytes)?;
        packs()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key.to_string(), pack);
        Ok(())
    }

    /// Install an EXTERNAL pack under `key`.
    ///
    /// The pack's bytes stay outside this address space (the browser worklet's JS heap),
    /// reachable only through the process-wide reader installed with
    /// [`sample_stream::cache::set_external_pack_reader`]. Header + index are
    /// parsed through that reader here (surfacing a bad pack, or a missing
    /// reader, at the transfer boundary); audio entries materialize
    /// per-entry at decode time. Replaces any previous entry.
    ///
    /// # Errors
    ///
    /// Returns an error if the external pack cannot be read or is malformed.
    pub fn install_external(key: &str, id: u32, len: u64) -> Result<(), SamplerError> {
        let pack = SignalPcmPack::open_external(id, len)?;
        packs()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key.to_string(), pack);
        Ok(())
    }

    /// Remove the entry under `key` (already-built engines keep their clone).
    pub fn remove(key: &str) {
        packs().lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(key);
    }

    /// The pack installed for `path` — exact key match first, then a
    /// file-name match so `packs/foo.signalpack` resolves an entry
    /// installed as `foo.signalpack` (and vice versa).
    pub fn get(path: &str) -> Option<SignalPcmPack> {
        let map = packs().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(p) = map.get(path) {
            return Some(p.clone());
        }
        let file_name = std::path::Path::new(path).file_name()?;
        map.iter()
            .find(|(k, _)| std::path::Path::new(k).file_name() == Some(file_name))
            .map(|(_, p)| p.clone())
    }

    /// Installed keys (diagnostics / soundsource-manager UIs).
    pub fn keys() -> Vec<String> {
        packs()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .cloned()
            .collect()
    }
}

/// Identifier for a loaded instrument within the bank.
pub type InstrumentId = String;

// ── Error ─────────────────────────────────────────────────────────────────────

// Defined in sample-stream (the audio-file layer); callers outside name it there.
pub(crate) use sample_stream::SamplerError;

// ── PlayerPatch ───────────────────────────────────────────────────────────────

/// A fully loaded library patch: spec + sample index.
///
/// Two playback modes are supported:
/// - **Convention mode** — sample lookup goes through `map` and decodes
///   `(section, articulation, mic, dynamic, note, direction, rr)`. Used by
///   libraries with regular filename conventions (Cinematic Strings, Keyscape).
/// - **Zone mode** — `spec.zones` is non-empty. Sample lookup goes through
///   `zone_paths` and resolves `(note, velocity, rr_idx)` directly via
///   [`resolve_zone`](Self::resolve_zone). Used by Spectrasonics-style
///   libraries (Omnisphere, Trilian) where the keymap is metadata, not
///   filenames.
///
/// Cloning is cheap-ish (spec + path lists; the pack's audio bytes are
/// shared) — per-mic kit engines clone one loaded patch per mic.
#[derive(Clone)]
pub struct PlayerPatch {
    pub spec: LibrarySpec,
    pub map: SampleMap,
    /// Absolute paths parallel to `spec.zones` (zone mode only; empty otherwise).
    pub zone_paths: Vec<std::path::PathBuf>,
    /// Absolute paths parallel to `spec.grooves`. Empty when the spec has none.
    pub groove_paths: Vec<std::path::PathBuf>,
    /// Absolute paths parallel to `spec.wavetables`. Empty when the spec has none.
    pub wavetable_paths: Vec<std::path::PathBuf>,
    pub prepared_cache_dir: Option<std::path::PathBuf>,
    /// When loaded from a `.signalpack`, the pack itself supplies all audio.
    /// `SampleEngine` builds its cache directly from this rather than from
    /// disk, so no on-disk source files need exist.
    pub pack: Option<SignalPcmPack>,
    /// A sample cache shared with other engines built from this patch (one
    /// decode per sample, process-wide): offline renderers that run many
    /// engines over the same library. `None`: each engine builds its own.
    pub shared_cache: Option<engine::cache::SampleCache>,
    /// Its Time Machine II zones' pitch marks (`ZoneSpec::tm2_block`),
    /// found as their samples are warmed; clones share them.
    pub tm2_marks: engine::tm2::MarkTable,
}

/// Resolved zone match: where to read the sample plus how to play it.
#[derive(Debug, Clone)]
pub struct ResolvedZone {
    pub path: std::path::PathBuf,
    /// Pitch at which the sample plays back unchanged.
    pub root_key: u8,
    /// Per-zone gain in dB.
    pub gain_db: f32,
    /// Per-zone fine-tune in cents (added on top of the root-key transposition).
    pub tune_cents: f32,
}

impl PlayerPatch {
    /// Load a spec and scan WAV files under `samples_root`.
    ///
    /// If the spec carries explicit `zones`, the patch is built in zone mode and
    /// the on-disk filename scan is skipped (zoned libraries have arbitrary
    /// filenames that the convention parser cannot handle).
    ///
    /// # Errors
    ///
    /// Returns an error if the spec file cannot be read or is invalid, or if
    /// scanning the samples directory fails.
    pub fn load(spec_path: &Path, samples_root: &Path) -> Result<Self, SamplerError> {
        // A library in the Signal home (an old disk's path too) is found
        // in this machine's.
        let spec_path = &assets::on_disk(spec_path)?;
        let samples_root = &assets::on_disk(samples_root)?;
        let spec = LibrarySpec::from_file(spec_path)?;
        let zoned = !spec.zones.is_empty();
        let zone_paths = if zoned {
            spec.zones.iter().map(|z| samples_root.join(&z.file)).collect()
        } else {
            Vec::new()
        };
        let groove_paths = spec.grooves.iter().map(|g| samples_root.join(&g.file)).collect();
        let wavetable_paths = spec.wavetables.iter().map(|w| samples_root.join(&w.file)).collect();
        // Filename-scan only when neither zones nor grooves carry the layout.
        let convention_mode = !zoned && spec.grooves.is_empty();
        let map = if convention_mode {
            SampleMap::scan(samples_root)?
        } else {
            SampleMap::empty()
        };
        let prepared_cache_dir = engine::cache::default_prepared_cache_dir(samples_root);
        let prepared_cache_dir = prepared_cache_dir.join("index.tsv").exists().then_some(prepared_cache_dir);
        Ok(Self {
            spec,
            map,
            zone_paths,
            groove_paths,
            wavetable_paths,
            prepared_cache_dir,
            pack: None,
            shared_cache: None,
            tm2_marks: engine::tm2::MarkTable::default(),
        })
    }

    /// Load a patch whose **samples** come from `zones_path` (a zone spec) but
    /// whose **engine config** — sections / mics / dynamics / articulations /
    /// legato engine / keyswitch + CC58 map — comes from a separate descriptive
    /// spec at `config_path`.
    ///
    /// Cinematic Studio libraries ship this way: `zones.styx` (or a per-section
    /// `_patches/<section>/library.styx`) carries only the sample paths, and its
    /// own header says to load `cinematic-strings.styx` alongside it for the
    /// engine config. Without the config, the runtime has no articulation
    /// definitions or keyswitch/CC58 map, so articulation switching can't work.
    ///
    /// # Errors
    ///
    /// Returns an error if either spec file cannot be read or is invalid.
    pub fn load_merged(config_path: &Path, zones_path: &Path, samples_root: &Path) -> Result<Self, SamplerError> {
        let mut patch = Self::load(zones_path, samples_root)?;
        let cfg = LibrarySpec::from_file(config_path)?;
        // Overlay the descriptive config; keep the zone spec's samples
        // (zones / zone_paths / grooves / wavetables / map stay as loaded).
        patch.spec.sections = cfg.sections;
        patch.spec.mics = cfg.mics;
        patch.spec.dynamics = cfg.dynamics;
        patch.spec.articulations = cfg.articulations;
        patch.spec.legato_engine = cfg.legato_engine;
        patch.spec.short_note_timing = cfg.short_note_timing;
        patch.spec.keyswitch = cfg.keyswitch;
        patch.spec.fretboard = cfg.fretboard;
        patch.spec.performance = cfg.performance;
        // Live legato gating is playing behaviour too — it belongs with the
        // config (CSS sets it so every connected note is a transition, as in
        // Kontakt). Dropping it here left the engine's 2-semitone default.
        patch.spec.live_legato_interval_max = cfg.live_legato_interval_max;
        patch.spec.live_chord_window_ms = cfg.live_chord_window_ms;
        // A section's own decoded numbers (`section.styx` beside its zones).
        if let Some(overlay) = zones_path.parent().map(|d| d.join("section.styx")).filter(|p| p.exists()) {
            crate::spec::SectionOverlay::from_file(&overlay)?.apply(&mut patch.spec);
        }
        Ok(patch)
    }

    /// Build a patch from an already-parsed spec with an empty sample map.
    #[must_use]
    pub fn from_spec(spec: LibrarySpec) -> Self {
        Self {
            spec,
            map: SampleMap::empty(),
            zone_paths: Vec::new(),
            groove_paths: Vec::new(),
            wavetable_paths: Vec::new(),
            prepared_cache_dir: None,
            pack: None,
            shared_cache: None,
            tm2_marks: engine::tm2::MarkTable::default(),
        }
    }

    /// Load a patch directly from a `.signalpack`.
    ///
    /// The pack's embedded styx supplies the [`LibrarySpec`]; sample data
    /// decodes straight from the pack body — no on-disk audio required.
    ///
    /// Wavetables are ignored entirely (out of scope for the sampler engine).
    /// Grooves with no explicit `zones` are surfaced as one synthesized zone
    /// per groove rooted at `slice_base_note` so a single MIDI key triggers
    /// the whole loop. Slicing and time-stretch are intentionally not
    /// implemented — the loop plays sample-rate-locked at original tempo.
    ///
    /// # Errors
    ///
    /// Returns an error if the pack file cannot be opened or parsed.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_pack(pack_path: &Path) -> Result<Self, SamplerError> {
        use crate::engine::cache::SignalPcmPack;
        let pack = SignalPcmPack::open(&crate::assets::on_disk(pack_path)?)?;
        Self::from_opened_pack(pack)
    }

    /// [`from_pack`](Self::from_pack) over a pack handed over as one
    /// in-memory buffer — the wasm path (a fetched pack), and anything else
    /// with no file to open. See also [`crate::pack_registry`].
    ///
    /// # Errors
    ///
    /// Returns an error if the bytes do not represent a valid `.signalpack`.
    pub fn from_pack_bytes(bytes: Vec<u8>) -> Result<Self, SamplerError> {
        let pack = crate::engine::cache::SignalPcmPack::open_bytes(bytes)?;
        Self::from_opened_pack(pack)
    }

    /// Build a patch from an ALREADY-OPENED pack, however its bytes arrived
    /// (mmap'd file, in-memory buffer, registry clone).
    ///
    /// # Errors
    ///
    /// Returns an error if the pack is malformed or lacks an embedded spec.
    pub fn from_opened_pack(pack: crate::engine::cache::SignalPcmPack) -> Result<Self, SamplerError> {
        let mut spec = pack::parse_embedded_spec(&pack)?;

        // Stylus / groove libraries: synthesize one zone per groove so the
        // existing zone-mode playback path triggers the whole loop on
        // note-on. This is the documented simplification — no slicing, no
        // time-stretch, no tempo sync. A single key (slice_base_note, or 36
        // by default) plays the entire loop at its native sample rate.
        if spec.zones.is_empty() && !spec.grooves.is_empty() {
            for g in &spec.grooves {
                let root = if g.slice_base_note == 0 { 36 } else { g.slice_base_note };
                spec.zones.push(crate::spec::ZoneSpec {
                    file: g.file.clone(),
                    key_min: root,
                    key_max: root,
                    root_key: root,
                    vel_min: 0,
                    vel_max: 127,
                    rr_index: 0,
                    rr_mode: String::new(),
                    gain_db: 0.0,
                    pan: 0.0,
                    tune_cents: 0.0,
                    sample_start: 0,
                    start_mod: None,
                    tm2_block: 0,
                    fixed_pitch: false,
                    velocity_trim_db: Vec::new(),
                    variant_starts: Vec::new(),
                    disabled: false,
                    borrowed: false,
                    marcato_start: 0,
                    marcato_gains_db: Vec::new(),
                    sample_end: 0,
                    loop_start: 0,
                    loop_end: 0,
                    loop_xfade: 0,
                    fade_in: 0,
                    release_start: 0,
                    playback_mode: String::new(),
                    trigger_mode: String::new(),
                    trigger_cc: 0,
                    trigger_value_min: 0,
                    trigger_value_max: 0,
                    pedal_state: String::new(),
                    mic: String::new(),
                    articulation: String::new(),
                    dynamic: String::new(),
                    direction: String::new(),
                    interval: 0,
                    string: 0,
                    stroke: String::new(),
                    lead_in_ms: 0.0,
                    arrival_ms: 0.0,
                    group: String::new(),
                    group_polyphony: 0,
                    choke_group: String::new(),
                    off_by: Vec::new(),
                    section: String::new(),
                    variant: String::new(),
                });
            }
        }

        // Build zone_paths from the relative file fields. The pack's
        // entry_for_path uses suffix-matching, so a relative or absolute
        // path resolves the same entry — we use the relative path verbatim
        // so the lookup is direct.
        let zone_paths: Vec<std::path::PathBuf> = spec.zones.iter().map(|z| std::path::PathBuf::from(&z.file)).collect();
        let groove_paths: Vec<std::path::PathBuf> = spec.grooves.iter().map(|g| std::path::PathBuf::from(&g.file)).collect();

        // Convention-mode packs (older Keyscape, CSS pre-zone-rewrite) ship
        // with no `zones` array — the engine resolves samples by parsing the
        // filenames of every entry. Build the SampleMap directly from the
        // pack's entry list so playback works even when no on-disk source
        // is available.
        let map = if spec.zones.is_empty() && spec.grooves.is_empty() {
            SampleMap::from_paths(pack.entry_paths().map(std::path::Path::to_path_buf))
        } else {
            SampleMap::empty()
        };

        // Re-derive each articulation's dynamic / RR list from the actual
        // sample map. The spec stored in the pack header is whatever the
        // importer wrote at pack-build time, which can be stale or wrong
        // (e.g. Keyscape Classic `clrr10` was authored with a single
        // "127" dynamic but the v01..v19 velocity-layer samples encode 19
        // dynamics — the spec list misses 18 of them). Trusting the map
        // here keeps spec + samples consistent regardless of importer
        // quirks.
        {
            use std::collections::{BTreeMap, BTreeSet};
            let mut by_artic: BTreeMap<String, (BTreeSet<String>, BTreeSet<usize>)> = BTreeMap::new();
            for (k, _) in map.iter() {
                let e = by_artic.entry(k.articulation.clone()).or_default();
                e.0.insert(k.dynamic.clone());
                e.1.insert(k.rr);
            }
            for a in &mut spec.articulations {
                if let Some((dyns, rrs)) = by_artic.get(&a.id) {
                    if !dyns.is_empty() {
                        a.dynamics = dyns.iter().cloned().collect();
                    }
                    if !rrs.is_empty() {
                        let max_rr = rrs.iter().max().copied().unwrap_or(0) + 1;
                        a.rr = max_rr.max(1);
                    }
                }
            }
        }

        Ok(Self {
            spec,
            map,
            zone_paths,
            groove_paths,
            wavetable_paths: Vec::new(),
            prepared_cache_dir: None,
            pack: Some(pack),
            shared_cache: None,
            tm2_marks: engine::tm2::MarkTable::default(),
        })
    }

    /// Whether the patch is in zone mode (explicit `(key × vel × RR)` zones).
    #[must_use]
    pub fn is_zoned(&self) -> bool {
        !self.zone_paths.is_empty()
    }

    #[must_use]
    pub fn total_samples(&self) -> usize {
        let base = if self.is_zoned() { self.zone_paths.len() } else { self.map.total() };
        base + self.groove_paths.len() + self.wavetable_paths.len()
    }

    pub fn sample_paths(&self) -> Box<dyn Iterator<Item = &std::path::PathBuf> + '_> {
        let base: Box<dyn Iterator<Item = &std::path::PathBuf> + '_> = if self.is_zoned() {
            Box::new(self.zone_paths.iter())
        } else {
            Box::new(self.map.paths())
        };
        Box::new(base.chain(self.groove_paths.iter()).chain(self.wavetable_paths.iter()))
    }

    /// Sample paths ordered by `|note - center|` so the middle of the
    /// keyboard decodes first and the extremes last. Used by the
    /// background preloader so the most-played range comes online first.
    /// `center` defaults to 60 (middle C) at the call site.
    ///
    /// - Zone-mode patches: zones sorted by `|root_key - center|`.
    /// - Convention-mode patches: sample-map entries sorted by `|note - center|`.
    /// - Grooves + wavetables: appended last (no inherent pitch priority).
    #[must_use]
    pub fn sample_paths_centered(&self, center: u8) -> Vec<std::path::PathBuf> {
        let center = center as i32;
        let mut out: Vec<std::path::PathBuf> = Vec::new();
        if self.is_zoned() {
            let mut indexed: Vec<(i32, &std::path::PathBuf)> = self
                .spec
                .zones
                .iter()
                .zip(self.zone_paths.iter())
                .map(|(z, p)| ((z.root_key as i32 - center).abs(), p))
                .collect();
            indexed.sort_by_key(|(d, _)| *d);
            out.extend(indexed.into_iter().map(|(_, p)| p.clone()));
        } else {
            let mut indexed: Vec<(i32, std::path::PathBuf)> =
                self.map.iter().map(|(k, p)| ((k.note as i32 - center).abs(), p.clone())).collect();
            indexed.sort_by_key(|(d, _)| *d);
            out.extend(indexed.into_iter().map(|(_, p)| p));
        }
        out.extend(self.groove_paths.iter().cloned());
        out.extend(self.wavetable_paths.iter().cloned());
        out
    }

    /// Sample paths ordered **coverage-first**: one sample for every note
    /// (nearest `center` first), then each note's second, and so on.
    ///
    /// This is the order a *bounded* preload wants.
    /// [`sample_paths_centered`](Self::sample_paths_centered) sorts purely by
    /// distance from the centre, so truncating it loads every dynamic of a
    /// narrow band of keys and leaves the rest of the keyboard with no body
    /// voice at all. Round-robining across notes spends the same budget on a
    /// playable instrument: every key sounds, dense velocity layers fill in
    /// as the budget allows.
    #[must_use]
    pub fn sample_paths_playable(&self, center: u8) -> Vec<std::path::PathBuf> {
        use std::collections::BTreeMap;
        let center = center as i32;
        // note → its samples, in declaration order.
        let mut by_note: BTreeMap<i32, Vec<std::path::PathBuf>> = BTreeMap::new();
        if self.is_zoned() {
            for (z, p) in self.spec.zones.iter().zip(self.zone_paths.iter()) {
                by_note.entry(z.root_key as i32).or_default().push(p.clone());
            }
        } else {
            for (k, p) in self.map.iter() {
                by_note.entry(k.note as i32).or_default().push(p.clone());
            }
        }
        // Notes nearest the centre get their samples first within each round.
        let mut notes: Vec<i32> = by_note.keys().copied().collect();
        notes.sort_by_key(|n| (n - center).abs());
        let depth = by_note.values().map(std::vec::Vec::len).max().unwrap_or(0);
        let mut out = Vec::new();
        for round in 0..depth {
            for note in &notes {
                if let Some(p) = by_note.get(note).and_then(|v| v.get(round)) {
                    out.push(p.clone());
                }
            }
        }
        out.extend(self.groove_paths.iter().cloned());
        out.extend(self.wavetable_paths.iter().cloned());
        out
    }

    #[must_use]
    pub fn resolve(&self, query: &crate::sample_map::SampleQuery<'_>) -> Option<(std::path::PathBuf, u8)> {
        self.map.resolve(&self.spec, query)
    }

    /// Resolve a zone for `(note, velocity)`, RR-cycling within the matching set.
    ///
    /// Returns `None` if the patch is not in zone mode or no zone contains the
    /// `(note, velocity)` point. Multiple matching zones form a round-robin
    /// group; `rr_idx` is reduced modulo the group size.
    #[must_use]
    pub fn resolve_zone(&self, note: u8, velocity: u8, rr_idx: usize) -> Option<ResolvedZone> {
        if !self.is_zoned() {
            return None;
        }
        // Indices of zones whose (key range, vel range) contains the point.
        let candidates: Vec<usize> = self
            .spec
            .zones
            .iter()
            .enumerate()
            .filter(|(_, z)| z.contains(note, velocity))
            .map(|(i, _)| i)
            .collect();
        if candidates.is_empty() {
            return None;
        }
        let pick = candidates[rr_idx % candidates.len()];
        let z = &self.spec.zones[pick];
        Some(ResolvedZone {
            path: self.zone_paths[pick].clone(),
            root_key: z.root_key,
            gain_db: z.gain_db,
            tune_cents: z.tune_cents,
        })
    }

    /// EVERY zone that could sound for `note`/`velocity` — all the
    /// round-robin alternatives, not just the one a given rr index lands
    /// on.
    ///
    /// [`resolve_zone`](Self::resolve_zone) picks
    /// `candidates[rr_idx % candidates.len()]`, so a warm that only
    /// resolves rr 0 opens ONE of them and leaves the rest unopened. On a
    /// piano with several round-robins per key that means most presses ask
    /// for a sample nobody opened — heard as wrong or missing samples.
    /// Warming needs the whole candidate set.
    #[must_use]
    pub fn resolve_zone_candidates(&self, note: u8, velocity: u8) -> Vec<std::path::PathBuf> {
        if !self.is_zoned() {
            return Vec::new();
        }
        self.spec
            .zones
            .iter()
            .enumerate()
            .filter(|(_, z)| z.contains(note, velocity))
            .map(|(i, _)| self.zone_paths[i].clone())
            .collect()
    }

    #[must_use]
    pub fn legato_delay_expressive(&self, velocity: u8) -> Option<u32> {
        self.spec.legato_engine.as_ref()?.expressive.as_ref()?.delay_for_velocity(velocity)
    }

    #[must_use]
    pub fn legato_delay_low_latency(&self, velocity: u8) -> Option<u32> {
        self.spec.legato_engine.as_ref()?.low_latency.as_ref()?.delay_for_velocity(velocity)
    }

    #[must_use]
    pub fn short_note_pre_delay_ms(&self) -> u32 {
        self.spec.short_note_timing.as_ref().map_or(0, |t| t.pre_delay_ms)
    }
}

#[cfg(test)]
mod tests;
