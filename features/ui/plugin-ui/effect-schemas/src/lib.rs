//! Each built-in effect's engine state as a face package is checked
//! against it ([`effect_face::Schema`]): its contract's parameters, the
//! parameter that picks its algorithm, its analysis feeds, and the schema
//! version packages name.
//!
//! **Raise an effect's version** when a parameter a package may map is
//! renamed, removed or changes its units: a package written for the newer
//! one is then refused by an older Studio rather than misread. Adding a
//! parameter needs no new version (an old face just doesn't show it; an old
//! Pro is refused for leaving it out, which is the truth).

use effect_face::{Added, Algorithms, Schema};

/// The compressor's schema version.
pub const COMP_VERSION: u32 = 1;

/// The EQ's schema version.
pub const EQ_VERSION: u32 = 1;

/// The EQ engine's spectra (the stage's input before it, its output after
/// it, and the key when it has one), and the levels into and out of its
/// block (the chain's taps, which the host feeds for any block). Each
/// band's own are [`eq_feeds`]'.
const EQ_FEEDS: &[&str] = &["spectrum", "spectrum_input", "spectrum_sidechain", "input", "output"];

/// The analysis feeds every dynamics effect's meters can show.
const DYNAMICS_FEEDS: &[&str] = &[
    "gain_reduction",
    "input",
    "output",
    "gain_reduction_history",
    "input_history",
    "output_history",
];

/// What an effect that holds a level measures for its own panel
/// (`dynamics_dsp::panel`): the level it hears now, and the fine traces a
/// whole window draws.
const PANEL_FEEDS: &[&str] = &["sidechain", "input_trace", "output_trace", "gain_reduction_trace", "beat_trace"];

/// `feeds`, one list after another.
fn listed(feeds: &[&[&str]]) -> Vec<String> {
    feeds.iter().copied().flatten().map(|f| (*f).to_string()).collect()
}

/// The compressor (`comp`): one stage's parameters, its profiles as its
/// algorithms.
#[must_use]
pub fn comp() -> Schema {
    Schema {
        effect: "comp".into(),
        version: COMP_VERSION,
        parameters: comp::parameters(),
        algorithm: Some(Algorithms {
            param: comp::id::PROFILE.into(),
            values: comp::profiles::PROFILES
                .iter()
                .enumerate()
                .map(|(at, p)| (p.id.to_string(), at as f64))
                .collect(),
            added: None,
        }),
        feeds: comp_feeds(),
    }
}

/// The compressor's feeds beside every dynamics effect's: spectra (its key's
/// behind the side-chain's level and EQ), momentary loudness, the key's
/// level, the threshold in force, the mean beside the peak history and the fine
/// trace a whole window draws, with its beats; and
/// per band (`band_reduction_3`) its gain reduction.
const COMP_FEEDS: &[&str] = &[
    "spectrum",
    "spectrum_input",
    "spectrum_sidechain",
    "input_loudness",
    "output_loudness",
    "sidechain",
    "auto_threshold",
    "input_mean_history",
    "output_mean_history",
    "input_trace",
    "output_trace",
    "gain_reduction_trace",
    "beat_trace",
];

fn comp_feeds() -> Vec<String> {
    let bands = (0..=comp::CROSSOVERS.len()).map(|band| comp::band_id("band_reduction", band));
    let whole = DYNAMICS_FEEDS.iter().chain(COMP_FEEDS).map(|f| (*f).to_string());
    whole.chain(bands).collect()
}

/// The saturator's feeds: spectra in, out and of each band
/// (`spectrum_band_2`), each band's levels, live drive and dynamics, and
/// where each modulation source, slot and pad stands; how the circuit and
/// each band bend the sound (`transfer`, `reach` and `harmonics`, as
/// `saturation-engine`'s `Shape` says them); and the levels either side of
/// its block, which the host feeds for any effect.
fn saturation_feeds() -> Vec<String> {
    let numbered = [
        ("spectrum_band", saturation::MAX_BANDS),
        ("band_input", saturation::MAX_BANDS),
        ("band_output", saturation::MAX_BANDS),
        ("band_drive", saturation::MAX_BANDS),
        ("band_dynamics", saturation::MAX_BANDS),
        ("source", saturation::MAX_MOD_SOURCES),
        ("source_phase", saturation::MAX_MOD_SOURCES),
        ("source_input", saturation::MAX_MOD_SOURCES),
        ("slot", saturation::MAX_MOD_SLOTS),
        ("pad_x", saturation::multiband::PADS),
        ("pad_y", saturation::multiband::PADS),
        ("transfer_band", saturation::MAX_BANDS),
        ("reach_band", saturation::MAX_BANDS),
        ("harmonics_band", saturation::MAX_BANDS),
    ];
    let whole = ["spectrum", "spectrum_input", "input", "output", "transfer", "reach", "harmonics"].map(str::to_string);
    whole
        .into_iter()
        .chain(
            numbered
                .into_iter()
                .flat_map(|(name, count)| (1..=count).map(move |at| format!("{name}_{at}"))),
        )
        .collect()
}

/// The gate's schema version.
pub const GATE_VERSION: u32 = 1;

/// The gate (`gate`): its style (Classic, Drum) as its algorithm.
#[must_use]
pub fn gate() -> Schema {
    Schema {
        effect: "gate".into(),
        version: GATE_VERSION,
        parameters: gate::parameters(),
        algorithm: Some(Algorithms {
            param: gate::id::STYLE.into(),
            values: gate::STYLE_NAMES
                .iter()
                .enumerate()
                .map(|(at, name)| (name.to_lowercase(), at as f64))
                .collect(),
            added: None,
        }),
        feeds: listed(&[DYNAMICS_FEEDS, PANEL_FEEDS]),
    }
}

/// The de-esser's schema version.
pub const DEESSER_VERSION: u32 = 1;

/// The de-esser (`de-esser`): one algorithm; the spectrum it listens to
/// besides the dynamics feeds.
#[must_use]
pub fn deesser() -> Schema {
    Schema {
        effect: "de-esser".into(),
        version: DEESSER_VERSION,
        parameters: deesser::parameters(),
        algorithm: None,
        feeds: listed(&[DYNAMICS_FEEDS, PANEL_FEEDS, &["spectrum"]]),
    }
}

/// The EQ (`eq`): one stage's parameters, its models as its algorithms.
#[must_use]
pub fn eq() -> Schema {
    Schema {
        effect: "eq".into(),
        version: EQ_VERSION,
        parameters: eq::parameters(),
        algorithm: Some(Algorithms {
            param: eq::id::MODEL.into(),
            values: eq::MODELS.iter().enumerate().map(|(at, m)| (m.id.to_string(), at as f64)).collect(),
            added: None,
        }),
        feeds: eq_feeds(),
    }
}

/// The EQ's feeds, and per band (`band_gain_3`) its gain as its dynamics
/// have moved it, the level they hear and the threshold it's held against.
fn eq_feeds() -> Vec<String> {
    let bands = (0..eq::BANDS).flat_map(|band| ["band_gain", "band_trigger", "band_threshold"].map(|name| eq::band_id(name, band)));
    EQ_FEEDS.iter().map(|f| (*f).to_string()).chain(bands).collect()
}

/// The levels into and out of a block: the chain's taps either side of it,
/// which the host feeds for any effect.
const LEVEL_FEEDS: &[&str] = &["input", "output"];

/// What an effect that colours a sound shows of it: its spectrum before
/// and after.
const SIDES_FEEDS: &[&str] = &["spectrum_input", "spectrum"];

/// The reverb's: the spectrum of what comes out, of what goes in and of the
/// reverb alone (`reverb-engine`'s `ReverbController::spectra`), how long
/// the tail rings at each of the spectra's frequencies and altogether, in
/// seconds (`ReverbController::tail`), the same without its decay bands, the
/// reverb's own level, the chain's levels, and what a panel makes of the
/// spectrum (`reverb::live::PAST`).
const REVERB_FEEDS: &[&str] = &[
    "spectrum",
    "spectrum_input",
    "spectrum_wet",
    "wet",
    "tail_span",
    "tail_plain",
    "tail_curve",
    "tail_seconds",
    "tail_past",
    "input",
    "output",
];

/// The limiter's schema version.
pub const LIMITER_VERSION: u32 = 1;

/// The limiter (`limiter`): its levels, the traces, and how high a converter
/// draws what comes out.
#[must_use]
pub fn limiter() -> Schema {
    Schema {
        effect: "limiter".into(),
        version: LIMITER_VERSION,
        parameters: limiter::parameters(),
        algorithm: None,
        feeds: listed(&[LEVEL_FEEDS, PANEL_FEEDS, &["gain_reduction", "output_true_peak"]]),
    }
}

/// The true peak limiter's schema version.
pub const MASTER_LIMITER_VERSION: u32 = 1;

/// The true peak limiter a mix ends with (`master-limiter`), its feeds the
/// limiter's.
#[must_use]
pub fn master_limiter() -> Schema {
    Schema {
        effect: "master-limiter".into(),
        version: MASTER_LIMITER_VERSION,
        parameters: limiter::master_parameters(),
        ..limiter()
    }
}

/// The transient designer's schema version.
pub const TRANSIENT_VERSION: u32 = 1;

/// The transient designer (`transient`): its levels, the traces, and what it
/// adds (over 0 dB) or takes.
#[must_use]
pub fn transient() -> Schema {
    Schema {
        effect: "transient".into(),
        version: TRANSIENT_VERSION,
        parameters: transient::parameters(),
        algorithm: None,
        feeds: listed(&[LEVEL_FEEDS, PANEL_FEEDS, &["gain_reduction"]]),
    }
}

/// The saturator's schema version.
pub const SATURATION_VERSION: u32 = 1;

/// The saturator (`saturation`): its profiles (the "Space") as its
/// algorithms, by their persisted ids. No feeds: its engine publishes no
/// analysis (the multiband monitor's band spectra and source levels are
/// read through `saturation-dsp`'s own slot, not the block's feeds).
#[must_use]
pub fn saturation() -> Schema {
    Schema {
        effect: "saturation".into(),
        version: SATURATION_VERSION,
        parameters: saturation::parameters(),
        algorithm: Some(Algorithms {
            param: saturation::id::PROFILE.into(),
            values: saturation::profiles::PROFILES
                .iter()
                .enumerate()
                .map(|(at, p)| (p.id.to_string(), at as f64))
                .collect(),
            added: None,
        }),
        feeds: saturation_feeds(),
    }
}

/// The delay's feeds: the chain's levels, and the repeats alone, before the
/// mix: their level (linear peak, left and right) and spectrum (dB, 20 Hz to
/// 20 kHz even in pitch), from `delay-engine`'s `Meters`.
///
/// `repeats` is the sound and each repeat of it as rows (`delay::live`), and
/// `loop_left` and `loop_right` one trip through the loop's filters, dB at
/// the spectrum's frequencies: `DelayController::feeds`.
const DELAY_FEEDS: &[&str] = &["input", "output", "wet", "spectrum_wet", "repeats", "loop_left", "loop_right"];

/// The delay's schema version.
pub const DELAY_VERSION: u32 = 1;

/// The delay (`delay`): one stage's parameters, its profiles (the
/// "Space": Digital, Tape, Bucket Brigade…) as its algorithms, by their
/// persisted ids. Its engine publishes no analysis: the levels into and
/// out of its block are the chain's taps.
#[must_use]
pub fn delay() -> Schema {
    Schema {
        effect: "delay".into(),
        version: DELAY_VERSION,
        parameters: delay::parameters(),
        algorithm: Some(Algorithms {
            param: delay::id::PROFILE.into(),
            values: delay::profiles::PROFILES
                .iter()
                .enumerate()
                .map(|(at, p)| (p.id.to_string(), at as f64))
                .collect(),
            added: None,
        }),
        feeds: DELAY_FEEDS.iter().map(|f| (*f).to_string()).collect(),
    }
}

/// The reverb's schema version.
pub const REVERB_VERSION: u32 = 1;

/// The reverb (`reverb`): one stage's parameters (its post EQ's and its
/// decay EQ's bands among them), its profiles (Concert Hall, Plate,
/// Spring…) as its algorithms, by their persisted ids. Its feeds are its
/// spectra (in, out and the reverb alone) and the chain's levels.
#[must_use]
pub fn reverb() -> Schema {
    Schema {
        effect: "reverb".into(),
        version: REVERB_VERSION,
        parameters: reverb::parameters(),
        algorithm: Some(Algorithms {
            param: reverb::id::PROFILE.into(),
            values: reverb::profiles::PROFILES
                .iter()
                .enumerate()
                .map(|(at, p)| (p.id.to_string(), at as f64))
                .collect(),
            added: None,
        }),
        feeds: REVERB_FEEDS.iter().map(|f| (*f).to_string()).collect(),
    }
}

/// The modulation effect's schema version.
pub const MODULATION_VERSION: u32 = 1;

/// The modulation effect (`modulation`): its circuits (eleven choruses,
/// two flangers, three vibratos, three tremolos, three wahs, and the two
/// phasers added since) as its algorithms, by their persisted ids. No analysis of its own; the levels
/// in and out are the chain's.
#[must_use]
pub fn modulation() -> Schema {
    Schema {
        effect: "modulation".into(),
        version: MODULATION_VERSION,
        parameters: modulation::parameters(),
        algorithm: Some(Algorithms {
            param: modulation::id::PROFILE.into(),
            values: modulation::profiles::PROFILES
                .iter()
                .enumerate()
                .map(|(at, p)| (p.id.to_string(), at as f64))
                .collect(),
            added: Some(Added {
                param: modulation::id::ADDED.into(),
                algorithms: modulation::profiles::ADDED
                    .iter()
                    .map(|p| (p.id.to_string(), p.name.to_string()))
                    .collect(),
            }),
        }),
        feeds: LEVEL_FEEDS.iter().chain(&MOTION_FEEDS).map(|f| (*f).to_string()).collect(),
    }
}

/// Where the modulation stands while it plays (`modulation-engine`'s
/// `Readings`): the lights along its picture, how high each line is now,
/// where it stands between the sides and how loud it is, the movement's own
/// place, its slow second one alone (what stands still is drawn anew when it
/// moves, so it doesn't come with what moves every frame), and what a wah that
/// follows the playing just did.
pub const MOTION_FEEDS: [&str; 7] = [
    "motion_light",
    "motion_now",
    "motion_place",
    "motion_loud",
    "motion_moment",
    "motion_slow",
    "motion_heard",
];

/// The pitch shifter's schema version.
pub const PITCH_VERSION: u32 = 1;

/// The pitch shifter's engines' ids, in `pitch::ENGINES`' order (a
/// package names one; persisted: never change, only append). The contract
/// names its engines by position and display name only, so the ids are
/// kept here.
pub const PITCH_ENGINE_IDS: [&str; 7] = ["psola", "wsola", "granular", "spectral", "poly_octave", "octave_divider", "pll"];

/// The pitch shifter (`pitch`): its engines (`algo`: PSOLA, WSOLA,
/// Granular, Spectral and the three octave-only ones) as its algorithms.
#[must_use]
pub fn pitch() -> Schema {
    Schema {
        effect: "pitch".into(),
        version: PITCH_VERSION,
        parameters: pitch::parameters(),
        algorithm: Some(Algorithms {
            param: pitch::id::ENGINE.into(),
            values: PITCH_ENGINE_IDS
                .iter()
                .enumerate()
                .map(|(at, id)| ((*id).to_string(), at as f64))
                .collect(),
            added: None,
        }),
        feeds: listed(&[LEVEL_FEEDS, SIDES_FEEDS]),
    }
}

/// The unison's schema version.
pub const UNISON_VERSION: u32 = 1;

/// The unison (`unison`): the engine its voices shift with (`algo`:
/// PSOLA, WSOLA, Granular, the pitch shifter's first three, by the same
/// ids) as its algorithms.
#[must_use]
pub fn unison() -> Schema {
    Schema {
        effect: "unison".into(),
        version: UNISON_VERSION,
        parameters: unison::parameters(),
        algorithm: Some(Algorithms {
            param: unison::id::ENGINE.into(),
            values: PITCH_ENGINE_IDS[..unison::ENGINES.len()]
                .iter()
                .enumerate()
                .map(|(at, id)| ((*id).to_string(), at as f64))
                .collect(),
            added: None,
        }),
        feeds: listed(&[LEVEL_FEEDS, SIDES_FEEDS]),
    }
}

/// The amp simulator's schema version.
pub const AMP_SIM_VERSION: u32 = 1;

/// The amp simulator (`amp-sim`): its amp capture's trims. No algorithm:
/// the amp and its cabinet are files the block's state names
/// (`amp_sim::Rig`), not a parameter.
#[must_use]
pub fn amp_sim() -> Schema {
    Schema {
        effect: "amp-sim".into(),
        version: AMP_SIM_VERSION,
        parameters: amp_sim::parameters(),
        algorithm: None,
        feeds: listed(&[LEVEL_FEEDS, SIDES_FEEDS]),
    }
}

/// The capture player's schema version.
pub const NAM_VERSION: u32 = 1;

/// The capture player (`nam`): a NAM capture's trims, the capture a file
/// its block names. No algorithm.
#[must_use]
pub fn nam() -> Schema {
    Schema {
        effect: "nam".into(),
        version: NAM_VERSION,
        parameters: nam::parameters(),
        algorithm: None,
        feeds: listed(&[LEVEL_FEEDS, SIDES_FEEDS]),
    }
}

/// The cabinet's schema version.
pub const CAB_VERSION: u32 = 1;

/// The cabinet on its own (`cab`, `amp_sim::cab`): its level after the
/// impulse response, the response a file its block names. No algorithm; it
/// shows what the response does to every frequency.
#[must_use]
pub fn cab() -> Schema {
    Schema {
        effect: "cab".into(),
        version: CAB_VERSION,
        parameters: amp_sim::cab::parameters(),
        algorithm: None,
        feeds: listed(&[LEVEL_FEEDS, &["spectrum_response"]]),
    }
}

/// The drum trigger's schema version.
pub const DRUM_TRIGGER_VERSION: u32 = 1;

/// The drum trigger (`drum-trigger`): how it finds a hit is its algorithm,
/// which no face is made for; besides the levels, what it hears and every
/// hit it found over the last seconds.
#[must_use]
pub fn drum_trigger() -> Schema {
    Schema {
        effect: "drum-trigger".into(),
        version: DRUM_TRIGGER_VERSION,
        parameters: drum_trigger::parameters(),
        algorithm: None,
        feeds: listed(&[LEVEL_FEEDS, &["input_trace", "sidechain", "hit_levels", "hit_velocities"]]),
    }
}

/// The microphones' schema version.
pub const MIC_MODELING_VERSION: u32 = 1;

/// The microphones (`mic-modeling`): which are modelled, how each is turned
/// and how the two are heard together. No algorithm of its own.
#[must_use]
pub fn mic_modeling() -> Schema {
    Schema {
        effect: "mic-modeling".into(),
        version: MIC_MODELING_VERSION,
        parameters: mic_modeling::parameters(),
        algorithm: None,
        feeds: listed(&[LEVEL_FEEDS]),
    }
}

/// Live pitch correction's schema version.
pub const PITCH_CORRECTION_VERSION: u32 = 1;

/// Live pitch correction (`pitch-correction`): one algorithm; besides the
/// levels, how far the pitch sung and the pitch played are from the note over
/// the last seconds, in cents, and the note meant now.
#[must_use]
pub fn pitch_correction() -> Schema {
    Schema {
        effect: "pitch-correction".into(),
        version: PITCH_CORRECTION_VERSION,
        parameters: pitch_correction::parameters(),
        algorithm: None,
        feeds: LEVEL_FEEDS
            .iter()
            .copied()
            .chain(["pitch_sung", "pitch_played", "pitch_note", "note_sung", "note_aimed", "pitch_pull"])
            .map(str::to_string)
            .chain((0..12).map(|key| format!("pitch_key_{key}")))
            .collect(),
    }
}

/// The MIDI effects' schema version.
pub const NOTES_VERSION: u32 = 1;

/// A MIDI effect's: it makes no sound, so it measures none.
#[must_use]
pub fn notes(effect: note_effects::NoteEffect) -> Schema {
    Schema {
        effect: effect.name().into(),
        version: NOTES_VERSION,
        parameters: effect.parameters(),
        algorithm: None,
        feeds: Vec::new(),
    }
}

/// Every built-in effect's schema.
#[must_use]
pub fn all() -> Vec<Schema> {
    let sounds = vec![
        comp(),
        gate(),
        deesser(),
        eq(),
        limiter(),
        master_limiter(),
        transient(),
        bass_enhancer(),
        saturation(),
        delay(),
        reverb(),
        modulation(),
        pitch(),
        unison(),
        pitch_correction(),
        amp_sim(),
        nam(),
        cab(),
        mic_modeling(),
        drum_trigger(),
    ];
    let notes = note_effects::NoteEffect::ALL.map(notes);
    sounds.into_iter().chain(notes).collect()
}

pub const BASS_ENHANCER_VERSION: u32 = 1;

#[must_use]
pub fn bass_enhancer() -> Schema {
    Schema {
        effect: "bass-enhancer".into(),
        version: BASS_ENHANCER_VERSION,
        parameters: bass_enhancer::parameters(),
        algorithm: None,
        feeds: listed(&[LEVEL_FEEDS, &["spectrum_input", "spectrum_wet"]]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compressor_picks_the_la2a_by_its_profile() {
        let schema = comp();
        assert_eq!(schema.algorithm_value("la2a"), Some(("profile", 2.0)));
        assert!(schema.parameter("la2a_peak_reduction").is_some());
    }

    #[test]
    fn the_eq_picks_its_hardware_models_by_the_model() {
        let schema = eq();
        assert_eq!(schema.algorithm_value("parametric"), Some(("model", 0.0)));
        assert_eq!(schema.algorithm_value("neve_1073"), Some(("model", 2.0)));
        assert_eq!(schema.parameters.len(), eq::PARAMETER_COUNT);
        assert!(schema.parameter("freq_24").is_some());
    }

    #[test]
    fn the_saturator_picks_its_profile_by_its_id() {
        let schema = saturation();
        assert_eq!(schema.algorithm_value("triode"), Some(("profile", 0.0)));
        assert_eq!(schema.algorithm_value("tape"), Some(("profile", 2.0)));
        assert_eq!(schema.parameters.len(), saturation::PARAMETER_COUNT);
        assert!(schema.parameter("mod_target_50").is_some());
        for feed in ["spectrum_band_6", "band_dynamics_1", "source_phase_8", "slot_50", "pad_y_6"] {
            assert!(schema.feeds.iter().any(|f| f == feed), "{feed}");
        }
    }

    #[test]
    fn the_delay_reverb_and_modulation_pick_their_profiles_by_their_ids() {
        assert_eq!(delay().algorithm_value("tape"), Some(("profile", 2.0)));
        assert_eq!(delay().parameters.len(), ::delay::PARAMETER_COUNT);
        assert_eq!(reverb().algorithm_value("hall_concert"), Some(("profile", 1.0)));
        assert_eq!(reverb().parameters.len(), ::reverb::PARAMETER_COUNT);
        assert!(reverb().parameter("drate_8").is_some());
        assert_eq!(modulation().algorithm_value("flanger"), Some(("profile", 11.0)));
        assert_eq!(modulation().algorithm_value("phaser"), Some(("circuit_added", 1.0)));
        assert_eq!(modulation().parameters.len(), ::modulation::PARAMETER_COUNT);
        assert_eq!(reverb().feeds, REVERB_FEEDS);
        assert_eq!(delay().feeds, DELAY_FEEDS);
        // As `modulation-engine`'s `Readings::feeds` names them.
        let moving = [
            "motion_light",
            "motion_now",
            "motion_place",
            "motion_loud",
            "motion_moment",
            "motion_slow",
            "motion_heard",
        ];
        assert_eq!(modulation().feeds[2..], moving);
    }

    #[test]
    fn the_pitch_shifter_and_the_unison_pick_their_engine_by_its_id() {
        assert_eq!(PITCH_ENGINE_IDS.len(), ::pitch::ENGINES.len());
        assert_eq!(pitch().algorithm_value("spectral"), Some(("algo", 3.0)));
        assert_eq!(
            ::pitch::engine(pitch().algorithm_value("octave_divider").expect("an engine").1),
            ::pitch::Algorithm::FreqDivider
        );
        assert_eq!(pitch().parameters.len(), ::pitch::PARAMETER_COUNT);
        assert_eq!(unison().algorithm_value("granular"), Some(("algo", 2.0)));
        assert_eq!(unison().algorithm_value("spectral"), None, "the voices have three engines");
        for (at, engine) in ::unison::ENGINES.iter().enumerate() {
            assert_eq!(::pitch::ENGINES[at], *engine, "the unison's engines are the shifter's first");
        }
    }

    #[test]
    fn what_holds_a_level_shows_what_it_was_and_what_it_is_now() {
        for schema in [gate(), deesser(), limiter(), master_limiter(), transient(), comp()] {
            for feed in PANEL_FEEDS.iter().chain(&["gain_reduction", "input", "output"]) {
                assert_eq!(schema.feeds.iter().filter(|f| f == feed).count(), 1, "{}: {feed}", schema.effect);
            }
        }
        assert!(limiter().feeds.iter().any(|f| f == "output_true_peak"));
    }

    #[test]
    fn the_amp_the_capture_and_the_cabinet_are_their_trims() {
        for schema in [amp_sim(), nam(), cab()] {
            assert!(schema.algorithm.is_none(), "{}: its model is a file", schema.effect);
            assert!(schema.feeds.starts_with(&["input".into(), "output".into()]), "{}", schema.effect);
        }
        assert!(amp_sim().parameter("input_db").is_some());
        assert_eq!(nam().parameters.len(), ::nam::PARAMETER_COUNT);
        assert_eq!(cab().parameters.len(), 1);
    }
}
