//! A block's parameter as a [`parameters::Address`]: what automation,
//! control surfaces, macros and snapshots point at.
//!
//! A chain sits on something that holds parameters (a track's strip, the
//! master, a slot hosting a Signal instance): that is the address's
//! [`Holder`]. Within it, a block's parameter is named
//! `<layer>|<block>|<parameter>` (`Main|rescue.gate|threshold`): a block id
//! is unique in its layer only, and block and parameter ids hold dots
//! (`tone.eq`, `band.7.freq`), so the separator is one no name may hold
//! ([`SEPARATOR`]; a name with it is refused). A strip's own parameters
//! (`volume`, `pan`) never hold it, so the two never meet.
//!
//! A hosted plug-in numbers its parameters ([`ParameterId::Number`]); a
//! block keeps a value by its parameter's key ([`parameter_key`]): a
//! name as it is, a number in decimal.

use alloc::format;
use alloc::string::{String, ToString};

use parameters::{Address, Holder, ParameterId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What separates the parts of a block parameter's name.
pub const SEPARATOR: char = '|';

/// One parameter of one block of a chain.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct BlockParameter {
    pub layer: String,
    pub block: String,
    /// Its key in the block ([`parameter_key`]).
    pub parameter: String,
}

impl BlockParameter {
    pub fn new(layer: impl Into<String>, block: impl Into<String>, parameter: &ParameterId) -> Self {
        Self {
            layer: layer.into(),
            block: block.into(),
            parameter: parameter_key(parameter),
        }
    }

    /// Its address, on the chain held by `holder`.
    #[must_use]
    pub fn address(&self, holder: Holder) -> Address {
        Address::new(
            holder,
            ParameterId::Name(format!("{}{SEPARATOR}{}{SEPARATOR}{}", self.layer, self.block, self.parameter)),
        )
    }

    /// The block parameter `address` names, if it names one.
    #[must_use]
    pub fn from_address(address: &Address) -> Option<Self> {
        let ParameterId::Name(name) = &address.parameter else {
            return None;
        };
        let mut parts = name.split(SEPARATOR);
        let (layer, block, parameter) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() || [layer, block, parameter].iter().any(|p| p.is_empty()) {
            return None;
        }
        Some(Self {
            layer: layer.to_string(),
            block: block.to_string(),
            parameter: parameter.to_string(),
        })
    }

    /// The parameter's id in its processor.
    #[must_use]
    pub fn parameter_id(&self) -> ParameterId {
        parameter_id(&self.parameter)
    }
}

/// The key a block keeps parameter `id`'s value under: a name as it is,
/// a number in decimal.
#[must_use]
pub fn parameter_key(id: &ParameterId) -> String {
    match id {
        ParameterId::Name(name) => name.clone(),
        ParameterId::Number(number) => number.to_string(),
    }
}

/// The parameter id a block's key stands for: all digits is a number (a
/// hosted plug-in's), anything else a name.
#[must_use]
pub fn parameter_id(key: &str) -> ParameterId {
    match key.parse::<u32>() {
        Ok(number) if !key.starts_with('+') && (key == "0" || !key.starts_with('0')) => ParameterId::Number(number),
        _ => ParameterId::Name(key.to_string()),
    }
}
