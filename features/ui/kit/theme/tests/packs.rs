//! The packs kept in their own repositories, held to the audit at the
//! commit Studio pins them to (`scripts/themes.sh`), wherever they've been
//! fetched (`just themes`: the themes folder, `STUDIO_THEMES` or the data
//! folder's `studio/Themes`). A pack that isn't there is skipped, and the
//! test says so; one that is must be at its pin and pass every check, so
//! moving a pin is tested by fetching it.

use std::path::{Path, PathBuf};

/// `(pack, repository, commit)` for each pin in `scripts/themes.sh`.
fn pins() -> Vec<(String, String, String)> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../scripts/themes.sh");
    let text = std::fs::read_to_string(&script).unwrap_or_else(|why| panic!("{}: {why}", script.display()));
    text.lines()
        .filter_map(|line| {
            let line = line.trim().strip_prefix('"')?.strip_suffix('"')?;
            let mut words = line.split_whitespace();
            let (pack, repository, commit) = (words.next()?, words.next()?, words.next()?);
            (commit.len() == 40 && commit.chars().all(|c| c.is_ascii_hexdigit())).then(|| (pack.into(), repository.into(), commit.into()))
        })
        .collect()
}

/// Where `just themes` puts them.
fn themes_folder() -> Option<PathBuf> {
    if let Some(folder) = std::env::var_os("STUDIO_THEMES") {
        return Some(folder.into());
    }
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(if cfg!(target_os = "macos") {
        home.join("Library/Application Support/studio/Themes")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map_or_else(|| home.join(".local/share"), PathBuf::from)
            .join("studio/Themes")
    })
}

/// The commit a checkout is at, from its `.git` (no git command).
fn head(folder: &Path) -> Option<String> {
    let git = folder.join(".git");
    let head = std::fs::read_to_string(git.join("HEAD")).ok()?;
    let head = head.trim();
    match head.strip_prefix("ref: ") {
        None => Some(head.to_owned()),
        Some(name) => std::fs::read_to_string(git.join(name)).ok().map(|commit| commit.trim().to_owned()),
    }
}

#[test]
fn every_outside_pack_that_is_here_is_at_its_pin_and_passes_the_audit() {
    let pins = pins();
    assert!(pins.len() >= 2, "scripts/themes.sh pins the outside packs: {pins:?}");
    let folder = themes_folder();
    for (pack, repository, commit) in pins {
        let found = folder.as_ref().and_then(|folder| {
            [folder.join(&pack), folder.join(format!("studio-{pack}-theme"))]
                .into_iter()
                .find(|dir| dir.join("pack.styx").is_file())
        });
        let Some(dir) = found else {
            println!(
                "skipped {pack}: not in {} (`just themes` fetches {repository} at {})",
                folder
                    .as_ref()
                    .map_or_else(|| "a themes folder".into(), |f| f.display().to_string()),
                &commit[..12]
            );
            continue;
        };
        if let Some(at) = head(&dir) {
            assert_eq!(
                at,
                commit,
                "{pack} in {} is at {at}, pinned at {commit}: `just themes` fetches the pin",
                dir.display()
            );
        }
        let opened = theme::Pack::open(&dir).unwrap_or_else(|why| panic!("{pack}: {why}"));
        for def in &opened.themes {
            let compiled = def.compile().unwrap_or_else(|why| panic!("{pack}/{}: {why}", def.name));
            let found = theme::audit::audit(&compiled);
            assert!(
                found.is_empty(),
                "{pack}/{}:\n{}",
                def.name,
                found.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
            );
            println!("{pack}/{} at {}: passes", def.name, &commit[..12]);
        }
    }
}
