//! The factory packages, carried in the binary: a released app has no
//! source tree to read them from. [`folder`] gives the folder to read:
//! the source folder in a development build (so a saved edit redraws a
//! running window), else a copy unpacked once into a cache folder.

use std::path::{Path, PathBuf};

/// The factory folder in the source tree.
pub const SOURCE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/factory");

/// Every factory file, by its path in the folder.
pub const FILES: &[(&str, &[u8])] = &[
    ("comp/1176-ln/face.frame", include_bytes!("../factory/comp/1176-ln/face.frame")),
    ("comp/1176-ln/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl", include_bytes!("../factory/comp/1176-ln/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl")),
    ("comp/1176-ln/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl", include_bytes!("../factory/comp/1176-ln/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl")),
    ("comp/1176-ln/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl", include_bytes!("../factory/comp/1176-ln/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl")),
    ("comp/1176-ln/face.frame.assets/manifest.json", include_bytes!("../factory/comp/1176-ln/face.frame.assets/manifest.json")),
    ("comp/1176-ln/face.styx", include_bytes!("../factory/comp/1176-ln/face.styx")),
    ("comp/1176-silver/face.frame", include_bytes!("../factory/comp/1176-silver/face.frame")),
    ("comp/1176-silver/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl", include_bytes!("../factory/comp/1176-silver/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl")),
    ("comp/1176-silver/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl", include_bytes!("../factory/comp/1176-silver/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl")),
    ("comp/1176-silver/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl", include_bytes!("../factory/comp/1176-silver/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl")),
    ("comp/1176-silver/face.frame.assets/manifest.json", include_bytes!("../factory/comp/1176-silver/face.frame.assets/manifest.json")),
    ("comp/1176-silver/face.styx", include_bytes!("../factory/comp/1176-silver/face.styx")),
    ("comp/1176/face.frame", include_bytes!("../factory/comp/1176/face.frame")),
    ("comp/1176/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl", include_bytes!("../factory/comp/1176/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl")),
    ("comp/1176/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl", include_bytes!("../factory/comp/1176/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl")),
    ("comp/1176/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl", include_bytes!("../factory/comp/1176/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl")),
    ("comp/1176/face.frame.assets/manifest.json", include_bytes!("../factory/comp/1176/face.frame.assets/manifest.json")),
    ("comp/1176/face.styx", include_bytes!("../factory/comp/1176/face.styx")),
    ("comp/cl1b/face.frame", include_bytes!("../factory/comp/cl1b/face.frame")),
    ("comp/cl1b/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl", include_bytes!("../factory/comp/cl1b/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl")),
    ("comp/cl1b/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl", include_bytes!("../factory/comp/cl1b/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl")),
    ("comp/cl1b/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl", include_bytes!("../factory/comp/cl1b/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl")),
    ("comp/cl1b/face.frame.assets/manifest.json", include_bytes!("../factory/comp/cl1b/face.frame.assets/manifest.json")),
    ("comp/cl1b/face.styx", include_bytes!("../factory/comp/cl1b/face.styx")),
    ("comp/dbx160/face.frame", include_bytes!("../factory/comp/dbx160/face.frame")),
    ("comp/dbx160/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl", include_bytes!("../factory/comp/dbx160/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl")),
    ("comp/dbx160/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl", include_bytes!("../factory/comp/dbx160/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl")),
    ("comp/dbx160/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl", include_bytes!("../factory/comp/dbx160/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl")),
    ("comp/dbx160/face.frame.assets/manifest.json", include_bytes!("../factory/comp/dbx160/face.frame.assets/manifest.json")),
    ("comp/dbx160/face.styx", include_bytes!("../factory/comp/dbx160/face.styx")),
    ("comp/distressor/face.frame", include_bytes!("../factory/comp/distressor/face.frame")),
    ("comp/distressor/face.styx", include_bytes!("../factory/comp/distressor/face.styx")),
    ("comp/fairchild670/face.frame", include_bytes!("../factory/comp/fairchild670/face.frame")),
    ("comp/fairchild670/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl", include_bytes!("../factory/comp/fairchild670/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl")),
    ("comp/fairchild670/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl", include_bytes!("../factory/comp/fairchild670/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl")),
    ("comp/fairchild670/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl", include_bytes!("../factory/comp/fairchild670/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl")),
    ("comp/fairchild670/face.frame.assets/manifest.json", include_bytes!("../factory/comp/fairchild670/face.frame.assets/manifest.json")),
    ("comp/fairchild670/face.styx", include_bytes!("../factory/comp/fairchild670/face.styx")),
    ("comp/la2a-gray/face.frame", include_bytes!("../factory/comp/la2a-gray/face.frame")),
    ("comp/la2a-gray/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl", include_bytes!("../factory/comp/la2a-gray/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl")),
    ("comp/la2a-gray/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl", include_bytes!("../factory/comp/la2a-gray/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl")),
    ("comp/la2a-gray/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl", include_bytes!("../factory/comp/la2a-gray/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl")),
    ("comp/la2a-gray/face.frame.assets/manifest.json", include_bytes!("../factory/comp/la2a-gray/face.frame.assets/manifest.json")),
    ("comp/la2a-gray/face.styx", include_bytes!("../factory/comp/la2a-gray/face.styx")),
    ("comp/pro/face.frame", include_bytes!("../factory/comp/pro/face.frame")),
    ("comp/pro/face.styx", include_bytes!("../factory/comp/pro/face.styx")),
    ("comp/ssl-bus/face.frame", include_bytes!("../factory/comp/ssl-bus/face.frame")),
    ("comp/ssl-bus/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl", include_bytes!("../factory/comp/ssl-bus/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl")),
    ("comp/ssl-bus/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl", include_bytes!("../factory/comp/ssl-bus/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl")),
    ("comp/ssl-bus/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl", include_bytes!("../factory/comp/ssl-bus/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl")),
    ("comp/ssl-bus/face.frame.assets/manifest.json", include_bytes!("../factory/comp/ssl-bus/face.frame.assets/manifest.json")),
    ("comp/ssl-bus/face.styx", include_bytes!("../factory/comp/ssl-bus/face.styx")),
    ("comp/vari-mu/face.frame", include_bytes!("../factory/comp/vari-mu/face.frame")),
    ("comp/vari-mu/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl", include_bytes!("../factory/comp/vari-mu/face.frame.assets/67bdc25c46843bc793f6cf4a2326be803f273e8868145665be5efd0a8b14a12b.wgsl")),
    ("comp/vari-mu/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl", include_bytes!("../factory/comp/vari-mu/face.frame.assets/c699bc2b612983434a1d07f599ed470945b49a46a06a9ffcf9041e2aaa05338f.wgsl")),
    ("comp/vari-mu/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl", include_bytes!("../factory/comp/vari-mu/face.frame.assets/dab9989ca6c5423ceba07bfa3ebb448cc99158e22345fdce8e8edd711b64720a.wgsl")),
    ("comp/vari-mu/face.frame.assets/manifest.json", include_bytes!("../factory/comp/vari-mu/face.frame.assets/manifest.json")),
    ("comp/vari-mu/face.styx", include_bytes!("../factory/comp/vari-mu/face.styx")),
    ("de-esser/pro/face.frame", include_bytes!("../factory/de-esser/pro/face.frame")),
    ("de-esser/pro/face.styx", include_bytes!("../factory/de-esser/pro/face.styx")),
    ("eq/api-550a/face.frame", include_bytes!("../factory/eq/api-550a/face.frame")),
    ("eq/api-550a/face.styx", include_bytes!("../factory/eq/api-550a/face.styx")),
    ("eq/neve-1073/face.frame", include_bytes!("../factory/eq/neve-1073/face.frame")),
    ("eq/neve-1073/face.styx", include_bytes!("../factory/eq/neve-1073/face.styx")),
    ("eq/pro/face.frame", include_bytes!("../factory/eq/pro/face.frame")),
    ("eq/pro/face.styx", include_bytes!("../factory/eq/pro/face.styx")),
    ("eq/pultec/face.frame", include_bytes!("../factory/eq/pultec/face.frame")),
    ("eq/pultec/face.styx", include_bytes!("../factory/eq/pultec/face.styx")),
    ("eq/ssl-e/face.frame", include_bytes!("../factory/eq/ssl-e/face.frame")),
    ("eq/ssl-e/face.styx", include_bytes!("../factory/eq/ssl-e/face.styx")),
    ("eq/ssl-g/face.frame", include_bytes!("../factory/eq/ssl-g/face.frame")),
    ("eq/ssl-g/face.styx", include_bytes!("../factory/eq/ssl-g/face.styx")),
    ("gate/pro/face.frame", include_bytes!("../factory/gate/pro/face.frame")),
    ("gate/pro/face.styx", include_bytes!("../factory/gate/pro/face.styx")),
    ("limiter/pro/face.frame", include_bytes!("../factory/limiter/pro/face.frame")),
    ("limiter/pro/face.styx", include_bytes!("../factory/limiter/pro/face.styx")),
    ("saturation/pro/face.frame", include_bytes!("../factory/saturation/pro/face.frame")),
    ("saturation/pro/face.styx", include_bytes!("../factory/saturation/pro/face.styx")),
    ("transient/pro/face.frame", include_bytes!("../factory/transient/pro/face.frame")),
    ("transient/pro/face.styx", include_bytes!("../factory/transient/pro/face.styx")),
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
