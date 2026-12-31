//! Signal's factory library: the presets (block and module), the profiles
//! and the captures that ship with Signal (`apps/signal/factory/`, in the
//! app's Resources), installed into Signal's home as it starts.
//!
//! The user's own library wins: a factory file goes in where the home has
//! none, or where the home's is still exactly what the factory last put
//! there (its hash kept in `factory/installed.json`); one the user changed,
//! or made themselves, is never overwritten. So a newer factory updates
//! what the user never touched, and nothing else.
//!
//! Factory files name the captures folder as
//! [`crate::import_old::CAPTURES_TOKEN`]; installed, it is the home's
//! `captures/` folder. The captures themselves (`factory/captures/`) come
//! from the private FastTrackStudios/signal-factory-captures at build time
//! (`scripts/signal-factory-captures.sh`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What the factory last installed in a home, by path: each file's hash.
const INSTALLED: &str = "factory/installed.json";

/// Where this build's factory library is: `SIGNAL_FACTORY`, else the app's
/// Resources (`Signal.app/Contents/Resources/factory`), else beside the
/// program, else this crate's own folder (a build from the checkout).
#[must_use]
pub fn bundled() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let dir = exe.as_deref().and_then(Path::parent);
    [
        std::env::var_os("SIGNAL_FACTORY").map(PathBuf::from),
        dir.map(|d| d.join("../Resources/factory")),
        dir.map(|d| d.join("factory")),
        Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("factory")),
    ]
    .into_iter()
    .flatten()
    .find(|p| p.join("presets").is_dir())
}

/// What an install did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Installed {
    pub written: usize,
    pub kept: usize,
    pub unchanged: usize,
}

/// FNV-1a, 64 bits: the same on every build and machine (what the record
/// is compared across).
fn hash(bytes: &[u8]) -> String {
    let h = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("{h:016x}")
}

/// Every file under `dir`, as its path from `dir` (`/`-separated), in order.
fn files(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_owned()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(rel) = path.strip_prefix(dir) {
                let rel = rel.to_string_lossy().replace('\\', "/");
                if !rel.split('/').any(|part| part.starts_with('.')) {
                    out.push(rel);
                }
            }
        }
    }
    out.sort();
    out
}

/// Factory library `factory` into Signal's home `home` (see the module's
/// docs for who wins).
///
/// # Errors
///
/// A file that couldn't be read or written.
pub fn install(factory: &Path, home: &Path) -> Result<Installed, String> {
    let captures = home.join("captures").display().to_string();
    // The path as it sits inside a JSON string.
    let escaped = serde_json::to_string(&captures).map_err(|why| why.to_string())?;
    let escaped = &escaped[1..escaped.len() - 1];
    let record_path = home.join(INSTALLED);
    let mut record: BTreeMap<String, String> = std::fs::read(&record_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let mut done = Installed::default();
    for rel in files(factory) {
        let from = factory.join(&rel);
        let bytes = std::fs::read(&from).map_err(|why| format!("{}: {why}", from.display()))?;
        let bytes = if rel.ends_with(".json") {
            String::from_utf8_lossy(&bytes)
                .replace(crate::import_old::CAPTURES_TOKEN, escaped)
                .into_bytes()
        } else {
            bytes
        };
        let to = home.join(&rel);
        let mine = std::fs::read(&to).ok();
        match mine {
            Some(now) if now == bytes => {
                record.insert(rel, hash(&bytes));
                done.unchanged += 1;
                continue;
            }
            // Changed or made by the user: theirs.
            Some(now) if record.get(&rel) != Some(&hash(&now)) => {
                done.kept += 1;
                continue;
            }
            // Deleted or renamed by the user: it stays so. A capture isn't
            // one they'd miss from a list, but from a sound: put back.
            None if record.contains_key(&rel) && !rel.starts_with("captures/") => {
                done.kept += 1;
                continue;
            }
            _ => {}
        }
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).map_err(|why| format!("{}: {why}", dir.display()))?;
        }
        let mut tmp = to.clone().into_os_string();
        tmp.push(".tmp");
        std::fs::write(&tmp, &bytes).map_err(|why| format!("{}: {why}", to.display()))?;
        std::fs::rename(&tmp, &to).map_err(|why| format!("{}: {why}", to.display()))?;
        record.insert(rel, hash(&bytes));
        done.written += 1;
    }
    if let Some(dir) = record_path.parent() {
        std::fs::create_dir_all(dir).map_err(|why| why.to_string())?;
    }
    std::fs::write(&record_path, serde_json::to_vec_pretty(&record).map_err(|why| why.to_string())?).map_err(|why| why.to_string())?;
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(dir: &Path, rel: &str, text: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Every block of kind delay in `value`, wherever it is, and every
    /// delay preset's own values.
    fn delays(value: &serde_json::Value, out: &mut Vec<serde_json::Value>) {
        if value.pointer("/kind/signal").and_then(|k| k.as_str()) == Some("delay") {
            out.push(value.clone());
        }
        match value {
            serde_json::Value::Array(all) => all.iter().for_each(|v| delays(v, out)),
            serde_json::Value::Object(all) => all.values().for_each(|v| delays(v, out)),
            _ => {}
        }
    }

    /// Every factory delay plays the time it did before a new delay opened
    /// synced: what a file says is kept, and a note one leaves out is the
    /// dotted eighth it was.
    #[test]
    fn every_factory_delay_keeps_its_times() {
        let factory = Path::new(env!("CARGO_MANIFEST_DIR")).join("factory");
        let mut found = Vec::new();
        for rel in files(&factory).iter().filter(|rel| rel.ends_with(".json")) {
            let text = std::fs::read_to_string(factory.join(rel)).unwrap();
            let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{rel}: {e}"));
            delays(&value, &mut found);
            if rel.starts_with("presets/blocks/delay/") {
                let mut block = serde_json::json!({"id": "delay", "kind": {"signal": "delay"}});
                block["params"] = value["params"].clone();
                found.push(block);
            }
        }
        assert!(found.len() > 100, "{} delays", found.len());
        for raw in found {
            let block: signal::Block = serde_json::from_value(raw.clone()).unwrap_or_else(|e| panic!("{e}: {raw}"));
            for (key, was) in [("time_sync", 0.0), ("div_l", 10.0), ("div_r", 10.0)] {
                let said = raw["params"][key].as_f64().unwrap_or(was);
                assert_eq!(block.params[key], said, "{key} of {raw}");
            }
        }
    }

    /// Every value a factory preset gives a MIDI effect, a block's own or in
    /// a module, is of a parameter it has and in its range; every one of
    /// them has a preset.
    #[test]
    fn the_midi_effects_presets_set_parameters_they_have() {
        use note_effects::NoteEffect;
        let presets = Path::new(env!("CARGO_MANIFEST_DIR")).join("factory/presets");
        let read = |rel: &str| -> serde_json::Value { serde_json::from_slice(&std::fs::read(presets.join(rel)).unwrap()).unwrap() };
        let mut set = Vec::new();
        for rel in files(&presets) {
            let kind = rel
                .strip_prefix("blocks/")
                .and_then(|rest| rest.split_once('/'))
                .map(|(kind, _)| kind);
            if let Some(effect) = kind.and_then(NoteEffect::named) {
                set.push((effect.name().to_owned(), read(&rel)["params"].clone()));
            } else if rel.starts_with("modules/Notes/") {
                let module = read(&rel);
                for block in module["blocks"].as_array().unwrap() {
                    let block: signal::Block = serde_json::from_value(block.clone()).unwrap();
                    set.push((block.kind.processor().id, serde_json::to_value(&block.params).unwrap()));
                }
            }
        }
        for effect in NoteEffect::ALL {
            assert!(set.iter().any(|(kind, _)| kind == effect.name()), "{effect:?} has a preset");
        }
        for (kind, params) in set {
            let effect = NoteEffect::named(&kind).unwrap_or_else(|| panic!("no MIDI effect {kind}"));
            let parameters = effect.parameters();
            for (id, value) in params.as_object().unwrap() {
                let at = effect.position(id).unwrap_or_else(|| panic!("{kind} has no {id}"));
                let (value, parameter) = (value.as_f64().unwrap(), &parameters[at]);
                assert!((parameter.min..=parameter.max).contains(&value), "{kind}'s {id} is {value}");
            }
        }
    }

    /// The files `text` (a rig's or a preset's JSON) names in the captures
    /// folder, as `<amp or pedal>/<file>`.
    fn named(text: &str) -> std::collections::BTreeSet<String> {
        let token = format!("{}/", crate::import_old::CAPTURES_TOKEN);
        let after = text.split(token.as_str()).skip(1);
        after.filter_map(|rest| rest.split(['"', '\\']).next()).map(str::to_owned).collect()
    }

    /// Named by the built-in bass rig and not in the factory library yet
    /// (#2518): its blocks say their file is missing.
    const NOT_SHIPPED: [&str; 4] = [
        "Aguilar Tone Hammer/Bethel tone hammer.nam",
        "Aguilar Tone Hammer/Full Flat - Gain 5, Bass 5, Mid Level 5, Mid Freq 5, Treble 5.nam",
        "JHS Kilt/JHS Kilt v1 Fuzz gain 3.nam",
        "JHS Kilt/JHS Kilt v2 OD gain 5.nam",
    ];

    /// A built-in rig names only files the factory's presets name, which
    /// every bundle is checked to have (`scripts/signal-factory-check.sh`):
    /// one of its own would play without its amp wherever Signal is new.
    #[test]
    fn a_built_in_rig_names_only_files_that_ship() {
        let factory = Path::new(env!("CARGO_MANIFEST_DIR")).join("factory");
        let read = |rel: &String| std::fs::read_to_string(factory.join(rel)).unwrap();
        let ships: std::collections::BTreeSet<String> = files(&factory)
            .iter()
            .filter(|rel| rel.ends_with(".json"))
            .flat_map(|rel| named(&read(rel)))
            .collect();
        assert!(ships.len() > 90, "{} files", ships.len());
        let mut missing = std::collections::BTreeSet::new();
        for template in signal_performance::Template::ALL {
            let rig = template.rig(template.name(), crate::import_old::CAPTURES_TOKEN);
            missing.extend(named(&serde_json::to_string(&rig).unwrap()).difference(&ships).cloned());
        }
        assert_eq!(missing.into_iter().collect::<Vec<_>>(), NOT_SHIPPED);
        // The rig a web page falls back on is served the Worship rig's files
        // (`apps/signal/web-assembly/scripts/factory-into.sh`).
        let worship = named(&read(&"profiles/Worship.json".to_owned()));
        let guitar = signal_performance::worship_guitar(crate::import_old::CAPTURES_TOKEN);
        let guitar = named(&serde_json::to_string(&guitar).unwrap());
        assert!(guitar.is_subset(&worship), "{:?}", guitar.difference(&worship));
    }

    #[test]
    fn the_factory_fills_in_updates_what_the_user_left_and_never_overwrites_their_edits() {
        let (factory, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (f, h) = (factory.path(), home.path());
        put(
            f,
            "presets/modules/Time/Ambience · Hall.json",
            r#"{"state": "{captures}/Amp/a.nam"}"#,
        );
        put(f, "presets/blocks/delay/Slap.json", r#"{"params": {"mix": 0.2}}"#);
        put(f, "captures/Amp/a.nam", "capture");
        put(h, "presets/blocks/delay/Mine.json", r#"{"params": {"mix": 0.9}}"#);
        assert_eq!(
            install(f, h).unwrap(),
            Installed {
                written: 3,
                kept: 0,
                unchanged: 0
            }
        );
        let hall = std::fs::read_to_string(h.join("presets/modules/Time/Ambience · Hall.json")).unwrap();
        assert_eq!(hall, format!(r#"{{"state": "{}/Amp/a.nam"}}"#, h.join("captures").display()));
        // Again: nothing to do.
        assert_eq!(
            install(f, h).unwrap(),
            Installed {
                written: 0,
                kept: 0,
                unchanged: 3
            }
        );
        // The user edits one; a newer factory changes both.
        put(h, "presets/blocks/delay/Slap.json", r#"{"params": {"mix": 0.5}}"#);
        put(f, "presets/blocks/delay/Slap.json", r#"{"params": {"mix": 0.3}}"#);
        put(f, "captures/Amp/a.nam", "capture v2");
        assert_eq!(
            install(f, h).unwrap(),
            Installed {
                written: 1,
                kept: 1,
                unchanged: 1
            }
        );
        assert_eq!(
            std::fs::read_to_string(h.join("presets/blocks/delay/Slap.json")).unwrap(),
            r#"{"params": {"mix": 0.5}}"#
        );
        assert_eq!(std::fs::read_to_string(h.join("captures/Amp/a.nam")).unwrap(), "capture v2");
        assert_eq!(
            std::fs::read_to_string(h.join("presets/blocks/delay/Mine.json")).unwrap(),
            r#"{"params": {"mix": 0.9}}"#
        );
        // One the user deletes stays deleted; a capture a preset needs comes
        // back.
        std::fs::remove_file(h.join("presets/blocks/delay/Slap.json")).unwrap();
        std::fs::remove_file(h.join("captures/Amp/a.nam")).unwrap();
        assert_eq!(install(f, h).unwrap().written, 1);
        assert!(!h.join("presets/blocks/delay/Slap.json").exists());
        assert!(h.join("captures/Amp/a.nam").exists());
    }

    #[test]
    fn a_file_the_user_made_before_the_factory_is_theirs() {
        let (factory, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        put(factory.path(), "profiles/Worship.json", "factory");
        put(home.path(), "profiles/Worship.json", "imported tonight");
        assert_eq!(
            install(factory.path(), home.path()).unwrap(),
            Installed {
                written: 0,
                kept: 1,
                unchanged: 0
            }
        );
        assert_eq!(
            std::fs::read_to_string(home.path().join("profiles/Worship.json")).unwrap(),
            "imported tonight"
        );
    }
}
