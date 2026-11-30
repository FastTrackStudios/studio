//! A contract value written as its serde form, field for field: for state
//! too deep to lay out by hand (an edit group's preset, settings and plan;
//! a lighting fixture's modes). Every field serde writes is written
//! (complete by construction), keys in one order (`group` and `id` first,
//! then the rest by name), strings always quoted so they never read back as
//! numbers, numbers exactly, a field with no value (`None`) left out.
//! Read back through the type's own `Deserialize`.

use serde::de::DeserializeOwned;
use serde_json::{Map, Number, Value as Json};
use styx_tree::{Payload, ScalarKind, Value};

use crate::write::{number, quoted, text};

/// Keys written before the rest, in this order.
const FIRST: [&str; 2] = ["group", "id"];

/// A serde form (an object, usually) as one Styx value.
pub fn json(value: &Json) -> String {
    match value {
        Json::Null => "@".into(),
        Json::Bool(flag) => if *flag { "true" } else { "false" }.into(),
        Json::Number(n) => match (n.as_u64(), n.as_i64(), n.as_f64()) {
            (Some(whole), _, _) if !n.is_f64() => whole.to_string(),
            (_, Some(whole), _) if !n.is_f64() => whole.to_string(),
            (_, _, Some(float)) => number(float),
            _ => unreachable!("a JSON number is a whole number or a float"),
        },
        Json::String(s) => quoted(s),
        Json::Array(values) => format!("({})", values.iter().map(json).collect::<Vec<_>>().join(" ")),
        Json::Object(fields) => {
            let mut keys: Vec<&String> = fields.keys().filter(|key| !fields[*key].is_null()).collect();
            keys.sort_by_key(|key| (FIRST.iter().position(|first| first == key).unwrap_or(FIRST.len()), key.as_str()));
            let parts: Vec<String> = keys
                .into_iter()
                .map(|key| format!("{} {}", text(key), json(&fields[key])))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// Why a mirrored value didn't read.
pub enum Unread<'v> {
    /// This part of the text isn't a value the mirror writes.
    Here(&'v Value, &'static str),
    /// It read, but the type refused it, saying why.
    Refused(String),
}

/// A Styx value back to its serde form.
pub fn to_json(value: &Value) -> Result<Json, Unread<'_>> {
    match (&value.tag, &value.payload) {
        (None, None) => Ok(Json::Null),
        (None, Some(Payload::Scalar(scalar))) => match scalar.kind {
            ScalarKind::Quoted | ScalarKind::Raw | ScalarKind::Heredoc => Ok(Json::String(scalar.text.clone())),
            ScalarKind::Bare => match scalar.text.as_str() {
                "true" => Ok(Json::Bool(true)),
                "false" => Ok(Json::Bool(false)),
                word => {
                    if let Ok(whole) = word.parse::<u64>() {
                        Ok(Json::Number(whole.into()))
                    } else if let Ok(whole) = word.parse::<i64>() {
                        Ok(Json::Number(whole.into()))
                    } else {
                        word.parse::<f64>()
                            .ok()
                            .and_then(Number::from_f64)
                            .map(Json::Number)
                            .ok_or(Unread::Here(value, "a number, true, false, or quoted text"))
                    }
                }
            },
        },
        (None, Some(Payload::Sequence(sequence))) => sequence.items.iter().map(to_json).collect::<Result<Vec<_>, _>>().map(Json::Array),
        (None, Some(Payload::Object(object))) => {
            let mut fields = Map::new();
            for entry in &object.entries {
                let Some(Payload::Scalar(key)) = &entry.key.payload else {
                    return Err(Unread::Here(&entry.key, "a field name"));
                };
                fields.insert(key.text.clone(), to_json(&entry.value)?);
            }
            Ok(Json::Object(fields))
        }
        (Some(_), _) => Err(Unread::Here(value, "a value without a tag")),
    }
}

/// A serde form read as `T`, through `T`'s own rules.
pub fn read<T: DeserializeOwned>(form: Json) -> Result<T, Unread<'static>> {
    serde_json::from_value(form).map_err(|why| Unread::Refused(why.to_string()))
}
