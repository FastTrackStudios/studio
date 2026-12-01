//! The media store's promises, kept by reading files.

media_conformance::suite!(|rate| media_store::FileStore::new(time::SampleRate::constant(rate)));
