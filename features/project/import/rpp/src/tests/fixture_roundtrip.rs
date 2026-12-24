//! Every RPP fixture in this crate reads, writes and reads back the same:
//! the chunk tree is stable after one write, and the typed project read from
//! the written text equals the one read from the file.
//!
//! The fixtures are the crate's own (`resources/`, `tests/fixtures/`) and
//! the six sessions the old DAW extension's tests opened
//! (`tests/fixtures/sessions/`).

use std::path::{Path, PathBuf};

use crate::{RNodeTree, ReaperProject, RppSerialize, parse_rpp_file, read_rpp_chunk, stringify_rpp_node};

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
    // 6 sessions + 3 setlist songs + 4 tempo/key fixtures + REAPER's
    // serialized JS + 5 resources + the envelopes, the VST3, the CLAP, AU
    // and VST2, their parameters' envelopes and two JS effects' sliders'
    // envelopes, a hardware output's envelopes, the master's and an input
    // chain's effects, an automation item on an effect's envelope, and a
    // parameter's modulation, REAPER saved.
    assert_eq!(fixtures().len(), 32, "{:#?}", fixtures());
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
fn the_typed_writer_loses_nothing() {
    let mut differ: Vec<String> = Vec::new();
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
    assert!(differ.is_empty(), "the typed writer lost: {differ:#?}");
}

/// REAPER's notation events (`TRAC …`, `NOTE …`: type-15 text in a MIDI
/// source's `<X>` blocks) come back from the typed writer as they were:
/// the same texts at the same places, in every fixture.
#[test]
fn every_fixture_keeps_its_notation_events_through_the_typed_writer() {
    let mut seen = 0;
    for path in fixtures() {
        let text = read(&path);
        let before = crate::notation::parse(&text);
        let after = crate::notation::parse(&typed(&text, &path).to_rpp_string());
        assert_eq!(before, after, "{}", path.display());
        seen += before.len();
    }
    assert!(seen >= 4, "key-signatures.RPP holds four: {seen}");
}

/// A parameter's modulation REAPER saved (`<PROGRAMENV>`: an LFO, a
/// parameter link, audio control) is read with its effect, and what
/// follows it in the effect (`WAK`) is still the effect's.
#[test]
fn a_parameters_modulation_is_read_with_its_effect() {
    use crate::types::FxChainNode;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/envelopes/reaper-saved-parameter-modulation.RPP");
    let project = typed(&read(&path), &path);
    let chain = project.tracks[0].fx_chain.as_ref().expect("its chain");
    let [FxChainNode::Plugin(eq)] = chain.nodes.as_slice() else {
        panic!("one effect: {:?}", chain.nodes)
    };
    let read: Vec<(u32, bool, bool, bool)> = eq
        .modulations
        .iter()
        .map(|m| (m.param.index, m.lfo, m.link, m.audio_control))
        .collect();
    assert_eq!(read, [(1, true, false, false), (4, false, true, false), (7, false, false, true)]);
    assert_eq!(eq.wak, Some([0, 0]), "the effect's WAK, after its modulation");
}
