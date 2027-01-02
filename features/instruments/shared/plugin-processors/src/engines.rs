//! Engines: the compiled-in DSP every algorithm runs on.
//!
//! An engine is a [`BlockProcessor`] whose parameters are its **targets**:
//! a versioned schema (`eq.fts@2`, `reverb.plate@1`) that algorithm
//! files map their controls onto. A target id never changes meaning within
//! a version; a new meaning is a new version beside the old one, so a
//! community algorithm written against `@1` keeps working.
//!
//! | engine | targets |
//! |---|---|
//! | `eq.fts@2` | the `eq` contract's parameters, by its ids (`freq_3`) in its order ([`crate::eq`]); `eq.canonical@1`'s old table is read through [`crate::eq::legacy`] |
//! | `dyn_eq.bands@1` | `band.{1..4}.{used,shape,freq,q,gain,range,source,threshold,attack,hold,release}`, `velocity`, `output` |
//! | `reverb.{room,hall,plate,spring,cloud,bloom,shimmer,chorale,magneto,nonlinear,swell,reflections,velvet,freeverb,random}@1` | the shared space controls (`decay`, `size`, `diffusion`, …) and the algorithm's own two (`extra_a`, `extra_b`) |
//! | `delay.{tape,clean,bbd,lofi,shimmer,reverse,pitch,rhythm,drum,oilcan,multitap,spectral,filter,reverb}@1` | `time`, `feedback`, `mix`, `high_cut`, `low_cut`, `width`, `drive`, `wow`, `flutter` |
//! | `comp.generic@1`, `saturate.preamp@1`, `gate.drum@1`, `transient.designer@1`, `gain@1` | the effect's own parameters |

use alloc::boxed::Box;

use crate::{BlockProcessor, BuildError, ParamSpec};

/// One engine this build has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineInfo {
    /// `eq.fts@2`.
    pub id: &'static str,
    /// The block family it serves: `eq`, `reverb`, `delay`, …
    pub family: &'static str,
    /// What a person calls it: "Plate".
    pub name: &'static str,
}

/// Every engine in this build.
#[must_use]
pub fn all() -> alloc::vec::Vec<EngineInfo> {
    let mut out = alloc::vec![EngineInfo {
        id: "gain@1",
        family: "gain",
        name: "Gain"
    }];
    #[cfg(feature = "gate")]
    out.push(EngineInfo {
        id: "gate.drum@1",
        family: "gate",
        name: "Drum Gate",
    });
    #[cfg(feature = "transient")]
    out.push(EngineInfo {
        id: "transient.designer@1",
        family: "transient",
        name: "Transient Shaper",
    });
    #[cfg(feature = "saturate")]
    out.push(EngineInfo {
        id: "saturate.preamp@1",
        family: "drive",
        name: "Class-A Preamp",
    });
    #[cfg(feature = "comp")]
    out.push(EngineInfo {
        id: "comp.generic@1",
        family: "comp",
        name: "Compressor",
    });
    #[cfg(feature = "eq")]
    out.push(EngineInfo {
        id: crate::eq::ENGINE,
        family: "eq",
        name: "FTS EQ",
    });
    #[cfg(feature = "eq")]
    out.push(EngineInfo {
        id: "dyn_eq.bands@1",
        family: "dyn_eq",
        name: "Dynamic EQ",
    });
    #[cfg(feature = "reverb")]
    out.extend(reverb::ALGORITHMS.iter().map(|a| EngineInfo {
        id: a.engine_id,
        family: "reverb",
        name: a.name,
    }));
    #[cfg(feature = "delay")]
    out.extend(delay::STYLES.iter().map(|s| EngineInfo {
        id: s.engine_id,
        family: "delay",
        name: s.name,
    }));
    out
}

/// Engine `id`'s target schema, without building it.
#[must_use]
pub fn targets_of(id: &str) -> Option<&'static [ParamSpec]> {
    Some(match id {
        "gain@1" => crate::GAIN_PARAMS,
        #[cfg(feature = "gate")]
        "gate.drum@1" => crate::gate::PARAMS,
        #[cfg(feature = "saturate")]
        "saturate.preamp@1" => crate::saturate::PARAMS,
        #[cfg(feature = "transient")]
        "transient.designer@1" => crate::transient::PARAMS,
        #[cfg(feature = "comp")]
        "comp.generic@1" => crate::comp::PARAMS,
        #[cfg(feature = "eq")]
        crate::eq::ENGINE => crate::eq::targets(),
        #[cfg(feature = "eq")]
        "dyn_eq.bands@1" => crate::dyn_eq::targets(),
        #[cfg(feature = "reverb")]
        id if reverb::find(id).is_some() => reverb::TARGETS,
        #[cfg(feature = "delay")]
        id if delay::find(id).is_some() => delay::TARGETS,
        _ => return None,
    })
}

/// Build engine `id` for `sample_rate` and blocks of up to `max_block`, its
/// targets at their defaults. `None` for an id this build doesn't have.
///
/// # Errors
///
/// [`BuildError`] when the engine refuses the rate or block size.
pub fn build(id: &str, sample_rate: f32, max_block: usize) -> Option<Result<Box<dyn BlockProcessor>, BuildError>> {
    let built: Result<Box<dyn BlockProcessor>, BuildError> = match id {
        "gain@1" => Ok(Box::new(crate::Gain::new())),
        #[cfg(feature = "gate")]
        "gate.drum@1" => Ok(Box::new(crate::gate::Gate::with_max_block(sample_rate, max_block))),
        #[cfg(feature = "saturate")]
        "saturate.preamp@1" => Ok(Box::new(crate::saturate::Drive::new(sample_rate))),
        #[cfg(feature = "transient")]
        "transient.designer@1" => Ok(Box::new(crate::transient::Transient::new(sample_rate))),
        #[cfg(feature = "comp")]
        "comp.generic@1" => crate::comp::Comp::new(sample_rate, max_block).map(|c| Box::new(c) as Box<dyn BlockProcessor>),
        #[cfg(feature = "eq")]
        crate::eq::ENGINE => Ok(Box::new(crate::eq::StageEngine::new(sample_rate, max_block))),
        #[cfg(feature = "eq")]
        "dyn_eq.bands@1" => Ok(Box::new(crate::dyn_eq::DynEqEngine::new(sample_rate, max_block))),
        #[cfg(feature = "reverb")]
        id if reverb::find(id).is_some() => {
            let algo = reverb::find(id)?;
            Ok(Box::new(reverb::ReverbEngine::new(algo, sample_rate, max_block)))
        }
        #[cfg(feature = "delay")]
        id if delay::find(id).is_some() => {
            let style = delay::find(id)?;
            Ok(Box::new(delay::DelayEngine::new(style, sample_rate, max_block)))
        }
        _ => return None,
    };
    let _ = (sample_rate, max_block);
    Some(built.map(|mut p| {
        for (i, spec) in p.params().iter().enumerate() {
            p.set_param(i, spec.default);
        }
        p.reset();
        p
    }))
}

// ── reverb.<algorithm>@1 ────────────────────────────────────────────────

#[cfg(feature = "reverb")]
pub mod reverb {
    //! One engine per reverb algorithm: each is its own DSP
    //! (`reverb::ReverbChain` on that algorithm), with its own look in
    //! the views and its own algorithm file.

    use alloc::vec;
    use alloc::vec::Vec;

    use dsp_core::audio::{AudioConfig, Processor as _};
    use dsp_core::num::narrow;
    use reverb::AlgorithmType;
    use reverb_dsp::ReverbChain;

    use crate::{BlockProcessor, ParamSpec, Unit};

    /// A reverb algorithm as an engine.
    #[derive(Clone, Copy, Debug)]
    pub struct Algorithm {
        pub engine_id: &'static str,
        pub name: &'static str,
        pub algorithm: AlgorithmType,
    }

    pub const ALGORITHMS: &[Algorithm] = &[
        Algorithm {
            engine_id: "reverb.room@1",
            name: "Room",
            algorithm: AlgorithmType::Room,
        },
        Algorithm {
            engine_id: "reverb.hall@1",
            name: "Hall",
            algorithm: AlgorithmType::Hall,
        },
        Algorithm {
            engine_id: "reverb.plate@1",
            name: "Plate",
            algorithm: AlgorithmType::Plate,
        },
        Algorithm {
            engine_id: "reverb.spring@1",
            name: "Spring",
            algorithm: AlgorithmType::Spring,
        },
        Algorithm {
            engine_id: "reverb.cloud@1",
            name: "Cloud",
            algorithm: AlgorithmType::Cloud,
        },
        Algorithm {
            engine_id: "reverb.bloom@1",
            name: "Bloom",
            algorithm: AlgorithmType::Bloom,
        },
        Algorithm {
            engine_id: "reverb.shimmer@1",
            name: "Shimmer",
            algorithm: AlgorithmType::Shimmer,
        },
        Algorithm {
            engine_id: "reverb.chorale@1",
            name: "Chorale",
            algorithm: AlgorithmType::Chorale,
        },
        Algorithm {
            engine_id: "reverb.magneto@1",
            name: "Magneto",
            algorithm: AlgorithmType::Magneto,
        },
        Algorithm {
            engine_id: "reverb.nonlinear@1",
            name: "Non-Linear",
            algorithm: AlgorithmType::NonLinear,
        },
        Algorithm {
            engine_id: "reverb.swell@1",
            name: "Swell",
            algorithm: AlgorithmType::Swell,
        },
        Algorithm {
            engine_id: "reverb.reflections@1",
            name: "Reflections",
            algorithm: AlgorithmType::Reflections,
        },
        Algorithm {
            engine_id: "reverb.velvet@1",
            name: "Velvet",
            algorithm: AlgorithmType::Velvet,
        },
        Algorithm {
            engine_id: "reverb.freeverb@1",
            name: "FreeVerb",
            algorithm: AlgorithmType::FreeVerb,
        },
        Algorithm {
            engine_id: "reverb.random@1",
            name: "Random Space",
            algorithm: AlgorithmType::Random,
        },
    ];

    #[must_use]
    pub fn find(engine_id: &str) -> Option<&'static Algorithm> {
        ALGORITHMS.iter().find(|a| a.engine_id == engine_id)
    }

    /// Every reverb engine's targets (the algorithm's own two are
    /// `extra_a` / `extra_b`; its algorithm file names them).
    pub const TARGETS: &[ParamSpec] = &[
        ParamSpec::new("decay", "Decay", Unit::Percent, 0.0, 1.0, 0.5).about("How long it rings, as a share of what the space can."),
        ParamSpec::new("size", "Size", Unit::Percent, 0.0, 1.0, 0.5).about("How big the space is."),
        ParamSpec::new("diffusion", "Diffusion", Unit::Percent, 0.0, 1.0, 0.7)
            .about("How smooth the start is: low is single echoes, high is dense at once."),
        ParamSpec::new("damping", "Damping", Unit::Percent, 0.0, 1.0, 0.4).about("How much faster the top dies away than the rest."),
        ParamSpec::new("modulation", "Modulation", Unit::Percent, 0.0, 1.0, 0.2).about("How much the tail moves, against a metallic ring."),
        ParamSpec::new("tone", "Tone", Unit::Plain(2), -1.0, 1.0, 0.0).about("Under 0 darker, over 0 brighter."),
        ParamSpec::new("predelay", "Pre-delay", Unit::Ms, 0.0, 250.0, 10.0)
            .skewed(0.5)
            .about("Time before the reverb starts."),
        ParamSpec::new("mix", "Mix", Unit::Percent, 0.0, 1.0, 0.25).about("How much reverb against the untouched sound."),
        ParamSpec::new("width", "Width", Unit::Percent, 0.0, 1.0, 1.0).about("Stereo width: 0 is mono."),
        ParamSpec::new("low_cut", "Low Cut", Unit::Hz, 20.0, 1000.0, 20.0)
            .skewed(0.25)
            .about("Takes the low end out of the reverb. 20 Hz is open."),
        ParamSpec::new("high_cut", "High Cut", Unit::Hz, 1000.0, 20_000.0, 20_000.0)
            .skewed(0.25)
            .about("Takes the top out of the reverb. 20 kHz is open."),
        ParamSpec::new("extra_a", "Character A", Unit::Percent, 0.0, 1.0, 0.5).about("The space's own first trim."),
        ParamSpec::new("extra_b", "Character B", Unit::Percent, 0.0, 1.0, 0.5).about("The space's own second trim."),
    ];

    #[expect(
        clippy::struct_excessive_bools,
        reason = "independent facts about its key (wired, every hit placed, a hit this piece, what the chain was told), each read on its own"
    )]
    pub struct ReverbEngine {
        chain: ReverbChain,
        l: Vec<f64>,
        r: Vec<f64>,
        /// Another lane keys it ([`BlockProcessor::keyed`]): a hit-driven
        /// space (Non-Linear) opens on that lane's hits, not its own input's
        /// onsets, which on a sum full of bleed it never hears.
        wired: bool,
        /// The host placed every hit: a gap is the song's, never a dead
        /// trigger's, so it never falls back to its own detector.
        hits_known: bool,
        /// Frames since the last hit, and how long without one before a
        /// keyed space listens to its own input again (a gate's ten
        /// seconds): a dead trigger never silences the lane for good.
        since_hit: usize,
        fail_open_after: usize,
        hit_this_piece: bool,
        /// What the chain was last told (keyed or not).
        keyed_now: bool,
    }

    impl ReverbEngine {
        #[must_use]
        pub fn new(algo: &Algorithm, sample_rate: f32, max_block: usize) -> Self {
            let config = AudioConfig {
                sample_rate: f64::from(sample_rate),
                max_buffer_size: max_block,
            };
            let mut chain = ReverbChain::new();
            // The algorithm builds its engine here, off the audio thread.
            chain.set_algorithm(algo.algorithm);
            chain.update(config);
            Self {
                chain,
                l: vec![0.0; max_block],
                r: vec![0.0; max_block],
                wired: false,
                hits_known: false,
                since_hit: 0,
                fail_open_after: dsp_core::num::f64_to_index(f64::from(sample_rate) * 10.0),
                hit_this_piece: false,
                keyed_now: false,
            }
        }
    }

    impl BlockProcessor for ReverbEngine {
        fn params(&self) -> &'static [ParamSpec] {
            TARGETS
        }

        fn set_param(&mut self, index: usize, value: f32) {
            let v = f64::from(value);
            let c = &mut self.chain;
            let slot: &mut f64 = match index {
                0 => &mut c.params.decay,
                1 => &mut c.params.size,
                2 => &mut c.params.diffusion,
                3 => &mut c.params.damping,
                4 => &mut c.params.modulation,
                5 => &mut c.params.tone,
                6 => &mut c.predelay_ms,
                7 => &mut c.mix,
                8 => &mut c.width,
                9 => &mut c.input_hp_freq,
                10 => &mut c.input_lp_freq,
                11 => &mut c.params.extra_a,
                12 => &mut c.params.extra_b,
                _ => return,
            };
            if slot.to_bits() == v.to_bits() {
                return;
            }
            *slot = v;
            c.update_params();
        }

        fn reset(&mut self) {
            self.chain.reset();
            self.since_hit = 0;
            self.hit_this_piece = false;
            self.keyed_now = self.wired;
            self.chain.set_keyed(self.wired);
        }

        fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
            let n = left.len().min(right.len()).min(self.l.len());
            if core::mem::take(&mut self.hit_this_piece) {
                self.since_hit = 0;
            } else {
                self.since_hit = self.since_hit.saturating_add(n);
            }
            let keyed = self.wired && (self.hits_known || self.since_hit < self.fail_open_after);
            if keyed != self.keyed_now {
                self.keyed_now = keyed;
                self.chain.set_keyed(keyed);
            }
            let (Some(l), Some(r)) = (self.l.get_mut(..n), self.r.get_mut(..n)) else {
                return;
            };
            for ((d, s), (e, t)) in l.iter_mut().zip(left.iter()).zip(r.iter_mut().zip(right.iter())) {
                *d = f64::from(*s);
                *e = f64::from(*t);
            }
            self.chain.process(l, r);
            for ((d, s), (e, t)) in left.iter_mut().zip(l.iter()).zip(right.iter_mut().zip(r.iter())) {
                *d = narrow(*s);
                *e = narrow(*t);
            }
        }

        fn keyed(&mut self) {
            self.wired = true;
            self.keyed_now = true;
            self.since_hit = 0;
            self.chain.set_keyed(true);
        }

        fn hits_known(&mut self, known: bool) {
            self.hits_known = known;
        }

        /// A hit of the lane that keys it, `offset` frames into the next
        /// piece: a hit-driven space opens its window on that frame.
        fn hit(&mut self, offset: u32, _velocity: f32) {
            self.hit_this_piece = true;
            self.chain.trigger_at(usize::try_from(offset).unwrap_or(usize::MAX));
        }
    }
}

// ── delay.<style>@1 ─────────────────────────────────────────────────────

#[cfg(feature = "delay")]
pub mod delay {
    //! One engine per delay style (`delay::chain::DelayChain` on that
    //! style): tape, BBD, lo-fi, shimmer, … each its own DSP.

    use alloc::vec;
    use alloc::vec::Vec;

    use delay::DelayStyle;
    use delay_dsp::chain::DelayChain;
    use dsp_core::audio::{AudioConfig, Processor as _};
    use dsp_core::num::narrow;

    use crate::{BlockProcessor, ParamSpec, Unit};

    #[derive(Clone, Copy, Debug)]
    pub struct Style {
        pub engine_id: &'static str,
        pub name: &'static str,
        pub style: DelayStyle,
    }

    pub const STYLES: &[Style] = &[
        Style {
            engine_id: "delay.tape@1",
            name: "Tape",
            style: DelayStyle::Tape,
        },
        Style {
            engine_id: "delay.clean@1",
            name: "Clean",
            style: DelayStyle::Clean,
        },
        Style {
            engine_id: "delay.bbd@1",
            name: "BBD",
            style: DelayStyle::Bbd,
        },
        Style {
            engine_id: "delay.lofi@1",
            name: "Lo-Fi",
            style: DelayStyle::LoFi,
        },
        Style {
            engine_id: "delay.shimmer@1",
            name: "Shimmer",
            style: DelayStyle::Shimmer,
        },
        Style {
            engine_id: "delay.reverse@1",
            name: "Reverse",
            style: DelayStyle::Reverse,
        },
        Style {
            engine_id: "delay.pitch@1",
            name: "Pitch",
            style: DelayStyle::Pitch,
        },
        Style {
            engine_id: "delay.rhythm@1",
            name: "Rhythm",
            style: DelayStyle::Rhythm,
        },
        Style {
            engine_id: "delay.drum@1",
            name: "Drum",
            style: DelayStyle::Drum,
        },
        Style {
            engine_id: "delay.oilcan@1",
            name: "Oil Can",
            style: DelayStyle::OilCan,
        },
        Style {
            engine_id: "delay.multitap@1",
            name: "Multi-Tap",
            style: DelayStyle::MultiTap,
        },
        Style {
            engine_id: "delay.spectral@1",
            name: "Spectral",
            style: DelayStyle::Spectral,
        },
        Style {
            engine_id: "delay.filter@1",
            name: "Filter",
            style: DelayStyle::Filter,
        },
        Style {
            engine_id: "delay.reverb@1",
            name: "Reverb Delay",
            style: DelayStyle::Reverb,
        },
    ];

    #[must_use]
    pub fn find(engine_id: &str) -> Option<&'static Style> {
        STYLES.iter().find(|s| s.engine_id == engine_id)
    }

    pub const TARGETS: &[ParamSpec] = &[
        ParamSpec::new("time", "Time", Unit::Ms, 1.0, 2000.0, 375.0)
            .skewed(0.5)
            .about("Time between the repeats."),
        ParamSpec::new("feedback", "Feedback", Unit::Percent, 0.0, 0.98, 0.35)
            .about("How much of each repeat comes back again: 0 is one repeat."),
        ParamSpec::new("mix", "Mix", Unit::Percent, 0.0, 1.0, 0.25).about("How much of the repeats against the untouched sound."),
        ParamSpec::new("high_cut", "High Cut", Unit::Hz, 1000.0, 20_000.0, 12_000.0)
            .skewed(0.25)
            .about("Takes the top out of the repeats."),
        ParamSpec::new("low_cut", "Low Cut", Unit::Hz, 20.0, 1000.0, 60.0)
            .skewed(0.25)
            .about("Takes the low end out of the repeats."),
        ParamSpec::new("width", "Width", Unit::Percent, 0.0, 1.0, 1.0).about("Stereo width of the repeats: 0 is mono."),
        ParamSpec::new("drive", "Drive", Unit::Percent, 0.0, 1.0, 0.2).about("How much the repeats are overdriven."),
        ParamSpec::new("wow", "Wow", Unit::Percent, 0.0, 1.0, 0.1).about("Slow wandering of the repeats' pitch, as a worn tape has."),
        ParamSpec::new("flutter", "Flutter", Unit::Percent, 0.0, 1.0, 0.1)
            .about("Fast wavering of the repeats' pitch, as a worn tape has."),
    ];

    pub struct DelayEngine {
        chain: DelayChain,
        config: AudioConfig,
        l: Vec<f64>,
        r: Vec<f64>,
    }

    impl DelayEngine {
        #[must_use]
        pub fn new(style: &Style, sample_rate: f32, max_block: usize) -> Self {
            let config = AudioConfig {
                sample_rate: f64::from(sample_rate),
                max_buffer_size: max_block,
            };
            let mut chain = DelayChain::new();
            chain.set_style(style.style);
            chain.update(config);
            Self {
                chain,
                config,
                l: vec![0.0; max_block],
                r: vec![0.0; max_block],
            }
        }
    }

    impl BlockProcessor for DelayEngine {
        fn params(&self) -> &'static [ParamSpec] {
            TARGETS
        }

        fn set_param(&mut self, index: usize, value: f32) {
            let v = f64::from(value);
            let c = &mut self.chain;
            let changed = match index {
                0 => set2(&mut c.delay_l.time_ms, &mut c.delay_r.time_ms, v),
                1 => set2(&mut c.delay_l.feedback, &mut c.delay_r.feedback, v),
                2 => set1(&mut c.mix, v),
                3 => set2(&mut c.delay_l.hicut_freq, &mut c.delay_r.hicut_freq, v),
                4 => set2(&mut c.delay_l.locut_freq, &mut c.delay_r.locut_freq, v),
                5 => set1(&mut c.width, v),
                6 => set2(&mut c.delay_l.drive, &mut c.delay_r.drive, v),
                7 => set2(&mut c.delay_l.wow_depth, &mut c.delay_r.wow_depth, v),
                8 => set2(&mut c.delay_l.flutter_depth, &mut c.delay_r.flutter_depth, v),
                _ => false,
            };
            // `update` is what hands time, feedback, drive and the rest to
            // the style's inner engine (and redesigns its filters). It is
            // not free of side effects (smoother timing, the freeze ramp, the
            // diffusers), so only for what needs it and only on a real
            // change: mix and width are read per sample, through the
            // chain's own smoothers.
            if changed && !matches!(index, 2 | 5) {
                self.chain.update(self.config);
            }
        }

        fn reset(&mut self) {
            self.chain.reset();
        }

        fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
            let n = left.len().min(right.len()).min(self.l.len());
            let (Some(l), Some(r)) = (self.l.get_mut(..n), self.r.get_mut(..n)) else {
                return;
            };
            for ((d, s), (e, t)) in l.iter_mut().zip(left.iter()).zip(r.iter_mut().zip(right.iter())) {
                *d = f64::from(*s);
                *e = f64::from(*t);
            }
            self.chain.process(l, r);
            for ((d, s), (e, t)) in left.iter_mut().zip(l.iter()).zip(right.iter_mut().zip(r.iter())) {
                *d = narrow(*s);
                *e = narrow(*t);
            }
        }
    }

    fn set1(slot: &mut f64, v: f64) -> bool {
        if slot.to_bits() == v.to_bits() {
            return false;
        }
        *slot = v;
        true
    }

    fn set2(a: &mut f64, b: &mut f64, v: f64) -> bool {
        let changed = set1(a, v);
        set1(b, v) || changed
    }
}

#[cfg(all(test, feature = "reverb"))]
mod keyed_reverb_tests {
    use crate::BlockProcessor;

    /// A snare sum: loud bleed throughout, the snare ~6 dB over it at
    /// `hits` (never the +12 dB Non-Linear's own detector needs).
    fn snare_sum(frames: usize, hits: &[usize]) -> alloc::vec::Vec<f32> {
        let mut x = 0x2468_ace0_u32;
        let mut out: alloc::vec::Vec<f32> = (0..frames)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                0.3 * (crate::util_f32(usize::try_from(x >> 8).unwrap_or(0)) / 8_388_608.0 - 1.0)
            })
            .collect();
        for &h in hits {
            for (i, s) in out.iter_mut().enumerate().skip(h).take(4_800) {
                let t = crate::util_f32(i.saturating_sub(h));
                *s += 0.6 * libm::expf(-t / 1_200.0) * libm::sinf(t * 200.0 * core::f32::consts::TAU / 48_000.0);
            }
        }
        out
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    /// The Non-Linear block keyed by a snare's hits (placed): a gated burst
    /// per hit on a sum its own detector can't hear, silence between.
    #[test]
    fn a_keyed_nonlinear_bursts_on_each_hit() {
        let Some(Ok(mut verb)) = crate::algorithms::build("reverb", Some("nonlinear"), 48_000.0, 512) else {
            panic!("the nonlinear reverb");
        };
        let set = |v: &mut crate::algorithms::FamilyBlock, id: &str, x: f32| {
            let i = v.params().iter().position(|p| p.id == id).unwrap_or_else(|| panic!("{id}"));
            v.set_param(i, x);
        };
        set(&mut verb, "decay", 0.08);
        set(&mut verb, "extra_a", 0.3);
        set(&mut verb, "mix", 1.0);
        verb.keyed();
        verb.hits_known(true);
        verb.reset();
        let hits = [24_000_usize, 84_000];
        let input = snare_sum(48_000 * 3, &hits);
        let mut out = alloc::vec::Vec::new();
        for (b, piece) in input.chunks(512).enumerate() {
            for &h in &hits {
                if (b * 512..(b + 1) * 512).contains(&h) {
                    verb.hit(u32::try_from(h - b * 512).unwrap_or(0), 1.0);
                }
            }
            let (mut l, mut r) = (piece.to_vec(), piece.to_vec());
            verb.process(&mut l, &mut r);
            out.extend(l);
        }
        assert!(peak(&out[..hits[0]]) < 1e-6, "silent before the first hit");
        for &h in &hits {
            assert!(peak(&out[h..h + 12_000]) > 0.05, "a burst at {h}");
            assert!(peak(&out[h + 12_500..h + 30_000]) < 1e-6, "shut after {h}");
        }
    }
}
