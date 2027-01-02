//! The action table as it is published ([`published`]), and what a change
//! to it would break ([`breaks`]): every value a caller could send before
//! must still be taken, by the same name, and do no more than it did.
//!
//! Published is each action by contract: its effect, the permission it
//! needs, when it arrived, whether it's going away, and the schema of its
//! arguments, without the words (they change freely). The definitions a
//! contract's actions share are beside them, once.

use std::collections::BTreeSet;

use actions::{API_VERSION, Alias, CATALOG};
use serde_json::{Map, Value, json};

use crate::input_of;

/// The table as published now.
#[must_use]
pub fn published() -> Value {
    let mut contracts = Map::new();
    let mut schema = (String::new(), Value::Null);
    for entry in CATALOG {
        let contract = entry.name.contract;
        if schema.0 != contract {
            schema = (contract.to_owned(), serde_json::to_value((entry.schema)()).unwrap_or_default());
        }
        let (mut input, _) = input_of(&schema.1, entry.name.action);
        let definitions = input.as_object_mut().and_then(|fields| fields.remove("$defs"));
        without_words(&mut input);
        let mut action = json!({ "effect": entry.effect, "since": entry.since().to_string(), "input": input });
        if let Some(needs) = entry.needs {
            action["needs"] = json!(needs);
        }
        if let Some(going) = entry.deprecated() {
            action["deprecated"] = json!({ "since": going.since.to_string(), "use": going.replaced_by, "removed_in": going.removed_in });
        }
        let kept = contracts
            .entry(contract)
            .or_insert_with(|| json!({ "actions": {}, "definitions": {} }));
        kept["actions"][entry.name.action] = action;
        if let Some(Value::Object(definitions)) = definitions {
            for (name, mut definition) in definitions {
                without_words(&mut definition);
                kept["definitions"][name] = definition;
            }
        }
    }
    json!({ "version": API_VERSION.to_string(), "contracts": contracts })
}

/// Take out what a schema says to a person: it isn't what it accepts.
fn without_words(schema: &mut Value) {
    match schema {
        Value::Object(fields) => {
            for word in ["description", "title", "examples", "$schema"] {
                // A property may be called `title`: then it's a schema, not words.
                if fields.get(word).is_some_and(|value| !value.is_object()) {
                    fields.remove(word);
                }
            }
            fields.values_mut().for_each(without_words);
        }
        Value::Array(values) => values.iter_mut().for_each(without_words),
        _ => {}
    }
}

/// What in `now` would break a caller of `before` (both as [`published`]
/// writes them), each with what to do instead. An action gone is found
/// under its new name through `aliases`.
#[must_use]
pub fn breaks(before: &Value, now: &Value, aliases: &[Alias]) -> Vec<String> {
    let mut broken = Vec::new();
    for (name, old, old_definitions) in actions_of(before) {
        let alias = actions::alias_in(aliases, &name);
        let named = alias.map_or(name.as_str(), |alias| alias.new);
        let Some((_, new, new_definitions)) = find(now, named) else {
            broken.push(match alias {
                Some(alias) => format!("{name}: its alias names {}, which isn't an action", alias.new),
                None => format!("{name} is gone: if it was renamed, add its old name to `ALIASES`; if not, keep it and add it to `DEPRECATED` until the next major version"),
            });
            continue;
        };
        if rank(&new["effect"]) > rank(&old["effect"]) {
            broken.push(format!(
                "{name} {} now, and it {} before: that is another action's name",
                new["effect"], old["effect"]
            ));
        }
        if new["needs"] != old["needs"] && !new["needs"].is_null() {
            broken.push(format!("{name} needs the permission {} now, not {}", new["needs"], old["needs"]));
        }
        let mut check = Check {
            old: old_definitions,
            new: new_definitions,
            seen: BTreeSet::new(),
            broken: Vec::new(),
        };
        check.narrower(&name, &old["input"], &new["input"]);
        broken.extend(check.broken);
    }
    broken
}

/// What `now` has that `before` hasn't, which asks for a minor version.
#[must_use]
pub fn additions(before: &Value, now: &Value) -> Vec<String> {
    let mut added = Vec::new();
    for (name, new, _) in actions_of(now) {
        match find(before, &name) {
            None => added.push(format!("{name} is new")),
            Some((_, old, _)) => {
                let fields = |action: &Value| -> BTreeSet<String> {
                    action["input"]["properties"]
                        .as_object()
                        .map(|fields| fields.keys().cloned().collect())
                        .unwrap_or_default()
                };
                added.extend(fields(new).difference(&fields(old)).map(|field| format!("{name} takes `{field}`")));
            }
        }
    }
    added
}

/// Every action of a published table: its full name, itself, and its
/// contract's definitions.
fn actions_of(table: &Value) -> impl Iterator<Item = (String, &Value, &Value)> {
    let contracts = table["contracts"].as_object().into_iter().flatten();
    contracts.flat_map(|(contract, held)| {
        let actions = held["actions"].as_object().into_iter().flatten();
        actions.map(move |(action, value)| (format!("{contract}.{action}"), value, &held["definitions"]))
    })
}

fn find<'t>(table: &'t Value, name: &str) -> Option<(String, &'t Value, &'t Value)> {
    let (contract, action) = name.split_once('.')?;
    let held = table["contracts"].get(contract)?;
    Some((name.to_owned(), held["actions"].get(action)?, &held["definitions"]))
}

/// How much an effect does, to compare.
fn rank(effect: &Value) -> u8 {
    match effect.as_str() {
        Some("reads") => 0,
        Some("changes") => 1,
        _ => 2,
    }
}

/// One action's arguments compared.
struct Check<'t> {
    old: &'t Value,
    new: &'t Value,
    /// The pairs of definitions compared already (one may hold itself).
    seen: BTreeSet<(String, String)>,
    broken: Vec<String>,
}

/// The definition a schema points at.
fn reference(schema: &Value) -> Option<&str> {
    schema.get("$ref")?.as_str()?.strip_prefix("#/$defs/")
}

/// Whether a schema takes anything at all.
fn takes_anything(schema: &Value) -> bool {
    match schema {
        Value::Bool(yes) => *yes,
        Value::Object(fields) => fields.keys().all(|key| matches!(key.as_str(), "default" | "format")),
        _ => false,
    }
}

fn types(schema: &Value) -> Option<Vec<&str>> {
    match schema.get("type")? {
        Value::String(one) => Some(vec![one]),
        Value::Array(many) => Some(many.iter().filter_map(Value::as_str).collect()),
        _ => None,
    }
}

/// The values a schema lists, when it lists them.
fn listed(schema: &Value) -> Option<Vec<&Value>> {
    match (schema.get("const"), schema.get("enum").and_then(Value::as_array)) {
        (Some(one), _) => Some(vec![one]),
        (None, Some(many)) => Some(many.iter().collect()),
        (None, None) => None,
    }
}

fn choices(schema: &Value) -> Option<&Vec<Value>> {
    schema.get("oneOf").or_else(|| schema.get("anyOf"))?.as_array()
}

impl Check<'_> {
    /// Note every way `new` takes less than `old` did, at `path`.
    fn narrower(&mut self, path: &str, old: &Value, new: &Value) {
        if takes_anything(new) {
            return;
        }
        let (old, new) = match (reference(old), reference(new)) {
            (None, None) => (old, new),
            (was, is) => {
                let pair = (format!("{}{old}", was.unwrap_or("=")), format!("{}{new}", is.unwrap_or("=")));
                if !self.seen.insert(pair) {
                    return;
                }
                let (before, now) = (self.old, self.new);
                (was.map_or(old, |name| &before[name]), is.map_or(new, |name| &now[name]))
            }
        };
        if reference(old).is_some() || reference(new).is_some() {
            return self.narrower(path, old, new);
        }
        // By name, too: a definition that is anything (`action_call::Value`).
        if takes_anything(new) {
            return;
        }
        if takes_anything(old) {
            self.broken.push(format!("{path} took anything, and takes less now"));
            return;
        }
        // Each way it could be written before must be one of the ways now.
        match (choices(old), choices(new)) {
            (Some(ways), Some(_)) => {
                for way in ways {
                    self.one_of(path, way, new);
                }
            }
            (Some(ways), None) => {
                for way in ways {
                    self.narrower(path, way, new);
                }
            }
            (None, Some(_)) => {
                for way in ways(old) {
                    self.one_of(path, &way, new);
                }
            }
            (None, None) => self.plain(path, old, new),
        }
    }

    /// `old` must be taken whole by one of `new`'s choices.
    fn one_of(&mut self, path: &str, old: &Value, new: &Value) {
        let mut nearest: Option<Vec<String>> = None;
        for way in choices(new).into_iter().flatten() {
            let mut trial = Check {
                old: self.old,
                new: self.new,
                seen: self.seen.clone(),
                broken: Vec::new(),
            };
            trial.narrower(path, old, way);
            if trial.broken.is_empty() {
                return;
            }
            if nearest.as_ref().is_none_or(|nearest| trial.broken.len() < nearest.len()) {
                nearest = Some(trial.broken);
            }
        }
        self.broken.push(match (listed_tag(old), nearest) {
            (Some(tag), _) if !choices(new).into_iter().flatten().any(|way| listed_tag(way).as_ref() == Some(&tag)) => {
                format!("{path} can't be {tag} any more")
            }
            (_, Some(nearest)) => nearest.join("; "),
            _ => format!("{path} can't be written as it was"),
        });
    }

    fn plain(&mut self, path: &str, old: &Value, new: &Value) {
        if let Some(now) = listed(new) {
            match listed(old) {
                Some(before) => self.broken.extend(
                    before
                        .iter()
                        .filter(|value| !now.contains(value))
                        .map(|value| format!("{path} can't be {value} any more")),
                ),
                None => self.broken.push(format!(
                    "{path} took any value of its type, and takes {} now",
                    now.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
                )),
            }
        }
        if let Some(now) = types(new) {
            match types(old) {
                Some(before) => {
                    let taken = |kind: &str| now.contains(&kind) || (kind == "integer" && now.contains(&"number"));
                    let gone: Vec<&str> = before.into_iter().filter(|kind| !taken(kind)).collect();
                    if !gone.is_empty() {
                        self.broken
                            .push(format!("{path} was {}, and is {} now", gone.join(" or "), now.join(" or ")));
                        return;
                    }
                }
                None if listed(old).is_none() => self.broken.push(format!("{path} is {} only now", now.join(" or "))),
                None => {}
            }
        }
        self.ranges(path, old, new);
        self.fields(path, old, new);
        // A list's members, and a map's.
        for (key, what) in [("items", "each of"), ("additionalProperties", "each value of")] {
            if let (Some(was), Some(is)) = (old.get(key).filter(|was| **was != Value::Bool(false)), new.get(key)) {
                self.narrower(&format!("{what} {path}"), was, is);
            }
        }
        if let (Some(was), Some(is)) = (
            old.get("prefixItems").and_then(Value::as_array),
            new.get("prefixItems").and_then(Value::as_array),
        ) {
            for (n, (was, is)) in was.iter().zip(is).enumerate() {
                self.narrower(&format!("{path}[{n}]"), was, is);
            }
        }
        if let (Some(was), Some(is)) = (
            old.get("allOf").and_then(Value::as_array),
            new.get("allOf").and_then(Value::as_array),
        ) {
            for (was, is) in was.iter().zip(is) {
                self.narrower(path, was, is);
            }
        }
    }

    fn ranges(&mut self, path: &str, old: &Value, new: &Value) {
        let at = |schema: &Value, key: &str| schema.get(key).and_then(Value::as_f64);
        for key in ["minimum", "exclusiveMinimum", "minLength", "minItems"] {
            if let Some(now) = at(new, key)
                && at(old, key).is_none_or(|before| before < now)
            {
                self.broken.push(format!("{path} is at least {now} now ({key})"));
            }
        }
        for key in ["maximum", "exclusiveMaximum", "maxLength", "maxItems"] {
            if let Some(now) = at(new, key)
                && at(old, key).is_none_or(|before| before > now)
            {
                self.broken.push(format!("{path} is at most {now} now ({key})"));
            }
        }
        if let Some(now) = new.get("pattern")
            && old.get("pattern") != Some(now)
        {
            self.broken.push(format!("{path} must read as {now} now"));
        }
    }

    fn fields(&mut self, path: &str, old: &Value, new: &Value) {
        let none = &Value::Null;
        let (before, now) = (old.get("properties").unwrap_or(none), new.get("properties").unwrap_or(none));
        for (field, was) in before.as_object().into_iter().flatten() {
            match now.get(field) {
                Some(is) => self.narrower(&format!("{path}'s `{field}`"), was, is),
                None if new.get("additionalProperties").is_some_and(|more| *more != Value::Bool(false)) => {}
                None => self.broken.push(format!(
                    "{path} has no `{field}` any more: keep it, and leave it out of what's shown"
                )),
            }
        }
        for field in required(new).difference(&required(old)) {
            self.broken.push(format!("{path} needs `{field}` now: give it a default"));
        }
    }
}

fn required(schema: &Value) -> BTreeSet<&str> {
    schema
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// A schema that isn't a choice as the ways it can be met, each alone: one
/// value of those it lists, one type of those it takes.
fn ways(schema: &Value) -> Vec<Value> {
    if let Some(values) = listed(schema).filter(|values| values.len() > 1) {
        return values.into_iter().map(|value| json!({ "const": value })).collect();
    }
    match types(schema) {
        Some(kinds) if kinds.len() > 1 => kinds
            .into_iter()
            .map(|kind| {
                let mut one = schema.clone();
                one["type"] = json!(kind);
                one
            })
            .collect(),
        _ => vec![schema.clone()],
    }
}

/// Which variant of a tagged choice a schema is: its one constant field.
fn listed_tag(schema: &Value) -> Option<String> {
    if let Some(values) = listed(schema) {
        return (values.len() == 1).then(|| values[0].to_string());
    }
    let fields = schema.get("properties")?.as_object()?;
    fields
        .iter()
        .find_map(|(name, field)| field.get("const").map(|tag| format!("{{{name:?}: {tag}}}")))
}

/// A published table as its file has it: an action or a definition a line,
/// so a change to one is one line of a diff.
#[must_use]
pub fn written(table: &Value) -> String {
    let mut out = format!("{{\n\"version\": {},\n\"contracts\": {{", table["version"]);
    for (n, (contract, held)) in table["contracts"].as_object().into_iter().flatten().enumerate() {
        out += &format!("{}\n{contract:?}: {{", if n == 0 { "" } else { "," });
        for (part, comma) in [("actions", ","), ("definitions", "")] {
            let lines = held[part].as_object().into_iter().flatten();
            let lines: Vec<String> = lines.map(|(name, value)| format!("  {name:?}: {value}")).collect();
            let lines = if lines.is_empty() {
                String::new()
            } else {
                format!("\n{}\n ", lines.join(",\n"))
            };
            out += &format!("\n {part:?}: {{{lines}}}{comma}");
        }
        out += "\n}";
    }
    out + "\n}\n}\n"
}

/// What an action does in a sentence: its description's first.
pub(crate) fn sentence(description: &str) -> String {
    let words = description
        .split("\n\n")
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    match words.find(". ") {
        Some(end) => words[..=end].to_owned(),
        None => words,
    }
}

/// The table as a page a person or an agent reads: `docs/api/ACTIONS.md`.
#[must_use]
pub fn page() -> String {
    use std::fmt::Write as _;

    let mut page = format!(
        "# Every action, version {API_VERSION}\n\nWritten from the action table by `UPDATE_API=1 cargo test -p action-surface --lib api` with \
         [`reference/api/actions.json`](../../reference/api/actions.json), which has each one's arguments. An action's name is `contract.action`; the \
         rule for what may change under it is in `features/control/actions/actions/src/api.rs`. `describe` (MCP) gives one's whole schema.\n"
    );
    let ops = crate::ops(true);
    let mut contract = "";
    for (entry, op) in CATALOG.iter().zip(&ops) {
        if entry.name.contract != contract {
            contract = entry.name.contract;
            let _ = write!(
                page,
                "\n## {contract}\n\n| action | does | effect | takes | since |\n|---|---|---|---|---|\n"
            );
        }
        let needs: Vec<&str> = op.input["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let takes: Vec<String> = op.input["properties"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(field, _)| {
                if needs.contains(&field.as_str()) {
                    format!("`{field}`")
                } else {
                    format!("`{field}`?")
                }
            })
            .collect();
        let going = entry
            .deprecated()
            .map_or_else(String::new, |going| format!(" (gone in {})", going.removed_in));
        let effect = match entry.effect {
            actions::Effect::Reads => "reads",
            actions::Effect::Changes => "changes",
            actions::Effect::Destroys => "destroys",
        };
        let does = sentence(&op.description).replace('|', "\\|");
        let _ = writeln!(
            page,
            "| `{}` | {does} | {effect} | {} | {}{going} |",
            entry.name.action,
            takes.join(", "),
            entry.since()
        );
    }
    page
}

#[cfg(test)]
mod tests;
