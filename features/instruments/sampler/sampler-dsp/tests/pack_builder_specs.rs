//! Every library spec the pack builder ships (`sampler-pack-builder`, read
//! by path so neither crate depends on the other) loads as `LibrarySpec`.

use std::path::{Path, PathBuf};

/// The library specs (not the `*-packs.styx` groupings, which the pack
/// assembler reads) under `sampler-pack-builder/<family>/specs`.
fn library_specs() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../sampler-pack-builder");
    let mut out: Vec<PathBuf> = ["orchestra", "fretted"]
        .iter()
        .flat_map(|family| std::fs::read_dir(root.join(family).join("specs")).expect("the specs folder exists"))
        .map(|entry| entry.expect("a readable entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "styx"))
        .filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().ends_with("-packs.styx")))
        .collect();
    out.sort();
    out
}

#[test]
fn every_pack_builder_spec_loads() {
    let specs = library_specs();
    assert!(specs.len() >= 10, "found {specs:?}");
    let failures: Vec<String> = specs
        .iter()
        .filter_map(|p| sampler_dsp::LibrarySpec::from_file(p).err().map(|e| format!("{}: {e}", p.display())))
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
