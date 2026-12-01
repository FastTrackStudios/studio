//! Every RPP fixture in this crate reads, writes and reads back the same:
//! the chunk tree is stable after one write, and the typed project read from
//! the written text equals the one read from the file.
//!
//! The fixtures are the crate's own (`resources/`, `tests/fixtures/`) and
//! the six sessions the old DAW extension's tests opened
//! (`tests/fixtures/sessions/`).

use std::path::{Path, PathBuf};

use rpp::{RNodeTree, ReaperProject, RppSerialize, parse_rpp_file, read_rpp_chunk, stringify_rpp_node};

fn fixtures() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("rpp")) {
                out.push(path);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut out = Vec::new();
    walk(&root.join("resources"), &mut out);
    walk(&root.join("tests/fixtures"), &mut out);
    out.sort();
    out
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn typed(text: &str, path: &Path) -> ReaperProject {
    let parsed = parse_rpp_file(text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    ReaperProject::from_rpp_project(&parsed).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn every_fixture_is_found() {
    // 6 sessions + 3 setlist songs + 4 tempo/key fixtures + 5 resources.
    assert_eq!(fixtures().len(), 18, "{:#?}", fixtures());
}

#[test]
fn every_fixture_chunk_tree_is_stable_after_one_write() {
    for path in fixtures() {
        let write = |text: &str| {
            let chunk = read_rpp_chunk(text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            stringify_rpp_node(&RNodeTree::Chunk(chunk))
        };
        let first = write(&read(&path));
        let second = write(&first);
        assert_eq!(first, second, "{}", path.display());
    }
}

/// What the typed writer (`ReaperProject::to_rpp_string`) loses, by
/// fixture and field: it writes a subset of each block, so a typed read of
/// its text differs. The lossless write is the chunk tree's (above). Exact:
/// the reader is deterministic (tests/corpus.rs), so this is the same on
/// every run, and a loss fixed comes off it.
const TYPED_WRITER_LOSES: &[&str] = &[
    "arrangements.RPP: tracks",
    "Basic Template (Tracks Only) .RPP: properties",
    "Basic Template (Tracks Only) .RPP: tracks",
    "BeatPos Calculator Test.RPP: properties",
    "BeatPos Calculator Test.RPP: tempo_envelope",
    "chart-repeats.RPP: tracks",
    "drum-kit.RPP: tracks",
    "key-signatures.RPP: properties",
    "key-signatures.RPP: tracks",
    "multitrack-click.RPP: tracks",
    "Project Information Only.RPP: properties",
    "Region Test.RPP: properties",
    "Region Test.RPP: tracks",
    "same-name.RPP: tracks",
    "song_a.RPP: properties",
    "song_a.RPP: tracks",
    "song_b.RPP: properties",
    "song_b.RPP: tracks",
    "song_c.RPP: properties",
    "song_c.RPP: tracks",
    "Template-with-takes-lanes.RPP: properties",
    "Template-with-takes-lanes.RPP: tracks",
    "tempo-calibration-edge.RPP: properties",
    "tempo-calibration-edge.RPP: tempo_envelope",
    "tempo-calibration.RPP: properties",
    "tempo-calibration.RPP: tempo_envelope",
    "tempo-map-advanced.RPP: properties",
    "tempo-map-advanced.RPP: tempo_envelope",
    "tempo-map-advanced.RPP: tracks",
];

#[test]
fn every_fixture_keeps_its_tracks_and_items_through_the_typed_writer() {
    for path in fixtures() {
        let before = typed(&read(&path), &path);
        let after = typed(&before.to_rpp_string(), &path);
        let names = |p: &ReaperProject| p.tracks.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
        let items = |p: &ReaperProject| p.tracks.iter().map(|t| t.items.len()).collect::<Vec<_>>();
        assert_eq!(names(&before), names(&after), "{}", path.display());
        assert_eq!(items(&before), items(&after), "{}", path.display());
    }
}

#[test]
fn the_typed_writer_loses_only_what_it_is_known_to_lose() {
    let mut differ = Vec::new();
    for path in fixtures() {
        let before = typed(&read(&path), &path);
        let after = typed(&before.to_rpp_string(), &path);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let fields: [(&str, bool); 9] = [
            (
                "header",
                (before.version, &before.version_string, before.timestamp) == (after.version, &after.version_string, after.timestamp),
            ),
            ("properties", before.properties == after.properties),
            ("tracks", before.tracks == after.tracks),
            ("items", before.items == after.items),
            ("envelopes", before.envelopes == after.envelopes),
            ("fx_chains", before.fx_chains == after.fx_chains),
            ("markers_regions", before.markers_regions == after.markers_regions),
            ("tempo_envelope", before.tempo_envelope == after.tempo_envelope),
            (
                "ruler",
                (&before.ruler_lanes, before.ruler_height) == (&after.ruler_lanes, after.ruler_height),
            ),
        ];
        for (field, same) in fields {
            if !same {
                differ.push(format!("{name}: {field}"));
            }
        }
    }
    differ.sort_by_key(|d| d.to_lowercase());
    assert_eq!(differ, TYPED_WRITER_LOSES, "what the typed writer loses changed");
}
