//! Two bundles holding the same class: which one a plug-in id means.
//!
//! A maker's installer can leave an older copy of a plug-in in another
//! folder (FabFilter's `VST3/Legacy Fabfilter/FabFilter Pro-Q 4.vst3`,
//! 4.02, beside 4.10 in `VST3/`), both with the same class id. The old copy
//! may not even play (that Pro-Q 4 4.02 gives silence). Whichever was read
//! last used to win; now the bundle's own version (macOS's
//! `CFBundleShortVersionString`, else `CFBundleVersion`) decides, the
//! newer kept. With no version, or the same one, the bundle nearer the top
//! of its folders, then the first by path: never the order a parallel scan
//! happened to read them in.

use std::{
    cmp::Ordering,
    path::{Path, PathBuf},
};

use plugin_host::Descriptor;

/// Whether `candidate` is to be kept over `kept`, both the same class.
pub(crate) fn preferred(candidate: &Descriptor, kept: &Descriptor) -> bool {
    let (Some(new), Some(old)) = (
        candidate.path.as_deref().map(PathBuf::from),
        kept.path.as_deref().map(PathBuf::from),
    ) else {
        return kept.path.is_none() && candidate.path.is_some();
    };
    if new == old {
        return true;
    }
    match compare_versions(bundle_version(&new).as_deref(), bundle_version(&old).as_deref()) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => (new.components().count(), &new) < (old.components().count(), &old),
    }
}

/// A bundle's version as numbers (`4.10` is `[4, 10]`), from its
/// `Contents/Info.plist`; none without one.
fn bundle_version(bundle: &Path) -> Option<Vec<u64>> {
    let info = plist::Value::from_file(bundle.join("Contents").join("Info.plist")).ok()?;
    let info = info.as_dictionary()?;
    let text = ["CFBundleShortVersionString", "CFBundleVersion"]
        .iter()
        .find_map(|key| info.get(key)?.as_string())?;
    version_numbers(text)
}

/// `"4.10"` as `[4, 10]`, `"2.3.1b"` as `[2, 3, 1]`: the leading digits of
/// each dot-separated part; none when the first part has no digits.
fn version_numbers(text: &str) -> Option<Vec<u64>> {
    let numbers: Vec<u64> = text
        .trim()
        .split('.')
        .map_while(|part| {
            let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .collect();
    (!numbers.is_empty()).then_some(numbers)
}

/// Newer is greater; a known version beats none; missing parts are 0.
fn compare_versions(new: Option<&[u64]>, old: Option<&[u64]>) -> Ordering {
    match (new, old) {
        (Some(new), Some(old)) => {
            let parts = new.len().max(old.len());
            (0..parts)
                .map(|n| new.get(n).copied().unwrap_or(0).cmp(&old.get(n).copied().unwrap_or(0)))
                .find(|order| order.is_ne())
                .unwrap_or(Ordering::Equal)
        }
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        (None, None) => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plugin_host::{Format, PluginId, Ports};

    fn descriptor(path: &Path) -> Descriptor {
        Descriptor {
            id: PluginId::new(Format::Vst3, "ED57BD725C60467EA64DD2F400758B6F"),
            name: "Pro-Q".into(),
            vendor: "FabFilter".into(),
            version: "1.0.0.0".into(),
            instrument: false,
            ports: Ports::default(),
            path: Some(path.display().to_string()),
            host_extensions: Vec::new(),
        }
    }

    /// A bundle at `folder/<name>` whose Info.plist says `version`.
    fn bundle(folder: &Path, name: &str, version: Option<&str>) -> PathBuf {
        let bundle = folder.join(name);
        std::fs::create_dir_all(bundle.join("Contents")).unwrap();
        if let Some(version) = version {
            let plist = format!(
                r#"<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>"#
            );
            std::fs::write(bundle.join("Contents").join("Info.plist"), plist).unwrap();
        }
        bundle
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("vst3-duplicates-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn the_newer_bundle_is_kept_whichever_is_read_first() {
        let folder = folder("newer");
        let current = descriptor(&bundle(&folder, "FabFilter Pro-Q 4.vst3", Some("4.10")));
        let legacy = descriptor(&bundle(&folder.join("Legacy Fabfilter"), "FabFilter Pro-Q 4.vst3", Some("4.02")));
        assert!(
            !preferred(&legacy, &current),
            "the legacy copy read after the current one doesn't replace it"
        );
        assert!(
            preferred(&current, &legacy),
            "the current one read after the legacy copy replaces it"
        );
    }

    #[test]
    fn with_no_version_to_tell_the_nearer_then_the_first_by_path_is_kept() {
        let folder = folder("ties");
        let top = descriptor(&bundle(&folder, "B.vst3", None));
        let deeper = descriptor(&bundle(&folder.join("Old"), "A.vst3", None));
        assert!(
            preferred(&top, &deeper) && !preferred(&deeper, &top),
            "nearer the top of its folders"
        );
        let same = folder.join("same");
        let a = descriptor(&bundle(&same, "A.vst3", Some("1.0")));
        let b = descriptor(&bundle(&same, "B.vst3", Some("1.0")));
        assert!(
            preferred(&a, &b) && !preferred(&b, &a),
            "the same version and depth: the first by path"
        );
        let known = descriptor(&bundle(&folder.join("x").join("y"), "C.vst3", Some("0.1")));
        assert!(preferred(&known, &top) && !preferred(&top, &known), "a version known beats none");
    }

    #[test]
    fn versions_are_read_as_numbers() {
        assert_eq!(version_numbers("4.10"), Some(vec![4, 10]));
        assert_eq!(version_numbers("2.3.1b4"), Some(vec![2, 3, 1]));
        assert_eq!(version_numbers("v2"), None);
        assert_eq!(compare_versions(Some(&[4, 10]), Some(&[4, 2])), Ordering::Greater);
        assert_eq!(compare_versions(Some(&[4, 1, 0]), Some(&[4, 1])), Ordering::Equal);
    }
}
