//! Which frame face edits a block: `rig-faces/faces.json`'s entry for it.
//!
//! The routing grid draws each block's small preview face (`blocks` in the
//! manifest, in `routing_canvas`); the FX row draws the block's whole unit,
//! which can be touched: a delay machine, a reverb algorithm, the gate, the
//! compressor. Which of these a block has is its kind (and, for a delay or
//! a reverb, its algorithm); what its controls are on the block is
//! [`super::face_binding`].

use std::sync::OnceLock;

use serde_json::Value;

/// The face that edits a block.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorFace {
    /// The face's file, without its extension (`60-dly-tape`).
    pub face: String,
    /// The namespace its addresses are under (`dly`).
    pub namespace: String,
    /// Its size, as designed: its proportions.
    pub size: (f64, f64),
}

// layout:allow(static) the manifest, read once from the faces folder
static MANIFEST: OnceLock<Option<Value>> = OnceLock::new();

fn manifest() -> Option<&'static Value> {
    MANIFEST
        .get_or_init(|| {
            let path = super::faces_dir().join("rig-faces").join("faces.json");
            std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok())
        })
        .as_ref()
}

/// The face that edits a block of `kind` (`delay`, `reverb`, `gate`,
/// `comp`) running `algorithm`, if the manifest has one.
#[must_use]
pub fn editor_face(kind: &str, algorithm: Option<&str>) -> Option<EditorFace> {
    editor_face_in(manifest()?, kind, algorithm)
}

fn editor_face_in(doc: &Value, kind: &str, algorithm: Option<&str>) -> Option<EditorFace> {
    let entry = match kind {
        "delay" => by_algorithm(doc.get("time")?.get("delay")?, algorithm, "digital")?,
        "reverb" => by_algorithm(doc.get("time")?.get("reverb")?, algorithm, "hall")?,
        "gate" => doc.get("gate")?,
        "comp" => doc.get("comp")?,
        _ => return None,
    };
    face_of(entry)
}

/// The entry whose `match` names `algorithm`, else the one for `default`.
fn by_algorithm<'a>(entries: &'a Value, algorithm: Option<&str>, default: &str) -> Option<&'a Value> {
    let named = |wanted: &str| {
        entries.as_array()?.iter().find(|e| {
            e.get("match")
                .and_then(Value::as_array)
                .is_some_and(|words| words.iter().filter_map(Value::as_str).any(|w| w == wanted))
        })
    };
    algorithm.and_then(|a| named(&a.to_lowercase())).or_else(|| named(default))
}

/// An entry's face for the FX row: the one made for it (`row`) when it has
/// one, else its own.
fn face_of(entry: &Value) -> Option<EditorFace> {
    let namespace = entry.get("ns")?.as_str()?.to_string();
    let made = entry.get("row").unwrap_or(entry);
    let size = made.get("size").or_else(|| entry.get("size"))?.as_array()?;
    Some(EditorFace {
        face: made.get("face")?.as_str()?.to_string(),
        namespace,
        size: (size.first()?.as_f64()?, size.get(1)?.as_f64()?),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn doc() -> Value {
        json!({
            "time": {
                "delay": [
                    { "match": ["tape"], "face": "60-dly-tape", "ns": "dly", "size": [960.0, 164.0] },
                    { "match": ["digital"], "face": "61-dly-digital", "ns": "dly", "size": [960.0, 164.0] },
                ],
                "reverb": [
                    { "match": ["hall"], "face": "81-verb-hall", "ns": "verb", "size": [960.0, 164.0] },
                    { "match": ["plate"], "face": "82-verb-plate", "ns": "verb", "size": [960.0, 164.0] },
                ],
            },
            "gate": { "face": "51-gate", "ns": "gate", "size": [250.0, 392.0], "row": { "face": "51-gate-row", "size": [860.0, 254.0] } },
            "comp": { "face": "56-comp-scope", "ns": "comp", "size": [500.0, 254.0] },
        })
    }

    #[test]
    fn a_delay_wears_its_machines_face() {
        let face = editor_face_in(&doc(), "delay", Some("Tape")).expect("tape");
        assert_eq!((face.face.as_str(), face.namespace.as_str()), ("60-dly-tape", "dly"));
    }

    #[test]
    fn an_unnamed_algorithm_takes_the_default() {
        assert_eq!(editor_face_in(&doc(), "delay", None).expect("digital").face, "61-dly-digital");
        assert_eq!(editor_face_in(&doc(), "reverb", Some("no-such")).expect("hall").face, "81-verb-hall");
        assert_eq!(editor_face_in(&doc(), "reverb", Some("plate")).expect("plate").face, "82-verb-plate");
    }

    #[test]
    fn the_face_made_for_the_row_is_taken_when_there_is_one() {
        let gate = editor_face_in(&doc(), "gate", None).expect("gate");
        assert_eq!((gate.face.as_str(), gate.size), ("51-gate-row", (860.0, 254.0)));
        assert_eq!(editor_face_in(&doc(), "comp", None).expect("comp").face, "56-comp-scope");
    }

    #[test]
    fn a_kind_without_a_face_has_none() {
        assert_eq!(editor_face_in(&doc(), "eq", None), None);
        assert_eq!(editor_face_in(&json!({}), "delay", None), None);
    }
}
