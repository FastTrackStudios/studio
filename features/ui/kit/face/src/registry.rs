//! Which faces each processor has, and the one a chain view draws.

use dioxus::prelude::*;
use parameters::{Parameter, ParameterId};

use crate::generic::GenericFace;
use face_form::FormFactor;

/// Parameter edits and editor state applied together in one undo step.
pub type PanelChange = (Vec<(ParameterId, f64)>, Option<String>);

/// A slot's saved editor state and a single undoable change to its controls.
#[derive(Clone, PartialEq)]
pub struct PanelSession {
    pub slot: String,
    pub state: Option<String>,
    pub apply: EventHandler<PanelChange>,
}

/// What a face is drawn from: the processor's parameters and values, what
/// it's called and whether it's on, and where a person's moves go.
#[derive(Props, Clone, PartialEq)]
pub struct FaceProps {
    #[props(default)]
    pub session: Option<PanelSession>,
    /// The processor's parameters (its contract's `parameters()`, or what
    /// the plug-in host describes).
    pub parameters: Vec<Parameter>,
    /// Their plain values, in the same order; a missing one is its default.
    #[props(default)]
    pub values: Vec<f64>,
    /// The form factor it's drawn in.
    pub form: FormFactor,
    /// The name shown (the block's, its preset's): also what an amp's or a
    /// pedal's face is chosen by (its capture's or preset's name).
    #[props(default)]
    pub name: String,
    /// The processor drawn (`fts:comp`): what a face shared by several
    /// processors (a picture of the right one) draws by.
    #[props(default)]
    pub processor: String,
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
    /// Faces chosen by the block's name as well (the second key): an amp
    /// face is a particular amp, a pedal face a particular pedal, matched
    /// by the capture's or preset's name (a word of it, any case). Each:
    /// the name's key, the form, the face.
    pub named: &'static [(&'static str, FormFactor, Render)],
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

    /// Its face for a block named `name` in `form`: a named one whose key
    /// the name holds, else its face for the form.
    pub fn face_named(&self, name: &str, form: FormFactor) -> Option<Render> {
        let name = name.to_lowercase();
        self.named
            .iter()
            .find(|(key, own, _)| *own == form && name.contains(&key.to_lowercase()))
            .map(|(_, _, render)| *render)
            .or_else(|| self.face(form))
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
        self.declared(processor)
            .and_then(|set| set.face(form))
            .map_or(Resolved::Generic, Resolved::Own)
    }

    /// The face for a block of `processor` named `name` in `form` (a
    /// named face first: an amp's, a pedal's).
    pub fn face_for(&self, processor: &str, name: &str, form: FormFactor) -> Resolved {
        self.declared(processor)
            .and_then(|set| set.face_named(name, form))
            .map_or(Resolved::Generic, Resolved::Own)
    }

    /// Every declaration, in order.
    pub fn declared_all(&self) -> impl Iterator<Item = &'static ProcessorFaces> + '_ {
        self.sets.iter().copied()
    }

    /// The form factors `processor` has a face of its own for.
    pub fn forms(&self, processor: &str) -> Vec<FormFactor> {
        self.declared(processor).map(|set| set.forms().collect()).unwrap_or_default()
    }
}

/// A processor drawn in a form factor: its own face, or the generic one.
#[component]
pub fn ProcessorFace(registry: Registry, processor: String, face: FaceProps) -> Element {
    let face = FaceProps {
        processor: processor.clone(),
        ..face
    };
    match registry.face_for(&processor, &face.name, face.form) {
        Resolved::Own(render) => render(face),
        Resolved::Generic => GenericFace(face),
    }
}
