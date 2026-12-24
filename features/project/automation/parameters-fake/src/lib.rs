//! [`parameters::Catalogue`] in memory. A strip (a track, send, item, take
//! or the master) answers by its fixed list (`parameters::strip`); every
//! other holder (an effect slot, the project, the lighting or video system)
//! has what it was given ([`FakeCatalogue::hold`]), and can lose it again
//! ([`FakeCatalogue::release`]): a processor replaced, a plug-in missing. It
//! runs the catalogue's conformance tests.

use std::collections::BTreeMap;
use std::sync::Mutex;

use parameters::{Address, Catalogue, Holder, Parameter, Unresolved, strip};

/// A catalogue of whatever it was given, and every strip.
#[derive(Debug, Default)]
pub struct FakeCatalogue {
    held: Mutex<BTreeMap<Holder, Vec<Parameter>>>,
}

impl FakeCatalogue {
    pub fn new() -> FakeCatalogue {
        FakeCatalogue::default()
    }

    /// `holder` has `parameters` from now on, in this order (a processor
    /// loaded into a slot, a lighting show's controls).
    pub fn hold(&self, holder: Holder, parameters: Vec<Parameter>) {
        self.held
            .lock()
            .expect("no test panics holding the catalogue")
            .insert(holder, parameters);
    }

    /// `holder` has nothing from now on (its processor taken away).
    pub fn release(&self, holder: Holder) {
        self.held.lock().expect("no test panics holding the catalogue").remove(&holder);
    }
}

impl Catalogue for FakeCatalogue {
    fn list(&self, holder: Holder) -> Vec<Parameter> {
        let listed = strip::list(holder);
        if !listed.is_empty() {
            return listed;
        }
        self.held
            .lock()
            .expect("no test panics holding the catalogue")
            .get(&holder)
            .cloned()
            .unwrap_or_default()
    }

    fn describe(&self, address: Address) -> Result<Parameter, Unresolved> {
        if !strip::names(address.holder).is_empty() {
            return match &address.parameter {
                parameters::ParameterId::Name(name) => strip::describe(address.holder, name).ok_or(Unresolved::NoParameter),
                parameters::ParameterId::Number(_) => Err(Unresolved::NoParameter),
            };
        }
        let held = self.held.lock().expect("no test panics holding the catalogue");
        let parameters = held.get(&address.holder).ok_or(Unresolved::NoHolder)?;
        parameters
            .iter()
            .find(|parameter| parameter.id == address.parameter)
            .cloned()
            .ok_or(Unresolved::NoParameter)
    }
}

#[cfg(test)]
mod tests;
