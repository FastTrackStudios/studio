//! What is at an address: the [`Catalogue`] service, and [`Resolution`],
//! an address described or kept with what it was last known as.
//!
//! Every holder of parameters answers for its own: a strip's fixed list
//! ([`strip::describe`](crate::strip::describe)), the plug-in host from a
//! plug-in's parameter list, a signal chain from its blocks' descriptions,
//! later the lighting and video systems. The engine's assembly joins them
//! into one. An envelope's range and typed entry come from here, never from
//! a list kept beside the envelope.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Address, Holder, Parameter, Unit};

/// Why nothing answers for an address. Not a fault: a plug-in that isn't
/// installed, a block replaced by one without that parameter, a lighting
/// control the show no longer has. What points at it is kept, unplayed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "unresolved", rename_all = "snake_case")]
pub enum Unresolved {
    #[error("nothing holds parameters there")]
    NoHolder,
    #[error("what's there has no such parameter")]
    NoParameter,
}

/// What a catalogue says of an address, as a view shows it: described, or
/// unresolved with the name and unit it had when it last was (so a lane
/// still reads "Cutoff (Hz), missing").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "resolution", rename_all = "snake_case")]
pub enum Resolution {
    Resolved(Parameter),
    Unresolved {
        why: Unresolved,
        #[serde(default)]
        last_name: Option<String>,
        #[serde(default)]
        last_unit: Option<Unit>,
    },
}

impl Resolution {
    /// What `catalogue` says of `address`, falling back on `last`, the
    /// description saved when the address last resolved.
    pub fn of(catalogue: &(impl Catalogue + ?Sized), address: &Address, last: Option<&Parameter>) -> Resolution {
        match catalogue.describe(address.clone()) {
            Ok(parameter) => Resolution::Resolved(parameter),
            Err(why) => Resolution::Unresolved {
                why,
                last_name: last.map(|parameter| parameter.name.clone()),
                last_unit: last.map(|parameter| parameter.unit.clone()),
            },
        }
    }

    /// The description, when it resolved.
    #[must_use]
    pub fn parameter(&self) -> Option<&Parameter> {
        match self {
            Resolution::Resolved(parameter) => Some(parameter),
            Resolution::Unresolved { .. } => None,
        }
    }
}

/// What parameters there are, and what each is. Read on the control side
/// (never inside `process`).
#[architect::service]
pub trait Catalogue {
    /// Every parameter `holder` has, in the order a menu lists them; none
    /// when nothing is there.
    fn list(&self, holder: Holder) -> Vec<Parameter>;

    /// The parameter at `address`, or why nothing answers for it.
    fn describe(&self, address: Address) -> Result<Parameter, Unresolved>;
}
