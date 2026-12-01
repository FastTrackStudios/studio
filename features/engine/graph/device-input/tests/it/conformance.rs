// The processor contract's promises, kept by a track's input.
processor_conformance::suite!(|| {
    let (_, reader) = device_input::device_input(2, processor_conformance::FORMAT.max_frames as usize);
    device_input::TrackInput::new(reader, device_input::Hearing::default()).1
});
