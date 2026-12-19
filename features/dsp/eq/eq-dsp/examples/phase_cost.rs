//! Steady-state stereo callback cost, measured in batches to include convolution hops.
use eq_dsp::{BandConfig, EqConfig, EqProcessor, Filter, LinearPhaseResolution, PhaseMode, ProcessSpec, Steepness};
use std::{hint::black_box, time::Instant};

fn main() -> Result<(), eq_dsp::Error> {
    let spec = ProcessSpec::new(48_000.0, 256)?;
    let linear = (0..5).map(|i| PhaseMode::LinearPhase(LinearPhaseResolution::from_index(i)));
    for mode in [PhaseMode::ZeroLatency, PhaseMode::NaturalPhase].into_iter().chain(linear) {
        let mut config = EqConfig::new();
        config.phase_mode = mode;
        for (frequency_hz, gain_db) in [(120., -3.), (450., 2.), (2800., -4.), (12000., 3.)] {
            config.add_band(BandConfig::new(Filter::Bell {
                frequency_hz,
                gain_db,
                q: 1.0,
                steepness: Steepness::Order2,
            }))?;
        }
        let prepared = config.prepare(spec)?;
        let mut processor = EqProcessor::new(&prepared)?;
        let input: [f64; 256] = std::array::from_fn(|i| (i as f64 * 0.17).sin() * 0.2);
        let mut batches = [0.0; 31];
        for batch in &mut batches {
            let start = Instant::now();
            for _ in 0..128 {
                let mut left = input;
                let mut right = input;
                processor.process_stereo(&mut left, &mut right)?;
                black_box((left, right));
            }
            *batch = start.elapsed().as_secs_f64() * 1e6 / 128.;
        }
        batches[1..].sort_by(f64::total_cmp);
        println!(
            "{mode:?} {} samples {:.2} us/block {:.3}% of deadline",
            prepared.latency_samples(),
            batches[16],
            batches[16] * 4.8 / 256.
        );
    }
    Ok(())
}
