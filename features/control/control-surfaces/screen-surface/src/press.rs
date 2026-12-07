//! What a press runs: a line as `studio do` takes it,
//! `playback.select_entry column=3 entry=2`, its `${…}` read first (a
//! fader's `${value}`, a record's `${each.column}`), made the
//! [`action_call::Call`] every front end makes. Whether the action exists
//! and takes those arguments is the host's to check (`actions::Action::from_call`).
//!
//! Two words of the surface's own, for its variables: `var.set <name> <value>`
//! and `var.toggle <name>` ([`Press::Variable`]).

use action_call::{Call, Value};

use crate::{
    SurfaceError,
    readings::{Reading, Readings},
    template::render,
};

/// A press, read.
#[derive(Debug, Clone, PartialEq)]
pub enum Press {
    /// An action of Studio's.
    Run(Call),
    /// One of the surface's variables set (`None`: turned the other way).
    Variable { name: String, to: Option<Reading> },
}

impl Press {
    /// `line` with `readings` (and a fader's or record's) read into it.
    pub fn read(line: &str, readings: &Readings) -> Result<Press, SurfaceError> {
        let line = render(line, readings);
        let mut words = split(&line).into_iter();
        let name = words.next().filter(|name| !name.is_empty()).ok_or(SurfaceError::NoAction)?;
        match name.as_str() {
            "var.set" => {
                let variable = words.next().ok_or(SurfaceError::NoAction)?;
                let to = words.next().map(|value| reading(&value));
                Ok(Press::Variable {
                    name: variable,
                    to: Some(to.unwrap_or(Reading::Bool(true))),
                })
            }
            "var.toggle" => Ok(Press::Variable {
                name: words.next().ok_or(SurfaceError::NoAction)?,
                to: None,
            }),
            _ => {
                let mut call = Call::new(name);
                for word in words {
                    let (field, value) = word
                        .split_once('=')
                        .ok_or_else(|| SurfaceError::BadArgument { word: word.clone() })?;
                    call = call.with(field, value_of(value));
                }
                Ok(Press::Run(call))
            }
        }
    }
}

/// Words split on spaces, a `"…"` one word.
fn split(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// An argument as `studio do` reads it: a bool, a number, else text.
fn value_of(text: &str) -> Value {
    match text {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        "null" => Value::Null,
        _ => text
            .parse::<u64>()
            .map(Value::Uint)
            .or_else(|_| text.parse::<i64>().map(Value::Int))
            .or_else(|_| text.parse::<f64>().map(Value::Float))
            .unwrap_or_else(|_| Value::Text(text.to_owned())),
    }
}

/// A variable's value as written: a bool, a number, else text.
pub fn reading(text: &str) -> Reading {
    match text {
        "true" => Reading::Bool(true),
        "false" => Reading::Bool(false),
        _ => text.parse().map_or_else(|_| Reading::Text(text.to_owned()), Reading::Number),
    }
}
