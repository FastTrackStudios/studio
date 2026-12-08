// The processor contract's promises, kept by the mic modeller.
mod common;

processor_conformance::suite!(
    || mic_modeling_engine::Mic::new(time::SampleRate::constant(48_000), common::models())
        .expect("the default mic")
        .1
);
