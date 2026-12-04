//! The fakes keep the contract's promises.

use signal_performance_fake::{FakeFiles, FakeRig};

signal_performance_conformance::suite!(rig, FakeRig::new);
signal_performance_conformance::suite!(files, FakeFiles::default);
