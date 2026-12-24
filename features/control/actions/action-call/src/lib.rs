//! An action named but not yet understood: its name and its arguments, as
//! any front end has it before the action is checked. A key binding holds
//! one, a control surface's button holds one, a line of the command line
//! and an MCP tool call are one.
//!
//! - [`Call`]: a name (`mixer.set_volume`, or the bare `set_volume`) and
//!   its arguments. As JSON it's the action as every front end sends it:
//!   `{"action": "mixer.set_volume", "id": 2, "gain": 0.5}`.
//! - [`Value`]: an argument, any JSON-like value, kept without a format
//!   crate so contracts can hold one. It's also a serde `Deserializer`,
//!   so `actions` turns a call into a contract's action with that
//!   contract's own `Deserialize`.
//! - [`Name`]: a name split into its contract and its action.
//!
//! Which names exist, and what each does, is `actions`'. This crate is
//! below it so that the contracts `actions` gathers (key bindings, control
//! surfaces) can name an action without depending on every other contract.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod value;

use alloc::{
    borrow::ToOwned,
    collections::BTreeMap,
    string::{String, ToString},
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use self::value::ValueError;

/// An argument: any JSON-like value.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    /// A whole number below zero.
    Int(i64),
    /// A whole number from zero.
    Uint(u64),
    Float(f64),
    Text(String),
    List(alloc::vec::Vec<Value>),
    Map(BTreeMap<String, Value>),
}

/// An action's name and arguments, before it's checked.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Call {
    /// `contract.action` or a bare `action`.
    pub name: String,
    pub args: BTreeMap<String, Value>,
}

/// The field a call's name travels in.
pub const ACTION: &str = "action";
/// The field an action's contract may travel in apart from its name:
/// `{"contract": "mixer", "action": "set_volume"}`, how an action is written back.
pub const CONTRACT: &str = "contract";

impl Call {
    /// A call of `name` with no arguments.
    pub fn new(name: impl Into<String>) -> Call {
        Call {
            name: name.into(),
            args: BTreeMap::new(),
        }
    }

    /// The call with one more argument.
    pub fn with(mut self, name: &str, value: Value) -> Call {
        self.args.insert(name.to_owned(), value);
        self
    }

    /// A call from the object every front end sends: `action` its name
    /// (`contract`, when given, before it), every other field an argument.
    pub fn from_value(value: Value) -> Result<Call, CallError> {
        let Value::Map(mut fields) = value else {
            return Err(CallError::NotAnObject);
        };
        let name = match fields.remove(ACTION) {
            Some(Value::Text(name)) => name,
            Some(_) | None => return Err(CallError::NoName),
        };
        let name = match fields.remove(CONTRACT) {
            Some(Value::Text(contract)) if !name.contains('.') => {
                let mut whole = contract;
                whole.push('.');
                whole.push_str(&name);
                whole
            }
            Some(_) | None => name,
        };
        if name.trim().is_empty() {
            return Err(CallError::NoName);
        }
        Ok(Call { name, args: fields })
    }

    /// The call as the object every front end sends.
    pub fn to_value(&self) -> Value {
        let mut fields = self.args.clone();
        fields.insert(ACTION.to_owned(), Value::Text(self.name.clone()));
        Value::Map(fields)
    }

    /// The name, split.
    pub fn parsed_name(&self) -> Name<'_> {
        Name::parse(&self.name)
    }
}

/// A name, split into its contract (when given) and its action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Name<'a> {
    pub contract: Option<&'a str>,
    pub action: &'a str,
}

impl<'a> Name<'a> {
    /// `mixer.set_volume` is the mixer's `set_volume`; `set_volume` names
    /// no contract.
    pub fn parse(name: &'a str) -> Name<'a> {
        match name.split_once('.') {
            Some((contract, action)) => Name {
                contract: Some(contract),
                action,
            },
            None => Name {
                contract: None,
                action: name,
            },
        }
    }
}

/// Why something isn't a call.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum CallError {
    #[error("an action is an object, like {{\"action\": \"play\"}}")]
    NotAnObject,
    #[error("an action needs its name, in \"action\"")]
    NoName,
}

impl Serialize for Call {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_value().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Call {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Call, D::Error> {
        Call::from_value(Value::deserialize(deserializer)?).map_err(|why| serde::de::Error::custom(why.to_string()))
    }
}

impl JsonSchema for Call {
    fn schema_name() -> alloc::borrow::Cow<'static, str> {
        "Call".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "An action: its name in `action` (`mixer.set_volume`, or `set_volume`), its arguments beside it.",
            "properties": { "action": { "type": "string" } },
            "required": ["action"]
        })
    }
}

impl JsonSchema for Value {
    fn schema_name() -> alloc::borrow::Cow<'static, str> {
        "Value".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!(true)
    }
}

#[cfg(test)]
mod tests;
