//! Every processor is metered through the graph, with no code in any
//! processor: load, peak, block times, blocks over budget, declared latency,
//! and how late the thread was woken.

use crate::tests::graph::common::{FIRST, Recording, demo, run};
use telemetry::metric;

#[test]
fn every_processor_in_the_graph_has_a_meter_named_by_it() {
    let mut demo = demo();
    run(&mut demo, FIRST, 100, &mut Recording::default());
    let meters = demo.graph.meters();
    let names: Vec<&str> = meters.iter().map(|meter| meter.meter.name()).collect();
    assert_eq!(names.first(), Some(&"graph"));
    assert_eq!(names.last(), Some(&"wake-up lateness"));
    assert_eq!(meters.iter().filter(|meter| meter.node.is_some()).count(), 17, "one per processor");
    for name in [
        "impulses",
        "gain",
        "fixed delay",
        "ducker",
        "notes",
        "click voice",
        "cue player",
        "camera",
        "frame pass",
        "outlet",
    ] {
        assert!(names.contains(&name), "{name} is metered");
    }
}

#[test]
fn each_meter_counts_every_block_and_knows_its_latency() {
    let mut demo = demo();
    run(&mut demo, FIRST, 100, &mut Recording::default());
    for meter in demo.graph.meters().iter().filter(|meter| meter.node.is_some()) {
        let stats = meter.meter.stats();
        assert_eq!(stats.blocks, 100, "{}", meter.meter.name());
        assert!(stats.max_micros >= stats.mean_micros, "{}", meter.meter.name());
        let declared = if meter.meter.name() == "fixed delay" { 100 } else { 0 };
        assert_eq!(meter.meter.latency_frames(), declared, "{}", meter.meter.name());
    }
    let graph = demo.graph.meters()[0].meter.stats();
    assert_eq!(graph.blocks, 100);
    assert!(graph.load_percent > 0.0 && graph.peak_load_percent >= graph.load_percent);
}

#[test]
fn wake_up_lateness_is_recorded_against_the_block_s_length() {
    let demo = demo();
    let budget = FIRST.budget_nanos();
    demo.processor.woke_late(10_000, budget); // 10 µs late: fine
    demo.processor.woke_late(budget * 2, budget); // a whole block late: an underrun
    let lateness = demo.graph.meters().last().map(|meter| meter.meter.stats()).unwrap();
    assert_eq!((lateness.blocks, lateness.over_budget), (2, 1));
}

/// The budget rule, with given numbers: a block's budget is its length at
/// its rate (256 frames at 48 kHz: 5 333 333 ns), and a time is over it only
/// when it's longer, by any amount.
#[test]
fn a_block_is_over_budget_only_when_it_takes_longer_than_it_lasts() {
    assert_eq!(
        time::Block::new(0, 256, time::SampleRate::constant(48_000)).budget_nanos(),
        5_333_333
    );
    let demo = demo();
    let budget = FIRST.budget_nanos();
    demo.processor.woke_late(budget, budget); // exactly the block: on time
    demo.processor.woke_late(budget + 1, budget); // a nanosecond more: over
    demo.processor.woke_late(0, budget);
    let lateness = demo.graph.meters().last().map(|meter| meter.meter.stats()).unwrap();
    assert_eq!((lateness.blocks, lateness.over_budget), (3, 1));
}

#[test]
fn the_report_uses_the_one_list_of_metric_names() {
    let mut demo = demo();
    run(&mut demo, FIRST, 10, &mut Recording::default());
    demo.graph.report(); // with no subscriber: costs nothing, panics on nothing
    assert!(metric::ALL.contains(&metric::PROCESSOR_LOAD_PERCENT) && metric::ALL.contains(&metric::GRAPH_LATENCY_FRAMES));
}
