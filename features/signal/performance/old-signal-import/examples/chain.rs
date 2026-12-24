//! `cargo run -p old-signal-import --example chain -- <old-rig-dir> <profile> <patch-id> <out.json>`:
//! one imported patch's chain as JSON, its captures named where they are
//! in the old rig folder (`<old-rig-dir>/models/…`), for a render to play.
//! Prints each capture's old path, one a line. Reads the old folder only.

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
    let [dir, profile, patch, out] = args.as_slice() else {
        eprintln!("chain <old-rig-dir> <profile> <patch-id> <out.json>");
        std::process::exit(2);
    };
    const ROOT: &str = "/captures";
    let imported = import(&read(Path::new(dir)), ROOT).expect("the old rig imports");
    let profile = imported
        .profiles
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(profile))
        .expect("the profile");
    let mut chain = profile
        .stacks
        .iter()
        .flat_map(|s| &s.patches)
        .find(|p| p.id.0 == *patch)
        .expect("the patch")
        .chain
        .clone();
    let old_of = |path: &str| -> Option<String> {
        let c = imported.captures.iter().find(|c| c.path(ROOT) == path)?;
        Some(if c.old.starts_with('/') {
            c.old.clone()
        } else {
            format!("{dir}/{}", c.old)
        })
    };
    for block in chain.lanes.iter_mut().flat_map(|l| l.blocks.iter_mut()) {
        if let Some(old) = block.state.as_deref().and_then(old_of) {
            println!("{old}");
            block.state = Some(old);
        }
        if let Some(asset) = block.asset.as_mut()
            && let Some(old) = old_of(&asset.path)
        {
            println!("{old}");
            asset.path = old;
        }
    }
    std::fs::write(out, serde_json::to_string_pretty(&chain).expect("a chain as JSON")).expect("written");
}
