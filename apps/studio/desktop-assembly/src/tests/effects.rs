//! Studio's built-in effects, as the assembly gives them.

use crate::effects::*;
use effect_making::{BuiltIns as _, Making, Unmade};

#[test]
fn eq_and_saturation_listen_to_midi_without_taking_the_instrument_slot() {
    let effects = StudioEffects::<false>::default();
    for name in ["eq", "saturation"] {
        assert_eq!(effects.takes(name), Some(project_graph::Takes::AudioWithMidiTap));
        assert!(effects.key_in(name));
    }
}

/// A built-in has a `timeline` input exactly when it's said to follow the
/// transport (one that has it and isn't listed would never hear the tempo;
/// one listed without it would be refused by the graph), and a `midi`
/// output exactly when it's said to put out MIDI, and a `key` input
/// exactly when it's said to take one. Moved from the engine's registry.
#[test]
fn the_built_ins_that_follow_the_transport_are_the_ones_with_a_timeline() {
    let making = Making {
        rate: time::SampleRate::constant(48_000),
        max_frames: 512,
        channels: 2,
        rendering: effect_making::Rendering::Live,
    };
    let effects = StudioEffects::<false>::default();
    for name in ENGINES {
        let block = signal::Block::signal("1", *name);
        // One that needs files it hasn't (a capture, a model) says so: nothing to look at.
        let Ok(made) = effects.make(name, &block, making) else { continue };
        let timeline = made
            .processor
            .ports()
            .iter()
            .any(|port| port.name == "timeline" && port.kind.is::<transport::Timeline>());
        assert_eq!(timeline, FOLLOW_THE_TRANSPORT.contains(name), "{name}");
        let midi_out = made
            .processor
            .ports()
            .iter()
            .any(|port| port.name == "midi" && port.direction == processor::Direction::Output && port.kind.is::<midi::Midi>());
        assert_eq!(midi_out, PUT_OUT_MIDI.contains(name), "{name}");
        assert_eq!(midi_out, effects.midi_out(name), "{name}");
        let key = made
            .processor
            .ports()
            .iter()
            .any(|port| port.name == "key" && port.direction == processor::Direction::Input && port.kind.is::<audio::Audio>());
        assert_eq!(key, TAKE_A_KEY.contains(name), "{name}");
        assert_eq!(key, effects.key_in(name), "{name}");
    }
}

/// Every built-in named is made or says why, and none is the engine's own.
#[test]
fn every_name_is_one_this_makes() {
    let effects = StudioEffects::<false>::default();
    for name in effects.names() {
        assert!(effects.takes(name).is_some(), "{name}");
        assert!(effects.parameters(name).is_some(), "{name}");
    }
    assert!(effects.takes("signal").is_none(), "a chain is the engine's");
    assert!(matches!(
        effects.make(
            "nothing",
            &signal::Block::signal("1", "nothing"),
            Making {
                rate: time::SampleRate::constant(48_000),
                max_frames: 64,
                channels: 2,
                rendering: effect_making::Rendering::Live
            }
        ),
        Err(Unmade::NoSuchBuiltIn { .. })
    ));
}
