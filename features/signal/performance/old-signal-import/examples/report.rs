//! `cargo run -p old-signal-import --example report -- <old-rig-dir> [profile]`:
//! the import's report for one profile (default `Worship`), read-only.
//! Prints the count of things with no equivalent in that profile's patches
//! (its own and its songs'), then each, grouped by what it was. Writes
//! nothing.

use std::collections::BTreeMap;
use std::path::Path;

use old_signal_import::{OldRig, import};

fn read(dir: &Path) -> OldRig {
    let mut files = BTreeMap::new();
    for (prefix, sub) in [("", dir.to_owned()), ("profiles/", dir.join("profiles"))] {
        for entry in std::fs::read_dir(&sub).expect("the old rig folder").flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().is_file() && (name.ends_with(".styx") || name == ".default") {
                files.insert(format!("{prefix}{name}"), std::fs::read_to_string(entry.path()).expect("a file"));
            }
        }
    }
    OldRig { files }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = args.first().map_or("/tmp/old-signal-rig", String::as_str);
    let profile = args.get(1).map_or("Worship", String::as_str);
    let imported = import(&read(Path::new(dir)), "/captures").expect("the old rig imports");
    let songs: Vec<String> = imported
        .profiles
        .iter()
        .filter(|p| p.name.eq_ignore_ascii_case(profile))
        .flat_map(|p| &p.stacks)
        .filter_map(|s| s.name.strip_prefix("♪ ").map(|n| format!("song {n} · ")))
        .collect();
    let own = format!("profile {profile}");
    let mine: Vec<_> = imported
        .report
        .unmapped
        .iter()
        .filter(|u| u.place.starts_with(&own) || songs.iter().any(|s| u.place.starts_with(s.as_str())))
        .collect();
    println!("all profiles: {} items with no equivalent", imported.report.unmapped.len());
    println!("{profile}: {} items with no equivalent", mine.len());
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    for u in &mine {
        // The kind of loss: what, less its value.
        let what = u.what.split(" = ").next().unwrap_or(&u.what).to_owned();
        *by.entry(what).or_default() += 1;
    }
    let mut by: Vec<_> = by.into_iter().collect();
    by.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for (what, n) in by {
        println!("{n:5}  {what}");
    }
    // `ALL=1`: every item, where it was and why.
    if std::env::var_os("ALL").is_some() {
        for u in &mine {
            println!("  {} :: {} :: {}", u.place, u.what, u.why);
        }
    }
}
