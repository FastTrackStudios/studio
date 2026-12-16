// The processor contract's promises, kept by a track's input.
processor_conformance::suite!(|| {
    let (_, reader) = crate::device_input(2, processor_conformance::FORMAT.max_frames as usize);
    crate::TrackInput::new(reader, crate::Hearing::default()).1
});
