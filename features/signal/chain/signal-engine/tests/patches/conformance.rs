// The processor contract's promises, kept by the rig (built for the
// suite's longest block, as the engine builds it for its own).
use super::blocks::{chain, make};

fn rig() -> signal_engine::patches::PatchesProcessor {
    let patches = signal::Patches {
        patches: vec![("a/1".into(), chain(&[("g", "gain")])), ("b/1".into(), chain(&[("m", "mute")]))],
        playing: "a/1".into(),
    };
    let making = signal_engine::patches::Making {
        rate: time::SampleRate::constant(48_000),
        max_frames: processor_conformance::FORMAT.max_frames,
    };
    signal_engine::patches::build(&patches, making, make()).expect("the rig builds").1
}

processor_conformance::suite!(rig);
