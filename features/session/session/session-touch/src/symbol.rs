//! What each of our effects looks like in a list: a drawing of what it does
//! to the sound, in its kind's colour.

use crate::effect::processor_colour;

/// An effect's sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Symbol {
    /// Lines on a 16 by 16 ground.
    pub path: &'static str,
    /// Its kind's; none for one whose kind has none.
    pub colour: Option<&'static str>,
}

/// The sign of `processor` (`fts:eq`), if it's one of ours.
#[must_use]
pub fn of(processor: &str) -> Option<Symbol> {
    let path = match processor.strip_prefix("fts:")? {
        "eq" => "M1.5 9.5c2.5 0 3-5 5-5s2.5 7 4.5 7 1.5-3 3.5-3",
        "comp" => "M2.5 2.5v11h11M2.5 13.5L8 7c1-1.1 1.7-1.5 3-1.8l3-.7",
        "saturation" => "M1.5 8C2 4.5 2.5 3.5 3.5 3.5h2C7 3.5 7.5 5.5 8 8s1 4.5 2.5 4.5h2c1 0 1.5-1 2-4.5",
        "de-esser" => "M1.5 4.5h5.5l2.5 8L12 4.5h2.5",
        "gate" => "M1.5 12.5h4v-9h5v9h4",
        "limiter" => "M2 3.5h12M2.5 13L5 6.5 7.5 13 10 6.5l2.5 6.5",
        "bass-channel" => "M5 2.5v11M11 2.5v11M3 10h4M9 5.5h4",
        "master-limiter" => "M2 2.5h12M2 5h12M4 13.5V8M8 13.5V8M12 13.5V8",
        "transient" => "M2 13L5 2.5 7.5 9c1.4 2.5 3.4 3.6 6.5 4",
        "bass-enhancer" => "M1.5 12.5c0-5.5 1.8-8 4-8s3 8 8.5 8M12 2.5v4M10 4.5h4",
        "reverb" => "M3 13V3M6 5a5 5 0 0 1 0 6M9 3.5a8 8 0 0 1 0 9M12 2a11 11 0 0 1 0 12",
        "delay" => "M2.5 13.5v-11M6.3 13.5V6M10 13.5V9M13.5 13.5v-2",
        "modulation" => "M1.5 8c2-6 4.5-6 6.5 0s4.5 6 6.5 0M1.5 8c2 6 4.5 6 6.5 0s4.5-6 6.5 0",
        "pitch-correction" => "M5 2.5V7a3 3 0 0 0 6 0V2.5M8 10v3.5",
        "pitch" => "M5 13V3M2.5 5.5L5 3l2.5 2.5M11 3v10M8.5 10.5L11 13l2.5-2.5",
        "unison" => "M2 8h12M2 8l12-4.5M2 8l12 4.5",
        "mic-modeling" => "M8 2a2 2 0 0 1 2 2v3.5a2 2 0 0 1-4 0V4a2 2 0 0 1 2-2M3.8 7.5a4.2 4.2 0 0 0 8.4 0M8 11.7V14",
        "amp-sim" => "M2 3.5h12v9H2zM2 7h12M4.5 5.2h.1M7 5.2h.1",
        "cab" => "M3 2.5h10v11H3zM8 5a3 3 0 1 0 0 6 3 3 0 0 0 0-6",
        "drum-trigger" => "M2.5 9.5h11v4h-11zM9 2L6.5 5.5h3L7 9",
        "layers" => "M2.5 5.5a5.5 2 0 1 0 11 0 5.5 2 0 1 0-11 0M2.5 5.5V11c0 1.1 2.5 2 5.5 2s5.5-.9 5.5-2V5.5",
        "arpeggiator" => "M2 12.5h2.5M5.5 9.5H8M9 6.5h2.5M12 3.5h2",
        "note-chord" => "M3 4h10M3 8h10M3 12h10",
        "note-scale" => "M2 13h3v-3h3V7h3V4h3",
        "note-transpose" => "M3 11.5h4M9 5.5h4M5 8.5V3M3 5l2-2 2 2",
        "note-velocity" => "M2.5 13.5C9 13.5 13.5 9 13.5 2.5",
        "note-length" => "M2.5 8h11M2.5 5v6M13.5 5v6",
        "note-repeat" => "M2.5 5.5v5M6 5.5v5M9.5 5.5v5M13 5.5v5",
        "note-echo" => "M2 4h5M6 8h4M10 12h3",
        "note-random" => "M2.5 2.5h11v11h-11zM5.5 5.5h.1M10.5 10.5h.1M8 8h.1",
        "note-filter" => "M2 3h12L9.5 8.5v5l-3-1.5V8.5z",
        _ => return None,
    };
    Some(Symbol {
        path,
        colour: processor_colour(processor),
    })
}

#[cfg(test)]
mod tests {
    use mixer_view_model::inserts::{NOTE_EFFECTS, OFFERED};

    #[test]
    fn every_effect_of_ours_has_a_sign_of_its_own() {
        let mut seen = Vec::new();
        for (id, name) in OFFERED.into_iter().chain(NOTE_EFFECTS) {
            let path = super::of(id).unwrap_or_else(|| panic!("{name} has none")).path;
            assert!(!seen.contains(&path), "{name}'s is another's too");
            seen.push(path);
        }
        assert!(super::of("clap:a.plug-in").is_none());
    }

    #[test]
    fn a_sign_has_its_kinds_colour() {
        let colour = |id: &str| super::of(id).and_then(|symbol| symbol.colour);
        assert!(colour("fts:comp").is_some());
        assert_eq!(colour("fts:comp"), colour("fts:master-limiter"), "all of them hold the level");
        assert_ne!(colour("fts:reverb"), colour("fts:delay"));
        assert_eq!(colour("fts:cab"), None);
    }
}
