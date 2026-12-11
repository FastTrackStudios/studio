//! The busk's looks by name (docs/ignition/concepts.md, "Looks"): what the
//! Console's Looks page lists and plays, read and written by an agent
//! without the desk's numbers.
//!
//! - `lighting.busk_looks`: the energy levels, and each desk look in the
//!   Console's order with its steps and what each recorded cell selects,
//!   columns and entries by name.
//! - `lighting.busk_look`: one look made, renamed, moved, given steps,
//!   recorded at an energy step and a focus (columns and entries by name),
//!   cleared, or removed: the desk's own look actions (`desk.add_look`,
//!   `desk.record_look_cell`…), each checked by the desk's rule first, as
//!   one undo step.

use architect_surface::{Class, Fault, Retry, Value};
use playback::{CellColumn, Column, ColumnId, Desk, DeskAction, EnergyStep, Focus, FxKind, Look, LookCell, LookId, Params};
use serde_json::json;

const OP: &str = "lighting.busk_look";

/// The desk's looks as the Console lists them.
pub(crate) fn looks(desk: &Desk) -> Value {
    json!({
        "energies": desk.energy_levels(),
        "looks": desk.looks.iter().enumerate().map(|(index, look)| view(desk, look, index)).collect::<Vec<_>>(),
        "next": "lighting_busk_look {look, cells: [{step, focus, columns: [{column, entries, level}]}]} records one; lighting_palettes {group} names a group's columns and entries",
    })
}

/// One look: its place, steps, cells (columns and entries by name) and
/// live FX changes.
fn view(desk: &Desk, look: &Look, index: usize) -> Value {
    let steps = desk.look_steps(look);
    let step_name = |id: u8| steps.iter().find(|s| s.id == id).map(|s| s.name.clone());
    let cells: Vec<Value> = look
        .cells
        .iter()
        .map(|cell| {
            let columns: Vec<Value> = cell
                .columns
                .iter()
                .map(|each| {
                    let column = desk.column(each.column);
                    let entries: Vec<Value> = each.live.iter().map(|id| column.and_then(|c| c.entry(*id)).map_or_else(|| json!(id.0), |e| json!(e.name))).collect();
                    json!({ "column": each.column.0, "name": column.map(|c| c.name.clone()), "entries": entries, "level": round(each.params.level) })
                })
                .collect();
            json!({ "step": step_name(cell.energy), "energy": cell.energy, "focus": cell.focus, "columns": columns })
        })
        .collect();
    json!({
        "look": look.id.0,
        "name": look.name,
        "index": index,
        "steps": steps.iter().map(|s| json!({ "id": s.id, "name": s.name, "at": round(s.at) })).collect::<Vec<_>>(),
        "cells": cells,
        "fx": look.fx,
    })
}

/// What `lighting.busk_look` asks, as the desk's look actions in order,
/// each checked on `desk` as it goes: the look made when it has no look of
/// `look`'s name, then renamed, given steps, its cells recorded and
/// cleared, its FX changed, moved; or removed. Answers the actions and the
/// look as it ends.
pub(crate) fn plan(desk: &Desk, args: &Value) -> Result<(Vec<DeskAction>, Value), Fault> {
    let name = args["look"]
        .as_str()
        .filter(|n| !n.trim().is_empty())
        .ok_or_else(|| Fault::bad_arguments(OP, "`look` is the look's name (made when the desk has none of that name)"))?;
    let mut desk = desk.clone();
    let mut actions = Vec::new();
    let mut run = |desk: &mut Desk, action: DeskAction| -> Result<(), Fault> {
        *desk = desk
            .apply(&action)
            .map_err(|why| Fault::refused(&why).with_see(["lighting.busk_looks"]))?;
        actions.push(action);
        Ok(())
    };
    let index = args["index"].as_u64().map(|i| usize::try_from(i).unwrap_or(usize::MAX));
    let made = desk.look_named(name).is_none();
    let id = match desk.look_named(name) {
        Some(look) => look.id,
        None => {
            if args["remove"] == true {
                return Err(not_found(&desk, name));
            }
            let id = LookId(desk.looks.iter().map(|l| l.id.0).max().map_or(1, |most| most + 1));
            run(
                &mut desk,
                DeskAction::AddLook {
                    look: Look::new(id, name),
                    index: index.unwrap_or(usize::MAX),
                },
            )?;
            id
        }
    };
    if args["remove"] == true {
        run(&mut desk, DeskAction::RemoveLook { look: id })?;
        return Ok((
            actions,
            json!({ "removed": name, "looks": desk.looks.iter().map(|l| l.name.clone()).collect::<Vec<_>>() }),
        ));
    }
    if let Some(rename) = args["rename"].as_str() {
        run(
            &mut desk,
            DeskAction::RenameLook {
                look: id,
                name: rename.to_owned(),
            },
        )?;
    }
    if let Some(steps) = args.get("steps").filter(|s| !s.is_null()) {
        let steps = new_steps(&desk, id, steps)?;
        run(&mut desk, DeskAction::SetLookSteps { look: id, steps })?;
    }
    for cell in args["cells"].as_array().into_iter().flatten() {
        let look = desk.look(id).cloned().ok_or_else(|| not_found(&desk, name))?;
        let (energy, focus) = place(&desk, &look, cell)?;
        let columns = cell["columns"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|each| cell_column(&desk, each))
            .collect::<Result<Vec<_>, _>>()?;
        if columns.is_empty() {
            return Err(Fault::bad_arguments(
                OP,
                "a cell's `columns` is a list of {column, entries, level}: what the cell selects (a column by its name or id, or by `group` and `family`)",
            ));
        }
        run(
            &mut desk,
            DeskAction::RecordLookCell {
                look: id,
                cell: LookCell { energy, focus, columns },
            },
        )?;
    }
    for cell in args["clear"].as_array().into_iter().flatten() {
        let look = desk.look(id).cloned().ok_or_else(|| not_found(&desk, name))?;
        let (energy, focus) = place(&desk, &look, cell)?;
        run(&mut desk, DeskAction::ClearLookCell { look: id, energy, focus })?;
    }
    for fx in args["fx"].as_array().into_iter().flatten() {
        let kind: FxKind = serde_json::from_value(fx["kind"].clone())
            .map_err(|_| Fault::bad_arguments(OP, "an `fx`'s kind is hit, build, fill, stop, final or swell"))?;
        let tags = |key: &str| {
            fx[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let (include, exclude) = (tags("include"), tags("exclude"));
        run(
            &mut desk,
            DeskAction::SetLookFx {
                look: id,
                kind,
                include,
                exclude,
            },
        )?;
    }
    if let Some(index) = index.filter(|_| !made) {
        // Moved: taken out and put back whole at `index`, cells and all.
        let look = desk.look(id).cloned().ok_or_else(|| not_found(&desk, name))?;
        run(&mut desk, DeskAction::RemoveLook { look: id })?;
        run(&mut desk, DeskAction::AddLook { look, index })?;
    }
    let at = desk.looks.iter().position(|l| l.id == id).unwrap_or_default();
    let look = &desk.looks[at];
    let mut answer = view(&desk, look, at);
    answer["made"] = json!(made);
    answer["looks"] = json!(desk.looks.iter().map(|l| l.name.clone()).collect::<Vec<_>>());
    Ok((actions, answer))
}

fn not_found(desk: &Desk, name: &str) -> Fault {
    let names: Vec<&str> = desk.looks.iter().map(|l| l.name.as_str()).collect();
    Fault::new(
        Class::NotFound,
        format!(
            "{OP}: the desk has no look {name}; its looks are: {}",
            if names.is_empty() { "none".to_owned() } else { names.join(", ") }
        ),
    )
    .with_see(["lighting.busk_looks"])
    .with_retry(Retry::AfterReading)
}

/// `[{name, at}]` as the look's steps: a step keeping its name keeps its
/// number (and its cells), a new one the lowest no step or cell holds.
fn new_steps(desk: &Desk, id: LookId, asked: &Value) -> Result<Vec<EnergyStep>, Fault> {
    let wrong = || {
        Fault::bad_arguments(
            OP,
            "`steps` is a list of {name, at} (at 0 to 1, the first at 0.2 or so: 0 is dark), calmest first; [] goes back to the desk's levels",
        )
    };
    let asked = asked.as_array().ok_or_else(wrong)?;
    let look = desk.look(id);
    let was = look.map(|look| desk.look_steps(look)).unwrap_or_default();
    // Numbers a new step may take: none a kept step or a recorded cell holds.
    let mut taken: Vec<u8> = look.map(|look| look.cells.iter().map(|c| c.energy).collect()).unwrap_or_default();
    taken.extend(
        asked
            .iter()
            .filter_map(|step| {
                was.iter()
                    .find(|s| step["name"].as_str().is_some_and(|n| s.name.eq_ignore_ascii_case(n)))
            })
            .map(|s| s.id),
    );
    asked
        .iter()
        .map(|step| {
            let name = step["name"].as_str().ok_or_else(wrong)?.to_owned();
            let at = step["at"].as_f64().ok_or_else(wrong)? as f32;
            let id = match was.iter().find(|s| s.name.eq_ignore_ascii_case(&name)) {
                Some(kept) => kept.id,
                None => {
                    let free = (0..=u8::MAX).find(|n| !taken.contains(n)).ok_or_else(wrong)?;
                    taken.push(free);
                    free
                }
            };
            Ok(EnergyStep { id, name, at })
        })
        .collect()
}

/// A cell's energy step (by name or number; none: the first) and focus
/// (none: all).
fn place(desk: &Desk, look: &Look, cell: &Value) -> Result<(u8, Focus), Fault> {
    let steps = desk.look_steps(look);
    let names = || {
        steps
            .iter()
            .map(|s| format!("{} ({})", s.name, s.id))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let energy = match &cell["step"] {
        Value::Null => steps.first().map(|s| s.id).unwrap_or_default(),
        Value::String(name) => steps
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))
            .map(|s| s.id)
            .ok_or_else(|| Fault::bad_arguments(OP, format!("{} has no step {name}; its steps are: {}", look.name, names())))?,
        Value::Number(n) => n
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .filter(|n| steps.iter().any(|s| s.id == *n))
            .ok_or_else(|| Fault::bad_arguments(OP, format!("{} has no step {n}; its steps are: {}", look.name, names())))?,
        _ => return Err(Fault::bad_arguments(OP, "a cell's `step` is a step's name or number")),
    };
    let focus = match &cell["focus"] {
        Value::Null => Focus::All,
        said => serde_json::from_value(Value::String(said.as_str().unwrap_or_default().to_lowercase()))
            .map_err(|_| Fault::bad_arguments(OP, "a cell's `focus` is dark, silhouette, ambient, lead or all"))?,
    };
    Ok((energy, focus))
}

/// One column of a cell: `column` (its name or id; or `group` and
/// `family`), `entries` (or `entry`) by name, `level` (0 to 1).
fn cell_column(desk: &Desk, asked: &Value) -> Result<CellColumn, Fault> {
    let column = column_of(desk, asked)?;
    let names: Vec<&str> = match (&asked["entries"], &asked["entry"]) {
        (Value::Array(many), _) => many.iter().filter_map(Value::as_str).collect(),
        (_, Value::String(one)) => vec![one.as_str()],
        _ => {
            return Err(Fault::bad_arguments(
                OP,
                format!("column {} ({}): `entries` names what it selects", column.id.0, column.name),
            ));
        }
    };
    let live = names
        .iter()
        .map(|name| {
            column
                .entries
                .iter()
                .find(|e| e.name.eq_ignore_ascii_case(name))
                .map(|e| e.id)
                .ok_or_else(|| {
                    let there: Vec<&str> = column.entries.iter().map(|e| e.name.as_str()).collect();
                    Fault::new(
                        Class::NotFound,
                        format!(
                            "{OP}: column {} ({}) has no entry {name}; its entries are: {}",
                            column.id.0,
                            column.name,
                            there.join(", ")
                        ),
                    )
                    .with_see(["lighting.palettes"])
                    .with_retry(Retry::AfterReading)
                })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let level = asked["level"].as_f64().unwrap_or(1.0) as f32;
    if !(0.0..=1.0).contains(&level) {
        return Err(Fault::bad_arguments(OP, "a column's `level` is 0 to 1"));
    }
    Ok(CellColumn {
        column: column.id,
        live,
        params: Params {
            level,
            ..Params::default()
        },
    })
}

/// A desk column by its id, its name, or its `group` and `family`.
fn column_of<'d>(desk: &'d Desk, asked: &Value) -> Result<&'d Column, Fault> {
    let found = match (&asked["column"], asked["group"].as_str()) {
        (Value::Number(id), _) => id
            .as_u64()
            .and_then(|id| u32::try_from(id).ok())
            .and_then(|id| desk.column(ColumnId(id))),
        (Value::String(name), _) => desk.columns.iter().find(|c| c.name.eq_ignore_ascii_case(name)),
        (Value::Null, Some(group)) => {
            let family = asked["family"].as_str().unwrap_or_default();
            desk.columns.iter().find(|c| {
                matches!(&c.target, Some(palette::Target::Group(g)) if g.eq_ignore_ascii_case(group))
                    && json!(c.family).as_str() == Some(family)
            })
        }
        _ => None,
    };
    found.ok_or_else(|| {
        let mut sample: Vec<String> = desk.columns.iter().take(40).map(|c| format!("{} {}", c.id.0, c.name)).collect();
        if desk.columns.len() > 40 {
            sample.push(format!("… {} in all", desk.columns.len()));
        }
        Fault::new(
            Class::NotFound,
            format!(
                "{OP}: no desk column {asked}; the desk's columns: {}",
                if sample.is_empty() {
                    "none (lighting_desk_from_rig makes a desk)".to_owned()
                } else {
                    sample.join(", ")
                }
            ),
        )
        .with_see(["lighting.palettes"])
        .with_retry(Retry::AfterReading)
    })
}

/// A level or a fader place as the reads give it, to three places.
fn round(value: f32) -> f64 {
    (f64::from(value) * 1000.0).round() / 1000.0
}
