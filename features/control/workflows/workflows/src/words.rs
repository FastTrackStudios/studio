//! A workflow in words, all from its folder: the prompt an agent is given,
//! the skill its own tooling can load, and the page of the docs.

use std::fmt::Write as _;

use crate::{Arg, Workflow};

/// The part of `guide` under the heading `step`, without the heading.
#[must_use]
pub fn section<'a>(guide: &'a str, step: &str) -> &'a str {
    let mut from = None;
    let mut at = 0;
    for line in guide.split_inclusive('\n') {
        let heading = line.strip_prefix("## ").map(str::trim);
        match (heading, from) {
            (Some(_), Some(from)) => return guide[from..at].trim(),
            (Some(name), None) if name == step => from = Some(at + line.len()),
            _ => {}
        }
        at += line.len();
    }
    from.map_or("", |from| guide[from..].trim())
}

/// What `guide` says before its first step.
#[must_use]
pub fn opening(guide: &str) -> &str {
    let end = if guide.starts_with("## ") { Some(0) } else { guide.find("\n## ") };
    guide[..end.unwrap_or(guide.len())].trim()
}

fn tool(op: &str) -> String {
    op.replace('.', "_")
}

/// The prompt for a run, its arguments as `{{name}}`.
#[must_use]
pub fn prompt(workflow: &Workflow) -> String {
    let told: Vec<String> = workflow
        .args
        .iter()
        .map(|arg| format!("{}: {{{{{}}}}}", arg.name, arg.name))
        .collect();
    let mut out = format!(
        "{}\n\n{}\n\nTools: tools {{sets: [{}]}}. Begin with {} {{name: \"{}\", args: {{{}}}}} (leave out what isn't said). \
It answers the first step with its guide; do it, then {} {{run, step}}. That is refused, saying what it read, until the step's check holds, \
and answers the next step. {} {{run}} says where a run is, tomorrow too; {} {{run, restore: true}} puts the song back as it was. The steps:\n",
        workflow.says,
        opening(&workflow.guide),
        ["workflow"]
            .into_iter()
            .chain(workflow.sets.iter().map(String::as_str))
            .map(|set| format!("\"{set}\""))
            .collect::<Vec<_>>()
            .join(", "),
        tool("workflow.begin"),
        workflow.name,
        told.join(", "),
        tool("workflow.step_done"),
        tool("workflow.status"),
        tool("workflow.abandon"),
    );
    for (n, step) in workflow.steps.iter().enumerate() {
        let _ = writeln!(out, "{}. {}: {}", n + 1, step.name, step.goal);
    }
    out
}

fn args(args: &[Arg]) -> String {
    args.iter().fold(String::new(), |mut out, arg| {
        let default = arg
            .default
            .as_ref()
            .map_or_else(|| " (needed)".into(), |default| format!(" (`{default}`)"));
        let _ = writeln!(out, "- `{}`{default}: {}", arg.name, arg.says);
        out
    })
}

/// The whole of it for an agent's own tooling: a `SKILL.md`.
#[must_use]
pub fn skill(workflow: &Workflow) -> String {
    let quoted = serde_json::Value::String(workflow.says.clone());
    format!("---\nname: {}\ndescription: {quoted}\n---\n\n{}", workflow.name, body(workflow))
}

/// The page of the docs.
#[must_use]
pub fn page(workflow: &Workflow) -> String {
    format!(
        "<!-- Made from workflows/{}/ by `UPDATE_WORKFLOWS=1 cargo test -p workflows`: edit it there. -->\n\n{}",
        workflow.name,
        body(workflow)
    )
}

fn body(workflow: &Workflow) -> String {
    let mut out = format!("# {}\n\n{}\n", workflow.name, workflow.says);
    if !workflow.waits_on.is_empty() {
        out += "\nIt can't be begun yet. It waits on:\n\n";
        workflow.waits_on.iter().for_each(|on| out += &format!("- {on}\n"));
    }
    let _ = write!(out, "\n{}\n", opening(&workflow.guide));
    if !workflow.args.is_empty() {
        let _ = write!(out, "\nTold:\n\n{}", args(&workflow.args));
    }
    for (n, step) in workflow.steps.iter().enumerate() {
        let uses: Vec<String> = step.uses.iter().map(|op| format!("`{op}`")).collect();
        let _ = write!(
            out,
            "\n## {}. {}\n\n{}\n\nWith {}.\n\n{}\n",
            n + 1,
            step.name,
            step.goal,
            uses.join(", "),
            section(&workflow.guide, &step.name)
        );
        if !step.checks.is_empty() {
            out += "\nDone when:\n\n";
        }
        for check in &step.checks {
            let _ = writeln!(
                out,
                "- {} (`{}`, `{}` must {})",
                check.says,
                check.read,
                check.at,
                check.must.words()
            );
        }
    }
    out
}
