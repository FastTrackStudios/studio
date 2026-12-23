//! Cathedral hall reverb — very large space with extreme diffusion.
//!
//! Compared to the Concert Hall variant:
//!   - Much longer delay lines (massive space)
//!   - More diffusion stages (stone walls scatter heavily)
//!   - Longer pre-delay gap between ER and late field
//!   - Less HF damping (hard surfaces preserve brightness)
//!   - More early reflection taps (complex geometry)
//!   - Stronger cross-coupling (omnidirectional sound field)

use dsp_core::num;

use crate::algorithm::{AlgorithmParams, HALL_CATHEDRAL_T60, ReverbAlgorithm, decay_to_t60};
use crate::primitives::allpass_diffuser::AllpassDiffuser;
use crate::primitives::fdn::{Fdn, MixMatrix};
use crate::primitives::modulated_allpass::ModulatedAllpass;
use crate::primitives::multitap_delay::{MultitapDelay, Tap};
use crate::primitives::one_pole::Lp1;

const FDN_MOD_AP_COUNT: usize = 8;

pub struct HallCathedral {
    er_l: MultitapDelay,
    er_r: MultitapDelay,
    er_level: f64,

    diffuser_l: AllpassDiffuser,
    diffuser_r: AllpassDiffuser,

    fdn_l: Fdn,
    fdn_r: Fdn,

    mod_ap_l: [ModulatedAllpass; FDN_MOD_AP_COUNT],
    mod_ap_r: [ModulatedAllpass; FDN_MOD_AP_COUNT],

    tone_lp_l: Lp1,
    tone_lp_r: Lp1,

    cross_feed: f64,
    sample_rate: f64,
    size: f64,
}

impl HallCathedral {
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        let max_er = num::f64_to_index(sample_rate * 0.25); // 250ms max ER (cathedral is huge)

        let mod_ap_l = std::array::from_fn(|_| ModulatedAllpass::new());
        let mod_ap_r = std::array::from_fn(|_| ModulatedAllpass::new());

        let mut tone_lp_l = Lp1::new();
        tone_lp_l.set_freq(18000.0, sample_rate); // Brighter than concert hall
        let mut tone_lp_r = Lp1::new();
        tone_lp_r.set_freq(18000.0, sample_rate);

        let mut cathedral = Self {
            er_l: MultitapDelay::new(max_er),
            er_r: MultitapDelay::new(max_er),
            er_level: 0.3,
            diffuser_l: AllpassDiffuser::with_defaults(sample_rate, 1.5),
            diffuser_r: AllpassDiffuser::with_defaults(sample_rate, 1.5),
            fdn_l: Self::make_fdn(sample_rate, 1.5, false),
            fdn_r: Self::make_fdn(sample_rate, 1.5, true),
            mod_ap_l,
            mod_ap_r,
            tone_lp_l,
            tone_lp_r,
            cross_feed: 0.25, // Stronger cross-feed (omnidirectional)
            sample_rate,
            size: 1.5,
        };

        cathedral.setup_er_taps(1.5);
        cathedral.setup_mod_allpass(0.25);
        cathedral
    }

    /// The engine's size for the `size` parameter.
    fn size_for(size: f64) -> f64 {
        size.mul_add(2.5, 1.0)
    }

    /// The networks' line lengths at `size`.
    fn delays(sample_rate: f64, size: f64, offset: bool) -> [usize; 8] {
        // Much longer delays than concert hall — cathedral scale
        let base = if offset {
            [2203, 2663, 3163, 3767, 4397, 5039, 5591, 6277]
        } else {
            [2113, 2557, 3049, 3631, 4241, 4871, 5483, 6143]
        };
        let scale = sample_rate / 48000.0 * size.max(0.5);
        base.map(|d| num::f64_to_index(f64::from(d) * scale).max(4))
    }

    /// A network at `size`, its lines long enough for the largest size
    /// (`size` 1), so a size is set in place ([`Self::resize_fdns`]).
    fn make_fdn(sample_rate: f64, size: f64, offset: bool) -> Fdn {
        let capacity = Self::delays(sample_rate, Self::size_for(1.0), offset);
        let mut fdn = Fdn::with_capacity(&Self::delays(sample_rate, size, offset), &capacity, MixMatrix::Householder);
        Self::tune(&mut fdn, sample_rate);
        fdn
    }

    /// What a network starts with.
    fn tune(fdn: &mut Fdn, sample_rate: f64) {
        fdn.set_decay(0.92); // Long decay — stone walls
        fdn.set_damping(12000.0, sample_rate); // Less HF absorption than carpet/wood
    }

    fn setup_er_taps(&mut self, size: f64) {
        let scale = self.sample_rate / 48000.0 * size.max(0.5);
        // Cathedral ER: sparse early, then increasingly dense
        // Long initial gap (sound travels far to first wall)
        let taps_l = [
            Tap {
                delay_samples: num::f64_to_index(347.0 * scale),
                gain: 0.80,
            },
            Tap {
                delay_samples: num::f64_to_index(631.0 * scale),
                gain: 0.68,
            },
            Tap {
                delay_samples: num::f64_to_index(887.0 * scale),
                gain: 0.58,
            },
            Tap {
                delay_samples: num::f64_to_index(1153.0 * scale),
                gain: 0.48,
            },
            Tap {
                delay_samples: num::f64_to_index(1471.0 * scale),
                gain: 0.39,
            },
            Tap {
                delay_samples: num::f64_to_index(1789.0 * scale),
                gain: 0.31,
            },
            Tap {
                delay_samples: num::f64_to_index(2111.0 * scale),
                gain: 0.24,
            },
            Tap {
                delay_samples: num::f64_to_index(2503.0 * scale),
                gain: 0.18,
            },
            Tap {
                delay_samples: num::f64_to_index(2897.0 * scale),
                gain: 0.13,
            },
            Tap {
                delay_samples: num::f64_to_index(3307.0 * scale),
                gain: 0.09,
            },
        ];
        let taps_r = [
            Tap {
                delay_samples: num::f64_to_index(389.0 * scale),
                gain: 0.80,
            },
            Tap {
                delay_samples: num::f64_to_index(701.0 * scale),
                gain: 0.68,
            },
            Tap {
                delay_samples: num::f64_to_index(953.0 * scale),
                gain: 0.58,
            },
            Tap {
                delay_samples: num::f64_to_index(1231.0 * scale),
                gain: 0.48,
            },
            Tap {
                delay_samples: num::f64_to_index(1559.0 * scale),
                gain: 0.39,
            },
            Tap {
                delay_samples: num::f64_to_index(1877.0 * scale),
                gain: 0.31,
            },
            Tap {
                delay_samples: num::f64_to_index(2237.0 * scale),
                gain: 0.24,
            },
            Tap {
                delay_samples: num::f64_to_index(2633.0 * scale),
                gain: 0.18,
            },
            Tap {
                delay_samples: num::f64_to_index(3041.0 * scale),
                gain: 0.13,
            },
            Tap {
                delay_samples: num::f64_to_index(3461.0 * scale),
                gain: 0.09,
            },
        ];
        self.er_l.set_taps(&taps_l);
        self.er_r.set_taps(&taps_r);
    }

    fn setup_mod_allpass(&mut self, modulation: f64) {
        // Longer mod AP delays for cathedral scale
        let base_delays = [191, 241, 293, 353, 421, 491, 569, 647];
        let scale = self.sample_rate / 48000.0 * self.size.max(0.5);

        for (i, ((&d, ap_l), ap_r)) in base_delays.iter().zip(self.mod_ap_l.iter_mut()).zip(&mut self.mod_ap_r).enumerate() {
            let delay = num::f64_to_index(f64::from(d) * scale);
            ap_l.sample_delay = delay.max(4);
            ap_l.feedback = 0.45;
            ap_l.set_modulation(
                num::count_to_f64(i).mul_add(0.12, 0.25),
                modulation * self.sample_rate * 0.0006,
                self.sample_rate,
            );
            ap_l.set_phase(num::count_to_f64(i) / num::count_to_f64(FDN_MOD_AP_COUNT));

            let delay_r = num::f64_to_index((f64::from(d) + 19.0) * scale);
            ap_r.sample_delay = delay_r.max(4);
            ap_r.feedback = 0.45;
            ap_r.set_modulation(
                num::count_to_f64(i).mul_add(0.1, 0.3),
                modulation * self.sample_rate * 0.0006,
                self.sample_rate,
            );
            ap_r.set_phase((num::count_to_f64(i) + 0.5) / num::count_to_f64(FDN_MOD_AP_COUNT));
        }
    }

    /// Both networks at `self.size`, in place: they keep ringing, each
    /// line reading back its new length. Allocation-free for every size
    /// the parameter reaches; past it (a `size` above 1), made anew.
    fn resize_fdns(&mut self) {
        let sample_rate = self.sample_rate;
        for (fdn, offset) in [(&mut self.fdn_l, false), (&mut self.fdn_r, true)] {
            if fdn.resize(&Self::delays(sample_rate, self.size, offset)) {
                Self::tune(fdn, sample_rate);
            } else {
                *fdn = Self::make_fdn(sample_rate, self.size, offset);
            }
        }
    }
}

impl ReverbAlgorithm for HallCathedral {
    fn reset(&mut self) {
        self.er_l.reset();
        self.er_r.reset();
        self.diffuser_l.reset();
        self.diffuser_r.reset();
        self.fdn_l.reset();
        self.fdn_r.reset();
        for ap in &mut self.mod_ap_l {
            ap.reset();
        }
        for ap in &mut self.mod_ap_r {
            ap.reset();
        }
        self.tone_lp_l.reset();
        self.tone_lp_r.reset();
    }

    fn set_sample_rate(&mut self, sample_rate: f64) {
        *self = Self::new(sample_rate);
    }

    fn set_vintage(&mut self, on: bool) -> bool {
        self.fdn_l.set_vintage_reads(on, self.sample_rate);
        self.fdn_r.set_vintage_reads(on, self.sample_rate);
        true
    }

    fn tail_t60(&self, hz: f64) -> Option<f64> {
        Some(Fdn::pair_t60(&self.fdn_l, &self.fdn_r, hz, self.sample_rate))
    }

    fn set_params(&mut self, params: &AlgorithmParams) {
        // Size — cathedral ranges from large church to massive basilica
        let new_size = Self::size_for(params.size); // 1.0x to 3.5x
        if (new_size - self.size).abs() > 0.01 {
            self.size = new_size;
            self.resize_fdns();
            self.setup_er_taps(new_size);
            self.setup_mod_allpass(params.modulation);
        }

        // Exact per-line T60 decay (Jot shelf): decay knob maps to a
        // midband T60, the Low End multiplier stretches/tames the DC
        // target and damping + the high multiplier set the Nyquist
        // target. decay pinned at 1.0 (freeze) holds ~forever.
        // In-loop allpasses (zita-style ±): hall density builds with
        // every recirculation instead of only at the input diffuser.
        self.fdn_l.set_loop_allpass(0.55);
        self.fdn_r.set_loop_allpass(0.55);

        let t60 = decay_to_t60(params.decay, HALL_CATHEDRAL_T60.0, HALL_CATHEDRAL_T60.1);
        let t60_dc = (t60 * params.low_decay_mult.max(0.05)).max(0.05);
        let hf_ratio = (0.85f64.mul_add(1.0 - params.damping, 0.15) * params.high_decay_mult.max(0.05)).clamp(0.02, 1.5);
        let t60_ny = (t60 * hf_ratio).max(0.02);
        self.fdn_l.set_t60(t60_dc, t60_ny, self.sample_rate);
        self.fdn_r.set_t60(t60_dc, t60_ny, self.sample_rate);
        // Decay Rate EQ (`fx.reverb.decay-eq`), layered over the T60 shelf.
        self.fdn_l.set_decay_curve(t60, &params.decay_bands, self.sample_rate);
        self.fdn_r.set_decay_curve(t60, &params.decay_bands, self.sample_rate);

        // Artifact-free tail animation: slow orthogonal rotation of the
        // feedback mix (no decay error, no pitch wobble).
        self.fdn_l
            .set_rotation(params.modulation.mul_add(0.6, 0.35), params.modulation * 0.2, self.sample_rate);
        self.fdn_r.set_rotation(
            params.modulation.mul_add(0.6, 0.35) * 1.13,
            params.modulation * 0.2,
            self.sample_rate,
        );

        // Diffusion — more stages, cathedral scatters heavily
        let stages = num::f64_to_index(params.diffusion * 12.0);
        self.diffuser_l.set_active_stages(stages);
        self.diffuser_r.set_active_stages(stages);
        self.diffuser_l.set_feedback(params.diffusion.mul_add(0.25, 0.55));
        self.diffuser_r.set_feedback(params.diffusion.mul_add(0.25, 0.55));

        // Modulation
        self.setup_mod_allpass(params.modulation);
        let diff_mod_depth = params.modulation * 8.0;
        self.diffuser_l.set_modulation(0.4, diff_mod_depth, self.sample_rate);
        self.diffuser_r.set_modulation(0.4, diff_mod_depth, self.sample_rate);

        // Tone
        let tone_freq = ((1.0 + params.tone) * 0.5).mul_add(14000.0, 4000.0);
        self.tone_lp_l.set_freq(tone_freq, self.sample_rate);
        self.tone_lp_r.set_freq(tone_freq, self.sample_rate);

        // Extra A → ER level
        self.er_level = params.extra_a * 0.5;

        // Extra B → cross-feed (stereo field)
        self.cross_feed = params.extra_b.mul_add(0.35, 0.1);
    }

    #[inline]
    fn tick(&mut self, left: f64, right: f64) -> (f64, f64) {
        let er_l = self.er_l.tick(left) * self.er_level;
        let er_r = self.er_r.tick(right) * self.er_level;

        let diff_l = self.diffuser_l.tick(left);
        let diff_r = self.diffuser_r.tick(right);

        // Cross-feed injection (stronger than concert hall)
        let fdn_in_l = er_r.mul_add(self.cross_feed, diff_l);
        let fdn_in_r = er_l.mul_add(self.cross_feed, diff_r);

        let mut late_l = self.fdn_l.tick(fdn_in_l);
        let mut late_r = self.fdn_r.tick(fdn_in_r);

        for (ap_l, ap_r) in self.mod_ap_l.iter_mut().zip(&mut self.mod_ap_r) {
            late_l = ap_l.tick(late_l);
            late_r = ap_r.tick(late_r);
        }

        late_l = self.tone_lp_l.tick(late_l);
        late_r = self.tone_lp_r.tick(late_r);

        (er_l + late_l, er_r + late_r)
    }

    fn process_block(&mut self, left: &mut [f64], right: &mut [f64]) {
        for (l, r) in left
            .chunks_mut(crate::algorithm::STAGE_BLOCK)
            .zip(right.chunks_mut(crate::algorithm::STAGE_BLOCK))
        {
            self.stage_block(l, r);
        }
    }
}

impl HallCathedral {
    /// [`ReverbAlgorithm::tick`] over at most `STAGE_BLOCK` samples, a
    /// stage at a time. Every stage below feeds only forward, so each one
    /// sees exactly the inputs, in the order, the sample loop gives it.
    fn stage_block(&mut self, left: &mut [f64], right: &mut [f64]) {
        use crate::algorithm::STAGE_BLOCK;
        let mut er_l = [0.0f64; STAGE_BLOCK];
        let mut er_r = [0.0f64; STAGE_BLOCK];
        for (e, x) in er_l.iter_mut().zip(left.iter()) {
            *e = self.er_l.tick(*x) * self.er_level;
        }
        for (e, x) in er_r.iter_mut().zip(right.iter()) {
            *e = self.er_r.tick(*x) * self.er_level;
        }
        // The diffusers, then the networks, in place: `left` and `right`
        // become each side's late field.
        self.diffuser_l.process(left);
        self.diffuser_r.process(right);
        for (x, e) in left.iter_mut().zip(er_r.iter()) {
            *x = e.mul_add(self.cross_feed, *x);
        }
        for (x, e) in right.iter_mut().zip(er_l.iter()) {
            *x = e.mul_add(self.cross_feed, *x);
        }
        self.fdn_l.process(left);
        self.fdn_r.process(right);
        for ap in &mut self.mod_ap_l {
            ap.process(left);
        }
        for ap in &mut self.mod_ap_r {
            ap.process(right);
        }
        for (x, e) in left.iter_mut().zip(er_l.iter()) {
            *x = *e + self.tone_lp_l.tick(*x);
        }
        for (x, e) in right.iter_mut().zip(er_r.iter()) {
            *x = *e + self.tone_lp_r.tick(*x);
        }
    }
}
