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
//! `aliases.json` or its name finds (`stage_viz::paths`).
//!
//! Left out (each over 1 MB, or read by nothing here): the rest of
//! `data/songs/jt-recital`, `data/venues/room138-cbu/daslight` (21 MB) and
//! `data/looks`.

use std::path::Path;

/// The folder that holds `data/`, standing in for the old lighting folder.
pub fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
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
