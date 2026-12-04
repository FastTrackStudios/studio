// The processor contract's promises, kept by the rig (built for the
// suite's longest block, as the engine builds it for its own).
use super::blocks::{chain, make};

fn rig() -> signal_rig_engine::RigProcessor {
    let patches = signal_performance::RigPatches {
        patches: vec![("a/1".into(), chain(&[("g", "gain")])), ("b/1".into(), chain(&[("m", "mute")]))],
        playing: "a/1".into(),
    };
    let making = signal_rig_engine::Making {
        rate: time::SampleRate::constant(48_000),
        max_frames: processor_conformance::FORMAT.max_frames,
    };
    signal_rig_engine::build(&patches, making, make()).expect("the rig builds").1
}

processor_conformance::suite!(rig);
