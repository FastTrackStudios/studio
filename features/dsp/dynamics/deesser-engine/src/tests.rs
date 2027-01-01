use super::*;
use processor::{Format, Rig};
architect::rt::count_allocations!();
mod conformance {
    processor_conformance::suite!(|| crate::Deesser::new(time::SampleRate::constant(48000)).1);
}
#[test]
fn contract_defaults_match_dsp() {
    let params = deesser::parameters();
    assert_eq!(config(std::array::from_fn(|i| params[i].default)), Config::default());
}
#[test]
fn delay_waits_for_graph_and_processing_with_meters_allocates_nothing() {
    let rate = SampleRate::constant(48000);
    let (control, mut p) = Deesser::new(rate);
    let mut rig = Rig::new(
        &p,
        &Format {
            max_frames: 128,
            channels: 2,
            events: 8,
        },
    );
    let block = Block::new(0, 128, rate);
    p.compensate(240);
    control.set_all([
        (7, Normalized::new(1.)),
        (5, Normalized::new(1.)),
        (8, Normalized::new(1.)),
        (12, Normalized::new(1.)),
    ]);
    rig.clear_inputs(128);
    rig.run(&mut p, &block);
    assert_eq!(p.latency(), 240);
    assert_eq!(control.latency(), 740);
    p.compensate(control.latency());
    assert_eq!(p.latency(), 740);
    let meters = control.meters();
    std::thread::scope(|s| {
        s.spawn(|| {
            for i in 0..2000 {
                control.set_all([(0, Normalized::new((i % 100) as f64 / 100.)), (7, Normalized::new(1.))]);
            }
        });
        architect::rt::assert_no_alloc(|| {
            for _ in 0..250 {
                rig.clear_inputs(128);
                for (i, x) in rig.input::<Audio>(0).unwrap().channel_mut(0).iter_mut().enumerate() {
                    *x = (i as f32 * 0.95).sin();
                }
                rig.run(&mut p, &block);
            }
        });
    });
    assert!(meters.readings().input_peak_db[0] > -30.);
}

/// Two seconds after a click it is halfway along the trace, at any block
/// size, and the meters beside it have come down.
#[test]
fn the_trace_keeps_time_at_any_block_size_and_allocates_nothing() {
    for frames in [64_u32, 256, 2_048] {
        let rate = SampleRate::constant(48_000);
        let (control, mut p) = Deesser::new(rate);
        let mut rig = Rig::new(
            &p,
            &Format {
                max_frames: frames,
                channels: 2,
                events: 8,
            },
        );
        let blocks = 96_000_u32.div_ceil(frames) + 1;
        for n in 0..blocks {
            rig.clear_inputs(frames);
            if n == 0 {
                rig.input::<Audio>(0).unwrap().channel_mut(0)[3] = 0.9;
            }
            let block = Block::new(u64::from(n) * u64::from(frames), frames, rate);
            architect::rt::assert_no_alloc(|| rig.run(&mut p, &block));
        }
        let readings = control.meters().readings();
        let outputs: Vec<f32> = readings.history.iter().map(|p| p.output_db).collect();
        let loudest = (0..outputs.len()).max_by(|a, b| outputs[*a].total_cmp(&outputs[*b])).unwrap();
        assert!(outputs[loudest] > -6.0, "{frames}: the click is kept: {} dB", outputs[loudest]);
        assert!((62..=65).contains(&loudest), "{frames}: at {loudest} of 128");
        assert!(readings.output_peak_db[0] < -60.0, "{frames}: {}", readings.output_peak_db[0]);
    }
}

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::check_rides(
        || crate::Deesser::new(time::SampleRate::constant(48_000)),
        |controller, index, value| controller.set_all([(index, value)]),
        &deesser::parameters(),
        // The tone has no sibilance: its level alone is heard.
        &[("output", 0.2)],
        &["lookahead"],
    );
}

#[test]
fn meters_show_the_stereo_signal_not_just_the_detection_band_and_allocates_nothing() {
    let rate = SampleRate::constant(48000);
    let (control, mut p) = Deesser::new(rate);
    let mut rig = Rig::new(
        &p,
        &Format {
            max_frames: 256,
            channels: 2,
            events: 8,
        },
    );
    for n in 0..16 {
        rig.clear_inputs(256);
        for (c, amp) in [0.5, 0.125].into_iter().enumerate() {
            for (i, sample) in rig.input::<Audio>(0).unwrap().channel_mut(c).iter_mut().enumerate() {
                *sample = amp * (std::f32::consts::TAU * i as f32 / 64.).sin();
            }
        }
        architect::rt::assert_no_alloc(|| rig.run(&mut p, &Block::new(n * 256, 256, rate)));
    }
    let seen = control.meters().readings();
    for (c, db) in [-6.0206, -18.0618].into_iter().enumerate() {
        assert!((seen.input_peak_db[c] - db).abs() < 0.01);
        let peak = rig.output::<Audio>(0).unwrap().channel(c).iter().fold(0f32, |a, v| a.max(v.abs()));
        assert!((seen.output_peak_db[c] - 20. * peak.log10()).abs() < 0.01);
    }
    assert!(seen.spectrum_db.iter().any(|db| *db > -20.));
}

/// Looking changes no sample, and reads how loud what it listens for is.
#[test]
fn a_panel_reads_what_it_catches_and_changes_nothing_and_allocates_nothing() {
    let rate = SampleRate::constant(48_000);
    let play = |look: bool| {
        let (controller, mut deesser) = Deesser::new(rate);
        let format = Format {
            max_frames: 256,
            channels: 2,
            events: 8,
        };
        let (mut rig, block, reader) = (Rig::new(&deesser, &format), Block::new(0, 256, rate), controller.reader());
        let (mut out, mut loudest) = (Vec::new(), f64::NEG_INFINITY);
        for n in 0..200 {
            rig.clear_inputs(256);
            for (i, x) in rig.input::<Audio>(0).unwrap().channel_mut(0).iter_mut().enumerate() {
                // An s, noise over 5 kHz, that comes and goes.
                let t = (n * 256 + i) as f32;
                let loud = if (n / 20) % 2 == 0 { 0.5 } else { 0.0 };
                *x = loud * ((t * 0.9).sin() + (t * t * 0.37).sin()) * 0.5;
            }
            if look {
                let feeds = reader.feeds();
                let spectrum = &feeds.iter().find(|(name, _)| name == "spectrum").expect("what it listens to").1;
                assert_eq!(spectrum.len(), 256);
                loudest = spectrum.iter().copied().fold(loudest, f64::max);
            }
            architect::rt::assert_no_alloc(|| rig.run(&mut deesser, &block));
            out.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        }
        (out, reader.feeds(), loudest)
    };
    let ((alone, ..), (watched, feeds, loudest)) = (play(false), play(true));
    assert_eq!(alone, watched);
    let feed = |name: &str| &feeds.iter().find(|(n, _)| n == name).expect("a feed").1;
    let (heard, left, gain) = (feed("input_trace"), feed("output_trace"), feed("gain_reduction_trace"));
    assert!(heard.iter().any(|db| *db > -20.0), "the s was heard");
    assert!(gain.iter().any(|db| *db < -1.0), "and turned down");
    assert!(loudest > -60.0, "and is in the spectrum it listens to: {loudest}");
    for ((heard, left), gain) in heard.iter().zip(left).zip(gain) {
        assert!(left <= heard && *gain <= 0.0);
    }
}
