//! The factory packages, carried in the binary: a released app has no
//! source tree to read them from. [`folder`] gives the folder to read:
//! the source folder in a development build (so a saved edit redraws a
//! running window), else a copy unpacked once into a cache folder.

use std::path::{Path, PathBuf};

/// The factory folder in the source tree.
pub const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/factory");

/// Every factory file, by its path in the folder.
pub const FILES: &[(&str, &[u8])] = &[
    ("comp/la2a-gray/face.frame", include_bytes!("../factory/comp/la2a-gray/face.frame")),
    (
        "comp/la2a-gray/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl",
        include_bytes!("../factory/comp/la2a-gray/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl"),
    ),
    (
        "comp/la2a-gray/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl",
        include_bytes!("../factory/comp/la2a-gray/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl"),
    ),
    (
        "comp/la2a-gray/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl",
        include_bytes!("../factory/comp/la2a-gray/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl"),
    ),
    (
        "comp/la2a-gray/face.frame.assets/manifest.json",
        include_bytes!("../factory/comp/la2a-gray/face.frame.assets/manifest.json"),
    ),
    ("comp/la2a-gray/face.styx", include_bytes!("../factory/comp/la2a-gray/face.styx")),
    ("comp/pro/face.frame", include_bytes!("../factory/comp/pro/face.frame")),
    ("comp/pro/face.styx", include_bytes!("../factory/comp/pro/face.styx")),
    ("de-esser/pro/face.frame", include_bytes!("../factory/de-esser/pro/face.frame")),
    ("de-esser/pro/face.styx", include_bytes!("../factory/de-esser/pro/face.styx")),
    ("eq/pro/face.frame", include_bytes!("../factory/eq/pro/face.frame")),
    ("eq/pro/face.styx", include_bytes!("../factory/eq/pro/face.styx")),
    ("gate/pro/face.frame", include_bytes!("../factory/gate/pro/face.frame")),
    ("gate/pro/face.styx", include_bytes!("../factory/gate/pro/face.styx")),
];

/// The factory folder to read: `SOURCE` when it is there (a development
/// build on its own machine), else `FILES` unpacked into `cache` under
/// this build's version (written once; a later build writes its own).
///
/// # Errors
/// A cache folder that can't be written.
pub fn folder(cache: &Path) -> Result<PathBuf, String> {
    let source = PathBuf::from(SOURCE);
    if source.is_dir() {
        return Ok(source);
    }
    let at = cache.join(format!("faces-factory-{}", env!("CARGO_PKG_VERSION")));
    for (path, bytes) in FILES {
        let file = at.join(path);
        if std::fs::read(&file).is_ok_and(|on_disk| on_disk == *bytes) {
            continue;
        }
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(at)
}
