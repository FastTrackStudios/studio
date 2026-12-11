//! Built-in **native DSP**: the synth's generators and the processors inside
//! its voices (filters, amp, waveshaper, frequency shifter, control sources,
//! the arpeggiator, wavetables). Moved from today's sampler (`native/`) as
//! they were; the envelope (`adsr`) and breakpoint player (`breakpoints`) are
//! sampler-dsp's, which the voice engine shares. Not moved: `registry` and
//! `ranges` (the old rig's block table, built on the old signal-effects
//! crate), `modal` and `wg` (City Grand's piano), `wurli` (dropped).

pub(crate) use sampler_dsp::native::{adsr, breakpoints};

mod amp;
mod arp;
mod control;
mod filter;
mod freq_shifter;
mod wavebank;
mod waveshaper;
mod wavetable;

pub use self::amp::NativeAmp;
pub use self::arp::{ArpEngine, ArpStep};
pub use self::control::{ControlEnv, ControlLfo, ControlMultiseg, ControlSource, LfoWave, MidiMod, MidiSource, ModSource, SegPoint};
pub use self::filter::{FilterCharacter, FilterMode, Ladder, NativeFilter, OnePole, ResonanceMap, Svf};
pub use self::freq_shifter::NativeDfs;
pub use self::wavebank::WaveBank;
pub use self::waveshaper::NativeWaveshaper;
pub use self::wavetable::{HarmVoice, NativeWavetable, SynthConfig};
