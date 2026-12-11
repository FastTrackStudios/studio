//! The keybind profiles, compiled in.
//!
//! An app installed away from a daw checkout has no profile directory to
//! read, and a keymap found relative to the working directory is found
//! only when the app happens to be started from the right place. So the
//! profile's files are embedded here, in the repo that owns them: a
//! consumer in another repo cannot `include_str!` across the boundary
//! (a git dependency has no stable path on disk), so it asks this crate
//! for the bytes instead.

use crate::loader::{Profile, load_profile_from};
use crate::proto::ProfileConfig;

/// Every file of `reaper-input/config/config/ableton`, by name.
pub const ABLETON: &[(&str, &str)] = &[
    (
        "profile.styx",
        include_str!(
            "../profiles/ableton/profile.styx"
        ),
    ),
    (
        "transport.styx",
        include_str!(
            "../profiles/ableton/transport.styx"
        ),
    ),
];

/// Every file of `reaper-input/config/config/fasttrackstudio`, by name.
pub const FASTTRACKSTUDIO: &[(&str, &str)] = &[
    (
        "profile.styx",
        include_str!(
            "../profiles/fasttrackstudio/profile.styx"
        ),
    ),
    (
        "automation.styx",
        include_str!(
            "../profiles/fasttrackstudio/automation.styx"
        ),
    ),
    (
        "editing.styx",
        include_str!(
            "../profiles/fasttrackstudio/editing.styx"
        ),
    ),
    (
        "expression-editor.styx",
        include_str!(
            "../profiles/fasttrackstudio/expression-editor.styx"
        ),
    ),
    (
        "fx.styx",
        include_str!(
            "../profiles/fasttrackstudio/fx.styx"
        ),
    ),
    (
        "grid.styx",
        include_str!(
            "../profiles/fasttrackstudio/grid.styx"
        ),
    ),
    (
        "lanes-takes.styx",
        include_str!(
            "../profiles/fasttrackstudio/lanes-takes.styx"
        ),
    ),
    (
        "markers.styx",
        include_str!(
            "../profiles/fasttrackstudio/markers.styx"
        ),
    ),
    (
        "midi-modes.styx",
        include_str!(
            "../profiles/fasttrackstudio/midi-modes.styx"
        ),
    ),
    (
        "midi.styx",
        include_str!(
            "../profiles/fasttrackstudio/midi.styx"
        ),
    ),
    (
        "modes.styx",
        include_str!(
            "../profiles/fasttrackstudio/modes.styx"
        ),
    ),
    (
        "mouse-profile.styx",
        include_str!(
            "../profiles/fasttrackstudio/mouse-profile.styx"
        ),
    ),
    (
        "mouse.styx",
        include_str!(
            "../profiles/fasttrackstudio/mouse.styx"
        ),
    ),
    (
        "navigation.styx",
        include_str!(
            "../profiles/fasttrackstudio/navigation.styx"
        ),
    ),
    (
        "options.styx",
        include_str!(
            "../profiles/fasttrackstudio/options.styx"
        ),
    ),
    (
        "scrolling.styx",
        include_str!(
            "../profiles/fasttrackstudio/scrolling.styx"
        ),
    ),
    (
        "tracks.styx",
        include_str!(
            "../profiles/fasttrackstudio/tracks.styx"
        ),
    ),
    (
        "transport.styx",
        include_str!(
            "../profiles/fasttrackstudio/transport.styx"
        ),
    ),
    (
        "utility.styx",
        include_str!(
            "../profiles/fasttrackstudio/utility.styx"
        ),
    ),
    (
        "views.styx",
        include_str!(
            "../profiles/fasttrackstudio/views.styx"
        ),
    ),
    (
        "visibility.styx",
        include_str!(
            "../profiles/fasttrackstudio/visibility.styx"
        ),
    ),
    (
        "zoom.styx",
        include_str!(
            "../profiles/fasttrackstudio/zoom.styx"
        ),
    ),
];

/// Every file of `reaper-input/config/config/logic`, by name.
pub const LOGIC: &[(&str, &str)] = &[
    (
        "profile.styx",
        include_str!(
            "../profiles/logic/profile.styx"
        ),
    ),
    (
        "editing.styx",
        include_str!(
            "../profiles/logic/editing.styx"
        ),
    ),
    (
        "midi.styx",
        include_str!(
            "../profiles/logic/midi.styx"
        ),
    ),
    (
        "mouse-profile.styx",
        include_str!(
            "../profiles/logic/mouse-profile.styx"
        ),
    ),
    (
        "mouse.styx",
        include_str!(
            "../profiles/logic/mouse.styx"
        ),
    ),
    (
        "navigation.styx",
        include_str!(
            "../profiles/logic/navigation.styx"
        ),
    ),
    (
        "scrolling.styx",
        include_str!(
            "../profiles/logic/scrolling.styx"
        ),
    ),
    (
        "transport.styx",
        include_str!(
            "../profiles/logic/transport.styx"
        ),
    ),
    (
        "views.styx",
        include_str!(
            "../profiles/logic/views.styx"
        ),
    ),
];

/// Every file of `reaper-input/config/config/pro-tools`, by name.
pub const PRO_TOOLS: &[(&str, &str)] = &[
    (
        "profile.styx",
        include_str!(
            "../profiles/pro-tools/profile.styx"
        ),
    ),
    (
        "transport.styx",
        include_str!(
            "../profiles/pro-tools/transport.styx"
        ),
    ),
];

/// Every file of `reaper-input/config/config/reaper`, by name.
pub const REAPER: &[(&str, &str)] = &[
    (
        "profile.styx",
        include_str!(
            "../profiles/reaper/profile.styx"
        ),
    ),
    (
        "editing.styx",
        include_str!(
            "../profiles/reaper/editing.styx"
        ),
    ),
    (
        "midi.styx",
        include_str!(
            "../profiles/reaper/midi.styx"
        ),
    ),
    (
        "mouse-profile.styx",
        include_str!(
            "../profiles/reaper/mouse-profile.styx"
        ),
    ),
    (
        "mouse.styx",
        include_str!(
            "../profiles/reaper/mouse.styx"
        ),
    ),
    (
        "navigation.styx",
        include_str!(
            "../profiles/reaper/navigation.styx"
        ),
    ),
    (
        "scrolling.styx",
        include_str!(
            "../profiles/reaper/scrolling.styx"
        ),
    ),
    (
        "transport.styx",
        include_str!(
            "../profiles/reaper/transport.styx"
        ),
    ),
    (
        "views.styx",
        include_str!(
            "../profiles/reaper/views.styx"
        ),
    ),
];

/// Every profile of `reaper-input/config/config`, by slug (its directory's
/// name there): the profiles a host offers, with or without a checkout.
pub const PROFILES: &[(&str, &[(&str, &str)])] = &[
    ("ableton", ABLETON),
    ("fasttrackstudio", FASTTRACKSTUDIO),
    ("logic", LOGIC),
    ("pro-tools", PRO_TOOLS),
    ("reaper", REAPER),
];

/// One profile's files, by slug.
fn files(slug: &str) -> Option<&'static [(&'static str, &'static str)]> {
    PROFILES.iter().find(|(s, _)| *s == slug).map(|(_, f)| *f)
}

/// The profile `slug`, from the embedded copy.
#[must_use]
pub fn profile(slug: &str) -> Option<Profile> {
    let files = files(slug)?;
    load_profile_from(|name| {
        files
            .iter()
            .find(|(file, _)| *file == name)
            .map(|(_, text)| (*text).to_owned())
    })
}

/// Every embedded profile's slug and header, sorted by name (as
/// [`crate::list_profiles`] lists a directory).
#[must_use]
pub fn list() -> Vec<(String, ProfileConfig)> {
    let mut profiles: Vec<(String, ProfileConfig)> = PROFILES
        .iter()
        .filter_map(|(slug, files)| {
            let text = files.iter().find(|(f, _)| *f == "profile.styx")?.1;
            let config = facet_styx::from_str::<ProfileConfig>(text).ok()?;
            Some(((*slug).to_owned(), config))
        })
        .collect();
    profiles.sort_by(|a, b| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()));
    profiles
}

/// The FastTrackStudio profile, from the embedded copy.
#[must_use]
pub fn fasttrackstudio() -> Option<Profile> {
    profile("fasttrackstudio")
}

#[cfg(test)]
mod tests {
    use key_bindings::{Context, KeyBindings, Keys, Lookup};

    use super::*;

    #[test]
    fn every_embedded_profile_loads_with_bindings() {
        for (slug, _) in PROFILES {
            let profile = profile(slug).unwrap_or_else(|| panic!("{slug} does not load"));
            assert!(!profile.profile.bindings.is_empty(), "{slug} has no bindings");
        }
    }

    #[test]
    fn the_list_names_every_profile_once_sorted_by_name() {
        let listed = list();
        assert_eq!(listed.len(), PROFILES.len());
        let names: Vec<String> = listed.iter().map(|(_, c)| c.name.to_lowercase()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
    }

    /// Restored from b79cf3475^, on the contract's types: the embedded
    /// profile carries the zoom tree, and names it.
    #[test]
    fn the_embedded_profile_has_the_zoom_tree_and_its_labels() {
        let loaded = fasttrackstudio().expect("the embedded profile parses");
        let zt = Keys::parse("z t").expect("keys");
        assert!(loaded.profile.bindings.iter().any(|binding| binding.keys == zt), "z t is bound");
        let z = Keys::parse("z").expect("keys");
        let labels = &loaded.profile.labels;
        assert_eq!(labels.iter().find(|label| label.keys == z).map(|label| label.label.as_str()), Some("Zoom"));
        assert!(labels.iter().any(|label| label.keys == zt), "z t has a label");
        // Which-key over the shipped profile: `z` titled, `t` among what follows.
        let name = loaded.profile.name.clone();
        let keys = KeyBindings::from_profiles(vec![loaded.profile], Some(name));
        assert_eq!(keys.label(&z), Some("Zoom"));
        let next = keys.continuations(&Context::Main, &z);
        assert!(next.iter().any(|next| next.chord.key == "t" && next.label.is_some()), "z t, named");
    }

    /// The default profile's transport and edit keys, as the contract looks them up.
    #[test]
    fn the_default_profiles_transport_and_edit_keys() {
        let loaded = fasttrackstudio().expect("the embedded profile parses");
        let name = loaded.profile.name.clone();
        let keys = KeyBindings::from_profiles(vec![loaded.profile], Some(name));
        let runs = |notation: &str| match keys.lookup(&Context::Main, &Keys::parse(notation).expect("keys")) {
            Lookup::Run(binding) => binding.run.name.clone(),
            other => panic!("{notation}: {other:?}"),
        };
        assert_eq!(runs("<space>"), "command.play_stop", "play/stop");
        assert_eq!(runs("<C-z>"), "command.undo", "undo");
        assert_eq!(runs("<C-S-z>"), "command.redo", "redo");
        assert_eq!(runs("<delete>"), "command.delete_selected_items", "delete");
        assert_eq!(runs("<plus>"), "command.zoom_in", "zoom in");
        assert_eq!(runs("<minus>"), "command.zoom_out", "zoom out");
        assert_eq!(keys.lookup(&Context::Main, &Keys::parse("z").expect("keys")), Lookup::Prefix, "z opens the zoom tree");
    }
}
