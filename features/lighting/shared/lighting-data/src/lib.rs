//! The lighting data the lighting crates' tests read: the default profile,
//! the fixture types, the venues (Norco, Riverside, Room 138 without its
//! Daslight captures and models), Bye Bye Bye's cue list and the shipped
//! shows.
//!
//! In today's Studio these files sit in `crates/studio-engine/lighting/data`
//! and each crate's tests climbed out of the crate to reach them. Here they
//! live in this one crate, under `data/`, laid out as they were, so a test
//! that read `<lighting>/data/profiles/ignition.ig-profile` reads
//! `lighting_data::root().join("data/profiles/ignition.ig-profile")`.
//!
//! Out of the Black (the JT recital's) is here for its golden: the song
//! packed (`data/songs/jt-recital/out-of-the-black.json.zz`, zlib, 24 KB
//! for 2.6 MB), its audio plan (warp markers only), the set's library
//! (`data/library/jt-recital.json`) and what old Studio put on the wire for
//! it (`data/goldens/`, see its README).
//!
//! `data/gdtf` holds old Studio's GDTF profiles, unchanged (31 files, 8.7
//! MB, none over 1 MB): the 3D stage draws each fixture from the one
//! `aliases.json` or its name finds (`visualizer_3d::paths`).
//!
//! Left out (each over 1 MB, or read by nothing here): the rest of
//! `data/songs/jt-recital`, `data/venues/room138-cbu/daslight` (21 MB) and
//! `data/looks`.

use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

// layout:allow(static) where the data is, found once
static ROOT: OnceLock<PathBuf> = OnceLock::new();

/// The folder that holds `data/`, standing in for the old lighting folder:
/// `$STUDIO_LIGHTING_DATA` if set; else, in an installed app,
/// `<program's folder>/../Resources/lighting-data` (macOS's
/// `Contents/Resources`), `<program's folder>/../lib/Studio/lighting-data`
/// (Linux's `/usr/lib/Studio`, where `dx bundle` puts resources) or
/// `<program's folder>/lighting-data` (an iOS app, flat: what
/// `scripts/bundle/ios.sh` copies in) when it is there; else this crate's own folder in the checkout it was built from.
pub fn root() -> &'static Path {
    ROOT.get_or_init(|| {
        let program = std::env::current_exe().ok().and_then(|exe| exe.canonicalize().ok());
        found(
            std::env::var_os("STUDIO_LIGHTING_DATA").map(PathBuf::from),
            program.as_deref(),
            Path::new(env!("CARGO_MANIFEST_DIR")),
        )
    })
}

/// [`root`]'s choice, given the variable, the program's path and the checkout's folder.
fn found(variable: Option<PathBuf>, program: Option<&Path>, checkout: &Path) -> PathBuf {
    if let Some(set) = variable.filter(|set| !set.as_os_str().is_empty()) {
        return set;
    }
    let folder = program.and_then(Path::parent);
    let bundled = ["../Resources/lighting-data", "../lib/Studio/lighting-data", "lighting-data"]
        .into_iter()
        .filter_map(|inside| folder.map(|folder| folder.join(inside)))
        .find(|bundled| bundled.join("data").is_dir());
    bundled.unwrap_or_else(|| checkout.to_path_buf())
}

/// `path`'s contents made `text`, whole or not at all: written beside it,
/// synced, then renamed over it, so a full disk, a crash or the power going
/// mid-write leaves the file as it was. A link is written through, not
/// replaced.
///
/// # Errors
/// The folder isn't there or can't be written, or the disk is full: `path`
/// is as it was.
pub fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut beside = path.clone().into_os_string();
    beside.push(".writing");
    let beside = PathBuf::from(beside);
    let written = std::fs::File::create(&beside)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&beside, &path));
    if written.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    written
}

/// `path`'s text, or `None` when there is no such file. One that is there
/// and can't be read is an error, never "none": an edit that took it for
/// none would write a new file over it.
///
/// # Errors
/// The file is there and doesn't read.
pub fn read_if_there(path: &Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(why) => Err(why),
    }
}

#[cfg(test)]
mod replace_tests {
    /// Where the new text can't be put beside it, the old text stays; where
    /// it can, nothing else is left in the folder.
    #[test]
    fn a_file_is_replaced_whole_or_not_at_all() {
        let dir = std::env::temp_dir().join(format!("lighting-data-replace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("beams.json");
        super::replace(&file, "old").unwrap();
        std::fs::create_dir_all(dir.join("beams.json.writing/in the way")).unwrap();
        assert!(super::replace(&file, "new").is_err());
        assert_eq!(super::read_if_there(&file).unwrap().as_deref(), Some("old"));
        std::fs::remove_dir_all(dir.join("beams.json.writing")).unwrap();
        super::replace(&file, "new").unwrap();
        assert_eq!(super::read_if_there(&file).unwrap().as_deref(), Some("new"));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(super::read_if_there(&file).unwrap(), None);
    }
}

#[cfg(test)]
mod root_tests {
    use std::path::{Path, PathBuf};

    use super::found;

    #[test]
    fn the_variable_wins_then_the_app_then_the_checkout() {
        let app = std::env::temp_dir().join(format!("lighting-data-root-{}", std::process::id()));
        let program = app.join("Contents/MacOS/studio");
        let checkout = Path::new("/checkout/lighting-data");
        assert_eq!(found(Some(PathBuf::from("/set")), Some(&program), checkout), PathBuf::from("/set"));
        assert_eq!(found(None, Some(&program), checkout), checkout, "no Resources yet");
        // The program's folder too: Linux resolves `..` only through a folder that is there.
        std::fs::create_dir_all(app.join("Contents/MacOS")).expect("our folder");
        std::fs::create_dir_all(app.join("Contents/Resources/lighting-data/data")).expect("our folder");
        assert_eq!(
            found(Some(PathBuf::new()), Some(&program), checkout),
            app.join("Contents/MacOS/../Resources/lighting-data")
        );
        assert_eq!(found(None, None, checkout), checkout);
        std::fs::remove_dir_all(&app).expect("our folder");
        let usr = std::env::temp_dir().join(format!("lighting-data-root-usr-{}", std::process::id()));
        std::fs::create_dir_all(usr.join("bin")).expect("our folder");
        std::fs::create_dir_all(usr.join("lib/Studio/lighting-data/data")).expect("our folder");
        assert_eq!(
            found(None, Some(&usr.join("bin/studio")), checkout),
            usr.join("bin/../lib/Studio/lighting-data"),
            "Linux's /usr/lib/Studio"
        );
        std::fs::remove_dir_all(&usr).expect("our folder");
        let ios = std::env::temp_dir().join(format!("lighting-data-root-ios-{}", std::process::id()));
        std::fs::create_dir_all(ios.join("Studio.app/lighting-data/data")).expect("our folder");
        assert_eq!(
            found(None, Some(&ios.join("Studio.app/studio-ios")), checkout),
            ios.join("Studio.app/lighting-data"),
            "an iOS app, flat"
        );
        std::fs::remove_dir_all(&ios).expect("our folder");
    }
}

/// The default profile, `data/profiles/ignition.ig-profile`, as text.
pub const IGNITION_PROFILE: &str = include_str!("../data/profiles/ignition.ig-profile");

/// The fixture type documents of `data/fixtures`, in the binary: an
/// installed Studio (no checkout to read them from) knows the same types.
/// By file name, sorted (`light_fixture::Library::from_texts`).
pub const FIXTURES: &[(&str, &str)] = &[
    ("adj-mbdmx-plus.json", include_str!("../data/fixtures/adj-mbdmx-plus.json")),
    ("betopper-150w-beam.json", include_str!("../data/fixtures/betopper-150w-beam.json")),
    (
        "cbu-tower-blinder-ring.json",
        include_str!("../data/fixtures/cbu-tower-blinder-ring.json"),
    ),
    (
        "chauvet-hurricane-haze-1dx.json",
        include_str!("../data/fixtures/chauvet-hurricane-haze-1dx.json"),
    ),
    (
        "chauvet-slimpar-tri-7-irc.json",
        include_str!("../data/fixtures/chauvet-slimpar-tri-7-irc.json"),
    ),
    (
        "czgor-15w2p-pinspot.json",
        include_str!("../data/fixtures/czgor-15w2p-pinspot.json"),
    ),
    ("endyshow-pl-32m.json", include_str!("../data/fixtures/endyshow-pl-32m.json")),
    (
        "generic-rgbwa-uv-wash-par-10ch.json",
        include_str!("../data/fixtures/generic-rgbwa-uv-wash-par-10ch.json"),
    ),
    (
        "hazebase-base-hazer-1500.json",
        include_str!("../data/fixtures/hazebase-base-hazer-1500.json"),
    ),
    ("led-mini-beam-wh.json", include_str!("../data/fixtures/led-mini-beam-wh.json")),
    ("mini-derby-9ch.json", include_str!("../data/fixtures/mini-derby-9ch.json")),
    (
        "mini-gobo-moving-head-ty30.json",
        include_str!("../data/fixtures/mini-gobo-moving-head-ty30.json"),
    ),
    (
        "rockville-rockstrip-252.json",
        include_str!("../data/fixtures/rockville-rockstrip-252.json"),
    ),
    (
        "solena-max-bar-28-rgb.json",
        include_str!("../data/fixtures/solena-max-bar-28-rgb.json"),
    ),
    (
        "solena-max-par-54-rgb.json",
        include_str!("../data/fixtures/solena-max-par-54-rgb.json"),
    ),
    ("uking-par-8ch-rgbw.json", include_str!("../data/fixtures/uking-par-8ch-rgbw.json")),
    (
        "uking-zq01082x8-36led-par.json",
        include_str!("../data/fixtures/uking-zq01082x8-36led-par.json"),
    ),
    ("uking-zq01334.json", include_str!("../data/fixtures/uking-zq01334.json")),
    ("uking-zq02341.json", include_str!("../data/fixtures/uking-zq02341.json")),
];

/// `data/gdtf/aliases.json`, in the binary: a venue's model names for
/// those types.
pub const ALIASES: &str = include_str!("../data/gdtf/aliases.json");

#[cfg(test)]
mod tests {
    /// Every document of `data/fixtures` is in [`super::FIXTURES`], as the file has it.
    #[test]
    fn the_embedded_fixtures_are_the_folders() {
        let dir = super::root().join("data/fixtures");
        let mut files: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".json"))
            .collect();
        files.sort();
        assert_eq!(
            super::FIXTURES.iter().map(|(n, _)| (*n).to_string()).collect::<Vec<_>>(),
            files,
            "a document added or removed: list it in FIXTURES"
        );
        for (name, text) in super::FIXTURES {
            assert_eq!(*text, std::fs::read_to_string(dir.join(name)).unwrap());
        }
    }

    #[test]
    fn the_data_is_where_the_tests_look() {
        for rel in [
            "data/profiles/ignition.ig-profile",
            "data/fixtures",
            "data/venues/norco/patch.json",
            "data/shows/sunday.ig-show",
        ] {
            assert!(super::root().join(rel).exists(), "{rel}");
        }
        assert!(super::IGNITION_PROFILE.starts_with('{'));
    }
}
