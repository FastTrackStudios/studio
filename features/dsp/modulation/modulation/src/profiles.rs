//! Modulation profiles — the six families of circuits, and what each one modulates.
//!
//! Modulation is usually sold as a pedalboard: chorus, flanger, phaser,
//! tremolo, wah, rotary, a dozen names. Underneath there are only three
//! things you can modulate, and which one a box moves decides almost
//! everything about how it sounds.
//!
//! Chorus · Flanger · Phaser · Vibrato · Tremolo · Wah
//!
//! - **Chorus** modulates *delay time* and mixes the result back with the dry
//!   signal. The pitch wobble is a side effect of the delay moving; the
//!   thickening is the comb filter between wet and dry.
//! - **Flanger** is the same mechanism with a much shorter delay and
//!   feedback. The comb notches are sparse enough to hear individually, and
//!   the feedback is what turns them into a resonant sweep — it is not a
//!   "deeper chorus", it is a different filter.
//! - **Phaser** delays nothing. Allpass filters turn the phase, more with
//!   every octave, and against the dry sound that leaves a few notches,
//!   spread evenly to the ear where a flanger's crowd towards the top. The
//!   filters' frequency is what moves.
//! - **Vibrato** is the same delay modulation with the dry signal *removed*.
//!   No comb, no thickening: just pitch. That is why it is here as its own
//!   circuit and not as a chorus with the mix turned up.
//! - **Tremolo** modulates *amplitude*. Nothing moves in pitch and nothing
//!   combs — which is why it survives on a mono source where the other three
//!   go strange.
//! - **Wah** modulates *filter cutoff*, and the interesting part is what
//!   drives it: an envelope follower, a pedal, or a pattern.
//!
//! Rate and depth are deliberately not families. They are the two controls
//! every one of these has, the way drive is on every saturator.
//!
//! Each profile carries the [`Voicing`] it *is* — which chain, which engine,
//! and where its own controls rest. How a knob reaches the DSP is
//! `modulation-dsp`'s `profiles::apply`.
//!
//! Pure data, moved here from `modulation-dsp` so that a face needs no DSP.

use crate::{AnalogStyle, EffectType, EngineType, TremMode, WahMode, WahSource};

/// Which of the four chains a profile runs.
///
/// Not a cosmetic distinction: the four are different processors with
/// different state, and the plugin dispatches on this every block.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Chain {
    Delay,
    Tremolo,
    Wah,
    Phaser,
}

/// The circuit a profile is, and how it is configured.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Circuit {
    /// Delay-line modulation. `effect` decides whether the wet signal is
    /// combed against the dry (chorus), combed with feedback (flanger), or
    /// used alone (vibrato); `engine` decides what the delay line is made of.
    Delay { engine: EngineType, effect: EffectType },
    /// Amplitude modulation.
    Tremolo { mode: TremMode },
    /// Filter modulation. `source` is what drives the cutoff, `filter` is
    /// what the cutoff is doing.
    Wah { source: WahSource, filter: WahMode },
    /// Notches from allpass filters, their frequency modulated.
    Phaser,
}

impl Circuit {
    #[must_use]
    pub const fn chain(self) -> Chain {
        match self {
            Self::Delay { .. } => Chain::Delay,
            Self::Tremolo { .. } => Chain::Tremolo,
            Self::Wah { .. } => Chain::Wah,
            Self::Phaser => Chain::Phaser,
        }
    }
}

/// What a circuit's own knobs are wired to.
///
/// The panels name these per profile — a Juno's second knob is "Brightness",
/// a BBD's is "Clock" — but a name is not a mapping. This is the single
/// vocabulary: the panel decides what to *call* a knob, this decides what it
/// *does*. Each variant's natural range is given, because that is what
/// [`Knob::at_noon`] is expressed in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Character {
    /// Not offered on this circuit.
    None,
    /// Chorus voices per channel, 1..4. More voices is a thicker comb, not a
    /// deeper one.
    Voices,
    /// The engine's own colour, 0..1 — and it means something different on
    /// each, which is exactly why it is a per-profile legend: BBD clock
    /// frequency, tape drive and brightness, orbit eccentricity, Juno filter
    /// cutoff. On the clean Cubic engine it does nothing at all, which is
    /// also worth knowing.
    Colour,
    /// Delay-line feedback, 0..1. The control that makes a flanger a flanger.
    Feedback,
    /// Stereo spread, 0..1.
    Width,
    /// Swing/shuffle, −1..1. Negative shortens the first beat.
    Groove,
    /// Dragging/rushing, −1..1 — up to ±50 ms of push or lay-back.
    Feel,
    /// Downbeat emphasis, −1..1.
    Accent,
    /// Which saturation the amplitude modulator runs through, 0..6 as an
    /// index into [`ANALOG_STYLES`].
    Analog,
    /// Harmonic tremolo's band split, in Hz.
    Crossover,
    /// Pedal position, 0..1 — where the filter sits before anything sweeps it.
    Position,
    /// Filter Q, 1..20. Higher is more vocal.
    Resonance,
    /// Envelope sensitivity, 0..1.
    Sensitivity,
    /// Cascaded filter stages, 1..4. A phaser's are pairs of allpasses, so
    /// each is a notch.
    Stages,
    /// The middle of a phaser's sweep, in Hz.
    Centre,
    /// How much of the cutoff comes from the pattern rather than the
    /// envelope, 0..1.
    Pattern,
    /// Which filter shape the wah sweeps, 0..3 as an index into [`WahMode`].
    Shape,
}

/// One circuit knob: what it does, and where this profile leaves it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Knob {
    pub role: Character,
    /// Where the knob sits at noon, in the role's own natural units.
    pub at_noon: f32,
}

const fn k(role: Character, at_noon: f32) -> Knob {
    Knob { role, at_noon }
}

const NO_KNOB: Knob = Knob {
    role: Character::None,
    at_noon: 0.0,
};

/// The engine settings a profile *is*.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Voicing {
    pub circuit: Circuit,
    /// Resting LFO rate, Hz.
    pub rate_hz: f32,
    /// Resting depth, 0..1.
    pub depth: f32,
    /// Resting dry/wet, 0..1.
    pub mix: f32,
    /// A circuit with no dry path. Vibrato is the only one, and it is what
    /// makes it vibrato rather than chorus — so the panel does not offer a
    /// Mix knob that would be a lie.
    pub wet_only: bool,
    pub knobs: [Knob; 4],
}

impl Voicing {
    const fn base(circuit: Circuit) -> Self {
        Self {
            circuit,
            rate_hz: 0.8,
            depth: 0.5,
            mix: 0.5,
            wet_only: false,
            knobs: [NO_KNOB, NO_KNOB, NO_KNOB, NO_KNOB],
        }
    }
}

/// One selectable modulator.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Profile {
    /// Stable id. **Persisted** — a session records this, never an index, so
    /// adding or reordering profiles cannot change what an old project opens
    /// with.
    pub id: &'static str,
    pub name: &'static str,
    pub voicing: Voicing,
    /// One line on what it is for.
    pub voice: &'static str,
}

/// A rail entry: one circuit, and the variants that cycle inside it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Category {
    pub id: &'static str,
    pub label: &'static str,
    pub badge: &'static str,
    pub profiles: &'static [&'static str],
}

pub static PROFILES: &[Profile] = &[
    // ── Chorus: delay modulation, combed against the dry ─────────────────
    Profile {
        id: "juno",
        name: "Juno",
        // Triangle LFO through an allpass delay, and the reason a Juno-60
        // sounds like one is that it is barely a chorus at all: one slow,
        // shallow voice with the mix well up. Turning the depth up does not
        // make it more Juno, it makes it less.
        voicing: Voicing {
            rate_hz: 0.6,
            depth: 0.32,
            mix: 0.6,
            knobs: [
                k(Character::Voices, 2.0),
                k(Character::Colour, 0.55), // filter cutoff on this engine
                k(Character::Feedback, 0.0),
                k(Character::Width, 0.85),
            ],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::Juno,
                effect: EffectType::Chorus,
            })
        },
        voice: "One slow shallow voice and a lot of it. The sound of a Juno-60, which is a smaller effect than people remember.",
    },
    Profile {
        id: "ce2",
        name: "CE-2",
        // One MN3007 on a rounded triangle with the wet cut steeply above
        // ~6 kHz: the two-detuned-voices pitch of a triangle, and the warmth
        // is the filter. Colour at noon is the pedal; the width puts a
        // second tap on the inverted LFO on the right.
        voicing: Voicing {
            rate_hz: 1.2,
            depth: 0.6,
            mix: 0.5,
            knobs: [
                k(Character::Colour, 0.5), // the wet's tone
                k(Character::Feedback, 0.0),
                k(Character::Width, 0.6),
                NO_KNOB,
            ],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::Ce2,
                effect: EffectType::Chorus,
            })
        },
        voice: "The Boss chorus: one warm bucket brigade on a triangle. Sweet at noon, seasick at the top.",
    },
    Profile {
        id: "dimension",
        name: "Dimension",
        // Two lines swung in opposite directions and cross-fed inverted: the
        // pitch moves cancel, so there is width and no sweep. Depth walks
        // the four buttons.
        voicing: Voicing {
            rate_hz: 0.4,
            depth: 0.45,
            mix: 0.5,
            knobs: [
                k(Character::Colour, 0.5),
                k(Character::Feedback, 0.0),
                k(Character::Width, 1.0),
                NO_KNOB,
            ],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::Dimension,
                effect: EffectType::Chorus,
            })
        },
        voice: "Space without a sweep. Two lines moving in opposite directions, so nothing seems to move at all.",
    },
    Profile {
        id: "clone",
        name: "Small Clone",
        // One deep, dark bucket brigade with a rounder LFO than the Boss —
        // the depth switch's "deep" is the top of the knob.
        voicing: Voicing {
            rate_hz: 1.1,
            depth: 0.8,
            mix: 0.5,
            knobs: [
                k(Character::Colour, 0.5),
                k(Character::Feedback, 0.0),
                k(Character::Width, 0.5),
                NO_KNOB,
            ],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::Clone,
                effect: EffectType::Chorus,
            })
        },
        voice: "Deep and dark, and it swims. The swirl on every grunge record, with the depth switch in.",
    },
    Profile {
        id: "tri",
        name: "Tri-Chorus",
        // Three clean lines 120° apart, left / centre / right: the net pitch
        // swing cancels, so the wet can sit high without warbling.
        voicing: Voicing {
            rate_hz: 0.7,
            depth: 0.5,
            mix: 0.6,
            knobs: [
                k(Character::Colour, 0.5),
                k(Character::Feedback, 0.0),
                k(Character::Width, 1.0),
                NO_KNOB,
            ],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::TriChorus,
                effect: EffectType::Chorus,
            })
        },
        voice: "The eighties rack: three voices around the room, lush and hi-fi, and never seasick.",
    },
    Profile {
        id: "scf",
        name: "SCF",
        // Depth is pitch, not delay: the sweep shrinks as the speed rises,
        // so fast settings shimmer instead of warbling. Colour is the
        // pre-delay.
        voicing: Voicing {
            rate_hz: 0.9,
            depth: 0.5,
            mix: 0.5,
            knobs: [
                k(Character::Colour, 0.5), // pre-delay
                k(Character::Feedback, 0.0),
                k(Character::Width, 1.0),
                NO_KNOB,
            ],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::Scf,
                effect: EffectType::Chorus,
            })
        },
        voice: "Bright, clean and wide, and the depth holds its pitch at any speed. The studio shimmer.",
    },
    Profile {
        id: "julia",
        name: "Julia",
        // An analogue chorus whose Lag sets the centre delay and, with it,
        // how far the depth can detune. The mix is the D-C-V knob: dry,
        // chorus at noon, vibrato at the top.
        voicing: Voicing {
            rate_hz: 1.0,
            depth: 0.5,
            mix: 0.5,
            knobs: [
                k(Character::Colour, 0.5), // lag
                k(Character::Feedback, 0.0),
                k(Character::Width, 0.6),
                NO_KNOB,
            ],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::Julia,
                effect: EffectType::Chorus,
            })
        },
        voice: "Lag and blend: tight and smooth with the lag down, nauseous with it up, vibrato with the mix all the way.",
    },
    Profile {
        id: "bbd",
        name: "Bucket Brigade",
        // A clocked analogue delay line: the clock rate sets both the delay
        // and the bandwidth, so Colour here is genuinely one control doing
        // two things — which is what makes it sound like a pedal.
        voicing: Voicing {
            rate_hz: 0.5,
            depth: 0.45,
            mix: 0.5,
            knobs: [
                k(Character::Voices, 2.0),
                k(Character::Colour, 0.45), // clock frequency → bandwidth
                k(Character::Feedback, 0.1),
                k(Character::Width, 0.7),
            ],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::Bbd,
                effect: EffectType::Chorus,
            })
        },
        voice: "A clocked analogue line. The clock sets the delay and the bandwidth at once, so it darkens as it deepens.",
    },
    Profile {
        id: "tape",
        name: "Tape",
        // Wow and flutter rather than an LFO, plus saturation. The slowest
        // and least periodic of the five: what you notice is that it never
        // quite repeats.
        voicing: Voicing {
            rate_hz: 0.35,
            depth: 0.5,
            mix: 0.5,
            knobs: [
                k(Character::Voices, 2.0),
                k(Character::Colour, 0.4), // drive + brightness together
                k(Character::Feedback, 0.05),
                k(Character::Width, 0.6),
            ],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::Tape,
                effect: EffectType::Chorus,
            })
        },
        voice: "Wow and flutter instead of an LFO. Slow, saturated, and never quite repeating.",
    },
    Profile {
        id: "orbit",
        name: "Orbit",
        // Two taps on an elliptical path rather than one on a sine. Colour is
        // the eccentricity: round is a plain chorus, flat is nearly a
        // ping-pong.
        voicing: Voicing {
            rate_hz: 0.25,
            depth: 0.6,
            mix: 0.5,
            knobs: [
                k(Character::Voices, 3.0),
                k(Character::Colour, 0.5), // eccentricity of the orbit
                k(Character::Feedback, 0.0),
                k(Character::Width, 1.0),
            ],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::Orbit,
                effect: EffectType::Chorus,
            })
        },
        voice: "Two taps on an elliptical path. Round is a chorus; flatten it and the image starts to swing.",
    },
    Profile {
        id: "cubic",
        name: "Clean",
        // Catmull-Rom interpolation and nothing else — no clock, no tape, no
        // filter. Its Colour knob does nothing, which the panel says by not
        // drawing one.
        voicing: Voicing {
            rate_hz: 0.9,
            depth: 0.4,
            mix: 0.5,
            knobs: [
                k(Character::Voices, 2.0),
                k(Character::Feedback, 0.0),
                k(Character::Width, 0.75),
                NO_KNOB,
            ],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::Cubic,
                effect: EffectType::Chorus,
            })
        },
        voice: "Interpolation and nothing else. The one to reach for when the effect should not have a character.",
    },
    // ── Flanger: the same mechanism, shorter and fed back ────────────────
    Profile {
        id: "flanger",
        name: "Flanger",
        // The feedback is the effect. At zero this is a chorus with a short
        // delay; the resonant sweep only exists because the comb is being
        // fed back into itself.
        voicing: Voicing {
            rate_hz: 0.3,
            depth: 0.6,
            mix: 0.5,
            knobs: [
                k(Character::Feedback, 0.6),
                k(Character::Colour, 0.5),
                k(Character::Width, 0.5),
                k(Character::Voices, 1.0),
            ],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::Cubic,
                effect: EffectType::Flanger,
            })
        },
        voice: "A short comb fed back into itself. Turn the feedback down and you have a chorus; the sweep is the feedback.",
    },
    Profile {
        id: "flanger_bbd",
        name: "Analog Flanger",
        // The same circuit built out of a bucket brigade, which is how every
        // flanger pedal worth owning was built. Darker, and the feedback path
        // loses top end each time round.
        voicing: Voicing {
            rate_hz: 0.22,
            depth: 0.7,
            mix: 0.5,
            knobs: [
                k(Character::Feedback, 0.7),
                k(Character::Colour, 0.4),
                k(Character::Width, 0.45),
                k(Character::Voices, 1.0),
            ],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::Bbd,
                effect: EffectType::Flanger,
            })
        },
        voice: "The same comb through a bucket brigade. Each pass round the feedback loop loses a little more top.",
    },
    // ── Vibrato: delay modulation with the dry path removed ──────────────
    Profile {
        id: "vibrato",
        name: "Vibrato",
        // No dry signal, so no comb: this is pitch and only pitch. Shallower
        // and faster than a chorus, because without the dry reference the ear
        // hears the full excursion.
        voicing: Voicing {
            rate_hz: 5.0,
            depth: 0.25,
            mix: 1.0,
            wet_only: true,
            knobs: [
                k(Character::Colour, 0.5),
                k(Character::Width, 0.3),
                k(Character::Voices, 1.0),
                NO_KNOB,
            ],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::Cubic,
                effect: EffectType::Vibrato,
            })
        },
        voice: "Pitch, with no dry signal to comb against it. Shallower than a chorus, because you hear all of it.",
    },
    Profile {
        id: "vibrato_ce1",
        name: "CE-1 Vibrato",
        // The Chorus Ensemble's vibrato: the bucket brigade on a sine, faster
        // and deeper, with the dry pulled.
        voicing: Voicing {
            rate_hz: 5.5,
            depth: 0.45,
            mix: 1.0,
            wet_only: true,
            knobs: [k(Character::Colour, 0.5), NO_KNOB, NO_KNOB, NO_KNOB],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::Ce2,
                effect: EffectType::Vibrato,
            })
        },
        voice: "The Chorus Ensemble's other switch: a warm bucket-brigade warble with nothing dry under it.",
    },
    Profile {
        id: "vibrato_juno",
        name: "Juno Vibrato",
        voicing: Voicing {
            rate_hz: 4.2,
            depth: 0.3,
            mix: 1.0,
            wet_only: true,
            knobs: [
                k(Character::Colour, 0.6),
                k(Character::Width, 0.4),
                k(Character::Voices, 1.0),
                NO_KNOB,
            ],
            ..Voicing::base(Circuit::Delay {
                engine: EngineType::Juno,
                effect: EffectType::Vibrato,
            })
        },
        voice: "The Juno's allpass line with the dry path pulled. Rounder than the clean one, and a little darker.",
    },
    // ── Tremolo: amplitude, and nothing else moves ───────────────────────
    Profile {
        id: "trem_opto",
        name: "Opto",
        // One lamp behind one cell: both channels together. Slow-ish, deep,
        // and slightly dirty — the amplifier tremolos that this models were
        // never clean.
        voicing: Voicing {
            rate_hz: 4.5,
            depth: 0.6,
            mix: 1.0,
            knobs: [
                k(Character::Groove, 0.0),
                k(Character::Feel, 0.0),
                k(Character::Accent, 0.0),
                k(Character::Analog, AnalogStyle::Fat as u8 as f32),
            ],
            ..Voicing::base(Circuit::Tremolo { mode: TremMode::Mono })
        },
        voice: "One lamp, one cell, both channels together. The amp tremolo, and it was never a clean effect.",
    },
    Profile {
        id: "trem_stereo",
        name: "Stereo",
        // The same modulation 90° apart on the two channels: the level never
        // drops, it moves. Only makes sense in stereo, and makes a mono
        // source into one.
        voicing: Voicing {
            rate_hz: 3.0,
            depth: 0.7,
            mix: 1.0,
            knobs: [
                k(Character::Groove, 0.0),
                k(Character::Feel, 0.0),
                k(Character::Accent, 0.0),
                k(Character::Analog, AnalogStyle::Clean as u8 as f32),
            ],
            ..Voicing::base(Circuit::Tremolo { mode: TremMode::Stereo })
        },
        voice: "Ninety degrees apart on the two channels: the level never drops, it crosses the room.",
    },
    Profile {
        id: "trem_harmonic",
        name: "Harmonic",
        // Brownface: the bands move out of phase with each other, so the
        // *tone* wobbles while the level barely does. Not a filter sweep and
        // not a tremolo — the third thing, and the crossover is where it
        // lives.
        voicing: Voicing {
            rate_hz: 3.5,
            depth: 0.8,
            mix: 1.0,
            knobs: [
                k(Character::Groove, 0.0),
                k(Character::Feel, 0.0),
                k(Character::Crossover, 800.0),
                k(Character::Analog, AnalogStyle::Fat as u8 as f32),
            ],
            ..Voicing::base(Circuit::Tremolo { mode: TremMode::Harmonic })
        },
        voice: "Low and high moving against each other. The level holds still and the tone sways — the brownface trick.",
    },
    // ── Wah: filter cutoff, and what drives it ───────────────────────────
    Profile {
        id: "wah_auto",
        name: "Auto Wah",
        // The envelope is the pedal. Sensitivity is the control that matters
        // and the one every auto-wah hides.
        voicing: Voicing {
            rate_hz: 1.0,
            depth: 0.7,
            mix: 1.0,
            knobs: [
                k(Character::Position, 0.3),
                k(Character::Resonance, 6.0),
                k(Character::Sensitivity, 0.5),
                k(Character::Shape, WahMode::Classic as u8 as f32),
            ],
            ..Voicing::base(Circuit::Wah {
                source: WahSource::Envelope,
                filter: WahMode::Classic,
            })
        },
        voice: "The envelope is the pedal. How hard you play is where the filter goes.",
    },
    Profile {
        id: "wah_pedal",
        name: "Pedal",
        // No envelope, no pattern: Position IS the effect, and it is there to
        // be automated or ridden by a controller. Cascaded stages are what
        // separate a real inductor pedal from a bandpass.
        voicing: Voicing {
            rate_hz: 1.0,
            depth: 0.0,
            mix: 1.0,
            knobs: [
                k(Character::Position, 0.4),
                k(Character::Resonance, 9.0),
                k(Character::Stages, 2.0),
                k(Character::Shape, WahMode::Mutron as u8 as f32),
            ],
            ..Voicing::base(Circuit::Wah {
                source: WahSource::Envelope,
                filter: WahMode::Mutron,
            })
        },
        voice: "Position is the effect. Nothing sweeps it but you — automate it, or ride it from a controller.",
    },
    Profile {
        id: "wah_pattern",
        name: "Rhythmic",
        // The pattern drives the cutoff, so this is the one wah that is a
        // modulator rather than a response. Everything else on the rail is
        // periodic; this is the only one where that is the point.
        voicing: Voicing {
            rate_hz: 2.0,
            depth: 0.6,
            mix: 1.0,
            knobs: [
                k(Character::Position, 0.35),
                k(Character::Resonance, 8.0),
                k(Character::Pattern, 0.8),
                k(Character::Shape, WahMode::Lowpass as u8 as f32),
            ],
            ..Voicing::base(Circuit::Wah {
                source: WahSource::Both,
                filter: WahMode::Lowpass,
            })
        },
        voice: "The pattern drives the filter. The only wah here that is a modulator rather than a response.",
    },
];

/// The circuits added since the `profile` parameter's list was closed: songs
/// have its choice as a share of [`PROFILES`]' length, so that never grows.
/// The `circuit_added` parameter picks these, by their place here from 1:
/// only append, up to [`ADDED_PLACES`].
pub static ADDED: &[Profile] = &[
    Profile {
        id: "phaser",
        name: "Phaser",
        // Two notches two and a half octaves apart, and nothing fed back:
        // the classic four stages. The mix is all the way up because that is
        // where the notches are deepest.
        voicing: Voicing {
            rate_hz: 0.4,
            depth: 0.6,
            mix: 1.0,
            knobs: [
                k(Character::Stages, 2.0),
                k(Character::Centre, 700.0),
                k(Character::Feedback, 0.0),
                k(Character::Width, 0.3),
            ],
            ..Voicing::base(Circuit::Phaser)
        },
        voice: "Two notches, slow and wide apart. It breathes rather than sweeps.",
    },
    Profile {
        id: "phaser_deep",
        name: "Deep Phaser",
        // Four notches and enough fed back that what is between them rings.
        voicing: Voicing {
            rate_hz: 0.18,
            depth: 0.7,
            mix: 1.0,
            knobs: [
                k(Character::Stages, 4.0),
                k(Character::Centre, 900.0),
                k(Character::Feedback, 0.55),
                k(Character::Width, 0.5),
            ],
            ..Voicing::base(Circuit::Phaser)
        },
        voice: "Four notches with a ring between them, turning slowly. The one that is heard moving.",
    },
];

/// How many positions the `circuit_added` parameter has: none, and this many
/// less one circuits. Never changes, for the reason [`ADDED`] is there.
pub const ADDED_PLACES: u32 = 16;

/// The families of [`ADDED`].
pub static ADDED_CATEGORIES: &[Category] = &[Category {
    id: "phaser",
    label: "Phaser",
    badge: "PHAS",
    profiles: &["phaser", "phaser_deep"],
}];

/// Every circuit: [`PROFILES`], then [`ADDED`]. One's place here is its
/// number wherever the two lists are one.
pub fn circuits() -> impl Iterator<Item = &'static Profile> + Clone {
    PROFILES.iter().chain(ADDED)
}

/// Where a circuit is among [`circuits`].
#[must_use]
pub fn circuit_index(id: &str) -> Option<usize> {
    circuits().position(|p| p.id == id)
}

/// Circuit number `number`, or the last.
#[must_use]
pub fn circuit(number: usize) -> &'static Profile {
    PROFILES
        .get(number)
        .unwrap_or_else(|| &ADDED[(number - PROFILES.len()).min(ADDED.len() - 1)])
}

/// The number, among [`circuits`], of the one these two parameters pick.
#[must_use]
pub fn picked(profile: f64, added: f64) -> usize {
    // A number is never under 0 here, and rounds by adding a half.
    let place = |value: f64, last: usize| ((value.max(0.0) + 0.5) as usize).min(last);
    match place(added, ADDED.len()) {
        0 => place(profile, PROFILES.len() - 1),
        n => PROFILES.len() - 1 + n,
    }
}

/// The `profile` and `circuit_added` values that pick circuit number
/// `circuit`. An added one leaves `profile` where it was (`None`).
#[must_use]
pub fn picking(circuit: usize) -> (Option<f64>, f64) {
    match circuit.checked_sub(PROFILES.len()) {
        None => (Some(circuit as f64), 0.0),
        Some(n) => (None, (n.min(ADDED.len() - 1) + 1) as f64),
    }
}

/// The rail: thickening first, then the two that only move one thing.
pub static CATEGORIES: &[Category] = &[
    Category {
        id: "chorus",
        label: "Chorus",
        badge: "CHOR",
        profiles: &[
            "juno",
            "ce2",
            "dimension",
            "clone",
            "tri",
            "scf",
            "julia",
            "bbd",
            "tape",
            "orbit",
            "cubic",
        ],
    },
    Category {
        id: "flanger",
        label: "Flanger",
        badge: "FLNG",
        profiles: &["flanger", "flanger_bbd"],
    },
    Category {
        id: "vibrato",
        label: "Vibrato",
        badge: "VIB",
        profiles: &["vibrato", "vibrato_ce1", "vibrato_juno"],
    },
    Category {
        id: "tremolo",
        label: "Tremolo",
        badge: "TREM",
        profiles: &["trem_opto", "trem_stereo", "trem_harmonic"],
    },
    Category {
        id: "wah",
        label: "Wah",
        badge: "WAH",
        profiles: &["wah_auto", "wah_pedal", "wah_pattern"],
    },
];

#[must_use]
pub fn profile_by_id(id: &str) -> Option<&'static Profile> {
    circuits().find(|p| p.id == id)
}

#[must_use]
pub fn profile_index(id: &str) -> Option<usize> {
    PROFILES.iter().position(|p| p.id == id)
}

#[must_use]
pub fn category_of(profile_id: &str) -> Option<(usize, usize)> {
    CATEGORIES
        .iter()
        .enumerate()
        .find_map(|(ci, category)| category.profiles.iter().position(|id| *id == profile_id).map(|vi| (ci, vi)))
}

/// Clicking the family you are in advances through it and wraps; clicking
/// another lands on its first.
#[must_use]
pub fn rail_click_target(current_index: usize, clicked_category: usize) -> usize {
    let current_id = PROFILES.get(current_index).map_or("", |p| p.id);
    let Some(category) = CATEGORIES.get(clicked_category) else {
        return current_index;
    };
    let next_id = match category_of(current_id) {
        Some((ci, vi)) if ci == clicked_category => category.profiles[(vi + 1) % category.profiles.len()],
        _ => category.profiles[0],
    };
    profile_index(next_id).unwrap_or(current_index)
}

/// The saturation styles the tremolo can run through, in [`AnalogStyle`]
/// order.
///
/// Kept here rather than derived because the DSP enum has no iteration and a
/// wrong count would silently make the last style unreachable.
pub const ANALOG_STYLES: [AnalogStyle; 7] = [
    AnalogStyle::Clean,
    AnalogStyle::Fat,
    AnalogStyle::Squash,
    AnalogStyle::Dirt,
    AnalogStyle::Crunch,
    AnalogStyle::Shred,
    AnalogStyle::Pump,
];

/// The wah's filter shapes, in [`WahMode`] order.
pub const WAH_SHAPES: [WahMode; 4] = [WahMode::Classic, WahMode::Mutron, WahMode::Lowpass, WahMode::Phaser];
