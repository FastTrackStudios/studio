//! The trace a panel draws: the same few seconds at any block size and
//! rate, with every peak in it, and the means at the same places.

use crate::{Comp, Values};
use audio::Audio;
use comp::id;
use dynamics_dsp::history::SECONDS;
use processor::{Format, Rig};
use time::{Block, SampleRate};

/// Where a click in a quiet tone is in the peaks and in the means, points
/// from the newest, `after` seconds after it.
fn click_after(after: f64, frames: u32, hz: u32, set: &[(&str, f64)]) -> [usize; 3] {
    let rate = SampleRate::constant(hz);
    let mut values = Values::default();
    for (name, value) in set {
        values.0[comp::position(name).unwrap_or_else(|| panic!("{name}"))] = *value;
    }
    let (controller, mut comp) = Comp::with_values(values, rate, frames);
    let mut rig = Rig::new(
        &comp,
        &Format {
            max_frames: frames,
            channels: 2,
            events: 8,
        },
    );
    let reader = controller.reader();
    let (click, seconds) = (0.5, 0.5 + after);
    let click = (click * f64::from(hz)) as u64;
    let mut start = 0;
    while (start as f64) < seconds * f64::from(hz) {
        // As a panel does, again and again: it's what keeps it measuring.
        let _ = reader.read();
        rig.clear_inputs(frames);
        for channel in 0..2 {
            for (i, sample) in rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                let at = start + i as u64;
                *sample = if at == click { 0.9 } else { 1e-3 * (at as f32 * 0.1).sin() };
            }
        }
        let block = Block::new(start, frames, rate);
        architect::rt::assert_no_alloc(|| rig.run(&mut comp, &block));
        start += u64::from(frames);
    }
    let readings = controller.meters().readings();
    let means = reader.read();
    let from_newest = |db: &[f32]| {
        let loudest = (0..db.len()).max_by(|a, b| db[*a].total_cmp(&db[*b])).unwrap();
        assert!(db[loudest] > -45.0, "the click is lost: {} dB", db[loudest]);
        db.len() - 1 - loudest
    };
    let peaks: Vec<f32> = readings.history.iter().map(|p| p.input_db).collect();
    let peak = peaks.iter().copied().fold(f32::MIN, f32::max);
    assert!((peak + 0.9).abs() < 0.2, "one sample at -0.9 dB reads {peak}");
    let outputs: Vec<f32> = readings.history.iter().map(|p| p.output_db).collect();
    [from_newest(&peaks), from_newest(&outputs), from_newest(&means.input_mean)]
}

/// Everything the compressor can be: its own engine, oversampled, in bands,
/// a measured model.
const KINDS: [&[(&str, f64)]; 4] = [
    &[],
    &[(id::OVERSAMPLING, 1.0)],
    &[("bands", 1.0)],
    &[(id::PROFILE, 2.0), (id::LA2A_PEAK_REDUCTION, 0.2)],
];

#[test]
fn a_click_keeps_its_pace_at_any_block_size_and_rate_and_allocates_nothing() {
    assert_eq!(comp::profiles::profile_index(comp::profiles::LA2A), Some(2));
    for (frames, hz) in [(64, 48_000), (256, 48_000), (2_048, 48_000), (256, 44_100), (512, 96_000)] {
        for set in KINDS {
            let [peak, output, mean] = click_after(2.0, frames, hz, set);
            let wanted = 2.0 / SECONDS * crate::METER_HISTORY_LEN as f64;
            // The point under way, and a block.
            let slack = 2.0 + f64::from(frames) / f64::from(hz) * wanted / 2.0;
            assert!(
                (peak as f64 - wanted).abs() <= slack,
                "{frames} at {hz}, {set:?}: {peak} points back, not {wanted}"
            );
            assert!(
                peak.abs_diff(mean) <= 1,
                "{frames} at {hz}, {set:?}: the mean at {mean}, the peak at {peak}"
            );
            assert!(
                peak.abs_diff(output) <= 1,
                "{frames} at {hz}, {set:?}: out at {output}, in at {peak}"
            );
        }
    }
}

#[test]
fn a_click_leaves_the_trace_after_its_few_seconds() {
    for frames in [64, 256, 1_024] {
        let [peak, ..] = click_after(SECONDS - 0.1, frames, 48_000, &[]);
        assert!(peak > 120, "{peak}");
    }
}
