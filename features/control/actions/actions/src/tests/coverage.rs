//! The measure of "the contracts are finished": every action and MCP tool
//! of old Studio (`reference/6985ad98f/actions.json`, `mcp-tools.json`,
//! and the app's own `STUDIO_*` actions, `studio-actions.json`),
//! each covered by actions in [`actions::CATALOG`], missing (with the
//! contract it belongs in), or not carried (with why). The judgments are
//! `reference/6985ad98f/coverage.tsv`; this checks them and writes
//! `reference/6985ad98f/ACTION-COVERAGE.md` from them.
//!
//! `cargo test -p actions --test coverage` fails when the table is stale;
//! `UPDATE_COVERAGE=1` rewrites it.

extern crate std;
#[allow(unused_imports)]
use std::{
    borrow::ToOwned,
    boxed::Box,
    eprintln, format, println,
    string::{String, ToString},
    vec,
    vec::Vec,
};

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::PathBuf,
};

fn reference(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../reference/6985ad98f")
        .join(file)
}

fn read(file: &str) -> String {
    std::fs::read_to_string(reference(file)).unwrap_or_else(|why| panic!("{file}: {why}"))
}

/// What a row says.
#[derive(Debug, Clone, PartialEq)]
enum Verdict {
    Covered(Vec<String>),
    Missing(String),
    NotCarried(String),
}

struct Row {
    kind: String,
    old: String,
    verdict: Verdict,
    note: String,
}

fn rows() -> Vec<Row> {
    read("coverage.tsv")
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            assert!(fields.len() >= 3, "a row is kind, old, verdict[, note]: {line}");
            let verdict = fields[2];
            let verdict = if let Some(names) = verdict.strip_prefix("covered: ") {
                Verdict::Covered(names.split(", ").map(str::to_owned).collect())
            } else if let Some(contract) = verdict.strip_prefix("missing: ") {
                Verdict::Missing(contract.to_owned())
            } else if let Some(why) = verdict.strip_prefix("not carried: ") {
                Verdict::NotCarried(why.to_owned())
            } else {
                panic!("{}: a verdict is covered, missing or not carried, not {verdict:?}", fields[1])
            };
            Row {
                kind: fields[0].to_owned(),
                old: fields[1].to_owned(),
                verdict,
                note: fields.get(3).copied().unwrap_or_default().trim().to_owned(),
            }
        })
        .collect()
}

/// Every old id, by kind: the engine's actions, each MCP server's tools,
/// and the app's own actions.
fn olds() -> BTreeMap<String, BTreeSet<String>> {
    let actions: serde_json::Value = serde_json::from_str(&read("actions.json")).expect("JSON");
    let tools: serde_json::Value = serde_json::from_str(&read("mcp-tools.json")).expect("JSON");
    let ids = |list: &serde_json::Value, field: &str| -> BTreeSet<String> {
        list.as_array()
            .expect("a list")
            .iter()
            .map(|entry| entry[field].as_str().expect("a name").to_owned())
            .collect()
    };
    let mut olds = BTreeMap::new();
    olds.insert("action".to_owned(), ids(&actions["actions"], "id"));
    olds.insert("engine-mcp".to_owned(), ids(&tools["engine"]["tools"], "name"));
    olds.insert("studio-mcp".to_owned(), ids(&tools["studio-mcp"]["tools"], "name"));
    let studio: serde_json::Value = serde_json::from_str(&read("studio-actions.json")).expect("JSON");
    olds.insert("studio".to_owned(), ids(&studio["actions"], "id"));
    olds
}

#[test]
fn every_old_action_and_tool_has_one_row_and_every_covering_action_exists() {
    let olds = olds();
    assert_eq!(olds["action"].len(), 290);
    assert_eq!(olds["studio"].len(), 41);
    let rows = rows();
    let mut seen: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for row in &rows {
        let ids = olds.get(&row.kind).unwrap_or_else(|| panic!("{}: no kind {}", row.old, row.kind));
        assert!(ids.contains(&row.old), "{} isn't an old {}", row.old, row.kind);
        assert!(
            seen.entry(row.kind.clone()).or_default().insert(row.old.clone()),
            "{} has two rows",
            row.old
        );
        match &row.verdict {
            Verdict::Covered(names) => {
                for name in names {
                    assert!(
                        name == "(dispatch)" || (name.contains('.') && crate::is_action(name)),
                        "{}: {name} isn't an action (write contract.action)",
                        row.old
                    );
                }
            }
            Verdict::Missing(contract) => assert!(!contract.trim().is_empty(), "{}: missing from which contract?", row.old),
            Verdict::NotCarried(why) => assert!(!why.trim().is_empty(), "{}: not carried, why?", row.old),
        }
    }
    for (kind, ids) in &olds {
        let missing: Vec<&String> = ids
            .iter()
            .filter(|id| !seen.get(kind).is_some_and(|seen| seen.contains(*id)))
            .collect();
        assert!(missing.is_empty(), "{kind}: no row for {missing:?}");
    }
}

/// The table, as markdown.
fn table() -> String {
    let rows = rows();
    let mut out = String::new();
    let count = |kind: Option<&str>, what: fn(&Verdict) -> bool| {
        rows.iter()
            .filter(|row| kind.is_none_or(|kind| row.kind == kind) && what(&row.verdict))
            .count()
    };
    let covered = |verdict: &Verdict| matches!(verdict, Verdict::Covered(_));
    let missing = |verdict: &Verdict| matches!(verdict, Verdict::Missing(_));
    let not_carried = |verdict: &Verdict| matches!(verdict, Verdict::NotCarried(_));
    writeln!(out, "# Action coverage: old Studio (`6985ad98f`) against the rewrite's contracts").unwrap();
    writeln!(out).unwrap();
    writeln!(
        out,
        "Generated by `cargo test -p actions --test coverage` from `coverage.tsv` (the judgments) and `actions.json` / `mcp-tools.json` / `studio-actions.json` (the old lists); `UPDATE_COVERAGE=1` rewrites it. **Covered** means an action in a contract (`actions::CATALOG`, {} actions) does that thing, alone or with others as one step; **missing** names the contract it belongs in; **not carried** says why.",
        crate::CATALOG.len()
    )
    .unwrap();
    writeln!(out).unwrap();
    writeln!(out, "| | rows | covered | missing | not carried |").unwrap();
    writeln!(out, "|---|---|---|---|---|").unwrap();
    for (kind, label) in [
        (Some("action"), "old actions"),
        (Some("engine-mcp"), "engine MCP tools"),
        (Some("studio-mcp"), "studio-mcp tools"),
        (Some("studio"), "the app's actions"),
        (None, "**all**"),
    ] {
        writeln!(
            out,
            "| {label} | {} | {} | {} | {} |",
            count(kind, |_| true),
            count(kind, covered),
            count(kind, missing),
            count(kind, not_carried)
        )
        .unwrap();
    }
    writeln!(out).unwrap();
    writeln!(out, "## Missing, by the contract it belongs in").unwrap();
    writeln!(out).unwrap();
    let mut by_contract: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for row in &rows {
        if let Verdict::Missing(contract) = &row.verdict {
            by_contract.entry(contract).or_default().push(&row.old);
        }
    }
    let mut groups: Vec<(&str, Vec<&str>)> = by_contract.into_iter().collect();
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(b.0)));
    writeln!(out, "| contract | rows | old |").unwrap();
    writeln!(out, "|---|---|---|").unwrap();
    for (contract, olds) in &groups {
        writeln!(out, "| {contract} | {} | {} |", olds.len(), olds.join(", ")).unwrap();
    }
    for (kind, title) in [
        ("action", "Old actions"),
        ("engine-mcp", "The engine's MCP tools"),
        ("studio-mcp", "studio-mcp's tools"),
        ("studio", "The app's own actions (`STUDIO_*`)"),
    ] {
        writeln!(out).unwrap();
        writeln!(out, "## {title}").unwrap();
        writeln!(out).unwrap();
        writeln!(out, "| old | verdict | note |").unwrap();
        writeln!(out, "|---|---|---|").unwrap();
        for row in rows.iter().filter(|row| row.kind == kind) {
            let verdict = match &row.verdict {
                Verdict::Covered(names) => format!(
                    "covered: {}",
                    names.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
                ),
                Verdict::Missing(contract) => format!("**missing: {contract}**"),
                Verdict::NotCarried(why) => format!("not carried: {why}"),
            };
            writeln!(out, "| `{}` | {verdict} | {} |", row.old, row.note).unwrap();
        }
    }
    out
}

#[test]
fn the_coverage_table_is_up_to_date() {
    let path = reference("ACTION-COVERAGE.md");
    let made = table();
    if std::env::var_os("UPDATE_COVERAGE").is_some() {
        std::fs::write(&path, &made).expect("writing ACTION-COVERAGE.md");
        return;
    }
    let kept = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        kept == made,
        "ACTION-COVERAGE.md is stale: run `UPDATE_COVERAGE=1 cargo test -p actions --test coverage`"
    );
}
