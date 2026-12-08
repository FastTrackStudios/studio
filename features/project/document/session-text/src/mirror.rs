//! A contract value written as its serde form, field for field: for state
//! too deep to lay out by hand (an edit group's preset, settings and plan;
//! a lighting fixture's modes). Every field serde writes is written
//! (complete by construction), keys in one order (`group`, `list`, `track`,
//! `id`, `chan` and `name` first, then the rest by name), strings always quoted so they never read back as
//! numbers, numbers exactly, a field with no value (`None`) left out.
//! Read back through the type's own `Deserialize`.

use serde::de::DeserializeOwned;
use serde_json::{Map, Number, Value as Json};
use styx_tree::{Payload, ScalarKind, Value};

use crate::write::{number, quoted, text};

/// Keys written before the rest, in this order: what a line hangs on,
/// its id, its name.
const FIRST: [&str; 7] = ["owner", "group", "list", "track", "id", "chan", "name"];

/// `value`'s serde form, each number as its own type writes it: an `f32`
/// field's 0.1 is `0.1`, not the `f64` it widens to (0.10000000149011612),
/// and reads back as the same `f32`.
pub fn form(value: &impl serde::Serialize) -> Json {
    without_nulls(full_form(value))
}

/// The form with every field, a field with no value (`null`) too.
fn full_form(value: &impl serde::Serialize) -> Json {
    let text = serde_json::to_string(value).expect("our own values serialize");
    let mut at = 0;
    let form = parse(text.as_bytes(), &mut at);
    debug_assert_eq!(at, text.len(), "one value");
    form
}

/// The form without its fields that have no value, when the type reads
/// their absence the same; with them (written `@`) when it doesn't (a send
/// with no audio, whose absent `audio` reads as stereo).
pub fn exact_form<T: serde::Serialize + DeserializeOwned + PartialEq>(value: &T) -> Json {
    let short = form(value);
    if read::<T>(short.clone()).is_ok_and(|back| back == *value) {
        short
    } else {
        full_form(value)
    }
}

fn without_nulls(form: Json) -> Json {
    match form {
        Json::Object(fields) => Json::Object(
            fields
                .into_iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k, without_nulls(v)))
                .collect(),
        ),
        Json::Array(values) => Json::Array(values.into_iter().map(without_nulls).collect()),
        other => other,
    }
}

/// serde_json's own text read back, its numbers by Rust's exact parser
/// (serde_json's reader rounds some `f64`s to a neighbour).
fn parse(text: &[u8], at: &mut usize) -> Json {
    let start = *at;
    match text[start] {
        b'{' | b'[' => {
            let object = text[start] == b'{';
            *at += 1;
            let (mut fields, mut values) = (Map::new(), Vec::new());
            while text[*at] != b'}' && text[*at] != b']' {
                if object {
                    let Json::String(key) = parse(text, at) else {
                        unreachable!("a key is text")
                    };
                    *at += 1; // the colon
                    fields.insert(key, parse(text, at));
                } else {
                    values.push(parse(text, at));
                }
                if text[*at] == b',' {
                    *at += 1;
                }
            }
            *at += 1;
            if object { Json::Object(fields) } else { Json::Array(values) }
        }
        b'"' => {
            *at += 1;
            while text[*at] != b'"' {
                *at += if text[*at] == b'\\' { 2 } else { 1 };
            }
            *at += 1;
            serde_json::from_slice(&text[start..*at]).expect("serde_json reads its own text")
        }
        b't' | b'f' | b'n' => {
            let word = [
                (&b"true"[..], Json::Bool(true)),
                (b"false", Json::Bool(false)),
                (b"null", Json::Null),
            ]
            .into_iter()
            .find(|(word, _)| text[start..].starts_with(word))
            .expect("a JSON word");
            *at += word.0.len();
            word.1
        }
        _ => {
            while *at < text.len() && matches!(text[*at], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                *at += 1;
            }
            let number = std::str::from_utf8(&text[start..*at]).expect("digits");
            if let Ok(whole) = number.parse::<u64>() {
                Json::Number(whole.into())
            } else if let Ok(whole) = number.parse::<i64>() {
                Json::Number(whole.into())
            } else {
                number
                    .parse::<f64>()
                    .ok()
                    .and_then(Number::from_f64)
                    .map_or(Json::Null, Json::Number)
            }
        }
    }
}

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
            let mut keys: Vec<&String> = fields.keys().collect();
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

/// The first key `written` has that `back` (the value read, written again)
/// doesn't, and that isn't empty (a default the type leaves out): a key
/// the type doesn't have, which serde would pass over in silence.
pub fn unknown_key(written: &Json, back: &Json) -> Option<String> {
    let empty = |value: &Json| match value {
        Json::Null => true,
        Json::Bool(flag) => !flag,
        Json::Number(n) => n.as_f64() == Some(0.0),
        Json::String(s) => s.is_empty(),
        Json::Array(values) => values.is_empty(),
        Json::Object(fields) => fields.is_empty(),
    };
    match (written, back) {
        (Json::Object(written), Json::Object(back)) => written.iter().find_map(|(key, value)| match back.get(key) {
            None if !empty(value) => Some(key.clone()),
            None => None,
            Some(again) => unknown_key(value, again),
        }),
        (Json::Array(written), Json::Array(back)) => written.iter().zip(back).find_map(|(value, again)| unknown_key(value, again)),
        _ => None,
    }
}
