// The processor contract's promises, kept by a strip's fader.
processor_conformance::suite!(|| crate::StripFader::new(
    crate::Settings {
        gain: 1.0,
        ..crate::Settings::default()
    },
    time::SampleRate::constant(48_000)
)
.1);
