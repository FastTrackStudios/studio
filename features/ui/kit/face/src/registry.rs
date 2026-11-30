//! Which faces each processor has, and the one a chain view draws.

use dioxus::prelude::*;
use parameters::{Parameter, ParameterId};

use crate::form::FormFactor;
use crate::generic::GenericFace;

/// What a face is drawn from: the processor's parameters and values, what
/// it's called and whether it's on, and where a person's moves go.
#[derive(Props, Clone, PartialEq)]
pub struct FaceProps {
    /// The processor's parameters (its contract's `parameters()`, or what
    /// the plug-in host describes).
    pub parameters: Vec<Parameter>,
    /// Their plain values, in the same order; a missing one is its default.
    #[props(default)]
    pub values: Vec<f64>,
    /// The form factor it's drawn in.
    pub form: FormFactor,
    /// The name shown (the block's, its preset's).
    #[props(default)]
    pub name: String,
    #[props(default)]
    pub bypassed: bool,
    /// A control moved: which, and its new plain value.
    pub on_change: EventHandler<(ParameterId, f64)>,
    /// The on/off pressed: whether it's now bypassed.
    #[props(default)]
    pub on_bypass: Option<EventHandler<bool>>,
}

/// A face: draws a processor in one form factor.
pub type Render = fn(FaceProps) -> Element;

/// What a processor's `-view` crate declares: its processor's id (the
/// `plugin_host::PluginId` text a block names it by, `fts:reverb`) and the
/// face it has for each form factor it supports.
pub struct ProcessorFaces {
    pub processor: &'static str,
    pub faces: &'static [(FormFactor, Render)],
}

impl ProcessorFaces {
    /// The form factors it has a face for.
    pub fn forms(&self) -> impl Iterator<Item = FormFactor> + '_ {
        self.faces.iter().map(|(form, _)| *form)
    }

    /// Its face for `form`, if it has one.
    pub fn face(&self, form: FormFactor) -> Option<Render> {
        self.faces.iter().find(|(own, _)| *own == form).map(|(_, render)| *render)
    }
}

/// The face a registry gives for a processor and a form factor.
#[derive(Debug, Clone, Copy)]
pub enum Resolved {
    /// The processor's own.
    Own(Render),
    /// The generic face, from its parameters alone: a processor with no
    /// face of its own in that form factor, or none at all (a hosted
    /// plug-in).
    Generic,
}

/// Every processor's faces, as the assembly puts them together. The first
/// declaration of a processor wins.
#[derive(Clone, Default)]
pub struct Registry {
    sets: Vec<&'static ProcessorFaces>,
}

impl PartialEq for Registry {
    fn eq(&self, other: &Registry) -> bool {
        self.sets.len() == other.sets.len() && self.sets.iter().zip(&other.sets).all(|(a, b)| core::ptr::eq(*a, *b))
    }
}

impl Registry {
    pub fn new() -> Registry {
        Registry::default()
    }

    /// With `faces` declared.
    pub fn with(mut self, faces: &'static ProcessorFaces) -> Registry {
        self.sets.push(faces);
        self
    }

    fn declared(&self, processor: &str) -> Option<&'static ProcessorFaces> {
        self.sets.iter().copied().find(|set| set.processor == processor)
    }

    /// The face for `processor` in `form`.
    pub fn face(&self, processor: &str, form: FormFactor) -> Resolved {
        self.declared(processor).and_then(|set| set.face(form)).map_or(Resolved::Generic, Resolved::Own)
    }

    /// The form factors `processor` has a face of its own for.
    pub fn forms(&self, processor: &str) -> Vec<FormFactor> {
        self.declared(processor).map(|set| set.forms().collect()).unwrap_or_default()
    }
}

/// A processor drawn in a form factor: its own face, or the generic one.
#[component]
pub fn ProcessorFace(registry: Registry, processor: String, face: FaceProps) -> Element {
    match registry.face(&processor, face.form) {
        Resolved::Own(render) => render(face),
        Resolved::Generic => GenericFace(face),
    }
}
