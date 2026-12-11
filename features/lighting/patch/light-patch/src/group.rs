//! A named, reusable set of fixture channels — the same concept as an Eos
//! "Group" or grandMA3 "Group Pool" entry.
//!
//! `ignition_viz::venue` loads Norco's own real 112 groups straight from
//! the live rig's exported `groups.json`/`group-names.txt` (Eos's own
//! group data — see `docs/domain/norco-patch-and-groups.md`) and converts
//! them into these; this type itself has no venue-file or JSON-shape
//! knowledge, just the resolved `(name, chans)` pairs `recipe.rs` targets.

/// Moved up into the `patch` contract.
pub type Group = patch::Group;

/// Finds a group by exact name: case-sensitive, matching Eos's own group
/// labels verbatim (operator-authored, not worth fuzzy-matching).
#[must_use]
pub fn find<'a>(groups: &'a [Group], name: &str) -> Option<&'a Group> {
    patch::find_group(groups, name)
}
