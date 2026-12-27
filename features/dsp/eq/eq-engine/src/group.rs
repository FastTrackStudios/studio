use super::{EqProcessor, Stage, playable};
use arrayvec::ArrayVec;
use audio::Audio;
use eq_dsp::stage::EqLane;
use processor::BatchLane;
use time::Block;

impl EqProcessor {
    pub(super) fn process_group(block: &Block, lanes: &mut [BatchLane<'_>]) -> bool {
        let n = block.frames as usize;
        if !(2..=16).contains(&lanes.len()) || n == 0 {
            return false;
        }
        for lane in &mut *lanes {
            let Some(eq) = lane.state.downcast_ref::<Self>() else {
                return false;
            };
            let Some(input) = lane.inputs.get::<Audio>(0) else { return false };
            let Some(out) = lane.outputs.get_mut::<Audio>(0) else {
                return false;
            };
            if n > eq.left.len()
                || input.frames() < n
                || input.channels() == 0
                || out.frames() < n
                || out.channels() == 0
                || !eq.stage.can_group(n)
                || (eq.midi_input
                    && lane
                        .inputs
                        .get::<midi::Midi>(1 + usize::from(eq.key.is_some()))
                        .is_some_and(|events| !events.is_empty()))
            {
                return false;
            }
        }
        let mut group = ArrayVec::<EqLane<'_>, 16>::new();
        for lane in &mut *lanes {
            let Some(eq) = lane.state.downcast_mut::<Self>() else {
                return false;
            };
            let Some(input) = lane.inputs.get::<Audio>(0) else { return false };
            for (buffer, ch) in [(&mut eq.left, 0), (&mut eq.right, 1)] {
                for (into, from) in buffer[..n].iter_mut().zip(input.channel(ch.min(input.channels() - 1))) {
                    *into = f64::from(playable(*from));
                }
            }
            group.push(EqLane {
                stage: &mut eq.stage,
                left: &mut eq.left[..n],
                right: &mut eq.right[..n],
            });
        }
        if !Stage::process_group(&mut group) {
            return false;
        }
        drop(group);
        for lane in lanes {
            if let Some(eq) = lane.state.downcast_ref::<Self>()
                && let Some(out) = lane.outputs.get_mut::<Audio>(0)
            {
                for (ch, buf) in [(0, &eq.left), (1, &eq.right)] {
                    if ch < out.channels() {
                        for (dst, x) in out.channel_mut(ch)[..n].iter_mut().zip(buf) {
                            *dst = *x as f32;
                        }
                    }
                }
            }
        }
        true
    }
}
