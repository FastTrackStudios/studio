//! The hardware faces (`plugin-faces`: the 1176s, the CL 1B, the Fairchild,
//! the vari-mu, the SSL bus, the dbx 160, the Distressor, the EQ's Pultec,
//! Neve, API and SSL, the rig's delay machines and reverb algorithms, and
//! its chorus, flanger, phaser, tremolo, vibrato, rotary and wah, the
//! pitch faces, the doubler, the amps and the cabinet) as face
//! packages: each one's Frame document with a manifest mapping its controls
//! to the engine through the laws `block-faces`' bindings used, the
//! algorithm it shows, and its meters. A face declares only the controls
//! its document shows.
//!
//! Generated once (`cargo run -p pro-faces`) into the factory folder; the
//! packages are data from then on.

use std::fmt::Write as _;
use std::path::Path;

use frame::surface::proto::{FeedKind, ParamInfo, ParamKind, ScalarKind, Source, Unit};
use plugin_faces::Face;

/// How a face's control becomes its parameter (the bindings' scales).
#[derive(Clone, Copy)]
pub enum Law {
    Same,
    Linear {
        slope: f64,
        at: f64,
    },
    /// The control's `face` over the engine's `engine`, as a log.
    Log {
        face: (f64, f64),
        engine: (f64, f64),
    },
    /// A switch whose positions are these engine values, in turn.
    Table(&'static [f64]),
    /// A switch of `n` positions, each the engine's index.
    Choice(usize),
    /// A switch whose positions are these engine indices, `None` one the
    /// engine has no equal of (shown as the nearest it has).
    Options(&'static [Option<f64>]),
    /// A level in dB (−60 and below as good as none, 0 dB and above all
    /// wet) as the engine's 0…1 mix, an amplitude (the bindings' `Gain`).
    Gain,
    /// The control's `lo…hi` (a rate in Hz) is the engine's 0…1 spaced as a
    /// log: `engine = ln(control / lo) / ln(hi / lo)` (the bindings'
    /// `Exponential`), drawn through points a twentieth of the way apart.
    Exponential {
        lo: f64,
        hi: f64,
    },
}

/// One hardware face's package.
pub struct Hardware {
    /// The package's id after `fts.<effect>.`.
    pub name: &'static str,
    pub title: &'static str,
    pub effect: &'static str,
    /// The algorithm it selects; empty for an effect that has one (the
    /// amps, the cabinet: their model is a file).
    pub algorithm: &'static str,
    /// The face in `plugin_faces::all()`, by its file.
    pub file: &'static str,
    pub rows: &'static [(&'static str, &'static str, Law)],
    pub description: &'static str,
    /// Controls the face draws that the face's own algorithm makes moot,
    /// each with why (a machine selector: the face is the machine).
    pub unbound: &'static [(&'static str, &'static str)],
    /// The description goes on to name what the face draws and the engine
    /// hasn't got (its local controls).
    pub lists_local: bool,
}

const FET: &[(&str, &str, Law)] = &[
    ("input", "ingain", Law::Linear { slope: 1.5, at: 36.0 }),
    ("output", "makeup", Law::Linear { slope: 1.5, at: 36.0 }),
    (
        "attack",
        "attack",
        Law::Log {
            face: (1.0, 7.0),
            engine: (0.8, 0.02),
        },
    ),
    (
        "release",
        "release",
        Law::Log {
            face: (1.0, 7.0),
            engine: (1100.0, 50.0),
        },
    ),
    ("ratio", "ratio", Law::Table(&[4.0, 8.0, 12.0, 20.0, 100.0])),
];
const OPTO_COMP: &[(&str, &str, Law)] = &[
    ("threshold", "threshold", Law::Same),
    ("ratio", "ratio", Law::Same),
    ("attack", "attack", Law::Same),
    ("release", "release", Law::Linear { slope: 1000.0, at: 0.0 }),
    ("gain", "makeup", Law::Same),
];
const TWIN_VALVE: &[(&str, &str, Law)] = &[
    ("input_gain", "ingain", Law::Same),
    ("threshold", "threshold", Law::Linear { slope: -4.0, at: 0.0 }),
];
const VARI_MU: &[(&str, &str, Law)] = &[
    ("input", "ingain", Law::Same),
    ("threshold_l", "threshold", Law::Same),
    ("attack_l", "attack", Law::Same),
    ("output_l", "makeup", Law::Same),
];
const BUS_COMP: &[(&str, &str, Law)] = &[
    ("threshold", "threshold", Law::Same),
    ("ratio", "ratio", Law::Table(&[2.0, 4.0, 10.0])),
    ("attack", "attack", Law::Table(&[0.1, 0.3, 1.0, 3.0, 10.0, 30.0])),
    ("release", "release", Law::Table(&[100.0, 300.0, 600.0, 1200.0, 1200.0])),
    ("makeup", "makeup", Law::Same),
];
const VCA_COMP: &[(&str, &str, Law)] = &[
    ("threshold", "threshold", Law::Same),
    ("ratio", "ratio", Law::Same),
    ("output", "makeup", Law::Same),
];
const DISTRESSOR: &[(&str, &str, Law)] = &[
    ("input", "threshold", Law::Linear { slope: -6.0, at: 0.0 }),
    ("ratio", "ratio", Law::Table(&[1.0, 2.0, 3.0, 4.0, 6.0, 10.0, 20.0, 20.0])),
    ("attack", "attack", Law::Same),
    ("release", "release", Law::Same),
    ("level", "makeup", Law::Same),
];
const PULTEC: &[(&str, &str, Law)] = &[
    ("low_boost", "pultec_low_boost", Law::Same),
    ("low_atten", "pultec_low_atten", Law::Same),
    ("low_freq", "pultec_low_freq", Law::Choice(4)),
    ("high_boost", "pultec_high_boost", Law::Same),
    ("high_boost_freq", "pultec_high_boost_freq", Law::Choice(7)),
    ("bandwidth", "pultec_bandwidth", Law::Same),
    ("high_atten", "pultec_high_atten", Law::Same),
    ("high_atten_freq", "pultec_high_atten_freq", Law::Choice(3)),
    ("eq_in", "pultec_eq_in", Law::Same),
];
const SSL: &[(&str, &str, Law)] = &[
    ("hpf", "ssl_hpf", Law::Same),
    ("lpf", "ssl_lpf", Law::Same),
    ("lf_gain", "ssl_lf_gain", Law::Same),
    ("lf_freq", "ssl_lf_freq", Law::Same),
    ("lmf_gain", "ssl_lmf_gain", Law::Same),
    ("lmf_freq", "ssl_lmf_freq", Law::Same),
    ("hmf_gain", "ssl_hmf_gain", Law::Same),
    ("hmf_freq", "ssl_hmf_freq", Law::Same),
    ("hf_gain", "ssl_hf_gain", Law::Same),
    ("hf_freq", "ssl_hf_freq", Law::Same),
    ("eq_in", "ssl_eq_in", Law::Same),
    ("trim", "ssl_trim", Law::Same),
];
const API: &[(&str, &str, Law)] = &[
    (
        "low_freq",
        "api_low_freq",
        Law::Options(&[None, None, Some(0.0), Some(1.0), Some(2.0), None, Some(3.0)]),
    ),
    ("low_gain", "api_low_gain", Law::Same),
    (
        "mid_freq",
        "api_mid_freq",
        Law::Options(&[None, Some(0.0), None, Some(1.0), Some(2.0), Some(3.0), Some(4.0)]),
    ),
    ("mid_gain", "api_mid_gain", Law::Same),
    (
        "high_freq",
        "api_high_freq",
        Law::Options(&[None, Some(0.0), Some(1.0), Some(2.0), Some(3.0), Some(4.0), None]),
    ),
    ("high_gain", "api_high_gain", Law::Same),
    ("eq_in", "api_eq_in", Law::Same),
];
const NEVE: &[(&str, &str, Law)] = &[
    ("drive", "neve_drive", Law::Same),
    ("high_gain", "neve_high_gain", Law::Same),
    ("mid_freq", "neve_mid_freq", Law::Choice(7)),
    ("mid_gain", "neve_mid_gain", Law::Same),
    ("low_freq", "neve_low_freq", Law::Choice(5)),
    ("low_gain", "neve_low_gain", Law::Same),
    ("hpf", "neve_hpf", Law::Choice(5)),
    ("phase", "neve_phase", Law::Same),
    ("eq_in", "neve_eq_in", Law::Same),
];

const fn hw(
    name: &'static str,
    title: &'static str,
    effect: &'static str,
    algorithm: &'static str,
    file: &'static str,
    rows: &'static [(&'static str, &'static str, Law)],
    description: &'static str,
) -> Hardware {
    Hardware {
        name,
        title,
        effect,
        algorithm,
        file,
        rows,
        description,
        unbound: &[],
        lists_local: false,
    }
}

/// A rig face (`hw` with `unbound`, naming what it draws the engine lacks).
#[allow(clippy::too_many_arguments)]
const fn rig(
    name: &'static str,
    title: &'static str,
    effect: &'static str,
    algorithm: &'static str,
    file: &'static str,
    rows: &'static [(&'static str, &'static str, Law)],
    unbound: &'static [(&'static str, &'static str)],
    description: &'static str,
) -> Hardware {
    Hardware {
        unbound,
        lists_local: true,
        ..hw(name, title, effect, algorithm, file, rows, description)
    }
}

/// The delay faces with a Time knob (`time_knob`, 0…1 over 20 ms…2.5 s,
/// as the bindings' switch has it free): feedback, the level as the mix,
/// Beat as sync, the duck (the bindings' `DELAY`).
const DELAY_KNOB: &[(&str, &str, Law)] = &[
    (
        "time_knob",
        "time_l",
        Law::Log {
            face: (0.0, 1.0),
            engine: (20.0, 2500.0),
        },
    ),
    ("feedback", "feedback", Law::Same),
    ("level", "mix", Law::Gain),
    ("sync", "time_sync", Law::Same),
    (
        "duck_sens",
        "duck",
        Law::Linear {
            slope: 1.0 / 18.0,
            at: 0.0,
        },
    ),
];
/// The digital rack, whose Time is in ms.
const DELAY_MS: &[(&str, &str, Law)] = &[
    ("time", "time_l", Law::Same),
    ("feedback", "feedback", Law::Same),
    ("level", "mix", Law::Gain),
];

/// The reverb faces (the bindings' `REVERB`): their Level the mix, Tone
/// the contract's 0…1, Beat the decay's Sync mode, the Time knob the
/// decay time (0.1…120 s).
const REVERB: &[(&str, &str, Law)] = &[
    ("decay", "decay", Law::Same),
    ("size", "size", Law::Same),
    ("predelay", "predelay", Law::Same),
    ("damping", "damping", Law::Same),
    ("modulation", "modulation", Law::Same),
    ("level", "mix", Law::Gain),
    ("tone", "tone", Law::Linear { slope: 0.5, at: 0.5 }),
    ("shim_shift1", "shimint", Law::Same),
    ("sync", "decay_mode", Law::Table(&[1.0, 2.0])),
    (
        "time_knob",
        "decay_time",
        Law::Log {
            face: (0.0, 1.0),
            engine: (0.1, 120.0),
        },
    ),
];

/// A modulation rate in Hz over the contract's 0…1 knob (0.05…20 Hz).
const MOD_RATE: Law = Law::Exponential { lo: 0.05, hi: 20.0 };

/// The chorus face on the Juno (knobs: voices, colour, feedback, width).
const CHORUS: &[(&str, &str, Law)] = &[
    ("rate", "rate", MOD_RATE),
    ("depth", "depth", Law::Same),
    ("mix", "mix", Law::Same),
    ("width", "knobd", Law::Same),
];
/// The flanger and phaser faces on the flanger (knobs: feedback, colour,
/// width, voices).
const FLANGER: &[(&str, &str, Law)] = &[
    ("rate", "rate", MOD_RATE),
    ("depth", "depth", Law::Same),
    ("mix", "mix", Law::Same),
    ("feedback", "knoba", Law::Same),
];
/// The tremolo, vibrato and rotary faces (the bindings' `MOTION`).
const MOTION: &[(&str, &str, Law)] = &[("rate", "rate", MOD_RATE), ("depth", "depth", Law::Same), ("mix", "mix", Law::Same)];
/// The wah's treadle, the pedal wah's Position (its first knob).
const WAH: &[(&str, &str, Law)] = &[("position", "knoba", Law::Same)];

/// The pitch faces (the bindings' `PITCH_VOICES`, `TRANSPOSE`, `HARMONY`):
/// the first voice's shift (and the voices' mix, or the fine shift).
const PITCH_VOICES: &[(&str, &str, Law)] = &[("semitones", "semitones", Law::Same), ("mix", "mix", Law::Same)];
const TRANSPOSE: &[(&str, &str, Law)] = &[("semitones", "semitones", Law::Same), ("cents", "cents", Law::Same)];
const HARMONY: &[(&str, &str, Law)] = &[("semitones", "semitones", Law::Same)];
/// The doubler on the unison (the bindings' `UNISON`): its detune (its
/// knob stops at 30 of the engine's 50 cents), delay, width the voices'
/// spread, mix the voices'.
const DOUBLER: &[(&str, &str, Law)] = &[
    ("detune", "detune", Law::Same),
    ("delay", "delay", Law::Same),
    ("width", "spread", Law::Same),
    ("mix", "wet", Law::Same),
];
/// An amp's face on a capture (the bindings' `AMP`): GAIN (0…1) the
/// capture's input, −24…+24 dB; LEVEL its output in dB.
const AMP: &[(&str, &str, Law)] = &[
    ("drive", "input_db", Law::Linear { slope: 48.0, at: -24.0 }),
    ("level", "output_db", Law::Same),
];

const MACHINE: &[(&str, &str)] = &[
    (
        "style",
        "the face is its machine: choose another face (or the Pro's Space) to change it",
    ),
];
const ALGORITHM: &[(&str, &str)] = &[(
    "algorithm",
    "the face is its algorithm: choose another face (or the Pro's Space) to change it",
)];
const ENGINE: &[(&str, &str)] = &[(
    "engine",
    "the face is its circuit: choose another face (or the Pro's Circuit) to change it",
)];
const MODE: &[(&str, &str)] = &[(
    "mode",
    "each mode is its own face (Tremolo, Stereo Tremolo, Harmonic Tremolo): choose that face",
)];

/// An amp's face on `effect` (the amp simulator or the capture player).
const fn amp(name: &'static str, title: &'static str, effect: &'static str, file: &'static str, description: &'static str) -> Hardware {
    hw(name, title, effect, "", file, AMP, description)
}

/// An amp face's description: `$amp`, then what every amp face says of itself.
macro_rules! amp_face {
    ($amp:literal) => {
        concat!(
            $amp,
            " Gain drives the capture's input (−24…+24 dB), Level trims its output. The face is how the amp looks: its sound is the capture the block holds, which the face doesn't choose."
        )
    };
}

/// Every hardware face that becomes a package.
pub const HARDWARE: &[Hardware] = &[
    hw(
        "1176",
        "1176",
        "comp",
        "urei_1176",
        "01-fet-black",
        FET,
        "The black-face FET limiter: input, output, attack, release and the ratio buttons.",
    ),
    hw(
        "1176-silver",
        "1176 Silver",
        "comp",
        "urei_1176_silver",
        "02-fet-silver",
        FET,
        "The silver-face FET limiter.",
    ),
    hw(
        "1176-ln",
        "1176 LN",
        "comp",
        "urei_1176_ln",
        "03-fet-late",
        FET,
        "The late low-noise FET limiter.",
    ),
    hw(
        "cl1b",
        "CL 1B",
        "comp",
        "cl1b",
        "05-opto-comp",
        OPTO_COMP,
        "The opto compressor: threshold, ratio, attack, release and gain.",
    ),
    hw(
        "fairchild670",
        "Fairchild 670",
        "comp",
        "fairchild670",
        "06-twin-valve",
        TWIN_VALVE,
        "The twin-valve limiter: input gain and the threshold dial.",
    ),
    hw(
        "vari-mu",
        "Vari-Mu",
        "comp",
        "manley_vari_mu",
        "07-vari-mu",
        VARI_MU,
        "The variable-mu compressor; its left channel is the block's.",
    ),
    hw(
        "ssl-bus",
        "SSL Bus",
        "comp",
        "ssl_bus",
        "08-bus-comp",
        BUS_COMP,
        "The console bus compressor: threshold, the ratio, attack and release switches, makeup.",
    ),
    hw(
        "dbx160",
        "dbx 160",
        "comp",
        "dbx160",
        "09-vca-comp",
        VCA_COMP,
        "The VCA compressor: threshold, compression and output.",
    ),
    hw(
        "distressor",
        "Distressor",
        "comp",
        "distressor",
        "55-post-comp-distressor",
        DISTRESSOR,
        "The hybrid compressor: input as the threshold, the ratio buttons, attack, release, output.",
    ),
    hw(
        "pultec",
        "Pultec EQP-1A",
        "eq",
        "pultec",
        "01-program-eq",
        PULTEC,
        "The program equalizer: its boost and cut, their switches.",
    ),
    hw(
        "neve-1073",
        "Neve 1073",
        "eq",
        "neve_1073",
        "04-classa-eq",
        NEVE,
        "The class-A preamp EQ: drive, its three bands, the high-pass, phase.",
    ),
    hw(
        "api-550a",
        "API 550A",
        "eq",
        "api_550a",
        "03-proportional-eq",
        API,
        "The proportional-Q EQ. Some switch positions have no equal in the model: they show as the nearest it has.",
    ),
    hw(
        "ssl-e",
        "SSL E",
        "eq",
        "ssl_e",
        "02-console-eq",
        SSL,
        "The console EQ, E-series curves.",
    ),
    hw(
        "ssl-g",
        "SSL G",
        "eq",
        "ssl_g",
        "02-console-eq",
        SSL,
        "The console EQ, G-series curves.",
    ),
    rig(
        "tape",
        "Tape",
        "delay",
        "tape",
        "60-dly-tape",
        DELAY_KNOB,
        MACHINE,
        "The tape echo: wow and flutter in the transport, repeats that soften. Its Time knob is the free time; Beat syncs it to the note the Pro sets.",
    ),
    rig(
        "digital",
        "Digital",
        "delay",
        "digital",
        "61-dly-digital",
        DELAY_MS,
        MACHINE,
        "The digital rack delay: exact repeats, the time in milliseconds.",
    ),
    rig(
        "analog",
        "Analog",
        "delay",
        "bbd",
        "62-dly-analog",
        DELAY_KNOB,
        MACHINE,
        "The bucket-brigade box: dark, smeared repeats. Its Time knob is the free time; Beat syncs it to the note the Pro sets.",
    ),
    rig(
        "lo-fi",
        "Lo-Fi",
        "delay",
        "lofi",
        "63-dly-lo-fi",
        DELAY_KNOB,
        MACHINE,
        "The bucket brigade with its bandwidth and bits taken away. Its Time knob is the free time; Beat syncs it to the note the Pro sets.",
    ),
    rig(
        "shimmer",
        "Shimmer",
        "delay",
        "shimmer",
        "64-dly-shimmer",
        DELAY_KNOB,
        MACHINE,
        "The octave delay fed back on itself: repeats that climb. Its Time knob is the free time; Beat syncs it to the note the Pro sets.",
    ),
    rig(
        "reverse",
        "Reverse",
        "delay",
        "reverse",
        "65-dly-reverse",
        DELAY_KNOB,
        MACHINE,
        "Repeats played backwards. Its Time knob is the free time; Beat syncs it to the note the Pro sets.",
    ),
    rig(
        "ice",
        "Ice",
        "delay",
        "pitch",
        "66-dly-ice",
        DELAY_KNOB,
        MACHINE,
        "The pitch delay: each repeat shifted. Its Time knob is the free time; Beat syncs it to the note the Pro sets.",
    ),
    rig(
        "rhythm",
        "Rhythm",
        "delay",
        "rhythm",
        "67-dly-rhythm",
        DELAY_KNOB,
        MACHINE,
        "Repeats on subdivisions of the tempo. Its Time knob is the free time; Beat syncs it to the note the Pro sets.",
    ),
    rig(
        "drum",
        "Drum",
        "delay",
        "drum",
        "68-dly-drum",
        DELAY_KNOB,
        MACHINE,
        "The magnetic drum echo: taps with their own accents. Its Time knob is the free time; Beat syncs it to the note the Pro sets.",
    ),
    rig(
        "oil-can",
        "Oil Can",
        "delay",
        "oilcan",
        "69-dly-oil-can",
        DELAY_KNOB,
        MACHINE,
        "The oil-can echo: smeared and chorused, never clean. Its Time knob is the free time; Beat syncs it to the note the Pro sets.",
    ),
    rig(
        "multitap",
        "MultiTap",
        "delay",
        "multitap",
        "70-dly-multitap",
        DELAY_KNOB,
        MACHINE,
        "Several taps at once across the stereo field. Its Time knob is the free time; Beat syncs it to the note the Pro sets.",
    ),
    rig(
        "spectral",
        "Spectral",
        "delay",
        "spectral",
        "71-dly-spectral",
        DELAY_KNOB,
        MACHINE,
        "Every band delayed by its own amount. Its Time knob is the free time; Beat syncs it to the note the Pro sets.",
    ),
    rig(
        "filter",
        "Filter",
        "delay",
        "filter",
        "72-dly-filter",
        DELAY_KNOB,
        MACHINE,
        "The repeat through a filter in the loop, darker each pass. Its Time knob is the free time; Beat syncs it to the note the Pro sets.",
    ),
    rig(
        "room",
        "Room",
        "reverb",
        "room_medium",
        "80-verb-room",
        REVERB,
        ALGORITHM,
        "The Room reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "hall",
        "Hall",
        "reverb",
        "hall_concert",
        "81-verb-hall",
        REVERB,
        ALGORITHM,
        "The Hall reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "plate",
        "Plate",
        "reverb",
        "plate_classic",
        "82-verb-plate",
        REVERB,
        ALGORITHM,
        "The Plate reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "spring",
        "Spring",
        "reverb",
        "spring_classic",
        "83-verb-spring",
        REVERB,
        ALGORITHM,
        "The Spring reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "cloud",
        "Cloud",
        "reverb",
        "cloud",
        "84-verb-cloud",
        REVERB,
        ALGORITHM,
        "The Cloud reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "bloom",
        "Bloom",
        "reverb",
        "bloom",
        "85-verb-bloom",
        REVERB,
        ALGORITHM,
        "The Bloom reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "shimmer",
        "Shimmer",
        "reverb",
        "shimmer",
        "86-verb-shimmer",
        REVERB,
        ALGORITHM,
        "The Shimmer reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "chorale",
        "Chorale",
        "reverb",
        "chorale",
        "87-verb-chorale",
        REVERB,
        ALGORITHM,
        "The Chorale reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "magneto",
        "Magneto",
        "reverb",
        "magneto",
        "88-verb-magneto",
        REVERB,
        ALGORITHM,
        "The Magneto reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "nonlinear",
        "Non-Linear",
        "reverb",
        "nonlinear",
        "89-verb-nonlinear",
        REVERB,
        ALGORITHM,
        "The Non-Linear reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "swell",
        "Swell",
        "reverb",
        "swell",
        "90-verb-swell",
        REVERB,
        ALGORITHM,
        "The Swell reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "reflections",
        "Reflections",
        "reverb",
        "reflections",
        "91-verb-reflections",
        REVERB,
        ALGORITHM,
        "The Reflections reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "velvet",
        "Velvet",
        "reverb",
        "velvet",
        "92-verb-velvet",
        REVERB,
        ALGORITHM,
        "The Velvet reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "freeverb",
        "Freeverb",
        "reverb",
        "freeverb",
        "93-verb-freeverb",
        REVERB,
        ALGORITHM,
        "The Freeverb reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "convolution",
        "Convolution",
        "reverb",
        "ir",
        "94-verb-convolution",
        REVERB,
        ALGORITHM,
        "The Convolution reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "random",
        "Random",
        "reverb",
        "random",
        "95-verb-random",
        REVERB,
        ALGORITHM,
        "The Random reverb's own unit. Its Beat switch is the decay's Sync mode; its Time knob is the decay time.",
    ),
    rig(
        "chorus",
        "Chorus",
        "modulation",
        "juno",
        "100-mod-chorus",
        CHORUS,
        ENGINE,
        "The chorus on the Juno circuit: rate, depth, mix and width.",
    ),
    rig(
        "flanger",
        "Flanger",
        "modulation",
        "flanger",
        "104-mod-flanger",
        FLANGER,
        ENGINE,
        "The flanger: rate, depth, mix, feedback.",
    ),
    rig(
        "phaser",
        "Phaser",
        "modulation",
        "flanger",
        "103-mod-phaser",
        FLANGER,
        ENGINE,
        "The phaser face. The engine has no phaser: it plays the flanger, the nearest (a swept comb with feedback rather than allpass notches).",
    ),
    rig(
        "tremolo",
        "Tremolo",
        "modulation",
        "trem_opto",
        "101-motion-tremolo",
        MOTION,
        MODE,
        "The opto tremolo: rate, depth, mix.",
    ),
    rig(
        "tremolo-stereo",
        "Stereo Tremolo",
        "modulation",
        "trem_stereo",
        "101-motion-tremolo",
        MOTION,
        MODE,
        "The stereo tremolo: left and right out of phase.",
    ),
    rig(
        "tremolo-harmonic",
        "Harmonic Tremolo",
        "modulation",
        "trem_harmonic",
        "101-motion-tremolo",
        MOTION,
        MODE,
        "The harmonic tremolo: low and high bands out of phase.",
    ),
    rig(
        "vibrato",
        "Vibrato",
        "modulation",
        "vibrato",
        "102-motion-vibrato",
        MOTION,
        MODE,
        "Pitch and only pitch: rate, depth, mix.",
    ),
    rig(
        "rotary",
        "Rotary",
        "modulation",
        "vibrato",
        "105-motion-rotary",
        MOTION,
        MODE,
        "The rotary speaker face. The engine has no rotary: it plays the vibrato, the nearest (the horn's Doppler pitch without its amplitude swirl).",
    ),
    rig(
        "wah",
        "Wah",
        "modulation",
        "wah_pedal",
        "30-wah-unit",
        WAH,
        MODE,
        "The wah pedal: the treadle is the filter's position.",
    ),
    rig(
        "voices",
        "Pitch Voices",
        "pitch",
        "spectral",
        "33-pitch-voices",
        PITCH_VOICES,
        &[],
        "The pitch shifter's voices on the Spectral engine (chords stay whole): voice A is the shift, Mix the shifted share.",
    ),
    rig(
        "transpose",
        "Transpose",
        "pitch",
        "spectral",
        "36-transpose",
        TRANSPOSE,
        &[],
        "The transposer on the Spectral engine (chords stay whole): the key it plays in, and the fine shift.",
    ),
    rig(
        "dive-bomb",
        "Dive Bomb",
        "pitch",
        "psola",
        "37-dive-bomb",
        TRANSPOSE,
        &[],
        "The dive bomb on the PSOLA engine (one note, followed cleanly): the treadle is the shift, ±2 octaves.",
    ),
    rig(
        "harmonizer",
        "Harmonizer",
        "pitch",
        "psola",
        "33-harmonizer-phone",
        HARMONY,
        &[],
        "The harmonizer on the PSOLA engine (a line, followed cleanly): voice A's interval is the shift.",
    ),
    rig(
        "doubler",
        "Doubler",
        "unison",
        "psola",
        "35-doubler",
        DOUBLER,
        &[],
        "The studio doubler on the PSOLA engine: detune (to 30 cents), delay, width as the voices' spread, mix as the voices'. Its voices are the Pro's (two, a new unison's).",
    ),
    amp(
        "dumble-sss",
        "Dumble SSS",
        "amp-sim",
        "20-amp-dumble-sss",
        amp_face!("The boutique clean head."),
    ),
    amp(
        "dumble-ods",
        "Dumble ODS",
        "amp-sim",
        "21-amp-dumble-ods",
        amp_face!("The overdrive special."),
    ),
    amp(
        "vibroverb",
        "'64 Vibroverb",
        "amp-sim",
        "22-amp-vibroverb",
        amp_face!("The blackface Vibroverb."),
    ),
    amp("two-rock", "Two-Rock", "amp-sim", "23-amp-tworock", amp_face!("The Two-Rock head.")),
    amp(
        "deluxe-reverb",
        "Deluxe Reverb",
        "amp-sim",
        "24-amp-deluxe",
        amp_face!("The blackface Deluxe Reverb."),
    ),
    amp(
        "twin-reverb",
        "Twin Reverb",
        "amp-sim",
        "25-amp-twin",
        amp_face!("The blackface Twin Reverb."),
    ),
    amp("ac30", "Vox AC30", "amp-sim", "26-amp-ac30", amp_face!("The AC30.")),
    amp(
        "trio",
        "Amp Trio",
        "amp-sim",
        "27-amp-jm-trio",
        amp_face!("Three amps side by side (a Vibroverb, a Dumble and a Two-Rock), one blended capture."),
    ),
    amp(
        "dumble-sss",
        "Dumble SSS",
        "nam",
        "20-amp-dumble-sss",
        amp_face!("The boutique clean head."),
    ),
    amp(
        "dumble-ods",
        "Dumble ODS",
        "nam",
        "21-amp-dumble-ods",
        amp_face!("The overdrive special."),
    ),
    amp(
        "vibroverb",
        "'64 Vibroverb",
        "nam",
        "22-amp-vibroverb",
        amp_face!("The blackface Vibroverb."),
    ),
    amp("two-rock", "Two-Rock", "nam", "23-amp-tworock", amp_face!("The Two-Rock head.")),
    amp(
        "deluxe-reverb",
        "Deluxe Reverb",
        "nam",
        "24-amp-deluxe",
        amp_face!("The blackface Deluxe Reverb."),
    ),
    amp(
        "twin-reverb",
        "Twin Reverb",
        "nam",
        "25-amp-twin",
        amp_face!("The blackface Twin Reverb."),
    ),
    amp("ac30", "Vox AC30", "nam", "26-amp-ac30", amp_face!("The AC30.")),
    amp(
        "trio",
        "Amp Trio",
        "nam",
        "27-amp-jm-trio",
        amp_face!("Three amps side by side (a Vibroverb, a Dumble and a Two-Rock), one blended capture."),
    ),
    rig(
        "2x12",
        "2x12 Cabinet",
        "cab",
        "",
        "54-cab-2x12",
        &[],
        &[],
        "The 2×12 cabinet, its two mics drawn where they sit. The engine plays the block's impulse response as it is: its one control, the level, is the Pro's.",
    ),
];

/// The face `file` among `faces`.
fn face<'a>(faces: &'a [Face], file: &str) -> Option<&'a Face> {
    faces.iter().find(|f| f.file == file)
}

/// `hardware`'s package in `folder`: its document and its manifest.
///
/// # Errors
/// The face isn't among `faces`, or a file can't be written.
pub fn write(hardware: &Hardware, faces: &[Face], folder: &Path) -> Result<(), String> {
    let face = face(faces, hardware.file).ok_or_else(|| format!("no face {}", hardware.file))?;
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    frame::document::io::save_surface(folder.join("face.frame"), &titled(&face.scene, hardware.title))
        .map_err(|e| format!("face.frame: {e}"))?;
    std::fs::write(folder.join("face.styx"), manifest(hardware, face)?).map_err(|e| format!("face.styx: {e}"))
}

/// `scene` with its root frame named `title`: a package carries its own
/// name, never what its source face was called in the workshop.
fn titled(scene: &frame::document::proto::Scene, title: &str) -> frame::document::proto::Scene {
    let mut scene = scene.clone();
    let root = scene
        .pages()
        .first()
        .and_then(|page| scene.node(*page))
        .and_then(|page| page.children.first().copied());
    if let Some(node) = root.and_then(|root| scene.node_mut(root)) {
        title.clone_into(&mut node.name);
    }
    scene
}

/// The face's designed size: its root frame's.
fn size(face: &Face) -> (f64, f64) {
    let scene = &face.scene;
    scene
        .pages()
        .first()
        .and_then(|page| scene.node(*page))
        .and_then(|page| page.children.first())
        .and_then(|root| scene.node(*root))
        .map_or((800.0, 300.0), |n| (n.size.width, n.size.height))
}

/// `hardware`'s manifest for `face`.
///
/// # Errors
/// A stream of a kind no feed is.
pub fn manifest(hardware: &Hardware, face: &Face) -> Result<String, String> {
    let (w, h) = size(face);
    let shown = shown(face);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "// Generated by `cargo run -p pro-faces` from the {} face: its controls",
        hardware.title
    );
    let _ = writeln!(
        out,
        "// through the laws its block bindings used. Edit freely; regenerating rewrites it."
    );
    let _ = writeln!(
        out,
        "format 1\nid fts.{}.{}\nname {}\nversion 1.0.0\nauthor FastTrackStudios\nlicense CC-BY-4.0",
        hardware.effect,
        hardware.name,
        quoted(hardware.title)
    );
    let _ = writeln!(
        out,
        "description {}\nkind face\neffect {}",
        quoted(&description(hardware, face, &shown)),
        hardware.effect,
    );
    if !hardware.algorithm.is_empty() {
        let _ = writeln!(out, "algorithm {}", hardware.algorithm);
    }
    let _ = writeln!(out, "schema 1\ndocument face.frame\nsize ({} {})", number(w), number(h));
    let _ = writeln!(out, "\ncontrols {{");
    let mut views = Vec::new();
    for info in face.params.iter().filter(|info| shown.is_shown(&info.addr.0)) {
        let leaf = leaf_of(&info.addr.0);
        if let Some((_, _, param)) = PICTURE_VIEWS.iter().find(|(l, e, _)| *l == leaf && *e == hardware.effect)
            && !hardware.rows.iter().any(|(l, _, _)| *l == leaf)
        {
            views.push((info.addr.0.clone(), *param, (info.range.min, info.range.max)));
            continue;
        }
        control(&mut out, hardware, info);
    }
    if !views.is_empty() {
        let _ = writeln!(out, "}}\n\nviews {{");
        for (address, param, (lo, hi)) in &views {
            let _ = writeln!(out, "    {} {{ param {param}, range ({} {}) }}", quoted(address), number(*lo), number(*hi));
        }
    }
    let _ = writeln!(out, "}}\n\nmeters {{");
    for stream in &face.streams {
        let feed = match &stream.kind {
            FeedKind::GainReduction => "gain_reduction",
            FeedKind::Level { .. } if stream.id.0.contains("in") => "input",
            FeedKind::Level { .. } => "output",
            FeedKind::History {
                of: ScalarKind::GainReduction,
                ..
            } => "gain_reduction_history",
            FeedKind::History { .. } => "input_history",
            other => return Err(format!("{}: a stream of kind {other:?} is no feed", stream.id.0)),
        };
        let _ = writeln!(out, "    {} {feed}", quoted(&stream.id.0));
    }
    let _ = writeln!(out, "}}");
    Ok(out)
}

/// What a face's document shows: the addresses its controls bind (their
/// own and the extra ones a curve or a condition reads), and its text (an
/// expression names an address too), as the library looks for them.
pub struct Shown {
    bound: Vec<String>,
    text: String,
}

impl Shown {
    /// Whether the document shows `address`.
    #[must_use]
    pub fn is_shown(&self, address: &str) -> bool {
        self.bound.iter().any(|b| b == address)
            || self.text.match_indices(address).any(|(at, _)| {
                // The whole address: `dly/time` isn't `dly/time_knob`.
                !self.text[at + address.len()..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_')
            })
    }
}

/// What `face`'s document shows.
#[must_use]
pub fn shown(face: &Face) -> Shown {
    let surface = frame::surface::runtime::Surface::from_scene(face.scene.clone());
    let mut bound = Vec::new();
    for control in surface.controls.values() {
        if let Some(binding) = &control.binding {
            match &binding.source {
                Source::Param { addr } => bound.push(addr.0.clone()),
                Source::Stream { id, .. } => bound.push(id.0.clone()),
                Source::Action { .. } | Source::Collection { .. } => {}
            }
        }
        bound.extend(control.extra_params().into_iter().map(|a| a.0.clone()));
    }
    Shown {
        bound,
        text: frame::document::text::print(&face.scene),
    }
}

/// The rig's nameplate controls: the host fills the preset and answers the
/// presses (`rig_time::entry`); in a panel they do nothing.
const NAMEPLATE: &[&str] = &[
    "preset",
    "algo_menu",
    "preset_prev",
    "preset_next",
    "preset_browse",
    "flip",
    "stacked",
    "time_text",
];

/// A face's own readings for its picture that no knob writes, by leaf and
/// effect: shown from this engine parameter, written by nothing (the delay
/// faces' echo picture reads `time`, their knob is `time_knob`).
const PICTURE_VIEWS: &[(&str, &str, &str)] = &[("time", "delay", "time_l")];

/// The face's leaf of a control's address.
fn leaf_of(address: &str) -> &str {
    address.rsplit_once('/').map_or(address, |(_, leaf)| leaf)
}

/// `hardware`'s description, and (for a rig face) what of `face` the
/// engine hasn't got.
fn description(hardware: &Hardware, face: &Face, shown: &Shown) -> String {
    if !hardware.lists_local {
        return hardware.description.to_string();
    }
    let local: Vec<&str> = face
        .params
        .iter()
        .filter(|info| shown.is_shown(&info.addr.0))
        .filter(|info| {
            let leaf = leaf_of(&info.addr.0);
            !matches!(leaf, "on" | "power")
                && !NAMEPLATE.contains(&leaf)
                && !hardware.rows.iter().any(|(l, _, _)| *l == leaf)
                && !hardware.unbound.iter().any(|(l, _)| *l == leaf)
                && !PICTURE_VIEWS.iter().any(|(l, e, _)| *l == leaf && *e == hardware.effect)
        })
        .map(|info| info.name.as_str())
        .collect();
    let mut text = hardware.description.to_string();
    if !local.is_empty() {
        let _ = write!(text, " Not connected (the engine hasn't got them): {}.", local.join(", "));
    }
    if face
        .params
        .iter()
        .any(|info| shown.is_shown(&info.addr.0) && NAMEPLATE.contains(&leaf_of(&info.addr.0)))
    {
        text.push_str(" The nameplate's preset and menu buttons are the rig's and do nothing here.");
    }
    text
}

/// One control: written through its row's law, or the bypass, or the face's own.
fn control(out: &mut String, hardware: &Hardware, info: &ParamInfo) {
    let leaf = leaf_of(&info.addr.0);
    let row = hardware.rows.iter().find(|(l, _, _)| *l == leaf);
    let options: Vec<String> = match &info.kind {
        ParamKind::Choice { options } => options.clone(),
        _ => Vec::new(),
    };
    let switch_of = |n: usize| -> Vec<String> { if options.len() == n { options.clone() } else { Vec::new() } };
    let (range, labels, law): ((f64, f64), Vec<String>, Option<String>) = match row.map(|r| r.2) {
        Some(Law::Table(values)) => (
            (0.0, (values.len() - 1) as f64),
            switch_of(values.len()),
            Some(table(values.iter().copied())),
        ),
        Some(Law::Choice(n)) => ((0.0, (n - 1) as f64), switch_of(n), Some(table((0..n).map(|i| i as f64)))),
        Some(Law::Options(options)) => (
            (0.0, (options.len() - 1) as f64),
            switch_of(options.len()),
            Some(table(nearest(options))),
        ),
        Some(law) => ((info.range.min, info.range.max), Vec::new(), Some(continuous(law))),
        None if !options.is_empty() => ((0.0, (options.len() - 1) as f64), options.clone(), None),
        None => ((info.range.min, info.range.max), Vec::new(), None),
    };
    // A switch holds its position's index; anything else its real value.
    let switch =
        matches!(row.map(|r| r.2), Some(Law::Table(_) | Law::Choice(_) | Law::Options(_))) || (row.is_none() && !options.is_empty());
    let default = if switch {
        (info.default * range.1).round()
    } else {
        info.range.to_real(info.default)
    };
    let _ = writeln!(out, "    {} {{", quoted(&info.addr.0));
    let _ = writeln!(out, "        label {}", quoted(&info.name));
    let _ = writeln!(out, "        range ({} {})", number(range.0), number(range.1));
    let _ = writeln!(
        out,
        "        default {}",
        number(default.clamp(range.0.min(range.1), range.0.max(range.1)))
    );
    if !labels.is_empty() {
        let names: Vec<String> = labels.iter().map(|l| quoted(l)).collect();
        let _ = writeln!(out, "        labels ({})", names.join(" "));
    }
    if let Some(unit) = unit(&info.range.unit) {
        let _ = writeln!(out, "        unit {}", quoted(unit));
    }
    let unbound = hardware.unbound.iter().find(|(l, _)| *l == leaf).filter(|_| row.is_none());
    match (row, law) {
        _ if unbound.is_some() => {
            let _ = writeln!(out, "        unbound {}", quoted(unbound.map_or("", |(_, why)| why)));
        }
        (Some((_, param, _)), Some(law)) => {
            let _ = writeln!(out, "        writes ({{param {param}, law {law}}})");
        }
        _ if matches!(leaf, "on" | "power") => {
            let _ = writeln!(out, "        bypass true");
        }
        _ => {
            let _ = writeln!(out, "        local true");
        }
    }
    let _ = writeln!(out, "    }}");
}

/// A switch's positions with none given the nearest position the engine has.
fn nearest(options: &[Option<f64>]) -> impl Iterator<Item = f64> + '_ {
    (0..options.len()).map(move |at| {
        (0..options.len())
            .filter_map(|other| options[other].map(|value| (at.abs_diff(other), value)))
            .min_by_key(|(distance, _)| *distance)
            .map_or(0.0, |(_, value)| value)
    })
}

fn table(values: impl Iterator<Item = f64>) -> String {
    let values: Vec<String> = values.map(number).collect();
    format!("@table{{values ({})}}", values.join(" "))
}

fn continuous(law: Law) -> String {
    match law {
        Law::Same => "@same".into(),
        Law::Linear { slope, at } => format!("@linear{{slope {}, at {}}}", number(slope), number(at)),
        Law::Log { face, engine } => format!(
            "@log{{face ({} {}), engine ({} {})}}",
            number(face.0),
            number(face.1),
            number(engine.0),
            number(engine.1)
        ),
        Law::Gain => "@log{face (-60 0), engine (0.001 1)}".into(),
        Law::Exponential { lo, hi } => exponential(lo, hi),
        Law::Table(_) | Law::Choice(_) | Law::Options(_) => unreachable!("a switch's law is a table"),
    }
}

/// The law from a control's `lo…hi` (a rate in Hz) to an engine's 0…1
/// spaced as a log, as straight lines through 21 points.
#[must_use]
pub fn exponential(lo: f64, hi: f64) -> String {
    const STEPS: u32 = 20;
    let points: Vec<String> = (0..=STEPS)
        .map(|at| {
            let k = f64::from(at) / f64::from(STEPS);
            let hz = lo * (hi / lo).powf(k);
            format!("({} {})", number((hz * 1e4).round() / 1e4), number(k))
        })
        .collect();
    format!("@curve{{points ({})}}", points.join(" "))
}

fn unit(unit: &Unit) -> Option<&str> {
    Some(match unit {
        Unit::Db => "dB",
        Unit::Hz => "Hz",
        Unit::Milliseconds => "ms",
        Unit::Seconds => "s",
        Unit::Percent => "%",
        Unit::Ratio => ":1",
        Unit::Custom { suffix } => suffix.as_str(),
        _ => return None,
    })
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else {
        format!("{value}")
    }
}
