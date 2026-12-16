//! The media store's promises, kept by reading files.

media_conformance::suite!(|rate| crate::FileStore::new(time::SampleRate::constant(rate)));
