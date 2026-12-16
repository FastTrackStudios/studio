// The processor contract's promises, kept by a live tap.
processor_conformance::suite!(|| crate::live_tap(4_096).0);
