// The processor contract's promises, kept by the struck notes' keyboard.
processor_conformance::suite!(|| crate::struck::Keyboard::new(std::sync::Arc::new(crate::struck::Strikes::default())));
