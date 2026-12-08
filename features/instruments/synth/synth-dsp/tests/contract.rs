//! The `synth` contract's numbers are the oscillator's own: its parameters'
//! ids and numbers, where each starts, and where a value set lands.

use synth_dsp::{NativeOscillator, Soundsource};

#[test]
fn the_oscillators_parameters_are_the_contracts_in_its_order() {
    let own = NativeOscillator::new(48_000).params();
    let contract = synth::parameters();
    assert_eq!(own.len(), synth::PARAMETER_COUNT);
    for (at, (own, theirs)) in own.iter().zip(&contract).enumerate() {
        assert_eq!(own.id as usize, at);
        assert_eq!(parameters::ParameterId::name(own.name.as_str()), theirs.id);
        let (starts, default) = (own.default, theirs.default_position().get());
        assert!(
            (starts - default).abs() < 1e-6,
            "{}: starts at {starts}, the contract's default is at {default}",
            own.name
        );
    }
}

#[test]
fn a_value_set_is_read_back_where_it_was_set() {
    for (at, parameter) in synth::parameters().iter().enumerate() {
        let mut oscillator = NativeOscillator::new(48_000);
        // A position the vibrato's floor and the wave's steps both keep.
        let position = if parameter.step_count().is_some() { 1.0 / 3.0 } else { 0.37 };
        oscillator.set_param(at as u32, position);
        let read = oscillator.params()[at].default;
        assert!((read - position).abs() < 1e-6, "{:?}: set {position}, read {read}", parameter.id);
    }
}
