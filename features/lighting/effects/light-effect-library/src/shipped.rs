//! The library Studio ships, in the binary: an installed Studio (no
//! checkout to read them from) has the same files. A user folder laid
//! over it ([`crate::folder::Watch`]) replaces any of them by name.
//!
//! The files are in `library/`; this list is every one of them, sorted
//! (the `every_shipped_file_is_listed` test holds it to the folder).

/// Every shipped file: its name and its text.
pub const FILES: &[(&str, &str)] = &[
    ("_prelude.luau", include_str!("../library/_prelude.luau")),
    ("chase.luau", include_str!("../library/chase.luau")),
];
