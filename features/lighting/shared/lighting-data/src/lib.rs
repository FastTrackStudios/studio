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
//! Left out (each over 1 MB, or only used by the 3D stage): `data/gdtf`
//! (8.8 MB, except `aliases.json`), the rest of `data/songs/jt-recital`,
//! `data/venues/room138-cbu/{daslight,model}` (22 MB) and `data/looks`.

use std::path::Path;

/// The folder that holds `data/`, standing in for the old lighting folder.
pub fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The default profile, `data/profiles/ignition.ig-profile`, as text.
pub const IGNITION_PROFILE: &str = include_str!("../data/profiles/ignition.ig-profile");

#[cfg(test)]
mod tests {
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
