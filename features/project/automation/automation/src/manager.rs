//! The envelope manager (automation 10, #1120): everything that can be
//! automated on some holders, with what is automated, shown, armed,
//! bypassed or unresolved ([`manager`]), and the bulk actions on it
//! ([`Filter`] and the `*Envelopes` actions, `Automate`, `Unautomate`).

use alloc::vec::Vec;

use parameters::{Address, Catalogue, Holder, Parameter, Resolution};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{AutomationItems, Automation, Envelope, EnvelopeId};

/// One parameter, as the manager lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub address: Address,
    /// What's there: described, or unresolved with what it was.
    pub parameter: Resolution,
    pub envelope: Option<EnvelopeId>,
    pub points: usize,
    pub visible: bool,
    pub armed: bool,
    pub bypassed: bool,
    pub has_items: bool,
}

/// Every parameter `catalogue` lists on each of `holders`, in its order,
/// each with its envelope's state; then every envelope on those holders
/// whose parameter the catalogue no longer has (unresolved, with what it
/// was last known as: kept, never dropped).
pub fn manager(automation: &Automation, items: &AutomationItems, catalogue: &(impl Catalogue + ?Sized), holders: &[Holder]) -> Vec<Row> {
    let row = |address: Address, parameter: Resolution, envelope: Option<&Envelope>| Row {
        address,
        parameter,
        envelope: envelope.map(|envelope| envelope.id),
        points: envelope.map_or(0, |envelope| envelope.points.len()),
        visible: envelope.is_some_and(|envelope| envelope.visible),
        armed: envelope.is_some_and(|envelope| envelope.armed),
        bypassed: envelope.is_some_and(|envelope| envelope.bypassed),
        has_items: envelope.is_some_and(|envelope| items.on(envelope.id).next().is_some()),
    };
    let mut rows = Vec::new();
    for holder in holders {
        let listed: Vec<Parameter> = catalogue.list(*holder);
        for parameter in &listed {
            let address = Address::new(*holder, parameter.id.clone());
            let envelope = automation.on(&address);
            rows.push(row(address, Resolution::Resolved(parameter.clone()), envelope));
        }
        for envelope in automation.envelopes().iter().filter(|envelope| envelope.target.holder == *holder) {
            if listed.iter().any(|parameter| parameter.id == envelope.target.parameter) {
                continue;
            }
            let parameter = Resolution::of(catalogue, &envelope.target, None);
            rows.push(row(envelope.target.clone(), parameter, Some(envelope)));
        }
    }
    rows
}

/// Which envelopes a bulk action takes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    /// These.
    Ids(Vec<EnvelopeId>),
    /// Those with points or items.
    WithPoints,
    /// Those armed.
    Armed,
    /// Every one.
    All,
}

impl Filter {
    pub(crate) fn takes(&self, envelope: &Envelope) -> bool {
        match self {
            Filter::Ids(ids) => ids.contains(&envelope.id),
            Filter::WithPoints => !envelope.points.is_empty(),
            Filter::Armed => envelope.armed,
            Filter::All => true,
        }
    }
}
