//! What a frame face's controls are on a block.
//!
//! The faces (`plugin-faces`, `rig-faces/faces.json`) were designed against
//! old Signal's blocks: `dly/time`, `verb/decay`, `gate/threshold`: an
//! address is `<namespace>/<leaf>`, its value in the face's own units (its
//! catalog's range). The blocks now are the effect contracts' (`delay`,
//! `reverb`, `gate`, `comp`: ids and ranges of their own). This is the one
//! place that says which leaf is which parameter, and how a value converts
//! each way. A leaf with no row here is not bound: the face draws it at its
//! default and an edit of it changes nothing (which is the truth: the block
//! has no such control).
//!
//! `on` is the block's bypass (on = not bypassed), not a parameter: the
//! caller handles it.

/// How a face's value becomes the block's, and back.
#[derive(Clone, Copy)]
enum Scale {
    /// The same number.
    Same,
    /// The face's −1…1 is the block's 0…1.
    Bipolar,
    /// The face stops short of the block's top: a value past it is held there.
    Capped(f64),
}

impl Scale {
    fn to_face(self, block: f64) -> f64 {
        match self {
            Self::Same => block,
            Self::Bipolar => block * 2.0 - 1.0,
            Self::Capped(top) => block.min(top),
        }
    }

    fn to_block(self, face: f64) -> f64 {
        match self {
            Self::Same | Self::Capped(_) => face,
            Self::Bipolar => (face + 1.0) / 2.0,
        }
    }
}

/// One bound control: the face's leaf, the block's parameter key, the scale.
struct Row {
    leaf: &'static str,
    key: &'static str,
    scale: Scale,
}

const fn row(leaf: &'static str, key: &'static str, scale: Scale) -> Row {
    Row { leaf, key, scale }
}

/// The delay face (`dly/`) on the delay block.
const DELAY: &[Row] = &[
    row("time", "time_l", Scale::Same),
    row("feedback", "feedback", Scale::Capped(0.95)),
    row("mix", "mix", Scale::Same),
    row("tap_div_l", "div_l", Scale::Same),
    row("sync", "time_sync", Scale::Same),
];

/// The reverb face (`verb/`) on the reverb block.
const REVERB: &[Row] = &[
    row("decay", "decay", Scale::Same),
    row("size", "size", Scale::Same),
    row("predelay", "predelay", Scale::Same),
    row("damping", "damping", Scale::Same),
    row("damp", "damping", Scale::Same),
    row("modulation", "modulation", Scale::Same),
    row("mix", "mix", Scale::Same),
    row("density", "diffusion", Scale::Same),
    row("tone", "tone", Scale::Bipolar),
];

/// The gate and compressor faces use the contracts' own names.
const DYNAMICS: &[Row] = &[
    row("threshold", "threshold", Scale::Same),
    row("attack", "attack", Scale::Same),
    row("release", "release", Scale::Same),
    row("hold", "hold", Scale::Same),
    row("range", "range", Scale::Same),
    row("hysteresis", "hysteresis", Scale::Same),
    row("ratio", "ratio", Scale::Same),
    row("knee", "knee", Scale::Same),
    row("makeup", "makeup", Scale::Same),
];

/// The rows of a face's namespace (none: nothing of it is bound).
fn rows(namespace: &str) -> &'static [Row] {
    match namespace {
        "dly" => DELAY,
        "verb" => REVERB,
        "gate" | "comp" => DYNAMICS,
        _ => &[],
    }
}

/// A block's parameter as the face's leaf has it: `(leaf, value)`, or
/// `None` when no face control is this parameter.
#[must_use]
pub fn to_face(namespace: &str, key: &str, value: f64) -> Option<(&'static str, f64)> {
    rows(namespace).iter().find(|r| r.key == key).map(|r| (r.leaf, r.scale.to_face(value)))
}

/// A face edit of `leaf` as the block's: `(key, value)`, or `None` when
/// the leaf is not bound (an edit of it changes nothing).
#[must_use]
pub fn to_block(namespace: &str, leaf: &str, value: f64) -> Option<(&'static str, f64)> {
    rows(namespace).iter().find(|r| r.leaf == leaf).map(|r| (r.key, r.scale.to_block(value)))
}

/// A block's parameters (by key) as the leaves a face is given, under the
/// namespace the face's manifest entry names: a leaf with two rows (reverb's
/// `damping` and `damp`) is given both.
#[must_use]
pub fn leaves(namespace: &str, params: &[(String, f64)]) -> Vec<(String, f64)> {
    params
        .iter()
        .flat_map(|(key, value)| rows(namespace).iter().filter(move |r| r.key == key).map(move |r| (r.leaf.to_string(), r.scale.to_face(*value))))
        .collect()
}

/// The namespace a block kind's faces use, for the grid's previews, which
/// are given leaves before the manifest has said which face: a kind has one.
#[must_use]
pub fn namespace_of(kind: &str) -> Option<&'static str> {
    match kind {
        "delay" => Some("dly"),
        "reverb" => Some("verb"),
        "gate" => Some("gate"),
        "comp" => Some("comp"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leaf_goes_to_its_parameter_and_back() {
        let (key, value) = to_block("dly", "time", 375.0).expect("bound");
        assert_eq!((key, value), ("time_l", 375.0));
        assert_eq!(to_face("dly", key, value), Some(("time", 375.0)));
    }

    #[test]
    fn the_reverbs_tone_is_bipolar_on_the_face_only() {
        assert_eq!(to_block("verb", "tone", -1.0), Some(("tone", 0.0)));
        assert_eq!(to_block("verb", "tone", 1.0), Some(("tone", 1.0)));
        assert_eq!(to_face("verb", "tone", 0.5), Some(("tone", 0.0)));
    }

    #[test]
    fn feedback_past_the_faces_top_is_held_there() {
        assert_eq!(to_face("dly", "feedback", 1.1), Some(("feedback", 0.95)));
    }

    #[test]
    fn a_leaf_the_block_lacks_is_not_bound() {
        assert_eq!(to_block("dly", "mod_depth", 0.5), None);
        assert_eq!(to_block("nowhere", "time", 1.0), None);
        assert_eq!(to_face("dly", "wow", 0.5), None);
    }

    #[test]
    fn the_dynamics_faces_use_the_contracts_names() {
        for leaf in ["threshold", "attack", "release", "hold", "range", "hysteresis", "ratio", "knee", "makeup"] {
            assert_eq!(to_block("gate", leaf, 1.0), Some((leaf, 1.0)));
            assert_eq!(to_block("comp", leaf, 1.0), Some((leaf, 1.0)));
        }
    }

    #[test]
    fn a_blocks_parameters_become_the_faces_leaves() {
        let params = [("damping".to_string(), 0.3), ("tone".to_string(), 0.75), ("wow".to_string(), 0.1)];
        let leaves = leaves("verb", &params);
        assert!(leaves.contains(&("damping".to_string(), 0.3)));
        assert!(leaves.contains(&("damp".to_string(), 0.3)));
        assert!(leaves.contains(&("tone".to_string(), 0.5)));
        assert_eq!(leaves.len(), 3);
    }

    #[test]
    fn every_row_round_trips() {
        for (namespace, table) in [("dly", DELAY), ("verb", REVERB), ("gate", DYNAMICS)] {
            for r in table {
                let (key, v) = to_block(namespace, r.leaf, 0.25).expect("bound");
                assert_eq!(key, r.key);
                let (leaf, back) = to_face(namespace, key, v).expect("bound");
                assert!(rows(namespace).iter().any(|x| x.leaf == leaf));
                assert!((back - 0.25).abs() < 1e-9 || matches!(r.scale, Scale::Capped(_)), "{namespace}/{}", r.leaf);
            }
        }
    }
}
