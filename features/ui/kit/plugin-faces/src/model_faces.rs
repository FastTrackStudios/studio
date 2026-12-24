//! The hardware faces drawn for the compressor's profiles and the EQ's
//! models (the `comp` and `eq` plugins' units), in the rig's set: each a
//! copy under the rig's plugin with the file Signal knows it by, and
//! `faces.json`'s `models`, each by its profile's (model's) index in its
//! contract's list (`comp::profiles`, `eq::models`).

use serde_json::{Value, json};

use crate::face::{Face, face_size};
use crate::rig_faces::PLUGIN;

/// One model's face: its index in its contract's list, its name there, the
/// face drawn for it (its plugin's file) and its file in the rig's set.
pub struct Model {
    pub index: usize,
    pub name: &'static str,
    pub source: &'static str,
    pub file: &'static str,
}

const fn model(index: usize, name: &'static str, source: &'static str, file: &'static str) -> Model {
    Model { index, name, source, file }
}

/// The compressor's profiles with a unit of their own (Control keeps the
/// scope; the Distressor wears the rig's post compressor).
pub const COMPRESSORS: &[Model] = &[
    model(1, "1176", "01-fet-black", "140-comp-1176"),
    model(2, "LA-2A", "04-opto-leveler", "143-comp-la2a"),
    model(3, "CL 1B", "05-opto-comp", "144-comp-cl1b"),
    model(4, "Fairchild 670", "06-twin-valve", "145-comp-fairchild"),
    model(5, "Manley Vari-Mu", "07-vari-mu", "146-comp-vari-mu"),
    model(6, "SSL Bus", "08-bus-comp", "147-comp-ssl-bus"),
    model(7, "dbx 160", "09-vca-comp", "148-comp-dbx160"),
    model(9, "1176 Silver", "02-fet-silver", "141-comp-1176-silver"),
    model(10, "1176 LN", "03-fet-late", "142-comp-1176-ln"),
];

/// The EQ's hardware models (the Default, the parametric, keeps the rig's
/// band EQ). The SSL E and G share the console.
pub const EQS: &[Model] = &[
    model(1, "Pultec EQP-1A", "01-program-eq", "150-eq-pultec"),
    model(2, "Neve 1073", "04-classa-eq", "151-eq-neve"),
    model(3, "API 550A", "03-proportional-eq", "152-eq-api"),
    model(4, "SSL E", "02-console-eq", "153-eq-ssl"),
    model(5, "SSL G", "02-console-eq", "153-eq-ssl"),
];

/// Each kind's models, and the plugin their faces are drawn under.
const KINDS: &[(&str, &str, &[Model])] = &[("comp", "comp", COMPRESSORS), ("eq", "eq", EQS)];

/// The copies of the models' faces in the rig's set, from `faces` (the
/// plugins' own, as `crate::all` makes them): one per file.
#[must_use]
pub fn copies(faces: &[Face]) -> Vec<Face> {
    let mut out: Vec<Face> = Vec::new();
    for (_, plugin, models) in KINDS {
        for m in *models {
            if out.iter().any(|f| f.file == m.file) {
                continue;
            }
            let Some(source) = faces.iter().find(|f| f.plugin == *plugin && f.file == m.source) else {
                continue;
            };
            out.push(Face {
                file: m.file,
                plugin: PLUGIN,
                scene: source.scene.clone(),
                params: source.params.clone(),
                streams: source.streams.clone(),
            });
        }
    }
    out
}

/// A face's namespace: its controls' (`fet/input` → `fet`).
fn namespace(face: &Face) -> Option<&str> {
    face.params.first().and_then(|p| p.addr.0.split_once('/')).map(|(ns, _)| ns)
}

/// `faces.json`'s `models`: each kind's models by index, given the
/// plugins' faces (`comp_*`, `eq`).
#[must_use]
pub fn manifest_of(faces: &[Face]) -> Value {
    let mut sections = serde_json::Map::new();
    for (kind, plugin, models) in KINDS {
        let entries: Vec<Value> = models
            .iter()
            .filter_map(|m| {
                let face = faces.iter().find(|f| f.plugin == *plugin && f.file == m.source)?;
                let (w, h) = face_size(face);
                Some(json!({ "match": [m.index.to_string()], "name": m.name, "face": m.file, "ns": namespace(face)?, "size": [w.round(), h.round()] }))
            })
            .collect();
        sections.insert((*kind).to_string(), Value::Array(entries));
    }
    Value::Object(sections)
}

/// [`manifest_of`] the plugins' faces, built for it.
#[must_use]
pub fn manifest() -> Value {
    let mut faces = crate::comp_fet::faces();
    faces.extend(crate::comp_tube::faces());
    faces.extend(crate::comp_vca::faces());
    faces.extend(crate::eq::faces());
    manifest_of(&faces)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_model_has_its_face_in_the_rigs_set() {
        let all = crate::all();
        for (_, _, models) in KINDS {
            for m in *models {
                assert!(all.iter().any(|f| f.plugin == PLUGIN && f.file == m.file), "{}", m.file);
            }
        }
        let doc = manifest();
        assert_eq!(doc["comp"].as_array().map(Vec::len), Some(COMPRESSORS.len()));
        assert_eq!(doc["comp"][0]["ns"], "fet");
        assert_eq!(doc["eq"][0]["ns"], "progeq");
    }
}
