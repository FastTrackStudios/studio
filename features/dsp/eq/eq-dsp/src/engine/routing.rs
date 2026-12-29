//! Band routing and parameter installation.
use super::{DynSettings, FtsEq, SideChain, eq_shape_to_filter};

impl FtsEq {
    /// Route + configure one band after any of its params changed.
    pub(super) fn sync_band(&mut self, band: usize) {
        self.sync_band_prepared(band, None);
    }

    /// Mirror static band parameters into the 4× oversampled Natural Phase chains.
    pub(super) fn sync_natural_chains(&mut self) {
        for (src, dst) in [(&self.eq, &mut self.eq_os), (&self.eq_b, &mut self.eq_os_b)] {
            for i in 0..src.num_bands() {
                if let (Some(a), Some(b)) = (src.band(i), dst.band_mut(i)) {
                    b.enabled = a.enabled;
                    b.freq_hz = a.freq_hz;
                    b.gain_db = a.gain_db;
                    b.q = a.q;
                    b.filter_type = a.filter_type;
                    b.order = a.order;
                    b.fractional_order = a.fractional_order;
                    b.old_curve = a.old_curve;
                    b.placement = a.placement;
                }
                dst.update_band(i);
            }
        }
        self.natural_dirty = false;
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one flat parameter sync per band across thirteen shapes, the dynamics routing and the side-chain; longer as a table than as thirteen helpers"
    )]
    pub(super) fn sync_band_prepared(&mut self, band: usize, prepared: Option<&crate::PreparedFilter>) {
        let Some(mut slot) = self.bands.get(band).copied() else {
            return;
        };
        let (used, on) = (slot.used, slot.enabled);
        let enabled = used && on;
        let shape = slot.shape;
        let DynSettings {
            range_db: range,
            threshold_db: thr,
            attack_pct: atk,
            release_pct: rel,
            auto,
            relative,
        } = slot.dynamics;
        // A band goes dynamic when it has a range and a dynamics-capable
        // shape (Bell/shelves — same rule as Pro-Q).
        let dyn_shape = match shape {
            crate::design::slope::FilterShape::Bell => Some(crate::dynamics::DynShape::Bell),
            crate::design::slope::FilterShape::LowShelf => Some(crate::dynamics::DynShape::LowShelf),
            crate::design::slope::FilterShape::HighShelf => Some(crate::dynamics::DynShape::HighShelf),
            _ => None,
        };
        let spectral = slot.spectral.on && range.abs() > 1.0e-3;
        // A single SVF can only realize a second-order band. Other slopes
        // need the same cascade as the static curve, including fractional poles.
        let dynamic = enabled && !spectral && range.abs() > 1.0e-3;
        let go_dynamic = dynamic && dyn_shape.is_some() && slot.slope.order == 2 && slot.slope.fraction <= 1.0e-6;
        slot.dyn_active = go_dynamic;
        let modulated = dynamic && !go_dynamic;
        slot.dyn_modulated = modulated;
        if !modulated {
            slot.dyn_modulated_gain = f64::NAN;
        }

        let freq = slot.freq_hz.clamp(10.0, 30000.0);
        let gain = slot.gain_db.clamp(-30.0, 30.0) * self.gain_scale;
        let filter_type = eq_shape_to_filter(slot.shape);
        let q = self.proportional_q.effective_q(slot.q.clamp(0.025, 40.0), gain, filter_type);

        // Stream routing (transient mode): 0 Both, 1 Transient (chain
        // A), 2 Steady (chain B). Outside transient mode chain A takes
        // everything and chain B idles.
        let stream = slot.stream;
        let in_a = !self.transient_mode || stream != crate::Stream::Steady;
        let in_b = self.transient_mode && stream != crate::Stream::Transient;
        if let Some(stored) = self.bands.get_mut(band) {
            *stored = slot;
        }
        let natural = self.phase_mode == crate::PhaseMode::NaturalPhase;
        if let Some(filter) = prepared {
            let chains = if natural {
                [(&mut self.eq_os, in_a), (&mut self.eq_os_b, in_b)]
            } else {
                [(&mut self.eq, in_a), (&mut self.eq_b, in_b)]
            };
            for (chain, present) in chains {
                if let Some(b) = chain.band_mut(band) {
                    b.enabled = enabled && !go_dynamic && present;
                    b.freq_hz = freq;
                    b.gain_db = gain;
                    b.q = q;
                    b.filter_type = filter_type;
                    let order = slot.slope.order;
                    let fraction = slot.slope.fraction;
                    b.order = order;
                    b.fractional_order = fraction;
                    b.old_curve = slot.old_curve;
                    b.enabled = b.enabled && (order > 0 || fraction > 1.0e-6);
                    b.placement = slot.placement;
                    let band_enabled = b.enabled;
                    b.install(filter);
                    b.enabled = band_enabled;
                }
            }
            if !natural {
                self.natural_dirty = true;
            }
        } else {
            for (chain, present) in [(&mut self.eq, in_a), (&mut self.eq_b, in_b)] {
                if let Some(b) = chain.band_mut(band) {
                    b.enabled = enabled && !go_dynamic && present;
                    b.freq_hz = freq;
                    b.gain_db = gain;
                    b.q = q;
                    b.filter_type = filter_type;
                    let order = slot.slope.order;
                    let fraction = slot.slope.fraction;
                    b.order = order;
                    b.fractional_order = fraction;
                    b.old_curve = slot.old_curve;
                    b.enabled = b.enabled && (order > 0 || fraction > 1.0e-6);
                    b.placement = slot.placement;
                }
                chain.update_band(band);
            }
            if natural {
                for (chain, present) in [(&mut self.eq_os, in_a), (&mut self.eq_os_b, in_b)] {
                    if let Some(b) = chain.band_mut(band) {
                        b.enabled = enabled && !go_dynamic && present;
                        b.freq_hz = freq;
                        b.gain_db = gain;
                        b.q = q;
                        b.filter_type = filter_type;
                        let order = slot.slope.order;
                        let fraction = slot.slope.fraction;
                        b.order = order;
                        b.fractional_order = fraction;
                        b.old_curve = slot.old_curve;
                        b.enabled = b.enabled && (order > 0 || fraction > 1.0e-6);
                        b.placement = slot.placement;
                    }
                    chain.update_band(band);
                }
            } else {
                self.natural_dirty = true;
            }
        }
        self.mark_linear_dirty();
        if prepared.is_none() {
            self.finish_update();
        }

        let Some(d) = self.dyn_bands.get_mut(band) else {
            return;
        };
        d.params.enabled = go_dynamic || modulated;
        // Switched off, it keeps the settings it had while it fades out.
        if go_dynamic || modulated {
            const BASE_RELEASE_MS: f64 = 300.0;
            d.params.modulate_only = modulated;
            d.params.shape = dyn_shape.unwrap_or(crate::dynamics::DynShape::Bell);
            d.params.freq_hz = freq;
            d.params.q = q;
            d.params.base_gain_db = gain;
            d.params.range_db = range * self.gain_scale;
            d.params.placement = slot.placement;
            // Side-chain range: a filtered band listens to what it is told to,
            // an unfiltered one listens to itself.
            let SideChain {
                filtered,
                lo_hz: lo,
                hi_hz: hi,
                key,
            } = slot.side;
            d.params.keyed = key;
            d.params.side_mode = if filtered {
                crate::dynamics::SideMode::Free
            } else {
                // A tilt is band-linked too, even though it reshapes the whole
                // spectrum. Driven to a FIXED threshold the plugin applies its
                // full static curve at every frequency — a trigger band around
                // the tilt's own frequency left ours 4.6 dB short at 62 Hz and
                // 5.6 at 16 kHz, and a wide one matched to 0.00. On AUTO,
                // which is what all 15 of the factory library's tilt bands
                // use, the wide trigger measures worse on every preset that
                // has one: four presets moved, none improved, up to 1 dB. The
                // library is the arbiter.
                crate::dynamics::SideMode::BandLinked
            };
            d.params.side_lo_hz = lo;
            d.params.side_hi_hz = hi;
            d.detector.params.threshold_db = if auto { 0.0 } else { thr };
            d.detector.params.auto = auto;
            // Auto FOLLOWS the programme. Measured by feeding the plugin
            // unchanging noise and reading one band every second: its gain
            // walked for about seven seconds and only then held, and it held
            // *partway* to the band's target rather than at it — -7.84 dB
            // where full range is -10.75. A fixed threshold cannot do either.
            //
            // An earlier reading said the opposite, because it was taken
            // before the plugin had settled: every measurement in a sweep of
            // levels was of a threshold still moving, and the same
            // configuration measured twice in one run disagreed by 7 dB.
            d.detector.params.adaptive = auto;
            d.detector.params.relative = relative;
            // Percent knobs around the ballistics measured from the plugin.
            //
            // Attack scales with the band's frequency — a low band cannot ride
            // faster than its own period, and Pro-Q's steps a decade of
            // frequency into roughly a halving of attack time (measured at
            // 1 ms after a step: -6.3 dB at 200 Hz, -8.7 at 1 kHz, -10.0 at
            // 8 kHz on a -12 dB band).
            //
            // Release does NOT. It measures the same at 200 Hz, 1 kHz and
            // 8 kHz — about a 300 ms time constant, an order of magnitude
            // slower than the frequency-scaled figure that used to be derived
            // from the attack. That mattered far more than it looks: on a
            // steady tone the ballistics settle and the difference vanishes,
            // but programme material never settles, so a release 12x too fast
            // let every dynamic band recover between transients and apply far
            // less average reduction than the plugin.
            // Attack time constants read off the plugin's step response on a
            // -12 dB band: 1.34 ms at 200 Hz, 0.77 at 1 kHz, 0.57 at 8 kHz.
            let fixed_attack = (0.5 + 170.0 / freq.max(1.0)).clamp(0.3, 20.0);
            // The narrow bandpass already delays the onset of a low bell.
            // Applying the shelf's frequency law as well misses the first
            // few cycles of short hits. The knob scales both in octaves.
            let base_atk = match (auto, d.params.shape) {
                (false, _) => fixed_attack,
                (true, crate::dynamics::DynShape::Bell) if go_dynamic && !filtered => 3.0,
                (true, crate::dynamics::DynShape::Bell) => 4.0,
                (true, _) => fixed_attack * 6.0,
            };
            // A shallow automatic bell holds its reduction between
            // syllables. The release knob still scales the whole tail.
            let base_rel = if auto && d.params.shape == crate::dynamics::DynShape::Bell {
                BASE_RELEASE_MS * (3.0 / range.abs().max(0.5)).clamp(1.0, 1.5)
            } else {
                BASE_RELEASE_MS
            };
            // With explicit detector cuts the upper half of the knob
            // spans four octaves. Preserve the midpoint and the fast end.
            let scale: f64 = if auto && filtered && atk > 50.0 && d.params.shape == crate::dynamics::DynShape::Bell {
                16.0
            } else {
                8.0
            };
            let attack = base_atk * scale.powf((atk.clamp(0.0, 100.0) - 50.0) / 50.0);
            // The slowest shelf settings still catch short hits. Ease
            // into a 36 ms limit above 32 ms without flattening the knob.
            d.detector.params.attack_ms = if auto && attack > 32.0 {
                36.0 - 16.0 / (attack - 28.0)
            } else {
                attack
            };
            d.detector.params.release_ms = base_rel * 8.0f64.powf((rel.clamp(0.0, 100.0) - 50.0) / 50.0);
            d.update(self.sample_rate);
        }
        if !self.played {
            d.snap_switch();
        }
    }
}

#[cfg(test)]
mod attack_law_tests {
    //! Pins the percent-to-milliseconds law above against the real engine
    //! code path, not a re-derivation of the formula — so a change to the
    //! constants or the shape of the curve here fails a test instead of
    //! silently retuning every preset that names an attack percentage.
    //!
    //! The four cases are the Overheads preset's dynamic bands (FTS EQ issue
    //! #2 in `processor`): Clank (300 Hz / 65 %), Snare Ring (450 Hz / 30 %),
    //! Lowest Cymbal (3.5 kHz / 95 %) and Highest Cymbal (6.5 kHz / 95 %).
    //! Spectral mode (bands 4 and 5) does not read this attack today — the
    //! spectral engine's per-region mask has no attack field — so this drives
    //! the same law through an ordinary (non-spectral) dynamic band at the
    //! same frequency and percentage; the mapping from (freq, pct) to ms is
    //! the same law either way.
    use crate::engine::{BandConfig, BandDynamics, FtsEq};

    const SAMPLE_RATE: f64 = 48_000.0;

    /// Drive one band dynamic (non-spectral, non-zero range) at `freq_hz` with
    /// `attack_pct`, and read back the attack time the real routing law
    /// produced.
    fn attack_ms_for(freq_hz: f64, attack_pct: f64) -> f64 {
        bell_attack(freq_hz, attack_pct, false)
    }

    #[test]
    fn automatic_bell_keeps_the_same_attack_across_octaves() {
        for hz in [125.0, 600.0, 6000.0] {
            assert!((bell_attack(hz, 50.0, true) - 3.0).abs() < 1e-9);
            assert!((bell_attack(hz, 100.0, true) - 24.0).abs() < 1e-9);
        }
    }

    fn bell_attack(freq_hz: f64, attack_pct: f64, auto: bool) -> f64 {
        band_attack(freq_hz, attack_pct, auto, 0)
    }

    #[test]
    fn automatic_low_shelf_catches_short_hits_at_maximum_attack() {
        let slow = band_attack(125.0, 100.0, true, 1);
        assert!((35.0..36.0).contains(&slow));
        assert!(band_attack(125.0, 90.0, true, 1) < slow);
    }

    #[test]
    fn shallow_auto_bell_holds_between_syllables() {
        let mut eq = FtsEq::new(SAMPLE_RATE);
        eq.set_band(
            0,
            BandConfig {
                used: true,
                enabled: true,
                freq_hz: 530.0,
                shape: 0,
                slope: 2.0,
                ..BandConfig::default()
            },
        );
        for (range_db, expected) in [(-2.0, 450.0), (2.5, 360.0), (-6.0, 300.0)] {
            eq.set_band_dynamics(
                0,
                BandDynamics {
                    range_db,
                    auto: true,
                    release_pct: 50.0,
                    ..BandDynamics::default()
                },
            );
            let params = &eq.dyn_bands[0].detector.params;
            assert!((params.release_ms - expected).abs() < 1e-9);
            assert!(params.knee_db >= 2.5);
        }
    }

    #[test]
    fn filtered_trigger_extends_only_the_slow_end_of_attack() {
        let mut eq = FtsEq::new(SAMPLE_RATE);
        for (attack_pct, expected) in [(0.0, 0.5), (50.0, 4.0), (75.0, 16.0)] {
            eq.set_canonical_band(
                0,
                BandConfig {
                    used: true,
                    enabled: true,
                    freq_hz: 168.0,
                    q: 1.0,
                    shape: 0,
                    slope: 2.4,
                    ..BandConfig::default()
                },
                BandDynamics {
                    range_db: 5.0,
                    auto: true,
                    attack_pct,
                    side_filtered: true,
                    side_lo_hz: 20.0,
                    side_hi_hz: 44.0,
                    ..BandDynamics::default()
                },
            );
            let actual = eq.dyn_bands[0].detector.params.attack_ms;
            assert!((actual - expected).abs() < 1e-9, "attack {actual}");
        }
    }

    fn band_attack(freq_hz: f64, attack_pct: f64, auto: bool, shape: u32) -> f64 {
        let mut eq = FtsEq::new(SAMPLE_RATE);
        eq.set_band(
            0,
            BandConfig {
                used: true,
                enabled: true,
                freq_hz,
                gain_db: 0.0,
                q: 1.0,
                shape,
                slope: 2.0,
                ..BandConfig::default()
            },
        );
        eq.set_band_dynamics(
            0,
            BandDynamics {
                range_db: -6.0, // pulled off rest so the band goes dynamic
                threshold_db: -18.0,
                auto,
                attack_pct,
                ..BandDynamics::default()
            },
        );
        eq.dyn_bands[0].detector.params.attack_ms
    }

    #[test]
    fn clank_300hz_65pct_pins_to_the_law() {
        let ms = attack_ms_for(300.0, 65.0);
        assert!((ms - 1.990_8).abs() < 0.001, "expected ~1.9908 ms, got {ms}");
    }

    #[test]
    fn snare_ring_450hz_30pct_pins_to_the_law() {
        let ms = attack_ms_for(450.0, 30.0);
        assert!((ms - 0.382_0).abs() < 0.001, "expected ~0.3820 ms, got {ms}");
    }

    #[test]
    fn lowest_cymbal_3500hz_95pct_pins_to_the_law() {
        let ms = attack_ms_for(3500.0, 95.0);
        assert!((ms - 3.565_2).abs() < 0.001, "expected ~3.5652 ms, got {ms}");
    }

    #[test]
    fn highest_cymbal_6500hz_95pct_pins_to_the_law() {
        let ms = attack_ms_for(6500.0, 95.0);
        assert!((ms - 3.419_2).abs() < 0.001, "expected ~3.4192 ms, got {ms}");
    }
}
