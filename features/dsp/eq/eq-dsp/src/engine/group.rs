//! Same-depth stereo EQs. Leave modulation and latency-changing paths
//! to process_keyed. Preserve each band's dry interpolation even at unity.
use super::FtsEq;
use crate::runtime::section::{SectionBatch, SectionLane};
use crate::stage::EqLane;
use arrayvec::ArrayVec;

impl FtsEq {
    pub(crate) fn can_group(&self, frames: usize) -> bool {
        self.prepared
            && self.phase_mode == crate::PhaseMode::ZeroLatency
            && frames <= self.side_ref.len()
            && frames <= self.difference_ref.len()
            && self.character == 0
            && self.listen.is_none()
            && !self.transient_mode
            && !self.auto_gain
            && self.output_gain_db == 0.0
            && self.auto_gain_db == 0.0
            && self.output_pan == 0.0
            && !self.phase_invert
            && !self.spectral.in_path()
            && !self.bands.iter().any(|slot| slot.dyn_active || slot.dyn_modulated)
            && !self.dyn_bands.iter().any(crate::dynamics::DynBand::is_switching)
            && self.eq.has_active_bands()
            && self.eq.bands().iter().all(|b| b.is_idle() || b.can_group())
    }

    pub(crate) fn process_group(batch: SectionBatch, lanes: &mut [EqLane<'_>]) {
        let mut next = [0; 16];
        for lane in &mut *lanes {
            lane.stage.parametric.played = true;
        }
        loop {
            let mut active = ArrayVec::<_, 16>::new();
            for (lane, index) in lanes.iter_mut().zip(&mut next) {
                let eq = &mut *lane.stage.parametric;
                while eq.eq.band(*index).is_some_and(|b| b.is_idle()) {
                    *index += 1;
                }
                if let Some(band) = eq.eq.band_mut(*index) {
                    *index += 1;
                    let n = lane.left.len();
                    // Those detector buffers are scratch, written afresh
                    // before any later block that needs a detector.
                    let dry_l = &mut eq.side_ref[..n];
                    let dry_r = &mut eq.difference_ref[..n];
                    dry_l.copy_from_slice(lane.left);
                    dry_r.copy_from_slice(lane.right);
                    active.push((band, &mut *lane.left, &mut *lane.right, dry_l, dry_r));
                }
            }
            if active.is_empty() {
                break;
            }
            let mut index = 0;
            loop {
                let mut sections = ArrayVec::<SectionLane<'_>, 16>::new();
                for (band, l, r, _, _) in &mut active {
                    if let Some(section) = band.group_sections().get_mut(index) {
                        sections.push(SectionLane {
                            section,
                            left: l,
                            right: r,
                        });
                    }
                }
                if sections.is_empty() {
                    break;
                }
                // Stage::process_group checked every length before entry.
                let done = batch.process(&mut sections);
                debug_assert!(done);
                index += 1;
            }
            for (band, l, r, dry_l, dry_r) in active {
                band.mix_group(l, r, dry_l, dry_r);
            }
        }
    }
}
