//! Group only spans that start and finish together. Changes inside the
//! block use the ordinary tempo runner after the same preparation.
use super::{CompProcessor, Span};
use arrayvec::ArrayVec;
use audio::{Audio, AudioBuffer};
use dynamics_dsp::comp::CleanLane;
use processor::BatchLane;
use time::Block;

const WIDTH: usize = 16;
type Prepared<'a> = (&'a mut CompProcessor, Span, &'a mut AudioBuffer);

impl CompProcessor {
    pub(super) fn process_group(block: &Block, lanes: &mut [BatchLane<'_>]) -> bool {
        let frames = block.frames as usize;
        if frames == 0 || !(2..=WIDTH).contains(&lanes.len()) {
            return false;
        }
        // A refusal here cannot have consumed an edit or advanced any DSP state.
        for lane in &mut *lanes {
            let Some(comp) = lane.state.downcast_ref::<Self>() else {
                return false;
            };
            if comp.left.len() < frames
                || !lane
                    .inputs
                    .get::<Audio>(0)
                    .is_some_and(|a| a.channels() > 0 && a.frames() >= frames)
                || !lane
                    .outputs
                    .get_mut::<Audio>(0)
                    .is_some_and(|a| a.channels() > 0 && a.frames() >= frames)
            {
                return false;
            }
        }
        let mut ready = ArrayVec::<Prepared<'_>, WIDTH>::new();
        for lane in lanes {
            // All three options were validated above. Once preparation
            // starts, any ineligible DSP mode falls back inside this call.
            if let Some(comp) = lane.state.downcast_mut::<Self>()
                && let Some(out) = lane.outputs.get_mut::<Audio>(0)
                && let Some(span) = comp.prepare_span(block, &lane.inputs, Some(out.frames()))
            {
                ready.push((comp, span, out));
            }
        }
        let grouped = Self::render_group(&mut ready);
        for (comp, span, out) in ready {
            if !grouped {
                comp.render_span(span);
            }
            comp.finish_span(span, out);
        }
        true
    }

    fn render_group(ready: &mut [Prepared<'_>]) -> bool {
        let mut lanes = ArrayVec::<CleanLane<'_>, WIDTH>::new();
        for (comp, span, _) in ready {
            if comp.runs.len() > 1 || comp.runs.first().is_some_and(|r| r.offset != 0) {
                return false;
            }
            if let Some(run) = comp.runs.first()
                && comp.tempo != Some(run.bpm)
            {
                comp.tempo = Some(run.bpm);
                comp.stage.sync_at(&comp.playing, comp.tempo);
            }
            let n = span.frames;
            let key = span.has_key.then_some((&comp.key_left[..n], &comp.key_right[..n]));
            let Some(lane) = comp.stage.clean_lane(&mut comp.left[..n], &mut comp.right[..n], key) else {
                return false;
            };
            lanes.push(lane);
        }
        CleanLane::process(&mut lanes)
    }
}
