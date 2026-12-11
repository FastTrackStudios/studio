//! The effect library's promises, on a fresh user folder each.

use std::sync::atomic::{AtomicU32, Ordering};

use effect_library_folder::FolderLibrary;

fn make() -> FolderLibrary {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("effect-library-conformance-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    FolderLibrary::new(folder)
}

effect_library_conformance::suite!(make());
