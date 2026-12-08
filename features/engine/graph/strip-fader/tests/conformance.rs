// The processor contract's promises, kept by a strip's fader.
processor_conformance::suite!(|| strip_fader::StripFader::new(
    strip_fader::Settings {
        gain: 1.0,
        ..strip_fader::Settings::default()
    },
    time::SampleRate::constant(48_000)
)
.1);
