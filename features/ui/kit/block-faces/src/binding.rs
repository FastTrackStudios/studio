//! What a frame face's controls are on a block.
//!
//! The faces (`plugin-faces`, `rig-faces/faces.json`) were designed against
//! old Signal's blocks: `dly/time`, `verb/decay`, `gate/threshold`: an
//! address is `<namespace>/<leaf>`, its value in the face's own units (its
//! catalog's range). The blocks now are the effect contracts' (`delay`,
//! `reverb`, `gate`, `comp`: ids and ranges of their own). This is the one
//! place that says which leaf is which parameter, and how a value converts
//! each way. A leaf with no row here is not bound: the face draws it at its
//! default and an edit of it changes nothing (which is the truth: the block
//! has no such control).
//!
//! `on` is the block's bypass (on = not bypassed), not a parameter: the
//! caller handles it.

/// How a face's value becomes the block's, and back.
#[derive(Clone, Copy)]
enum Scale {
    /// The same number.
    Same,
    /// The face's −1…1 is the block's 0…1.
    Bipolar,
    /// The face stops short of the block's top: a value past it is held there.
    Capped(f64),
    /// The block's is the face's times this (the EQ's Q, which the block
    /// holds √2 times over).
    Times(f64),
    /// The block's is `slope × face + at` (the manifest's `linear` map: a
    /// Distressor's input as a threshold).
    Linear { slope: f64, at: f64 },
    /// A choice of `n` on the face (its value runs 0…1 over them) is the
    /// block's index.
    Choice(usize),
    /// A choice on the face whose options are these block values in turn
    /// (the manifest's `table` map); the block's value is the nearest.
    Table(&'static [f64]),
    /// A level in dB on the face (its `level`) is the block's 0…1 mix, as
    /// an amplitude: 0 dB is all wet, −60 dB as good as none.
    Gain,
    /// A choice on the face whose options are these block indices in turn,
    /// `None` an option the block has no equal of (an edit of it changes
    /// nothing). A block index no option names shows its family's: the
    /// option with the greatest index below it (the contracts list a
    /// family's members after its first: Cathedral after Concert Hall).
    Options(&'static [Option<f64>]),
    /// As [`Scale::Options`], on a face whose choice holds the option's
    /// index (0, 1, 2…) rather than 0…1 across them (the modulation faces').
    Indexed(&'static [Option<f64>]),
    /// The block's 0…1 is the face's `lo·(hi/lo)^k` (a modulation rate in
    /// Hz: the contract's knob is exponential).
    Exponential { lo: f64, hi: f64 },
    /// A dial running `face.0…face.1` over block values `block.0…block.1`
    /// spaced as a log (the 1176's attack: 1 is slow, 7 fast).
    LogDial { face: (f64, f64), block: (f64, f64) },
    /// A knob's 0…1 is the block's `lo·(hi/lo)^k` (a Time knob's time,
    /// spaced as a log).
    LogKnob { lo: f64, hi: f64 },
}

impl Scale {
    fn to_face(self, block: f64) -> f64 {
        match self {
            Self::Same => block,
            Self::Bipolar => block * 2.0 - 1.0,
            Self::Capped(top) => block.min(top),
            Self::Times(k) => block / k,
            Self::Linear { slope, at } => (block - at) / slope,
            Self::Choice(n) => choice_to_face(block.round().max(0.0) as usize, n),
            Self::Gain => (20.0 * block.max(0.001).log10()).max(-60.0),
            Self::Exponential { lo, hi } => lo * (hi / lo).powf(block.clamp(0.0, 1.0)),
            Self::LogKnob { lo, hi } => ((block.max(lo) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0),
            Self::LogDial { face, block: (lo, hi) } => {
                let at = ((block.max(1e-9) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0);
                face.0 + at * (face.1 - face.0)
            }
            Self::Indexed(options) => option_at(options, block).unwrap_or(0) as f64,
            Self::Options(options) => choice_to_face(option_at(options, block).unwrap_or(0), options.len()),
            Self::Table(values) => {
                let nearest = values
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| (*a - block).abs().total_cmp(&(*b - block).abs()))
                    .map_or(0, |(at, _)| at);
                choice_to_face(nearest, values.len())
            }
        }
    }

    /// The block's value for the face's, `None` for an option the block
    /// has no equal of.
    fn to_block(self, face: f64) -> Option<f64> {
        Some(match self {
            Self::Same | Self::Capped(_) => face,
            Self::Bipolar => (face + 1.0) / 2.0,
            Self::Times(k) => face * k,
            Self::Linear { slope, at } => slope * face + at,
            Self::Choice(n) => choice_of_face(face, n) as f64,
            Self::Table(values) => values.get(choice_of_face(face, values.len())).copied().unwrap_or_default(),
            Self::Gain => 10f64.powf(face / 20.0).min(1.0),
            Self::Options(options) => return options.get(choice_of_face(face, options.len())).copied().flatten(),
            Self::Indexed(options) => return options.get(face.round().max(0.0) as usize).copied().flatten(),
            Self::Exponential { lo, hi } => ((face.max(lo) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0),
            Self::LogKnob { lo, hi } => lo * (hi / lo).powf(face.clamp(0.0, 1.0)),
            Self::LogDial {
                face: (from, to),
                block: (lo, hi),
            } => lo * (hi / lo).powf(((face - from) / (to - from)).clamp(0.0, 1.0)),
        })
    }
}

/// The option that shows block value `block`: its own, else its family's
/// (the option with the greatest value below it).
fn option_at(options: &[Option<f64>], block: f64) -> Option<usize> {
    options.iter().position(|o| *o == Some(block)).or_else(|| {
        options
            .iter()
            .enumerate()
            .filter_map(|(at, o)| o.filter(|v| *v <= block).map(|v| (at, v)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(at, _)| at)
    })
}

/// Option `at` of `n` as a face's choice holds it (0…1 across them).
fn choice_to_face(at: usize, n: usize) -> f64 {
    if n < 2 { 0.0 } else { at.min(n - 1) as f64 / (n - 1) as f64 }
}

/// The option a face's choice value is on.
fn choice_of_face(face: f64, n: usize) -> usize {
    if n < 2 {
        0
    } else {
        (face.clamp(0.0, 1.0) * (n - 1) as f64).round() as usize
    }
}

/// One bound control: the face's leaf, the block's parameter key, the scale.
struct Row {
    leaf: &'static str,
    key: &'static str,
    scale: Scale,
}

const fn row(leaf: &'static str, key: &'static str, scale: Scale) -> Row {
    Row { leaf, key, scale }
}

/// The delay face's Division switch (`dly/tap_div_l`, `kit::DIVS`: 1/4,
/// 1/8., 1/8, 1/8T, 1/16, Golden, Silver, Free, 1/4., 1/2, 1/4T), each the
/// contract's note index (`dsp_core::time::MusicalTime::ALL`: a value's
/// straight, dotted and triplet in turn, from the whole note). The golden
/// and silver ratios and Free have none.
const DELAY_DIVISIONS: &[Option<f64>] = &[
    Some(6.0),
    Some(10.0),
    Some(9.0),
    Some(11.0),
    Some(12.0),
    None,
    None,
    None,
    Some(7.0),
    Some(3.0),
    Some(8.0),
];

/// The reverb face's Algorithm switch (`verb/algorithm`, `kit::VERB_ALGOS`:
/// Room, Hall, Plate, Spring, Cloud, Bloom, Shimmer, Chorale, Magneto,
/// Nonlinear, Swell, Reflections, Velvet, Freeverb, Convolution, Random),
/// each the reverb contract's profile index (a family's first).
const REVERB_OPTIONS: &[Option<f64>] = &[
    Some(7.0),
    Some(1.0),
    Some(4.0),
    Some(10.0),
    Some(12.0),
    Some(13.0),
    Some(16.0),
    Some(17.0),
    Some(18.0),
    Some(19.0),
    Some(14.0),
    Some(20.0),
    Some(15.0),
    Some(21.0),
    Some(0.0),
    Some(22.0),
];

/// The delay face (`dly/`) on the delay block. Its Level is the block's
/// mix (its machine is picked on its nameplate's menu).
const DELAY: &[Row] = &[
    row("time", "time_l", Scale::Capped(2500.0)),
    row("feedback", "feedback", Scale::Capped(0.95)),
    row("level", "mix", Scale::Gain),
    row("tap_div_l", "div_l", Scale::Options(DELAY_DIVISIONS)),
    row("sync", "time_sync", Scale::Same),
    row(
        "duck_sens",
        "duck",
        Scale::Linear {
            slope: 1.0 / 18.0,
            at: 0.0,
        },
    ),
];

/// The reverb face (`verb/`) on the reverb block. Its Level is the
/// block's mix; its Algorithm its profile; its pre-delay stops at 200 ms.
const REVERB: &[Row] = &[
    row("decay", "decay", Scale::Same),
    row("size", "size", Scale::Same),
    row("predelay", "predelay", Scale::Capped(200.0)),
    row("damping", "damping", Scale::Same),
    row("modulation", "modulation", Scale::Same),
    row("level", "mix", Scale::Gain),
    row("tone", "tone", Scale::Bipolar),
    row("shim_shift1", "shimint", Scale::Same),
    row("algorithm", "profile", Scale::Options(REVERB_OPTIONS)),
    // TIME | BEAT: the decay in seconds, or in note values.
    row("sync", "decay_mode", Scale::Table(&[1.0, 2.0])),
];

/// A modulation rate: the contract's 0…1 knob over 0.05…20 Hz
/// (`modulation_dsp::profiles::rate_hz_from`).
const MOD_RATE: Scale = Scale::Exponential { lo: 0.05, hi: 20.0 };

/// The tremolo face's Mode switch (`rig_mod::TREM_MODES`: Mono, Stereo,
/// Harmonic): the opto, stereo and harmonic tremolos.
const TREMOLO_MODES: &[Option<f64>] = &[Some(16.0), Some(17.0), Some(18.0)];

/// Each modulation profile's four character knobs (`knoba`…`knobd`), by
/// role, in the contract's profile order (`modulation::profiles::PROFILES`,
/// each one's `voicing.knobs`; checked by `apps/signal/tests/integration/blocks.rs`).
/// A face's Color, Feedback, Width or Position is the knob in that role.
pub(crate) const MODULATION_KNOBS: [[&str; 4]; 22] = [
    ["Voices", "Colour", "Feedback", "Width"],
    ["Colour", "Feedback", "Width", "None"],
    ["Colour", "Feedback", "Width", "None"],
    ["Colour", "Feedback", "Width", "None"],
    ["Colour", "Feedback", "Width", "None"],
    ["Colour", "Feedback", "Width", "None"],
    ["Colour", "Feedback", "Width", "None"],
    ["Voices", "Colour", "Feedback", "Width"],
    ["Voices", "Colour", "Feedback", "Width"],
    ["Voices", "Colour", "Feedback", "Width"],
    ["Voices", "Feedback", "Width", "None"],
    ["Feedback", "Colour", "Width", "Voices"],
    ["Feedback", "Colour", "Width", "Voices"],
    ["Colour", "Width", "Voices", "None"],
    ["Colour", "None", "None", "None"],
    ["Colour", "Width", "Voices", "None"],
    ["Groove", "Feel", "Accent", "Analog"],
    ["Groove", "Feel", "Accent", "Analog"],
    ["Groove", "Feel", "Crossover", "Analog"],
    ["Position", "Resonance", "Sensitivity", "Shape"],
    ["Position", "Resonance", "Stages", "Shape"],
    ["Position", "Resonance", "Pattern", "Shape"],
];

/// Each modulation profile's family, the word its face matches (the
/// contract's profile order: eleven choruses, two flangers, three
/// vibratos, three tremolos, three wahs).
pub(crate) const MODULATION_FAMILIES: [&str; 22] = [
    "chorus", "chorus", "chorus", "chorus", "chorus", "chorus", "chorus", "chorus", "chorus", "chorus", "chorus", "flanger", "flanger",
    "vibrato", "vibrato", "vibrato", "tremolo", "tremolo", "tremolo", "wah", "wah", "wah",
];

/// The chorus, phaser and flanger faces (`mod/`) on the modulation block:
/// its rate, depth and mix, and Color, Feedback and
/// Width its knobs in those roles (`@` a knob's role).
const MODULATION: &[Row] = &[
    row("rate", "rate", MOD_RATE),
    row("depth", "depth", Scale::Same),
    row("mix", "mix", Scale::Same),
    row("color", "@Colour", Scale::Same),
    row("feedback", "@Feedback", Scale::Same),
    row("width", "@Width", Scale::Same),
    row("sync", "rate_sync", Scale::Same),
];

/// The tremolo, vibrato and rotary faces (`motion/`) on the modulation block.
const MOTION: &[Row] = &[
    row("rate", "rate", MOD_RATE),
    row("depth", "depth", Scale::Same),
    row("mix", "mix", Scale::Same),
    row("mode", "profile", Scale::Indexed(TREMOLO_MODES)),
    row("sync", "rate_sync", Scale::Same),
];

/// The wah's face (`wah/`) on the modulation block's wahs: its pedal the
/// Position knob.
const WAH: &[Row] = &[row("position", "@Position", Scale::Same)];

/// The pitch faces on the pitch block: the voices' (`pitch/`, its first
/// voice and mix), the transposer's and the dive bomb's (semitones, cents).
const PITCH_VOICES: &[Row] = &[row("semitones", "semitones", Scale::Same), row("mix", "mix", Scale::Same)];
const TRANSPOSE: &[Row] = &[row("semitones", "semitones", Scale::Same), row("cents", "cents", Scale::Same)];
/// The harmonizer's (`harm/`): its first voice's interval.
const HARMONY: &[Row] = &[row("semitones", "semitones", Scale::Same)];

/// The doubler's face (`doubler/`) on the unison block: its detune (to 30
/// cents), delay, width (the voices' spread) and mix (the voices').
const UNISON: &[Row] = &[
    row("detune", "detune", Scale::Capped(30.0)),
    row("delay", "delay", Scale::Same),
    row("width", "spread", Scale::Same),
    row("mix", "wet", Scale::Same),
];

/// The units drawn for the blocks with no hardware face (`plugin-faces`'
/// `unit_faces`): each control is its block's parameter of the same id and
/// range.
const SATURATION: &[Row] = &[
    row("drive", "drive", Scale::Same),
    row("q_point", "q_point", Scale::Same),
    row("sag", "sag", Scale::Same),
    row("tilt", "tilt", Scale::Same),
    row("mix", "mix", Scale::Same),
    row("output", "output", Scale::Same),
];
const LIMITER: &[Row] = &[
    row("in_gain", "in_gain", Scale::Same),
    row("ceiling", "ceiling", Scale::Same),
    row("release", "release", Scale::Same),
    row("character", "character", Scale::Same),
];
const PITCH_CORRECTION: &[Row] = &[
    row("speed", "speed", Scale::Same),
    row("humanise", "humanise", Scale::Same),
    row("vibrato", "vibrato", Scale::Same),
    row("amount", "amount", Scale::Same),
    row("mix", "mix", Scale::Same),
    row("output", "output", Scale::Same),
];
const TRANSIENT: &[Row] = &[
    row("attack", "attack", Scale::Same),
    row("sustain", "sustain", Scale::Same),
    row("attack_time", "attack_time", Scale::Same),
    row("sustain_time", "sustain_time", Scale::Same),
    row("key_window", "key_window", Scale::Same),
    row("output", "output", Scale::Same),
];
const DRUM_TRIGGER: &[Row] = &[
    row("threshold", "threshold", Scale::Same),
    row("sensitivity", "sensitivity", Scale::Same),
    row("retrigger", "retrigger", Scale::Same),
    row("dynamics", "dynamics", Scale::Same),
    row("vel_min", "vel_min", Scale::Same),
    row("vel_max", "vel_max", Scale::Same),
];

/// The compressor's profiles' hardware (`plugin-faces`' `model_faces`):
/// the 1176s (`fet/`): input and output each half again the dial's travel
/// about unity, attack and release dials of 1 (slow) to 7 (fast), the
/// ratio keys (All is 100:1).
const FET: &[Row] = &[
    row("input", "ingain", Scale::Linear { slope: 1.5, at: 36.0 }),
    row("output", "makeup", Scale::Linear { slope: 1.5, at: 36.0 }),
    row(
        "attack",
        "attack",
        Scale::LogDial {
            face: (1.0, 7.0),
            block: (0.8, 0.02),
        },
    ),
    row(
        "release",
        "release",
        Scale::LogDial {
            face: (1.0, 7.0),
            block: (1100.0, 50.0),
        },
    ),
    row("ratio", "ratio", Scale::Table(&[4.0, 8.0, 12.0, 20.0, 100.0])),
];
/// The LA-2A (`opto/`): its gain and peak reduction, 0…100, the
/// contract's own two.
const OPTO_LEVELER: &[Row] = &[
    row("gain", "la2a_gain", Scale::Linear { slope: 0.01, at: 0.0 }),
    row("peak_reduction", "la2a_peak_reduction", Scale::Linear { slope: 0.01, at: 0.0 }),
];
/// The CL 1B (`optocomp/`): its release in seconds.
const OPTO_COMP: &[Row] = &[
    row("threshold", "threshold", Scale::Same),
    row("ratio", "ratio", Scale::Same),
    row("attack", "attack", Scale::Same),
    row("release", "release", Scale::Times(1000.0)),
    row("gain", "makeup", Scale::Same),
];
/// The Fairchild (`twinvalve/`): its threshold dial 0…10 down to −40 dB.
const TWIN_VALVE: &[Row] = &[
    row("input_gain", "ingain", Scale::Same),
    row("threshold", "threshold", Scale::Linear { slope: -4.0, at: 0.0 }),
];
/// The vari-mu (`varimu/`): its left channel, the block's.
const VARI_MU: &[Row] = &[
    row("input", "ingain", Scale::Same),
    row("threshold_l", "threshold", Scale::Same),
    row("attack_l", "attack", Scale::Same),
    row("output_l", "makeup", Scale::Same),
];
/// The SSL bus (`buscomp/`): its ratio, attack and release switches.
const BUS_COMP: &[Row] = &[
    row("threshold", "threshold", Scale::Same),
    row("ratio", "ratio", Scale::Table(&[2.0, 4.0, 10.0])),
    row("attack", "attack", Scale::Table(&[0.1, 0.3, 1.0, 3.0, 10.0, 30.0])),
    row("release", "release", Scale::Table(&[100.0, 300.0, 600.0, 1200.0, 1200.0])),
    row("makeup", "makeup", Scale::Same),
];
/// The dbx 160 (`vcacomp/`).
const VCA_COMP: &[Row] = &[
    row("threshold", "threshold", Scale::Same),
    row("ratio", "ratio", Scale::Same),
    row("output", "makeup", Scale::Same),
];

/// The EQ's models' hardware: the Pultec (`progeq/`), its switches the
/// contract's steps.
const PULTEC: &[Row] = &[
    row("low_boost", "pultec_low_boost", Scale::Same),
    row("low_atten", "pultec_low_atten", Scale::Same),
    row("low_freq", "pultec_low_freq", Scale::Choice(4)),
    row("high_boost", "pultec_high_boost", Scale::Same),
    row("high_boost_freq", "pultec_high_boost_freq", Scale::Choice(7)),
    row("bandwidth", "pultec_bandwidth", Scale::Same),
    row("high_atten", "pultec_high_atten", Scale::Same),
    row("high_atten_freq", "pultec_high_atten_freq", Scale::Choice(3)),
    row("eq_in", "pultec_eq_in", Scale::Same),
];
/// The SSL E and G (`consoleeq/`).
const SSL: &[Row] = &[
    row("hpf", "ssl_hpf", Scale::Same),
    row("lpf", "ssl_lpf", Scale::Same),
    row("lf_gain", "ssl_lf_gain", Scale::Same),
    row("lf_freq", "ssl_lf_freq", Scale::Same),
    row("lmf_gain", "ssl_lmf_gain", Scale::Same),
    row("lmf_freq", "ssl_lmf_freq", Scale::Same),
    row("hmf_gain", "ssl_hmf_gain", Scale::Same),
    row("hmf_freq", "ssl_hmf_freq", Scale::Same),
    row("hf_gain", "ssl_hf_gain", Scale::Same),
    row("hf_freq", "ssl_hf_freq", Scale::Same),
    row("eq_in", "ssl_eq_in", Scale::Same),
    row("trim", "ssl_trim", Scale::Same),
];
/// The API 550A (`propeq/`): its seven-way frequency switches, of which
/// the contract has four or five (the rest are none).
const API: &[Row] = &[
    row(
        "low_freq",
        "api_low_freq",
        Scale::Options(&[None, None, Some(0.0), Some(1.0), Some(2.0), None, Some(3.0)]),
    ),
    row("low_gain", "api_low_gain", Scale::Same),
    row(
        "mid_freq",
        "api_mid_freq",
        Scale::Options(&[None, Some(0.0), None, Some(1.0), Some(2.0), Some(3.0), Some(4.0)]),
    ),
    row("mid_gain", "api_mid_gain", Scale::Same),
    row(
        "high_freq",
        "api_high_freq",
        Scale::Options(&[None, Some(0.0), Some(1.0), Some(2.0), Some(3.0), Some(4.0), None]),
    ),
    row("high_gain", "api_high_gain", Scale::Same),
    row("eq_in", "api_eq_in", Scale::Same),
];
/// The Neve 1073 (`classaeq/`).
const NEVE: &[Row] = &[
    row("drive", "neve_drive", Scale::Same),
    row("high_gain", "neve_high_gain", Scale::Same),
    row("mid_freq", "neve_mid_freq", Scale::Choice(7)),
    row("mid_gain", "neve_mid_gain", Scale::Same),
    row("low_freq", "neve_low_freq", Scale::Choice(5)),
    row("low_gain", "neve_low_gain", Scale::Same),
    row("hpf", "neve_hpf", Scale::Choice(5)),
    row("phase", "neve_phase", Scale::Same),
    row("eq_in", "neve_eq_in", Scale::Same),
];

/// The gate's faces use the contract's own names.
const GATE: &[Row] = &[
    row("threshold", "threshold", Scale::Same),
    row("attack", "attack", Scale::Same),
    row("release", "release", Scale::Same),
    row("hold", "hold", Scale::Same),
    row("range", "range", Scale::Same),
    row("hysteresis", "hysteresis", Scale::Same),
];

/// The compressor's scope uses the contract's own names.
const COMP: &[Row] = &[
    row("threshold", "threshold", Scale::Same),
    row("attack", "attack", Scale::Same),
    row("release", "release", Scale::Same),
    row("ratio", "ratio", Scale::Same),
    row("knee", "knee", Scale::Same),
];

/// The post compressor's face (`dist/`, a Distressor) on a comp block: the
/// manifest's `post_comp` maps (input as the threshold, the ratio's
/// switch as its ratios), its times and its output.
const DISTRESSOR: &[Row] = &[
    row("input", "threshold", Scale::Linear { slope: -6.0, at: 0.0 }),
    row("ratio", "ratio", Scale::Table(&[1.0, 2.0, 3.0, 4.0, 6.0, 10.0, 20.0, 20.0])),
    row("attack", "attack", Scale::Same),
    row("release", "release", Scale::Same),
    row("level", "makeup", Scale::Same),
];

/// The drive board's compressor pedal (`precomp/`): its sustain the
/// threshold (the manifest's `pre_comp_pedal` map).
const PRE_COMP_PEDAL: &[Row] = &[row("sustain", "threshold", Scale::Linear { slope: -5.0, at: 0.0 })];

/// An amp's face (`deluxe/`, `trio/`…) on a capture block: GAIN (0…1) the
/// capture's input, −24…+24 dB; LEVEL its output in dB. A capture has no
/// tone stack: an amp face's other knobs, where it has them, are not bound.
const AMP: &[Row] = &[
    row("drive", "input_db", Scale::Linear { slope: 48.0, at: -24.0 }),
    row("level", "output_db", Scale::Same),
];

/// The amps' faces' namespaces (`rig_faces::ns`, and the trio's).
const AMP_FACES: &[&str] = &["dumble_sss", "dumble_ods", "vibroverb", "tworock", "deluxe", "twin", "ac30", "trio"];

/// The EQ face's per-band controls (`eq/b{n}_<leaf>`) and the EQ block's
/// (`<key>_{n}`): on, the shape (the face's ten are the block's first
/// ten), frequency, gain, Q and the cut's slope.
const EQ_BAND: &[Row] = &[
    row("on", "on", Scale::Same),
    row("shape", "type", Scale::Choice(10)),
    row("freq", "freq", Scale::Same),
    row("gain", "gain", Scale::Same),
    row("q", "q", Scale::Times(core::f64::consts::SQRT_2)),
    row("slope", "slope", Scale::Choice(11)),
];

/// The EQ block's bands (`eq::BANDS`).
const EQ_BANDS: usize = 24;

/// A control that is one of two parameters by a third: a Time knob is the
/// time, or (synced) the division. `by` at `on` picks `synced`.
struct Switch {
    leaf: &'static str,
    by: &'static str,
    on: f64,
    free: (&'static str, Scale),
    synced: (&'static str, Scale),
}

/// A note value's choice of the contracts' 21 (`MusicalTime::ALL`): the
/// knob's 0…1 across them.
const NOTES: Scale = Scale::Choice(21);

/// The Time faces' and the modulation faces' Time knob (`kit::time_knob`,
/// `<ns>/time_knob`, 0…1): the delay's time (20 ms…2.5 s) or division, the
/// modulation's rate (its own 0…1) or division, the reverb's decay time
/// (0.1…120 s) or division (its `decay_mode` Sync).
const SWITCHES: &[(&str, Switch)] = &[
    (
        "dly",
        Switch {
            leaf: "time_knob",
            by: "time_sync",
            on: 1.0,
            free: ("time_l", Scale::LogKnob { lo: 20.0, hi: 2500.0 }),
            synced: ("div_l", NOTES),
        },
    ),
    (
        "mod",
        Switch {
            leaf: "time_knob",
            by: "rate_sync",
            on: 1.0,
            free: ("rate", Scale::Same),
            synced: ("rate_div", NOTES),
        },
    ),
    (
        "motion",
        Switch {
            leaf: "time_knob",
            by: "rate_sync",
            on: 1.0,
            free: ("rate", Scale::Same),
            synced: ("rate_div", NOTES),
        },
    ),
    (
        "verb",
        Switch {
            leaf: "time_knob",
            by: "decay_mode",
            on: 2.0,
            free: ("decay_time", Scale::LogKnob { lo: 0.1, hi: 120.0 }),
            synced: ("decay_div", NOTES),
        },
    ),
];

/// The note values, as the Time knob's readout prints them.
const NOTE_NAMES: [&str; 21] = [
    "1/1", "1/1.", "1/1T", "1/2", "1/2.", "1/2T", "1/4", "1/4.", "1/4T", "1/8", "1/8.", "1/8T", "1/16", "1/16.", "1/16T", "1/32", "1/32.",
    "1/32T", "1/64", "1/64.", "1/64T",
];

/// A namespace's controls on a block holding `params`: `(leaf, key,
/// scale)` for each row and switch it has (a row whose key is a role the
/// profile has no knob in, none).
fn resolved(namespace: &str, params: &[(String, f64)]) -> Vec<(&'static str, String, Scale)> {
    let rows = rows(namespace).iter().filter_map(|r| Some((r.leaf, key_on(r, params)?, r.scale)));
    let switches = SWITCHES.iter().filter(|(ns, _)| *ns == namespace).map(|(_, s)| {
        let synced = params
            .iter()
            .find(|(key, _)| key == s.by)
            .is_some_and(|(_, v)| (v - s.on).abs() < 0.5);
        let (key, scale) = if synced { s.synced } else { s.free };
        (s.leaf, key.to_string(), scale)
    });
    rows.chain(switches).collect()
}

/// The readouts a face prints for a block holding `params`: its Time
/// knob's (`<ns>/time_text`), the time or the note value it is on.
#[must_use]
pub fn texts(namespace: &str, params: &[(String, f64)]) -> Vec<(String, String)> {
    resolved(namespace, params)
        .into_iter()
        .filter(|(leaf, _, _)| *leaf == "time_knob")
        .filter_map(|(_, key, _)| {
            let value = params.iter().find(|(held, _)| *held == key)?.1;
            let text = match key.as_str() {
                k if k.ends_with("_div") || k.starts_with("div_") => NOTE_NAMES.get(value.round().max(0.0) as usize)?.to_string(),
                "time_l" => format!("{value:.0} ms"),
                "decay_time" => format!("{value:.1} s"),
                "rate" => format!("{:.2} Hz", 0.05 * 400f64.powf(value.clamp(0.0, 1.0))),
                _ => format!("{value:.2}"),
            };
            Some((format!("{namespace}/time_text"), text))
        })
        .collect()
}

/// The rows of a face's namespace (none: nothing of it is bound). The
/// EQ's are per band: [`eq_to_block`], [`eq_to_face`].
fn rows(namespace: &str) -> &'static [Row] {
    match namespace {
        "dly" => DELAY,
        "verb" => REVERB,
        "gate" => GATE,
        "comp" => COMP,
        "dist" => DISTRESSOR,
        "mod" => MODULATION,
        "motion" => MOTION,
        "wah" => WAH,
        "pitch" => PITCH_VOICES,
        "transpose" | "dive" => TRANSPOSE,
        "harm" => HARMONY,
        "fet" => FET,
        "opto" => OPTO_LEVELER,
        "optocomp" => OPTO_COMP,
        "twinvalve" => TWIN_VALVE,
        "varimu" => VARI_MU,
        "buscomp" => BUS_COMP,
        "vcacomp" => VCA_COMP,
        "progeq" => PULTEC,
        "consoleeq" => SSL,
        "propeq" => API,
        "classaeq" => NEVE,
        "sat" => SATURATION,
        "lim" => LIMITER,
        "tune" => PITCH_CORRECTION,
        "trans" => TRANSIENT,
        "trig" => DRUM_TRIGGER,
        "doubler" => UNISON,
        "precomp" => PRE_COMP_PEDAL,
        amp if AMP_FACES.contains(&amp) => AMP,
        _ => &[],
    }
}

/// An EQ face's band leaf (`b3_freq`) as the block's key (`freq_3`), its
/// value converted.
fn eq_to_block(leaf: &str, value: f64) -> Option<(String, f64)> {
    let (band, what) = leaf.strip_prefix('b')?.split_once('_')?;
    let band: usize = band.parse().ok().filter(|n| (1..=EQ_BANDS).contains(n))?;
    let r = EQ_BAND.iter().find(|r| r.leaf == what)?;
    Some((format!("{}_{band}", r.key), r.scale.to_block(value)?))
}

/// An EQ block's band key (`freq_3`) as the face's leaves: the control, and
/// for `on` the band's `used` too (a band the block has on is drawn).
fn eq_to_face(key: &str, value: f64) -> Vec<(String, f64)> {
    let Some((what, band)) = key.rsplit_once('_') else {
        return Vec::new();
    };
    let Some(band) = band.parse::<usize>().ok().filter(|n| (1..=EQ_BANDS).contains(n)) else {
        return Vec::new();
    };
    let Some(r) = EQ_BAND.iter().find(|r| r.key == what) else {
        return Vec::new();
    };
    let mut out = vec![(format!("b{band}_{}", r.leaf), r.scale.to_face(value))];
    if r.leaf == "on" {
        out.push((format!("b{band}_used"), value));
    }
    out
}

/// A delay machine, by the name its `profile` has in the delay contract, and
/// the word its face's manifest entry matches. A machine with no face of its
/// own (the pitch delay, the diffuse one) is not here: it wears the default.
const DELAY_MACHINES: &[(&str, &str)] = &[
    ("Digital", "digital"),
    ("Filtered", "filter"),
    ("Tape", "tape"),
    ("Oil Can", "oil can"),
    ("Bucket Brigade", "analog"),
    ("Lo-Fi", "lo-fi"),
    ("Shimmer", "shimmer"),
    ("Multi-Tap", "multitap"),
    ("Rhythmic", "rhythm"),
    ("Drum", "drum"),
    ("Reverse", "reverse"),
    ("Spectral", "spectral"),
];

/// A reverb algorithm, likewise.
const REVERB_ALGORITHMS: &[(&str, &str)] = &[
    ("Impulse Response", "convolution"),
    ("Concert Hall", "hall"),
    ("Cathedral", "hall"),
    ("Arena", "hall"),
    ("Plate", "plate"),
    ("Digital Plate", "plate"),
    ("Modern Plate", "plate"),
    ("Room", "room"),
    ("Chamber", "room"),
    ("Studio", "room"),
    ("Spring", "spring"),
    ("Vintage Spring", "spring"),
    ("Cloud", "cloud"),
    ("Bloom", "bloom"),
    ("Swell", "swell"),
    ("Velvet", "velvet"),
    ("Shimmer", "shimmer"),
    ("Chorale", "chorale"),
    ("Magneto", "magneto"),
    ("Non-Linear", "nonlinear"),
    ("Reflections", "reflections"),
    ("Freeverb", "freeverb"),
    ("Random", "random"),
];

/// The word that picks a delay's or reverb's face: the block's `algorithm`
/// when it names one, else its `profile` parameter's machine (an index in
/// the contract's list; the block holds a choice as its index). `None`: the
/// kind's default face.
#[must_use]
pub fn machine(kind: &str, algorithm: Option<&str>, profile: Option<f64>) -> Option<String> {
    if let Some(named) = algorithm.filter(|named| !named.is_empty()) {
        return Some(named.to_lowercase());
    }
    let index = profile.filter(|p| p.is_finite() && *p >= 0.0)?.round() as usize;
    let (name, table) = match kind {
        "delay" => (delay::profiles::PROFILES.get(index)?.name, DELAY_MACHINES),
        "reverb" => (reverb::profiles::PROFILES.get(index)?.name, REVERB_ALGORITHMS),
        "modulation" => return MODULATION_FAMILIES.get(index).map(|family| (*family).to_string()),
        // The units are matched by the algorithm's index itself.
        "saturation" | "drum-trigger" | "comp" | "eq" => return Some(index.to_string()),
        _ => return None,
    };
    table.iter().find(|(known, _)| *known == name).map(|(_, word)| (*word).to_string())
}

/// A block's parameter as the face's leaf has it: `(leaf, value)`, or
/// `None` when no face control is this parameter.
#[cfg(test)]
#[must_use]
pub fn to_face(namespace: &str, key: &str, value: f64) -> Option<(String, f64)> {
    if namespace == "eq" {
        return eq_to_face(key, value).into_iter().next();
    }
    rows(namespace)
        .iter()
        .find(|r| r.key == key)
        .map(|r| (r.leaf.to_string(), r.scale.to_face(value)))
}

/// A row's parameter on a block holding `params`: its key, or for a knob's
/// role (`@Colour`) the knob in that role on the block's modulation profile
/// (none: the profile has no knob in it).
fn key_on(r: &Row, params: &[(String, f64)]) -> Option<String> {
    let Some(role) = r.key.strip_prefix('@') else {
        return Some(r.key.to_string());
    };
    let profile = params.iter().find(|(key, _)| key == "profile")?.1;
    let knobs = MODULATION_KNOBS.get(profile.round().max(0.0) as usize)?;
    let slot = knobs.iter().position(|known| *known == role)?;
    Some(format!("knob{}", ["a", "b", "c", "d"][slot]))
}

/// A face edit of `leaf` as the block's: `(key, value)`, or `None` when
/// the leaf is not bound (an edit of it changes nothing). A knob's role is
/// none here: [`to_block_on`] has the block.
#[must_use]
pub fn to_block(namespace: &str, leaf: &str, value: f64) -> Option<(String, f64)> {
    to_block_on(namespace, leaf, value, &[])
}

/// As [`to_block`], on a block holding `params` (its profile places a
/// knob's role, its sync a Time knob's parameter).
#[must_use]
pub fn to_block_on(namespace: &str, leaf: &str, value: f64, params: &[(String, f64)]) -> Option<(String, f64)> {
    if namespace == "eq" {
        return eq_to_block(leaf, value);
    }
    let (_, key, scale) = resolved(namespace, params).into_iter().find(|(l, _, _)| *l == leaf)?;
    Some((key, scale.to_block(value)?))
}

/// Which face control is which of a block's parameters, on a block holding
/// `params`: `(leaf, key)` for each parameter a control of the namespace's
/// faces reaches.
#[must_use]
pub fn bindings(namespace: &str, params: &[(String, f64)]) -> Vec<(String, String)> {
    if namespace == "eq" {
        return params
            .iter()
            .flat_map(|(key, value)| eq_to_face(key, *value).into_iter().map(move |(leaf, _)| (leaf, key.clone())))
            .collect();
    }
    resolved(namespace, params)
        .into_iter()
        .filter(|(_, key, _)| params.iter().any(|(held, _)| held == key))
        .map(|(leaf, key, _)| (leaf.to_string(), key))
        .collect()
}

/// A block's parameters (by key) as the leaves a face is given, under the
/// namespace the face's manifest entry names.
#[must_use]
pub fn leaves(namespace: &str, params: &[(String, f64)]) -> Vec<(String, f64)> {
    if namespace == "eq" {
        return params.iter().flat_map(|(key, value)| eq_to_face(key, *value)).collect();
    }
    resolved(namespace, params)
        .into_iter()
        .filter_map(|(leaf, key, scale)| {
            let value = params.iter().find(|(held, _)| *held == key)?.1;
            Some((leaf.to_string(), scale.to_face(value)))
        })
        .collect()
}

/// The namespace a block kind's faces use, for the grid's previews, which
/// are given leaves before the manifest has said which face: a kind has one.
#[must_use]
pub fn namespace_of(kind: &str) -> Option<&'static str> {
    match kind {
        "delay" => Some("dly"),
        "reverb" => Some("verb"),
        "gate" => Some("gate"),
        "comp" => Some("comp"),
        "eq" => Some("eq"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_picks_its_machines_face() {
        assert_eq!(machine("delay", None, Some(2.0)).as_deref(), Some("tape"));
        assert_eq!(machine("delay", None, Some(0.0)).as_deref(), Some("digital"));
        assert_eq!(machine("reverb", None, Some(1.0)).as_deref(), Some("hall"));
        assert_eq!(machine("reverb", None, Some(4.0)).as_deref(), Some("plate"));
    }

    #[test]
    fn a_named_algorithm_wins_and_an_unknown_one_is_the_default() {
        assert_eq!(machine("delay", Some("Tape"), Some(0.0)).as_deref(), Some("tape"));
        assert_eq!(machine("delay", None, None), None);
        assert_eq!(machine("delay", None, Some(1000.0)), None);
        assert_eq!(machine("gate", None, Some(1.0)), None);
    }

    #[test]
    fn every_machine_named_is_in_the_contract() {
        for (name, _) in DELAY_MACHINES {
            assert!(delay::profiles::PROFILES.iter().any(|p| p.name == *name), "{name}");
        }
        for (name, _) in REVERB_ALGORITHMS {
            assert!(reverb::profiles::PROFILES.iter().any(|p| p.name == *name), "{name}");
        }
    }

    #[test]
    fn a_leaf_goes_to_its_parameter_and_back() {
        let (key, value) = to_block("dly", "time", 375.0).expect("bound");
        assert_eq!((key.as_str(), value), ("time_l", 375.0));
        assert_eq!(to_face("dly", &key, value), Some(("time".to_string(), 375.0)));
    }

    #[test]
    fn the_reverbs_tone_is_bipolar_on_the_face_only() {
        assert_eq!(to_block("verb", "tone", -1.0), Some(("tone".to_string(), 0.0)));
        assert_eq!(to_block("verb", "tone", 1.0), Some(("tone".to_string(), 1.0)));
        assert_eq!(to_face("verb", "tone", 0.5), Some(("tone".to_string(), 0.0)));
    }

    #[test]
    fn feedback_past_the_faces_top_is_held_there() {
        assert_eq!(to_face("dly", "feedback", 1.1), Some(("feedback".to_string(), 0.95)));
    }

    #[test]
    fn a_leaf_the_block_lacks_is_not_bound() {
        assert_eq!(to_block("dly", "mod_depth", 0.5), None);
        assert_eq!(to_block("nowhere", "time", 1.0), None);
        assert_eq!(to_face("dly", "wow", 0.5), None);
    }

    #[test]
    fn the_dynamics_faces_use_the_contracts_names() {
        for leaf in ["threshold", "attack", "release", "hold", "range", "hysteresis"] {
            assert_eq!(to_block("gate", leaf, 1.0), Some((leaf.to_string(), 1.0)));
        }
        for leaf in ["threshold", "attack", "release", "ratio", "knee"] {
            assert_eq!(to_block("comp", leaf, 1.0), Some((leaf.to_string(), 1.0)));
        }
        assert_eq!(to_block("comp", "hold", 1.0), None, "the scope has no hold");
    }

    #[test]
    fn an_algorithm_switch_is_the_blocks_profile_and_wears_its_face() {
        let reverbs = [
            "room",
            "hall",
            "plate",
            "spring",
            "cloud",
            "bloom",
            "shimmer",
            "chorale",
            "magneto",
            "nonlinear",
            "swell",
            "reflections",
            "velvet",
            "freeverb",
            "convolution",
            "random",
        ];
        assert_eq!(reverbs.len(), REVERB_OPTIONS.len());
        for (at, word) in reverbs.iter().enumerate() {
            let (_, profile) = to_block("verb", "algorithm", choice_to_face(at, reverbs.len())).expect("every algorithm is a profile");
            assert_eq!(machine("reverb", None, Some(profile)).as_deref(), Some(*word));
        }
        // Cathedral (2) shows its family's first, Hall; Vintage Spring (11) Spring.
        assert_eq!(
            to_face("verb", "profile", 2.0),
            Some(("algorithm".to_string(), choice_to_face(1, 16)))
        );
        assert_eq!(
            to_face("verb", "profile", 11.0),
            Some(("algorithm".to_string(), choice_to_face(3, 16)))
        );
    }

    #[test]
    fn a_division_is_the_contracts_note_and_golden_is_none() {
        // 1/8. is the contract's dotted eighth, one past its default eighth.
        assert_eq!(
            to_block("dly", "tap_div_l", choice_to_face(1, 11)),
            Some(("div_l".to_string(), f64::from(delay::DEFAULT_NOTE + 1)))
        );
        assert_eq!(to_block("dly", "tap_div_l", choice_to_face(5, 11)), None, "golden has no note");
        assert_eq!(to_face("dly", "div_l", 6.0), Some(("tap_div_l".to_string(), 0.0)), "a quarter");
    }

    #[test]
    fn a_level_in_db_is_the_blocks_mix() {
        assert_eq!(to_block("verb", "level", 0.0), Some(("mix".to_string(), 1.0)));
        assert_eq!(
            to_block("dly", "level", 12.0),
            Some(("mix".to_string(), 1.0)),
            "past all wet is all wet"
        );
        let (_, half) = to_block("dly", "level", -6.0).expect("bound");
        assert!((half - 0.501).abs() < 1e-3);
        assert_eq!(to_face("dly", "mix", 0.0), Some(("level".to_string(), -60.0)));
    }

    #[test]
    fn a_blocks_parameters_become_the_faces_leaves() {
        let params = [("damping".to_string(), 0.3), ("tone".to_string(), 0.75), ("wow".to_string(), 0.1)];
        let leaves = leaves("verb", &params);
        assert!(leaves.contains(&("damping".to_string(), 0.3)));
        assert!(leaves.contains(&("tone".to_string(), 0.5)));
        assert_eq!(leaves.len(), 2);
    }

    #[test]
    fn every_row_round_trips() {
        for (namespace, table) in [
            ("dly", DELAY),
            ("verb", REVERB),
            ("gate", GATE),
            ("comp", COMP),
            ("mod", MODULATION),
            ("motion", MOTION),
            ("pitch", PITCH_VOICES),
            ("transpose", TRANSPOSE),
            ("harm", HARMONY),
            ("doubler", UNISON),
            ("dist", DISTRESSOR),
            ("precomp", PRE_COMP_PEDAL),
            ("deluxe", AMP),
        ] {
            // A knob's role needs the block's profile: `knob_roles_follow_the_profile`.
            for r in table.iter().filter(|r| !r.key.starts_with('@')) {
                let (key, v) = to_block(namespace, r.leaf, 0.25).expect("bound");
                assert_eq!(key, r.key);
                let (leaf, back) = to_face(namespace, &key, v).expect("bound");
                assert!(rows(namespace).iter().any(|x| x.leaf == leaf));
                // A choice lands on its option, not between.
                let exact = !matches!(
                    r.scale,
                    Scale::Capped(_) | Scale::Choice(_) | Scale::Table(_) | Scale::Options(_) | Scale::Indexed(_) | Scale::Gain
                );
                assert!(!exact || (back - 0.25).abs() < 1e-9, "{namespace}/{}", r.leaf);
            }
        }
    }

    #[test]
    fn every_eq_band_control_goes_to_its_band_and_back() {
        for band in [1, 5, 24] {
            for r in EQ_BAND {
                let leaf = format!("b{band}_{}", r.leaf);
                let face = match r.scale {
                    Scale::Choice(n) => choice_to_face(2, n),
                    _ => 0.5,
                };
                let (key, value) = to_block("eq", &leaf, face).expect("bound");
                assert_eq!(key, format!("{}_{band}", r.key));
                assert!((to_face("eq", &key, value).expect("bound").1 - face).abs() < 1e-9, "{leaf}");
            }
        }
        assert_eq!(to_block("eq", "b25_freq", 100.0), None, "the block has 24 bands");
        assert_eq!(to_block("eq", "range", 2.0), None, "the graph's own controls are the face's");
    }

    #[test]
    fn the_eqs_q_shows_without_the_blocks_root_two() {
        let (key, block) = to_block("eq", "b2_q", 1.0).expect("bound");
        assert_eq!(key, "q_2");
        assert!((block - core::f64::consts::SQRT_2).abs() < 1e-12);
    }

    #[test]
    fn a_band_on_is_drawn_in_use() {
        let leaves = leaves(
            "eq",
            &[
                ("on_3".to_string(), 1.0),
                ("freq_3".to_string(), 560.0),
                ("output_gain".to_string(), 2.0),
            ],
        );
        assert!(leaves.contains(&("b3_on".to_string(), 1.0)));
        assert!(leaves.contains(&("b3_used".to_string(), 1.0)));
        assert!(leaves.contains(&("b3_freq".to_string(), 560.0)));
        assert_eq!(leaves.len(), 3, "the EQ's own output is not a band's");
    }

    #[test]
    fn the_distressors_input_is_the_threshold_and_its_ratio_switch_the_ratios() {
        assert_eq!(to_block("dist", "input", 4.0), Some(("threshold".to_string(), -24.0)));
        assert_eq!(
            to_face("dist", "threshold", -23.0).map(|(_, v)| (v * 1e6).round() / 1e6),
            Some(3.833333)
        );
        // 2:1 is the second of eight.
        assert_eq!(to_face("dist", "ratio", 2.0), Some(("ratio".to_string(), 1.0 / 7.0)));
        assert_eq!(to_block("dist", "ratio", 1.0 / 7.0), Some(("ratio".to_string(), 2.0)));
        assert_eq!(
            to_face("dist", "ratio", 5.5),
            Some(("ratio".to_string(), 4.0 / 7.0)),
            "between two: the nearer, 6:1"
        );
    }

    #[test]
    fn an_amps_gain_and_level_are_its_captures_input_and_output() {
        for amp in AMP_FACES {
            assert_eq!(to_block(amp, "drive", 0.375), Some(("input_db".to_string(), -6.0)), "{amp}");
            assert_eq!(to_block(amp, "level", -19.0), Some(("output_db".to_string(), -19.0)), "{amp}");
            assert_eq!(to_block(amp, "bass", 5.0), None, "a capture has no tone stack");
        }
    }

    #[test]
    fn knob_roles_follow_the_profile() {
        let knobs = |profile: f64| -> Vec<(String, f64)> {
            vec![
                ("profile".into(), profile),
                ("knoba".into(), 0.1),
                ("knobb".into(), 0.2),
                ("knobc".into(), 0.3),
                ("knobd".into(), 0.4),
            ]
        };
        // The Juno's colour is knob B; the CE-2's knob A.
        assert_eq!(to_block_on("mod", "color", 0.7, &knobs(0.0)), Some(("knobb".to_string(), 0.7)));
        assert_eq!(to_block_on("mod", "color", 0.7, &knobs(1.0)), Some(("knoba".to_string(), 0.7)));
        assert!(leaves("mod", &knobs(1.0)).contains(&("color".to_string(), 0.1)));
        // The clean chorus has no colour at all.
        assert_eq!(to_block_on("mod", "color", 0.7, &knobs(10.0)), None);
        assert_eq!(to_block("mod", "color", 0.7), None, "no block, no role");
        assert!(bindings("mod", &knobs(0.0)).contains(&("width".to_string(), "knobd".to_string())));
    }

    #[test]
    fn a_modulation_rate_is_hz_on_the_face() {
        assert_eq!(to_block("mod", "rate", 0.05), Some(("rate".to_string(), 0.0)));
        assert_eq!(to_block("mod", "rate", 20.0), Some(("rate".to_string(), 1.0)));
        let (_, mid) = to_face("motion", "rate", 0.5).expect("bound");
        assert!((mid - 1.0).abs() < 1e-9, "the knob's middle is 1 Hz: {mid}");
    }

    #[test]
    fn the_tremolo_and_vibrato_switches_pick_their_profiles() {
        assert_eq!(to_block("motion", "mode", 1.0), Some(("profile".to_string(), 17.0)), "stereo");
        assert_eq!(machine("modulation", None, Some(19.0)).as_deref(), Some("wah"));
    }

    #[test]
    fn the_hardware_compressors_dials_are_the_blocks_values() {
        let near = |got: Option<(String, f64)>, key: &str, want: f64| got.is_some_and(|(k, v)| k == key && (v - want).abs() < 1e-9);
        // The 1176's attack: 7 fastest (20 µs), 1 slowest (800 µs).
        assert!(near(to_block("fet", "attack", 7.0), "attack", 0.02));
        assert!(near(to_block("fet", "attack", 1.0), "attack", 0.8));
        assert!((to_face("fet", "attack", 0.02).expect("bound").1 - 7.0).abs() < 1e-9);
        // All buttons in is 100:1; unity input is two thirds up the dial.
        assert_eq!(to_block("fet", "ratio", 1.0), Some(("ratio".to_string(), 100.0)));
        assert_eq!(to_face("fet", "ingain", 0.0), Some(("input".to_string(), -24.0)));
        // The CL 1B's release dial is in seconds.
        assert_eq!(to_block("optocomp", "release", 1.5), Some(("release".to_string(), 1500.0)));
    }

    #[test]
    fn the_hardware_eqs_switches_are_the_contracts_steps() {
        // The API's 50 Hz is the contract's first low frequency; its 30 Hz none.
        assert_eq!(
            to_block("propeq", "low_freq", choice_to_face(2, 7)),
            Some(("api_low_freq".to_string(), 0.0))
        );
        assert_eq!(to_block("propeq", "low_freq", choice_to_face(0, 7)), None);
        // The Neve's 80 Hz high-pass is its third step.
        assert_eq!(
            to_block("classaeq", "hpf", choice_to_face(2, 5)),
            Some(("neve_hpf".to_string(), 2.0))
        );
        assert_eq!(machine("eq", None, Some(1.0)).as_deref(), Some("1"));
    }

    #[test]
    fn a_time_knob_is_the_time_or_synced_the_division() {
        let free = vec![
            ("time_sync".to_string(), 0.0),
            ("time_l".to_string(), 250.0),
            ("div_l".to_string(), 10.0),
        ];
        let synced = vec![
            ("time_sync".to_string(), 1.0),
            ("time_l".to_string(), 250.0),
            ("div_l".to_string(), 10.0),
        ];
        let (key, ms) = to_block_on("dly", "time_knob", 1.0, &free).expect("bound");
        assert_eq!(key, "time_l");
        assert!((ms - 2500.0).abs() < 1e-6);
        assert_eq!(
            to_block_on("dly", "time_knob", choice_to_face(9, 21), &synced),
            Some(("div_l".to_string(), 9.0)),
            "an eighth"
        );
        assert!(leaves("dly", &synced).contains(&("time_knob".to_string(), choice_to_face(10, 21))));
        assert_eq!(texts("dly", &free), vec![("dly/time_text".to_string(), "250 ms".to_string())]);
        assert_eq!(texts("dly", &synced), vec![("dly/time_text".to_string(), "1/8.".to_string())]);
        assert!(bindings("dly", &free).contains(&("time_knob".to_string(), "time_l".to_string())));
    }

    #[test]
    fn a_reverbs_time_knob_is_its_decay_and_its_beat_switch_the_decay_mode() {
        let held = vec![
            ("decay_mode".to_string(), 1.0),
            ("decay_time".to_string(), 2.0),
            ("decay_div".to_string(), 3.0),
        ];
        let (key, seconds) = to_block_on("verb", "time_knob", 0.0, &held).expect("bound");
        assert_eq!((key.as_str(), seconds), ("decay_time", 0.1));
        assert_eq!(to_block("verb", "sync", 1.0), Some(("decay_mode".to_string(), 2.0)), "BEAT is Sync");
        assert_eq!(to_block("verb", "sync", 0.0), Some(("decay_mode".to_string(), 1.0)), "TIME is Time");
        let synced = vec![("decay_mode".to_string(), 2.0), ("decay_div".to_string(), 3.0)];
        assert_eq!(texts("verb", &synced), vec![("verb/time_text".to_string(), "1/2".to_string())]);
    }

    #[test]
    fn a_modulations_time_knob_is_its_rate() {
        let held = vec![("rate_sync".to_string(), 0.0), ("rate".to_string(), 0.5)];
        assert_eq!(to_block_on("mod", "time_knob", 0.3, &held), Some(("rate".to_string(), 0.3)));
        assert_eq!(to_block_on("motion", "sync", 1.0, &held), Some(("rate_sync".to_string(), 1.0)));
        assert_eq!(
            texts("motion", &held),
            vec![("motion/time_text".to_string(), "1.00 Hz".to_string())]
        );
    }
}
