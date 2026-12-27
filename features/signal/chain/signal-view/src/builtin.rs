//! What the chain editor offers and how it draws it, put together from
//! the contracts: every built-in processor with its parameters (each from
//! its own contract, `reverb::parameters()` and the rest: the ids the
//! engine and `plugin-host` use, `fts:<name>`), and the face registry from
//! every processor's `-view` crate.

use face::Registry;
use parameters::{Parameter, ParameterId, Unit};
use signal_view_model::{Catalog, Processor};

/// Signal's own processors, by name, with their parameters.
pub fn built_in() -> Vec<Processor> {
    let processor = |name: &str, parameters: Vec<Parameter>| Processor {
        id: format!("fts:{name}"),
        name: name.into(),
        hosted: false,
        parameters,
    };
    vec![
        processor("eq", eq::parameters()),
        processor("comp", comp::parameters()),
        processor("de-esser", deesser::parameters()),
        processor("gate", gate::parameters()),
        processor("bass-channel", bass_channel::parameters()),
        processor("limiter", limiter::parameters()),
        processor("master-limiter", limiter::master_parameters()),
        processor("transient", transient::parameters()),
        processor("bass-enhancer", bass_enhancer::parameters()),
        processor("saturation", saturation::parameters()),
        processor("modulation", modulation::parameters()),
        processor("delay", delay::parameters()),
        processor("reverb", reverb::parameters()),
        processor("pitch", pitch::parameters()),
        processor("unison", unison::parameters()),
        processor("pitch-correction", pitch_correction::parameters()),
        processor("mic-modeling", mic_modeling::parameters()),
        processor("drum-trigger", drum_trigger::parameters()),
        processor("amp-sim", amp_sim::parameters()),
        processor("cab", amp_sim::cab::parameters()),
        processor("nam", nam::parameters()),
        processor("synth", synth::parameters()),
        processor("sampler", sampler::parameters()),
    ]
}

/// A hosted plug-in as `plugin-host` would describe one, for the bench and
/// tests where no host runs: its id is a CLAP's, its parameters numbered.
pub fn example_hosted() -> Processor {
    let knob = |number: u32, name: &str, default: f64| {
        Parameter::new(ParameterId::Number(number), name, Unit::Number { decimals: 2 }, 0.0, 1.0, default)
    };
    Processor {
        id: "clap:com.example.room".into(),
        name: "Example Room".into(),
        hosted: true,
        parameters: vec![knob(0, "Size", 0.5), knob(1, "Damping", 0.3), knob(2, "Mix", 0.25)],
    }
}

/// The browser's catalog: the built-in processors, then `hosted`.
pub fn catalog(hosted: Vec<Processor>) -> Catalog {
    let mut processors = built_in();
    processors.extend(hosted);
    Catalog { processors }
}

/// Every processor's faces: each `-view` crate's declaration (the amp's
/// and the cabinet's in `amp-sim-view`).
pub fn registry() -> Registry {
    Registry::new()
        .with(&reverb_view::ui::forms::FACES)
        .with(&dynamics_view::registered::FACES)
        .with(&crate::gate_face::FACES)
        .with(&bass_channel_view::FACES)
        .with(&crate::master_face::FACES)
        .with(&bass_enhancer_view::FACES)
        .with(&deesser_view::FACES)
        .with(&eq_view::registered::FACES)
        .with(&delay_view::registered::FACES)
        .with(&saturation_view::registered::FACES)
        .with(&modulation_view::registered::FACES)
        .with(&mic_modeling_view::registered::FACES)
        .with(&amp_sim_view::AMP_SIM)
        .with(&amp_sim_view::NAM)
        .with(&amp_sim_view::CABINET)
}
