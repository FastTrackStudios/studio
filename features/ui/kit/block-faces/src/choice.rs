//! Which frame face edits a block: `rig-faces/faces.json`'s entry for it.
//!
//! A block's whole unit, which can be touched: a delay machine, a reverb
//! algorithm, the gate, the compressor's profile's hardware (the Post Comp
//! a Distressor), the EQ's model's, the cab, an amp (by its capture's file
//! name), the modulation, pitch and unison faces, the units drawn for the
//! rest. Which of these a block has is its kind and its algorithm; what
//! its controls are on the block is [`crate::binding`].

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
    /// Every version of it made for another room (the row's, the desktop's,
    /// the tall one, the iPad's, the phone's, an amp's other proportions),
    /// this one first: [`best_tier`] picks one for a box.
    pub tiers: Vec<Tier>,
}

/// One version of a face: its file and its size, as designed.
#[derive(Clone, Debug, PartialEq)]
pub struct Tier {
    pub face: String,
    pub size: (f64, f64),
}

/// The version of a face that fills a `width × height` box most when fitted
/// whole (the share of the box it covers), the first of equals. `None`
/// for no versions.
#[must_use]
pub fn best_tier(tiers: &[Tier], (width, height): (f64, f64)) -> Option<&Tier> {
    let covers = |tier: &Tier| {
        let (w, h) = tier.size;
        if w <= 0.0 || h <= 0.0 || width <= 0.0 || height <= 0.0 {
            return 0.0;
        }
        let scale = (width / w).min(height / h);
        (w * scale) * (h * scale) / (width * height)
    };
    tiers
        .iter()
        .fold(None, |best: Option<(&Tier, f64)>, tier| {
            let cover = covers(tier);
            match best {
                Some((_, most)) if most >= cover - 1e-9 => best,
                _ => Some((tier, cover)),
            }
        })
        .map(|(tier, _)| tier)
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
/// `comp`, `eq`, `cab`, `nam`, `amp-sim`, `modulation`, `pitch`, `unison`,
/// `saturation`, `limiter`, `pitch-correction`, `transient`, `drum-trigger`) set up as `pick`,
/// in manifest `doc` (`rig-faces/faces.json`, parsed), if it has one.
#[must_use]
pub fn editor_face_in(doc: &Value, kind: &str, pick: Pick<'_>) -> Option<EditorFace> {
    let entry = match kind {
        "delay" => by_algorithm(doc.get("time")?.get("delay")?, pick.algorithm, "digital")?,
        "reverb" => by_algorithm(doc.get("time")?.get("reverb")?, pick.algorithm, "hall")?,
        "gate" => doc.get("gate")?,
        "comp" if pick.name.to_lowercase().contains("post comp") => doc.get("post_comp")?,
        // A compressor's profile's hardware (the Distressor's is the post
        // compressor's), else the scope.
        "comp" if pick.algorithm == Some(DISTRESSOR) => doc.get("post_comp")?,
        "comp" => model(doc, kind, pick.algorithm).or_else(|| doc.get("comp"))?,
        // An EQ's hardware model, else (the parametric) the band EQ.
        "eq" => model(doc, kind, pick.algorithm).or_else(|| doc.get("eq").filter(|_| pick.bands))?,
        "cab" => doc.get("cab")?,
        "nam" => by_words(doc.get("amps")?, pick.capture)?,
        // A modulation profile's family: the wah's own unit, else the
        // modulation faces' (the chorus for none).
        "modulation" if pick.algorithm == Some("wah") => by_words(doc.get("input")?, "wah")?,
        "modulation" => by_algorithm(doc.get("modulation")?, pick.algorithm, "chorus")?,
        // A pitch block by its name (a transposer, a dive bomb, a
        // harmonizer), else the voices.
        "pitch" => {
            let input = doc.get("input")?;
            let pitched = |entry: &&Value| {
                entry
                    .get("ns")
                    .and_then(Value::as_str)
                    .is_some_and(|ns| ["pitch", "transpose", "dive", "harm"].contains(&ns))
            };
            by_words(input, pick.name).filter(pitched).or_else(|| by_words(input, "pitch"))?
        }
        "unison" => by_words(doc.get("input")?, "doubler")?,
        // An amp model wears the amps' faces as a capture does.
        "amp-sim" => by_words(doc.get("amps")?, pick.capture)?,
        // The units drawn for the blocks with no hardware face, each
        // algorithm by its index (the first for a kind with one).
        "saturation" | "limiter" | "pitch-correction" | "transient" | "drum-trigger" => {
            by_algorithm(doc.get("units")?.get(kind)?, pick.algorithm, "0")?
        }
        _ => return None,
    };
    face_of(entry)
}

/// The compressor's Distressor profile, by its index (`comp::profiles`).
const DISTRESSOR: &str = "8";

/// The `models` entry of a compressor's profile or an EQ's model, by its
/// index (none for one with no hardware of its own).
fn model<'a>(doc: &'a Value, kind: &str, index: Option<&str>) -> Option<&'a Value> {
    let index = index?;
    doc.get("models")?.get(kind)?.as_array()?.iter().find(|e| {
        e.get("match")
            .and_then(Value::as_array)
            .is_some_and(|words| words.iter().any(|w| w.as_str() == Some(index)))
    })
}

/// The first entry one of whose `match` words `name` has (`a+b` needs
/// every word), as the routing grid picks.
fn by_words<'a>(entries: &'a Value, name: &str) -> Option<&'a Value> {
    let name = name.to_lowercase();
    if name.is_empty() {
        return None;
    }
    entries.as_array()?.iter().find(|e| {
        e.get("match").and_then(Value::as_array).is_some_and(|words| {
            words
                .iter()
                .filter_map(Value::as_str)
                .any(|w| w.split('+').all(|part| name.contains(part.trim())))
        })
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
    let face = made.get("face")?.as_str()?.to_string();
    let size = (size.first()?.as_f64()?, size.get(1)?.as_f64()?);
    let mut tiers = vec![Tier { face: face.clone(), size }];
    for tier in tiers_of(entry) {
        if !tiers.iter().any(|known| known.face == tier.face) {
            tiers.push(tier);
        }
    }
    Some(EditorFace {
        face,
        namespace,
        size,
        tiers,
    })
}

/// A manifest entry's versions with sizes: its own, its row's, its tall
/// one, its iPad's and phone's, and each one's proportioned variants.
fn tiers_of(entry: &Value) -> Vec<Tier> {
    let sized = |value: &Value, size_key: &str, face_key: &str| -> Option<Tier> {
        let size = value.get(size_key)?.as_array()?;
        Some(Tier {
            face: value.get(face_key)?.as_str()?.to_string(),
            size: (size.first()?.as_f64()?, size.get(1)?.as_f64()?),
        })
    };
    let variants = |value: &Value| -> Vec<Tier> {
        value
            .get("variants")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| sized(v, "size", "face"))
            .collect()
    };
    let mut out: Vec<Tier> = Vec::new();
    out.extend(entry.get("row").and_then(|r| sized(r, "size", "face")));
    out.extend(sized(entry, "size", "face"));
    out.extend(variants(entry));
    out.extend(sized(entry, "tall_size", "tall"));
    for room in ["ipad", "phone", "portrait"] {
        if let Some(tier) = entry.get("tiers").and_then(|t| t.get(room)) {
            out.extend(sized(tier, "size", "face"));
            out.extend(variants(tier));
        }
    }
    out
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
        Pick {
            algorithm,
            ..Pick::default()
        }
    }

    #[test]
    fn the_post_comp_wears_the_distressor_and_the_pre_comp_the_scope() {
        let post = Pick {
            name: "Post Comp",
            ..Pick::default()
        };
        assert_eq!(editor_face_in(&doc(), "comp", post).expect("post").namespace, "dist");
        let pre = Pick {
            name: "Pre Comp",
            ..Pick::default()
        };
        assert_eq!(editor_face_in(&doc(), "comp", pre).expect("pre").face, "56-comp-scope");
    }

    #[test]
    fn an_eq_with_bands_wears_the_eq_row_and_a_level_only_one_none() {
        let bands = Pick {
            bands: true,
            ..Pick::default()
        };
        assert_eq!(editor_face_in(&doc(), "eq", bands).expect("eq").face, "52-amp-eq-row");
        assert_eq!(editor_face_in(&doc(), "eq", Pick::default()), None);
    }

    #[test]
    fn an_amp_capture_wears_its_amp_by_its_file_name() {
        let deluxe = Pick {
            capture: "CLEAN - Fender Deluxe Reverb 1965.nam",
            ..Pick::default()
        };
        assert_eq!(editor_face_in(&doc(), "nam", deluxe).expect("deluxe").namespace, "deluxe");
        let trio = Pick {
            capture: "JM Vibroverb Dumble Two-Rock blend.nam",
            ..Pick::default()
        };
        assert_eq!(editor_face_in(&doc(), "nam", trio).expect("trio").namespace, "trio");
        let drive = Pick {
            capture: "King of Tone ver4 Red.nam",
            ..Pick::default()
        };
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
        assert_eq!(
            editor_face_in(&doc(), "delay", Pick::default()).expect("digital").face,
            "61-dly-digital"
        );
        assert_eq!(
            editor_face_in(&doc(), "reverb", named(Some("no-such"))).expect("hall").face,
            "81-verb-hall"
        );
        assert_eq!(
            editor_face_in(&doc(), "reverb", named(Some("plate"))).expect("plate").face,
            "82-verb-plate"
        );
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

    fn tier(face: &str, w: f64, h: f64) -> Tier {
        Tier {
            face: face.to_string(),
            size: (w, h),
        }
    }

    #[test]
    fn a_face_carries_every_version_its_entry_has() {
        let doc = json!({ "time": { "delay": [ { "match": ["tape"], "face": "60-dly-tape", "ns": "dly", "size": [960.0, 164.0],
            "tall": "60-dly-tape-tall", "tall_size": [760.0, 328.0],
            "tiers": { "ipad": { "face": "60-dly-tape-ipad", "size": [510.0, 164.0] }, "phone": { "face": "60-dly-tape-phone", "size": [760.0, 164.0] } } } ] } });
        let face = editor_face_in(&doc, "delay", named(Some("tape"))).expect("tape");
        let files: Vec<&str> = face.tiers.iter().map(|t| t.face.as_str()).collect();
        assert_eq!(files, ["60-dly-tape", "60-dly-tape-tall", "60-dly-tape-ipad", "60-dly-tape-phone"]);
    }

    #[test]
    fn the_version_that_fills_the_box_most_is_drawn() {
        let tiers = [tier("desk", 960.0, 164.0), tier("tall", 760.0, 328.0), tier("pane", 510.0, 164.0)];
        // A wide desktop row: the desktop face.
        assert_eq!(best_tier(&tiers, (1684.0, 237.0)).map(|t| t.face.as_str()), Some("desk"));
        // An iPad's row with the sidebar out: the tall one.
        assert_eq!(best_tier(&tiers, (598.0, 237.0)).map(|t| t.face.as_str()), Some("tall"));
        // Equals: the first.
        assert_eq!(
            best_tier(&[tier("a", 100.0, 50.0), tier("b", 200.0, 100.0)], (400.0, 100.0)).map(|t| t.face.as_str()),
            Some("a")
        );
        assert_eq!(best_tier(&[], (400.0, 100.0)), None);
    }
}
