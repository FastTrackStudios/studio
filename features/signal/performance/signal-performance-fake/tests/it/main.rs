//! The fakes keep the contract's promises.

use signal_performance_fake::{FakeFiles, FakeRig};

signal_performance_conformance::rig_suite!(FakeRig::new);
signal_performance_conformance::files_suite!(FakeFiles::default);
