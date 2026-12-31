//! The drums as a recorded kit's tracks are read: which part of the kit a
//! track is ([`DrumFamily`]), and the lane it's in when the kit's folder is
//! shut ([`LaneRole`], [`kit_role`]): from its place in the folders first
//! and its name second.
//!
//! Plain classification of names, no drawing: a view colours a role with
//! its own theme.

/// The part of the kit a lane belongs to.
///
/// Grouping is what makes a real kit navigable: the FTS map is 39 rows,
/// and a wall of evenly-striped lanes gives the eye nothing to steer by.
/// Banding by family means you find the toms by *shape* rather than by
/// reading every label.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DrumFamily {
    Kick,
    Snare,
    Tom,
    HiHat,
    Cymbal,
    /// Ride is its own band rather than a cymbal, because it is played
    /// like a hat — a continuous part — not struck like a crash.
    Ride,
    Other,
}

/// Which family a lane name belongs to.
///
/// Reads the FTS abbreviations first and exactly — `K`, `S`, `T1`, `H-`,
/// `C-`, `R-` — then falls back to the words a General MIDI map uses.
/// Matching a single letter by substring would put half the kit in the
/// wrong band.
pub fn drum_family(name: &str) -> DrumFamily {
    let n = name.to_ascii_lowercase();
    let head = n.split([' ', '-']).next().unwrap_or("");
    match head {
        "k" | "kl" => return DrumFamily::Kick,
        "s" | "sr" => return DrumFamily::Snare,
        "t1" | "t2" | "t3" | "t4" => return DrumFamily::Tom,
        "h" => return DrumFamily::HiHat,
        "r" => return DrumFamily::Ride,
        "c" => return DrumFamily::Cymbal,
        _ => {}
    }
    if n.contains("kick") {
        DrumFamily::Kick
    } else if n.contains("snare") || n.contains("stick") || n.contains("clap") {
        DrumFamily::Snare
    } else if n.contains("tom") {
        DrumFamily::Tom
    } else if n.contains("hh") || n.contains("hat") {
        DrumFamily::HiHat
    } else if n.contains("ride") {
        DrumFamily::Ride
    } else if n.contains("crash") || n.contains("china") || n.contains("splash") {
        DrumFamily::Cymbal
    } else {
        DrumFamily::Other
    }
}

/// The role a lane plays in a folded group.
///
/// Order is draw order **top to bottom** — `Other` is drawn first
/// (top), `Kick` last (bottom) — so sorting lanes by role puts the kick
/// at the bottom where a drum editor expects it.
///
/// A role is a label plus two draw/detect rules, not a drum-specific
/// type: a guitar workspace defines `DI` / `Amps` over the same `Lane`
/// machinery by adding variants here, and the fold, the group rule and
/// the apply path need no changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LaneRole {
    /// Cymbals, hats, rooms, returns — everything that is not a drum the
    /// editor targets. Drawn summed, not a detection source.
    Other,
    /// One sub-row per tom.
    Toms,
    Snare,
    Kick,
}

impl LaneRole {
    /// The label drawn on the lane.
    pub fn label(self) -> &'static str {
        match self {
            LaneRole::Kick => "Kick",
            LaneRole::Snare => "Snare",
            LaneRole::Toms => "Toms",
            LaneRole::Other => "Other",
        }
    }

    /// Every role, top to bottom.
    pub const ALL: [LaneRole; 4] = [LaneRole::Other, LaneRole::Toms, LaneRole::Snare, LaneRole::Kick];
}

/// Whether a folder name is the kit itself (`Drums`, `Drum`, `Kit`).
pub fn is_kit_folder(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    matches!(n.as_str(), "drums" | "drum" | "kit" | "drum kit" | "drumkit")
}

/// The role a folder name claims for everything under it, if any.
///
/// `SUM` and similar bus names claim nothing: the folder *above* them
/// decides. Uses [`drum_family`] so the two never disagree
/// about what a "Tom" is.
pub fn folder_role(name: &str) -> Option<LaneRole> {
    match drum_family(name) {
        DrumFamily::Kick => Some(LaneRole::Kick),
        DrumFamily::Snare => Some(LaneRole::Snare),
        DrumFamily::Tom => Some(LaneRole::Toms),
        DrumFamily::HiHat | DrumFamily::Cymbal | DrumFamily::Ride => Some(LaneRole::Other),
        DrumFamily::Other => {
            let n = name.trim().to_ascii_lowercase();
            let head = n.split([' ', '-', '_']).next().unwrap_or("");
            // Words the drum map does not know but a session uses for
            // the whole non-drum remainder.
            if n.contains("overhead")
                || n.contains("room")
                || n.contains("cymbal")
                || n.contains("verb")
                || matches!(head, "oh" | "ohs" | "amb" | "ambience")
            {
                Some(LaneRole::Other)
            } else {
                None
            }
        }
    }
}

/// The role of a track, given its name and its folders **nearest
/// first** (`["SUM", "Kick", "Drums"]` for `Kick/SUM/In`).
///
/// Hierarchy wins over name: a track called `Trig` under the `Snare`
/// folder is a snare mic, and a track called `In` says nothing on its
/// own. The kit folder itself claims no role, so a `Hi-Hat` track
/// directly under `Drums` falls through to its name.
pub fn kit_role(name: &str, folders_nearest_first: &[&str]) -> LaneRole {
    for f in folders_nearest_first {
        if is_kit_folder(f) {
            break;
        }
        if let Some(role) = folder_role(f) {
            return role;
        }
    }
    folder_role(name).unwrap_or(LaneRole::Other)
}

/// Whether a track is a trigger — a `Trig` / `Trigger` token in its name.
///
/// Matched as a whole token, not a substring: a mic called `Trigate` is
/// not a trigger, and the token is what the FTS naming actually writes
/// (`T3 Trig`, `Kick Trigger`).
pub fn is_trigger_name(name: &str) -> bool {
    name.to_ascii_lowercase()
        .split([' ', '-', '_'])
        .any(|t| t == "trig" || t == "trigger")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_decides_before_the_name() {
        assert_eq!(kit_role("In", &["SUM", "Kick", "Drums"]), LaneRole::Kick);
        assert_eq!(kit_role("Trig", &["Snare", "Drums"]), LaneRole::Snare);
    }

    #[test]
    fn the_kit_folder_claims_nothing() {
        assert_eq!(kit_role("Hi-Hat", &["Drums"]), LaneRole::Other);
        assert_eq!(kit_role("T2 Close", &["Drums"]), LaneRole::Toms);
    }

    #[test]
    fn fts_abbreviations_read_exactly() {
        assert_eq!(drum_family("K In"), DrumFamily::Kick);
        assert_eq!(drum_family("S-Buzz"), DrumFamily::Snare);
        assert_eq!(drum_family("T3"), DrumFamily::Tom);
        assert_eq!(drum_family("Overheads"), DrumFamily::Other);
    }

    #[test]
    fn a_trigger_is_a_whole_token() {
        assert!(is_trigger_name("T3 Trig"));
        assert!(!is_trigger_name("Trigate"));
    }
}
