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
