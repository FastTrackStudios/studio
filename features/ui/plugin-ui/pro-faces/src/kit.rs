//! What every Pro is written with: the record of the controls it draws and
//! which parameter each writes ([`Sheet`]), and moves of a node.

use frame::document::proto::{NodeId, Transform};
use frame::surface::widgets::Builder;
use parameters::{Parameter, ParameterId};

use crate::ProControl;

/// The controls drawn so far, and the effect's parameters to draw them for.
pub struct Sheet {
    pub ns: &'static str,
    /// What its pictures read but nobody turns.
    pub views: Vec<crate::ProView>,
    pub parameters: Vec<Parameter>,
    pub controls: Vec<ProControl>,
}

impl Sheet {
    pub fn new(ns: &'static str, parameters: Vec<Parameter>) -> Sheet {
        Sheet {
            ns,
            parameters,
            controls: Vec::new(),
            views: Vec::new(),
        }
    }

    pub fn address(&self, id: &str) -> String {
        format!("{}/{id}", self.ns)
    }

    /// Parameter `id`, recorded as drawn.
    ///
    /// # Panics
    /// An id the effect hasn't got, or one drawn twice: the Pro is a literal.
    pub fn take(&mut self, id: &str) -> Parameter {
        let parameter = self
            .parameters
            .iter()
            .find(|p| matches!(&p.id, ParameterId::Name(n) if n == id))
            .unwrap_or_else(|| panic!("no parameter {id}"))
            .clone();
        assert!(!self.controls.iter().any(|c| c.id() == id), "{id} drawn twice");
        self.controls.push(ProControl {
            address: self.address(id),
            parameter: parameter.clone(),
            local: false,
            shown: None,
        });
        parameter
    }

    /// Parameter `id`, recorded as drawn by a component's control at
    /// `address` (under the namespace), which shows it as `shown` and
    /// writes it through `law` (Frame's manifest text; empty is `@same`).
    ///
    /// # Panics
    /// As [`Sheet::take`].
    pub fn map(&mut self, address: &str, id: &str, shown: Parameter, law: &str) {
        let parameter = self.take(id);
        let address = self.address(address);
        let last = self.controls.last_mut().expect("just taken");
        last.address = address;
        last.shown = Some((
            Parameter {
                name: parameter.name,
                ..shown
            },
            law.into(),
        ));
    }

    /// A view `<ns>/<name>` of parameter `param` through `law`, in `range`:
    /// what a picture reads; its address.
    pub fn view(&mut self, name: &str, param: &str, law: &str, range: (f64, f64)) -> String {
        let address = self.address(name);
        self.views.push(crate::ProView {
            address: address.clone(),
            param: param.to_string(),
            law: law.to_string(),
            range,
            synced: None,
            beats: false,
        });
        address
    }

    /// A view of time parameter `param` (as it is) that, while parameter
    /// `when` is at `is`, shows the length of note-value parameter `note`
    /// at the host's tempo instead.
    pub fn synced_view(&mut self, name: &str, param: &str, range: (f64, f64), (when, is, note): (&str, f64, &str)) -> String {
        let address = self.view(name, param, "@same", range);
        if let Some(view) = self.views.last_mut() {
            view.synced = Some((when.to_string(), is, note.to_string()));
        }
        address
    }

    /// [`Self::synced_view`] in quarter notes at the host's tempo, which a
    /// handle can move: it sets the time, or the note nearest to it.
    pub fn beats_view(&mut self, name: &str, param: &str, range: (f64, f64), synced: (&str, f64, &str)) -> String {
        let address = self.synced_view(name, param, range, synced);
        if let Some(view) = self.views.last_mut() {
            view.beats = true;
        }
        address
    }

    /// A view of the host's tempo ([`TEMPO`]), quarter notes a minute:
    /// what a picture's beat grid follows.
    pub fn tempo_view(&mut self) -> String {
        self.view("bpm_picture", TEMPO, "@same", (20.0, 400.0))
    }

    /// A control of the face's own, a choice of `labels`, recorded as drawn.
    pub fn local(&mut self, id: &str, name: &str, labels: &[&str]) -> Parameter {
        self.local_as(id, Parameter::choice(ParameterId::name(id), name, labels))
    }

    /// A control of the face's own, `parameter`, recorded as drawn.
    pub fn local_as(&mut self, id: &str, parameter: Parameter) -> Parameter {
        self.controls.push(ProControl {
            address: self.address(id),
            parameter: parameter.clone(),
            local: true,
            shown: None,
        });
        parameter
    }
}

/// Move node `id` so its top-left is at `(x, y)` in its parent.
pub fn move_to(b: &mut Builder<'_>, id: NodeId, x: f64, y: f64) {
    if let Some(n) = b.scene.node_mut(id) {
        n.transform = Transform::translate(x, y);
    }
}

/// Draw `id` over everything beside it.
pub fn to_front(b: &mut Builder<'_>, id: NodeId) {
    let Some(parent) = b.scene.node(id).and_then(|n| n.parent) else {
        return;
    };
    if let Some(n) = b.scene.node_mut(parent) {
        n.children.retain(|child| *child != id);
        n.children.push(id);
    }
}

/// The note values a synced time picks from, by index
/// (`dsp_core::time::MusicalTime::ALL`: each value straight, dotted and
/// triplet, from the whole note).
pub const NOTES: [&str; 21] = [
    "1/1", "1/1.", "1/1T", "1/2", "1/2.", "1/2T", "1/4", "1/4.", "1/4T", "1/8", "1/8.", "1/8T", "1/16", "1/16.", "1/16T", "1/32", "1/32.",
    "1/32T", "1/64", "1/64.", "1/64T",
];

/// The host's tempo as a view reads it (`effect_face::TEMPO`).
pub const TEMPO: &str = "@bpm";

/// The contract's parameter `id`, as it is.
pub fn contract(sheet: &Sheet, id: &str) -> Parameter {
    sheet
        .parameters
        .iter()
        .find(|p| matches!(&p.id, ParameterId::Name(name) if name == id))
        .unwrap_or_else(|| panic!("no parameter {id}"))
        .clone()
}

/// `@table` from a choice's positions to the same numbers, `0…count-1`.
pub fn table(count: usize) -> String {
    let values: Vec<String> = (0..count).map(|v| v.to_string()).collect();
    format!("@table{{values ({})}}", values.join(" "))
}
