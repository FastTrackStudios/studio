// The processor contract's promises, kept by the rig (built for the
// suite's longest block, as the engine builds it for its own).
use crate::tests::blocks::{chain, make};

fn rig() -> crate::patches::PatchesProcessor {
    let patches = signal::Patches {
        patches: vec![("a/1".into(), chain(&[("g", "gain")])), ("b/1".into(), chain(&[("m", "mute")]))],
        playing: "a/1".into(),
    };
    let making = crate::patches::Making {
        rate: time::SampleRate::constant(48_000),
        far: false,
        max_frames: processor_conformance::FORMAT.max_frames,
    };
    crate::patches::build(&patches, making, make()).expect("the rig builds").1
}

processor_conformance::suite!(rig);
