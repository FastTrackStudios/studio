//! What the chain editor offers and how it draws it, put together from
//! the contracts: every built-in processor with its parameters (each from
//! its own contract, `reverb::parameters()` and the rest: the ids the
//! engine and `plugin-host` use, `fts:<name>`), and the face registry from
//! every processor's `-view` crate.

use face::Registry;
use note_effects::NoteEffect;
use parameters::{Parameter, ParameterId, Unit};
use signal_view_model::{Catalog, Processor};

/// Signal's own processors, by name, with their parameters.
pub fn built_in() -> Vec<Processor> {
    processors(None)
}

/// A floating window needs only one schema. Building and copying the
/// entire browser catalog on every open includes all the instruments.
pub fn for_panel(name: &str) -> Catalog {
    Catalog {
        processors: processors(Some(name)),
    }
}

fn processors(only: Option<&str>) -> Vec<Processor> {
    type Describe = fn() -> Vec<Parameter>;
    let known: &[(&str, Describe)] = &[
        ("eq", eq::parameters),
        ("comp", comp::parameters),
        ("de-esser", deesser::parameters),
        ("gate", gate::parameters),
        ("bass-channel", bass_channel::parameters),
        ("limiter", limiter::parameters),
        ("master-limiter", limiter::master_parameters),
        ("transient", transient::parameters),
        ("bass-enhancer", bass_enhancer::parameters),
        ("saturation", saturation::parameters),
        ("modulation", modulation::parameters),
        ("delay", delay::parameters),
        ("reverb", reverb::parameters),
        ("pitch", pitch::parameters),
        ("unison", unison::parameters),
        ("pitch-correction", pitch_correction::parameters),
        ("mic-modeling", mic_modeling::parameters),
        ("drum-trigger", drum_trigger::parameters),
        ("amp-sim", amp_sim::parameters),
        ("cab", amp_sim::cab::parameters),
        ("nam", nam::parameters),
        ("synth", synth::parameters),
        ("sampler", sampler::parameters),
        // A kit is its state: it has nothing to automate.
        ("layers", Vec::new),
    ];
    let ours = |name: &str, parameters: Vec<Parameter>| Processor {
        id: format!("fts:{name}"),
        name: name.into(),
        hosted: false,
        parameters,
    };
    let wanted = |name: &str| only.is_none_or(|only| only == name);
    let known = known.iter().filter(|(name, _)| wanted(name));
    let notes = NoteEffect::ALL.into_iter().filter(|effect| wanted(effect.name()));
    known
        .map(|(name, describe)| ours(name, describe()))
        .chain(notes.map(|effect| ours(effect.name(), effect.parameters())))
        .collect()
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
        .with(&sound_layers_view::FACES)
        .with(&crate::master_face::FACES)
        .with(&crate::master_face::MICS)
        .with(&bass_enhancer_view::FACES)
        .with(&deesser_view::FACES)
        .with(&eq_view::registered::FACES)
        .with(&delay_view::registered::FACES)
        .with(&saturation_view::registered::FACES)
        .with(&modulation_view::registered::FACES)
        .with(&amp_sim_view::AMP_SIM)
        .with(&amp_sim_view::NAM)
        .with(&amp_sim_view::CABINET)
}
