//! Which frame face edits a block: `rig-faces/faces.json`'s entry for it.
//!
//! The routing grid draws each block's small preview face (`blocks` in the
//! manifest, in `routing_canvas`); the FX row draws the block's whole unit,
//! which can be touched: a delay machine, a reverb algorithm, the gate, the
//! compressor (the Post Comp a Distressor), the EQ, the cab, an amp (by
//! its capture's file name). Which of these a block has is its kind (and, for a delay or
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

/// What picks a block's face beyond its kind.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pick<'a> {
    /// A delay's machine or a reverb's algorithm.
    pub algorithm: Option<&'a str>,
    /// The block's name (`Post Comp`: the Distressor).
    pub name: &'a str,
    /// A capture block's file name (an amp's, which names its amp).
    pub capture: &'a str,
    /// An EQ block has bands (a level-only EQ, the boost, has no face).
    pub bands: bool,
}

/// The face that edits a block of `kind` (`delay`, `reverb`, `gate`,
/// `comp`, `eq`, `cab`, `nam`), if the manifest has one.
#[must_use]
pub fn editor_face(kind: &str, pick: Pick<'_>) -> Option<EditorFace> {
    editor_face_in(manifest()?, kind, pick)
}

/// As [`editor_face`], in manifest `doc` (`faces.json`, parsed).
#[must_use]
pub fn editor_face_in(doc: &Value, kind: &str, pick: Pick<'_>) -> Option<EditorFace> {
    let entry = match kind {
        "delay" => by_algorithm(doc.get("time")?.get("delay")?, pick.algorithm, "digital")?,
        "reverb" => by_algorithm(doc.get("time")?.get("reverb")?, pick.algorithm, "hall")?,
        "gate" => doc.get("gate")?,
        "comp" if pick.name.to_lowercase().contains("post comp") => doc.get("post_comp")?,
        "comp" => doc.get("comp")?,
        "eq" if pick.bands => doc.get("eq")?,
        "cab" => doc.get("cab")?,
        "nam" => by_words(doc.get("amps")?, pick.capture)?,
        _ => return None,
    };
    face_of(entry)
}

/// The first entry one of whose `match` words `name` has (`a+b` needs
/// every word), as the routing grid picks.
fn by_words<'a>(entries: &'a Value, name: &str) -> Option<&'a Value> {
    let name = name.to_lowercase();
    if name.is_empty() {
        return None;
    }
    entries.as_array()?.iter().find(|e| {
        e.get("match")
            .and_then(Value::as_array)
            .is_some_and(|words| words.iter().filter_map(Value::as_str).any(|w| w.split('+').all(|part| name.contains(part.trim()))))
    })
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
            "post_comp": { "face": "55-post-comp-distressor", "ns": "dist", "size": [960.0, 340.0] },
            "eq": { "face": "52-amp-eq", "ns": "eq", "size": [792.0, 392.0], "row": { "face": "52-amp-eq-row", "size": [860.0, 254.0] } },
            "cab": { "face": "54-cab-2x12", "ns": "cab", "size": [392.0, 392.0] },
            "amps": [
                { "match": ["vibroverb+dumble+two-rock"], "face": "27-amp-jm-trio", "ns": "trio", "size": [1180.0, 392.0] },
                { "match": ["deluxe reverb", "deluxe"], "face": "24-amp-deluxe", "ns": "deluxe", "size": [792.0, 392.0] },
            ],
        })
    }

    fn named(algorithm: Option<&str>) -> Pick<'_> {
        Pick { algorithm, ..Pick::default() }
    }

    #[test]
    fn the_post_comp_wears_the_distressor_and_the_pre_comp_the_scope() {
        let post = Pick { name: "Post Comp", ..Pick::default() };
        assert_eq!(editor_face_in(&doc(), "comp", post).expect("post").namespace, "dist");
        let pre = Pick { name: "Pre Comp", ..Pick::default() };
        assert_eq!(editor_face_in(&doc(), "comp", pre).expect("pre").face, "56-comp-scope");
    }

    #[test]
    fn an_eq_with_bands_wears_the_eq_row_and_a_level_only_one_none() {
        let bands = Pick { bands: true, ..Pick::default() };
        assert_eq!(editor_face_in(&doc(), "eq", bands).expect("eq").face, "52-amp-eq-row");
        assert_eq!(editor_face_in(&doc(), "eq", Pick::default()), None);
    }

    #[test]
    fn an_amp_capture_wears_its_amp_by_its_file_name() {
        let deluxe = Pick { capture: "CLEAN - Fender Deluxe Reverb 1965.nam", ..Pick::default() };
        assert_eq!(editor_face_in(&doc(), "nam", deluxe).expect("deluxe").namespace, "deluxe");
        let trio = Pick { capture: "JM Vibroverb Dumble Two-Rock blend.nam", ..Pick::default() };
        assert_eq!(editor_face_in(&doc(), "nam", trio).expect("trio").namespace, "trio");
        let drive = Pick { capture: "King of Tone ver4 Red.nam", ..Pick::default() };
        assert_eq!(editor_face_in(&doc(), "nam", drive), None, "a drive's capture is no amp");
        assert_eq!(editor_face_in(&doc(), "cab", Pick::default()).expect("cab").face, "54-cab-2x12");
    }

    #[test]
    fn a_delay_wears_its_machines_face() {
        let face = editor_face_in(&doc(), "delay", named(Some("Tape"))).expect("tape");
        assert_eq!((face.face.as_str(), face.namespace.as_str()), ("60-dly-tape", "dly"));
    }

    #[test]
    fn an_unnamed_algorithm_takes_the_default() {
        assert_eq!(editor_face_in(&doc(), "delay", Pick::default()).expect("digital").face, "61-dly-digital");
        assert_eq!(editor_face_in(&doc(), "reverb", named(Some("no-such"))).expect("hall").face, "81-verb-hall");
        assert_eq!(editor_face_in(&doc(), "reverb", named(Some("plate"))).expect("plate").face, "82-verb-plate");
    }

    #[test]
    fn the_face_made_for_the_row_is_taken_when_there_is_one() {
        let gate = editor_face_in(&doc(), "gate", Pick::default()).expect("gate");
        assert_eq!((gate.face.as_str(), gate.size), ("51-gate-row", (860.0, 254.0)));
        assert_eq!(editor_face_in(&doc(), "comp", Pick::default()).expect("comp").face, "56-comp-scope");
    }

    #[test]
    fn a_kind_without_a_face_has_none() {
        assert_eq!(editor_face_in(&doc(), "eq", Pick::default()), None);
        assert_eq!(editor_face_in(&json!({}), "delay", Pick::default()), None);
    }
}
