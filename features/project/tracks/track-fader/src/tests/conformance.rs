//! The processor contract's promises, kept by the fader.

processor_conformance::suite!(|| crate::TrackFader::pair(mixer::Mix::UNITY).1);
