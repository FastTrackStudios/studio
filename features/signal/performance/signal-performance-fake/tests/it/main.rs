//! The fakes keep the contract's promises.

use signal_performance_fake::{FakeDocument, FakeFiles, FakeRig};

signal_performance_conformance::suite!(rig, FakeRig::new);
signal_performance_conformance::suite!(files, FakeFiles::default);
signal_performance_conformance::suite!(document, FakeDocument::holding);
