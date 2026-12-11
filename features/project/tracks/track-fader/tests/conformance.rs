//! The processor contract's promises, kept by the fader.

processor_conformance::suite!(|| track_fader::TrackFader::pair(mixer::Mix::UNITY).1);
