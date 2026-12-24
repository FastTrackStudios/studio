//! The shared timeline, and the lanes Ignition draws on it, link nothing of
//! charts, notation, lyrics or editing: their trees (normal dependencies,
//! what's linked into an app) hold none of the crates the apps split
//! names (`docs/handoff-split.md`, "Chart presence check"). The `chart`
//! data crate is the one the owner kept; it isn't here either.

use std::process::Command;

/// The crates that must be absent, by the handoff's pattern:
/// `chart|chord|keyflow|engrav|notation|lyric|score-items|midi-editor|timeline-view|lrc`.
const ABSENT: &[&str] = &[
    "chart",
    "chord",
    "keyflow",
    "engrav",
    "notation",
    "lyric",
    "score-items",
    "midi-editor",
    "timeline-view",
    "lrc",
];

/// Every crate in `package`'s tree of normal dependencies, by name.
fn tree(package: &str) -> Vec<String> {
    let out = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--offline",
            "-p",
            package,
            "-e",
            "normal",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo tree runs");
    assert!(
        out.status.success(),
        "cargo tree -p {package}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut names: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
        .collect();
    names.sort();
    names.dedup();
    names
}

#[test]
fn the_shared_timeline_and_ignitions_lanes_hold_no_chart_notation_or_lyrics_crate() {
    for package in ["timeline-lanes", "reference-lane", "lighting-lane"] {
        let names = tree(package);
        assert!(names.iter().any(|name| name == package), "{package} is in its own tree: {names:?}");
        let found: Vec<&String> = names
            .iter()
            .filter(|name| ABSENT.iter().any(|absent| name.contains(absent)))
            .collect();
        assert!(found.is_empty(), "{package} links {found:?}");
    }
}

#[test]
fn the_check_sees_a_chart_crate_where_there_is_one() {
    // Session's view model does pull the chart in: the check must say so.
    let names = tree("timeline-view-model");
    assert!(names.iter().any(|name| name.contains("chart")), "the pattern finds what it's for");
}
