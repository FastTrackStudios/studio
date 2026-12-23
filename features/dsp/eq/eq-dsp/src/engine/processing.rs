//! Bounded audio callback path.
use super::{FtsEq, character_gain_db};

impl FtsEq {
    #[expect(
        clippy::too_many_lines,
        reason = "a decoded routine: one contiguous function in the binary, whose commentary cites the captured rows each branch was verified against. Splitting it would separate the arithmetic from its evidence"
    )]
    /// Process one block in place.
    pub fn process(&mut self, buf_l: &mut [f64], buf_r: &mut [f64]) {
        self.process_keyed(buf_l, buf_r, None);
    }

    /// Run each detector once on the unsplit input. Both streams that
    /// carry the band must receive the same gain before processing.
    fn modulate_cascades(&mut self, left: &[f64], right: &[f64], keyed: bool) {
        let natural = self.phase_mode == crate::PhaseMode::NaturalPhase;
        let mut changed = false;
        for (index, (detector, slot)) in self.dyn_bands.iter_mut().zip(&mut self.bands).enumerate() {
            if !slot.dyn_modulated {
                continue;
            }
            let side = if slot.side.key && keyed { &self.key_ref } else { &self.side_ref };
            for ((l, r), s) in left.iter().zip(right).zip(side) {
                detector.observe(*l, *r, *s);
            }
            let gain = detector.live_gain_db();
            if (gain - slot.dyn_modulated_gain).abs() < 0.1 {
                continue;
            }
            slot.dyn_modulated_gain = gain;
            let chains = if natural {
                [&mut self.eq_os, &mut self.eq_os_b]
            } else {
                [&mut self.eq, &mut self.eq_b]
            };
            for (chain, linear) in chains.into_iter().zip([&mut self.linear_phase, &mut self.linear_phase_b]) {
                if let Some(band) = chain.band_mut(index)
                    && band.enabled
                {
                    band.gain_db = gain;
                    chain.update_band(index);
                    if !natural && let Some(lp) = linear {
                        lp.mark_dirty();
                    }
                    changed = true;
                }
            }
        }
        // Modulated bands live in the static response grid. Update its
        // existing storage only when the cascade actually changed.
        if changed && self.auto_gain {
            let (chain, rate) = if natural {
                (&self.eq_os, self.sample_rate * 4.0)
            } else {
                (&self.eq, self.sample_rate)
            };
            for (db, hz) in self.auto_grid_static_db.iter_mut().zip(&self.auto_grid_hz) {
                *db = chain.magnitude_db(*hz, rate);
            }
        }
    }

    /// Process one block in place, with an external side-chain `key` (left,
    /// right) for the bands set to listen to it. `None`, or a key shorter
    /// than the block, and every band hears its own input.
    pub fn process_keyed(&mut self, buf_l: &mut [f64], buf_r: &mut [f64], key: Option<(&[f64], &[f64])>) {
        if !self.prepared || buf_l.len() != buf_r.len() || buf_l.len() > self.side_ref.len() {
            return;
        }
        self.played = true;
        let keyed = match key {
            Some((kl, kr)) if kl.len() >= buf_l.len() && kr.len() >= buf_l.len() => {
                for (slot, (l, r)) in self.key_ref.iter_mut().zip(kl.iter().zip(kr.iter())) {
                    *slot = 0.5 * (l + r);
                }
                true
            }
            _ => false,
        };

        // Fully-idle block (ZeroLatency only — NaturalPhase and LinearPhase carry
        // deterministic latency even when flat, so impulses always land at latency()).
        // A dynamic band switched off is still at work until it has faded out.
        let any_dyn = self.bands.iter().any(|slot| slot.dyn_active || slot.dyn_modulated)
            || self.dyn_bands.iter().any(crate::dynamics::DynBand::is_switching);
        if self.phase_mode == crate::PhaseMode::ZeroLatency
            && self.character == 0
            && self.listen.is_none()
            && !self.transient_mode
            && !any_dyn
            && !self.spectral.in_path()
            && !self.eq.has_active_bands()
            && (self.output_gain_db + self.auto_gain_db + character_gain_db(self.character)).abs() < 1.0e-9
            && self.output_pan.abs() < 1.0e-9
            && !self.phase_invert
        {
            return;
        }
        if self.phase_mode == crate::PhaseMode::NaturalPhase && self.natural_dirty {
            self.sync_natural_chains();
        }
        // Snapshot the input for the detectors before anything touches it.
        let n_in = buf_l.len().min(buf_r.len());
        for (slot, (l, r)) in self.side_ref.iter_mut().zip(buf_l.iter().zip(buf_r.iter())).take(n_in) {
            *slot = 0.5 * (l + r);
        }
        if any_dyn {
            for (slot, (l, r)) in self.difference_ref.iter_mut().zip(buf_l.iter().zip(buf_r.iter())) {
                *slot = 0.5 * (l - r);
            }
            self.modulate_cascades(buf_l, buf_r, keyed);
        }
        if self.auto_gain {
            self.update_auto_gain();
        }
        // Delta listening compares against the dry signal delayed by the active
        // path latency (phase mode + spectral).
        let dry_delay = dsp_core::num::u32_to_index(self.latency());
        let phase_mode = self.phase_mode;
        let eq = &mut self.eq;
        let eq_b = &mut self.eq_b;
        let eq_os = &mut self.eq_os;
        let eq_os_b = &mut self.eq_os_b;
        let natural_os = &mut self.natural_os;
        let natural_os_b = &mut self.natural_os_b;
        let os_l = &mut self.os_l;
        let os_r = &mut self.os_r;
        let os_sl = &mut self.os_sl;
        let os_sr = &mut self.os_sr;
        let linear_phase = &mut self.linear_phase;
        let linear_phase_b = &mut self.linear_phase_b;
        let splitter = &mut self.splitter;
        let spectral = &mut self.spectral;
        let dyn_bands = &mut self.dyn_bands;
        let slots = &mut self.bands;
        let character = self.character;
        let character_shaper = &mut self.character_shaper;
        let character_os = &mut self.character_os;
        let pan = self.output_pan;
        let pan_mid_side = self.output_pan_mid_side;
        let phase_invert = self.phase_invert;
        let transient_mode = self.transient_mode;
        let split_solo = self.split_solo;
        let tg = dsp_core::audio::db::db_to_linear(self.transient_gain_db);
        let sg = dsp_core::audio::db::db_to_linear(self.steady_gain_db);
        let out_gain = dsp_core::audio::db::db_to_linear(self.output_gain_db + self.auto_gain_db + character_gain_db(self.character));
        let scratch_left = &mut self.scratch_sl;
        let scratch_right = &mut self.scratch_sr;
        let listen = self.listen;
        let solo_filter = &mut self.solo_filter;
        let dry_ring = &mut self.dry_ring;
        let dry_pos = &mut self.dry_pos;
        if matches!(listen, Some((_, 2))) {
            self.dry_touched = true;
        }
        let side_ref = &self.side_ref;
        let key_ref = &self.key_ref;
        // What a band's detector hears: the key when it asks for it and one
        // is routed, else its own input.
        let heard = |listens: bool| if listens && keyed { key_ref } else { side_ref };

        {
            let left: &mut [f64] = buf_l;
            let right: &mut [f64] = buf_r;
            {
                // Record dry for delta listening (cheap ring write,
                // only while a delta listen is active).
                if matches!(listen, Some((_, 2))) {
                    let ring = dry_ring[0].len();
                    let mut p = *dry_pos;
                    let [ring_l, ring_r] = dry_ring;
                    for (l, r) in left.iter().zip(right.iter()) {
                        if let (Some(dl), Some(dr)) = (ring_l.get_mut(p), ring_r.get_mut(p)) {
                            *dl = *l;
                            *dr = *r;
                        }
                        p = p.saturating_add(1).checked_rem(ring).unwrap_or(0);
                    }
                }
                if transient_mode {
                    // Split the whole block, run each stream's chain
                    // block-wise (left/right become the transient stream, the
                    // steady stream rides the dedicated scratch), then
                    // recombine. Complementary split keeps flat
                    // settings a null.
                    let n = left.len();
                    for (((l, r), sl), sr) in left
                        .iter_mut()
                        .zip(right.iter_mut())
                        .zip(scratch_left.iter_mut())
                        .zip(scratch_right.iter_mut())
                        .take(n)
                    {
                        let mask = splitter.tick_mask(0.5 * (*l + *r));
                        let tl = *l * mask;
                        let tr = *r * mask;
                        *sl = *l - tl;
                        *sr = *r - tr;
                        *l = tl;
                        *r = tr;
                    }
                    match phase_mode {
                        crate::PhaseMode::ZeroLatency => {
                            eq.process(left, right);
                            if let (Some(sl), Some(sr)) = (scratch_left.get_mut(..n), scratch_right.get_mut(..n)) {
                                eq_b.process(sl, sr);
                            }
                        }
                        crate::PhaseMode::NaturalPhase => {
                            let n4 = n.saturating_mul(4);
                            if let (Some(ol), Some(or)) = (os_l.get_mut(..n4), os_r.get_mut(..n4)) {
                                natural_os[0].upsample_block_4x(left, ol);
                                natural_os[1].upsample_block_4x(right, or);
                                eq_os.process(ol, or);
                                natural_os[0].downsample_block_4x(ol, left);
                                natural_os[1].downsample_block_4x(or, right);
                            }
                            if let (Some(sl), Some(sr), Some(osl), Some(osr)) = (
                                scratch_left.get_mut(..n),
                                scratch_right.get_mut(..n),
                                os_sl.get_mut(..n4),
                                os_sr.get_mut(..n4),
                            ) {
                                natural_os_b[0].upsample_block_4x(sl, osl);
                                natural_os_b[1].upsample_block_4x(sr, osr);
                                eq_os_b.process(osl, osr);
                                natural_os_b[0].downsample_block_4x(osl, sl);
                                natural_os_b[1].downsample_block_4x(osr, sr);
                            }
                        }
                        crate::PhaseMode::LinearPhase(_) => {
                            if let Some(lp) = linear_phase.as_mut() {
                                lp.process(left, right, eq);
                            }
                            if let (Some(lp_b), Some(sl), Some(sr)) =
                                (linear_phase_b.as_mut(), scratch_left.get_mut(..n), scratch_right.get_mut(..n))
                            {
                                lp_b.process(sl, sr, eq_b);
                            }
                        }
                    }
                    for (((l, r), &sl), &sr) in left
                        .iter_mut()
                        .zip(right.iter_mut())
                        .zip(scratch_left.iter())
                        .zip(scratch_right.iter())
                        .take(n)
                    {
                        (*l, *r) = match split_solo {
                            1 => (*l * tg, *r * tg),
                            2 => (sl * sg, sr * sg),
                            _ => (l.mul_add(tg, sl * sg), r.mul_add(tg, sr * sg)),
                        };
                    }
                } else {
                    match phase_mode {
                        crate::PhaseMode::ZeroLatency => eq.process(left, right),
                        crate::PhaseMode::NaturalPhase => {
                            let n4 = left.len().saturating_mul(4);
                            if let (Some(ol), Some(or)) = (os_l.get_mut(..n4), os_r.get_mut(..n4)) {
                                natural_os[0].upsample_block_4x(left, ol);
                                natural_os[1].upsample_block_4x(right, or);
                                eq_os.process(ol, or);
                                natural_os[0].downsample_block_4x(ol, left);
                                natural_os[1].downsample_block_4x(or, right);
                            }
                        }
                        crate::PhaseMode::LinearPhase(_) => {
                            if let Some(lp) = linear_phase.as_mut() {
                                lp.process(left, right, eq);
                            }
                        }
                    }
                }
                for (d, slot) in dyn_bands.iter_mut().zip(slots.iter()) {
                    if d.is_switching() {
                        for (((l, r), s), diff) in left
                            .iter_mut()
                            .zip(right.iter_mut())
                            .zip(heard(slot.side.key))
                            .zip(&self.difference_ref)
                        {
                            d.tick_switching(l, r, *s, *diff);
                        }
                        continue;
                    }
                    if !slot.dyn_active {
                        continue;
                    }
                    for (((l, r), s), diff) in left
                        .iter_mut()
                        .zip(right.iter_mut())
                        .zip(heard(slot.side.key))
                        .zip(&self.difference_ref)
                    {
                        d.tick_linked(l, r, *s, *diff);
                    }
                }
                // Per-band spectral dynamics (engaged only while at
                // least one band has its spectral toggle on).
                if spectral.in_path() {
                    let key = key.filter(|_| keyed);
                    let switching = spectral.is_switching();
                    for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
                        let frame = key.map(|(kl, kr)| (kl[i], kr[i]));
                        (*l, *r) = if switching {
                            spectral.tick_switching(*l, *r, frame)
                        } else {
                            spectral.tick_keyed(*l, *r, frame)
                        };
                    }
                }
                // Character's waveshaper sits at the OUTPUT — its own makeup
                // is already in `out_gain`. Placed at the input instead, where
                // the EQ would then shape its harmonics, it measures worse on
                // programme material: "Production Ready Vocals" 1.49 dB to
                // 1.81, "Kick - IN 01" 1.65 to 1.82.
                if character > 0 {
                    let [os_l, os_r] = character_os;
                    let [shaper_l, shaper_r] = character_shaper;
                    let warm = character == 2;
                    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                        *l = os_l.process(*l, |x| shaper_l.tick(x, warm));
                        *r = os_r.process(*r, |x| shaper_r.tick(x, warm));
                    }
                }
                if (out_gain - 1.0).abs() > 1.0e-9 {
                    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                        *l *= out_gain;
                        *r *= out_gain;
                    }
                }
                // Output Pan: turn one side down, never boost the other.
                if pan.abs() > 1.0e-9 {
                    let (pan_neg, pan_pos) = (1.0 + pan.min(0.0), 1.0 - pan.max(0.0));
                    if pan_mid_side {
                        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                            let (mid, side_diff) = (0.5 * (*l + *r), 0.5 * (*l - *r));
                            let (mid, side_diff) = (mid * pan_pos, side_diff * pan_neg);
                            *l = mid + side_diff;
                            *r = mid - side_diff;
                        }
                    } else {
                        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                            *l *= pan_neg;
                            *r *= pan_pos;
                        }
                    }
                }
                if phase_invert {
                    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                        *l = -*l;
                        *r = -*r;
                    }
                }
                // ── Listen: solo the band's region, or hear only the
                // delta this EQ creates. Composes with split_solo (the
                // stream solo already happened upstream), so
                // "transients of the soloed band" is stream solo +
                // band solo together.
                if let Some((band, mode)) = listen {
                    if mode == 1 {
                        let placement = slots.get(band).map_or(crate::Placement::Stereo, |s| s.placement);
                        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                            let a = solo_filter.tick(0, *l);
                            let b = solo_filter.tick(1, *r);
                            (*l, *r) = match placement {
                                crate::Placement::Stereo => (a, b),
                                crate::Placement::Left => (a, 0.0),
                                crate::Placement::Right => (0.0, b),
                                crate::Placement::Mid => (0.5 * (a + b), 0.5 * (a + b)),
                                crate::Placement::Side => (0.5 * (a - b), 0.5 * (b - a)),
                            };
                        }
                    } else {
                        let [ring_l, ring_r] = dry_ring;
                        let ring = ring_l.len();
                        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                            // `+ ring` before the subtraction keeps the index
                            // positive when the delay reaches back past the
                            // ring's origin.
                            let read = dry_pos
                                .saturating_add(ring)
                                .saturating_sub(dry_delay)
                                .checked_rem(ring)
                                .unwrap_or(0);
                            *l -= ring_l.get(read).copied().unwrap_or(0.0);
                            *r -= ring_r.get(read).copied().unwrap_or(0.0);
                            *dry_pos = dry_pos.saturating_add(1).checked_rem(ring).unwrap_or(0);
                        }
                    }
                }
            }
        }
    }
}
