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
//! Left out (each over 1 MB, or only used by the 3D stage): `data/gdtf`
//! (8.8 MB, except `aliases.json`), `data/songs/jt-recital` (4.7 MB),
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
