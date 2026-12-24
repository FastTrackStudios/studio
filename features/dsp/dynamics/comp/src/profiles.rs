//! The compressor's profiles as the `profile` parameter knows them: their
//! ids and labels in the parameter's value order ([`PROFILES`]), and the
//! families the face groups them in ([`CATEGORIES`]). Moved from
//! `dynamics-dsp`'s `comp::profiles`, which keeps what each profile *does*
//! (its controls and their mappings, `all_profiles()`, in this order: its
//! tests hold the two equal).

/// One profile, as the parameter names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileName {
    /// Stable id: what a session restores the choice from.
    pub id: &'static str,
    /// The parameter's label for it (the plug-in's `PROFILE_LABELS`).
    pub label: &'static str,
}

/// Every profile, in the order the UI lists them: the FTS surface first, then
/// each compressor family, and within a family the units in the order the
/// category cycles through them.
///
/// This order IS the `profile` parameter's value order, so **append only** —
/// hosts persist the parameter, and reordering silently repoints a saved
/// session at a different unit.
pub static PROFILES: &[ProfileName] = &[
    ProfileName {
        id: "control",
        label: "Control",
    },
    ProfileName {
        id: "urei_1176",
        label: "1176",
    },
    ProfileName {
        id: "la2a",
        label: "LA-2A",
    },
    ProfileName {
        id: "cl1b",
        label: "CL 1B",
    },
    ProfileName {
        id: "fairchild670",
        label: "Fairchild 670",
    },
    ProfileName {
        id: "manley_vari_mu",
        label: "Manley Vari-Mu",
    },
    ProfileName {
        id: "ssl_bus",
        label: "SSL Bus",
    },
    ProfileName {
        id: "dbx160",
        label: "dbx 160",
    },
    ProfileName {
        id: "distressor",
        label: "Distressor",
    },
    // Appended: the parameter's value order is this order, and the id is
    // what a session restores from either way.
    ProfileName {
        id: "urei_1176_silver",
        label: "1176 Silver",
    },
    ProfileName {
        id: "urei_1176_ln",
        label: "1176 LN",
    },
];

/// The profile whose model is the measured LA-2A Gray (the engine selects
/// that model, not the extended core, for it).
pub const LA2A: &str = "la2a";

/// A compressor family — how the units are grouped in the UI, and the shape of
/// the rail: one button per family, clicking it again cycles the units inside.
///
/// The grouping is by *topology*, because that is what actually predicts how a
/// unit behaves: a FET is fast and gritty, an opto is slow and self-correcting,
/// a variable-mu glues, a VCA punches. Which specific unit you want inside the
/// family is a finer decision than which family you want, so it is the second
/// click rather than the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Category {
    /// Stable id, used for test ids and rail keys.
    pub id: &'static str,
    /// "Opto".
    pub label: &'static str,
    /// Rail badge when no unit in the family is active.
    pub badge: &'static str,
    /// Profile ids, in cycling order.
    pub profiles: &'static [&'static str],
}

pub static CATEGORIES: &[Category] = &[
    Category {
        id: "main",
        label: "Main",
        badge: "MAIN",
        profiles: &["control"],
    },
    Category {
        id: "fet",
        label: "FET",
        badge: "FET",
        // Three finishes of one unit — the second click changes the paint,
        // not the circuit.
        profiles: &["urei_1176_silver", "urei_1176", "urei_1176_ln"],
    },
    Category {
        id: "opto",
        label: "Opto",
        badge: "OPT",
        profiles: &["la2a", "cl1b"],
    },
    Category {
        id: "vari_mu",
        label: "Vari-Mu",
        badge: "MU",
        profiles: &["fairchild670", "manley_vari_mu"],
    },
    Category {
        id: "vca",
        label: "VCA",
        badge: "VCA",
        profiles: &["ssl_bus", "dbx160"],
    },
    Category {
        id: "hybrid",
        label: "Hybrid",
        badge: "HYB",
        profiles: &["distressor"],
    },
];

/// Index of a profile id in [`PROFILES`] — the value the `profile`
/// parameter holds.
#[must_use]
pub fn profile_index(id: &str) -> Option<usize> {
    PROFILES.iter().position(|p| p.id == id)
}

/// The category a profile belongs to, and its position within it.
#[must_use]
pub fn category_of(profile_id: &str) -> Option<(usize, usize)> {
    CATEGORIES
        .iter()
        .enumerate()
        .find_map(|(ci, category)| category.profiles.iter().position(|id| *id == profile_id).map(|vi| (ci, vi)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_profile_belongs_to_exactly_one_category() {
        for profile in PROFILES {
            let hits = CATEGORIES.iter().filter(|c| c.profiles.contains(&profile.id)).count();
            assert_eq!(hits, 1, "{} appears in {hits} categories, expected exactly 1", profile.id);
        }
    }

    #[test]
    fn every_category_entry_names_a_real_profile() {
        for category in CATEGORIES {
            assert!(!category.profiles.is_empty(), "{} is empty", category.id);
            for id in category.profiles {
                assert!(profile_index(id).is_some(), "{} lists unknown profile {id}", category.id);
            }
        }
    }

    #[test]
    fn a_profile_resolves_back_to_its_category_and_position() {
        assert_eq!(category_of("control").map(|(c, _)| CATEGORIES[c].id), Some("main"));
        assert_eq!(category_of("la2a"), Some((2, 0)));
        assert_eq!(category_of("cl1b"), Some((2, 1)));
        assert_eq!(category_of("dbx160").map(|(_, v)| v), Some(1));
        assert_eq!(category_of("nope"), None);
    }

    #[test]
    fn profile_indices_are_stable_and_start_with_the_fts_surface() {
        // The parameter's value order. Appending is fine; reordering silently
        // repoints saved sessions at a different unit.
        assert_eq!(profile_index("control"), Some(0));
        assert_eq!(profile_index("urei_1176"), Some(1));
        assert_eq!(profile_index(LA2A), Some(2));
        assert_eq!(profile_index("nope"), None);
    }

    #[test]
    fn ids_are_unique() {
        for (i, a) in PROFILES.iter().enumerate() {
            assert!(PROFILES[i + 1..].iter().all(|b| b.id != a.id), "{} twice", a.id);
        }
    }
}
