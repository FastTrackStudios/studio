//! A setlist made from an RPL: its songs concatenated (the raw chunk
//! approach, keeping every RPP line) into one master, and a shell copy per
//! role (Vocals, Guitar, Keys, Drum Enhancement) with the tempo map, the
//! ruler lanes and the role's folder.
//!
//! On the tree's own setlist (`tests/fixtures/setlist`), always, into a
//! temp folder. On a real one only when asked: `RPP_REAL_RPL=<file.RPL>
//! cargo test -p rpp --lib tests::setlist_real_rpl -- --ignored --nocapture`.
//! (It was written against a personal setlist read from a hard-coded path,
//! passed silently wherever that file wasn't, and wrote its output into
//! the owner's Music folder.)

use crate::io::read_project;
use crate::setlist_rpp::{self, build_song_infos_from_projects, concatenate_projects, measures_to_seconds, resolve_song_bounds};
use std::path::{Path, PathBuf};

const SETLIST_NAME: &str = "Setlist";

#[test]
fn a_setlist_and_its_role_shells_are_made_from_an_rpl() {
    let rpl = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/setlist/test_setlist.RPL");
    let output = tempfile::tempdir().unwrap();
    make_setlist(&rpl, output.path());
}

#[test]
#[ignore = "needs RPP_REAL_RPL: a real REAPER project list (the fixture's run above always runs)"]
fn a_setlist_is_made_from_a_real_rpl() {
    let rpl = std::env::var_os("RPP_REAL_RPL")
        .map(PathBuf::from)
        .expect("RPP_REAL_RPL names no file: set it to a real .RPL to run this test");
    assert!(rpl.exists(), "RPP_REAL_RPL names {}, which isn't there", rpl.display());
    let output = tempfile::tempdir().unwrap();
    make_setlist(&rpl, output.path());
}

/// The setlist of `rpl` written into `output_dir`, then checked.
fn make_setlist(rpl: &Path, output_dir: &Path) {
    // ── 1. Parse RPL and read all projects ───────────────────────────
    let rpp_paths = setlist_rpp::parse_rpl(rpl).unwrap();

    println!("RPL: {} ({} songs)", rpl.display(), rpp_paths.len());

    let mut projects = Vec::new();
    let mut names = Vec::new();

    for path in &rpp_paths {
        let name = setlist_rpp::song_name_from_path(path);
        println!("  Parsing: {} ...", name);
        match read_project(path) {
            Ok(project) => {
                let bounds = resolve_song_bounds(&project);
                let tempo = project.tempo_envelope.as_ref().map(|e| e.default_tempo).unwrap_or(120.0);
                println!(
                    "    ✓ {} tracks, {:.0} BPM, bounds {:.1}→{:.1}s ({:.1}s)",
                    project.tracks.len(),
                    tempo,
                    bounds.start,
                    bounds.end,
                    bounds.end - bounds.start
                );
                projects.push(project);
                names.push(name);
            }
            Err(e) => {
                println!("    ✗ Failed: {}", e);
            }
        }
    }

    assert!(!projects.is_empty(), "Should parse at least one project");
    println!("\nParsed {}/{} projects successfully", projects.len(), rpp_paths.len());

    // ── 2. Build song infos with 2-measure gap at 120 BPM ───────────
    let gap = measures_to_seconds(16, 120.0, 4);
    let name_refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let mut song_infos = build_song_infos_from_projects(&projects, &name_refs, gap);

    // Set source directories so file paths get resolved to absolute
    for (si, path) in song_infos.iter_mut().zip(rpp_paths.iter()) {
        si.source_dir = path.parent().map(|p| p.to_path_buf());
    }

    println!("\nSong layout:");
    for si in &song_infos {
        println!(
            "  {:<40} @ {:>6.1}s  ({:.1}s)",
            si.name, si.global_start_seconds, si.duration_seconds
        );
    }

    let total = song_infos
        .last()
        .map(|s| s.global_start_seconds + s.duration_seconds)
        .unwrap_or(0.0);
    println!("\nTotal timeline: {:.1}s ({:.1} minutes)", total, total / 60.0);

    // ── 3. Concatenate using raw chunk approach ────────────────────
    // This preserves ALL RPP data by directly patching the text.
    let rpp_text = setlist_rpp::concatenate_rpp_files_raw(&rpp_paths, &song_infos);

    println!("\nCombined RPP: {} bytes", rpp_text.len());

    // ── 4. Write to output directory ─────────────────────────────────
    println!("\nWriting to: {}", output_dir.display());

    let master_path = output_dir.join(format!("Tracks - {}.RPP", SETLIST_NAME));
    std::fs::write(&master_path, &rpp_text).expect("Failed to write master RPP");

    // Also generate shell copies using the parsed approach (shells don't need audio)
    let combined = concatenate_projects(&projects, &song_infos);
    let roles: &[&str] = &["Vocals", "Guitar", "Keys", "Drum Enhancement"];
    for role in roles {
        let shell = setlist_rpp::generate_shell_copy(&combined, role);
        let shell_text = setlist_rpp::project_to_rpp_text(&shell);
        let shell_path = output_dir.join(format!("{} - {}.RPP", role, SETLIST_NAME));
        std::fs::write(&shell_path, &shell_text).expect("Failed to write shell RPP");
    }

    let mut paths = vec![master_path.clone()];
    for role in roles {
        paths.push(output_dir.join(format!("{} - {}.RPP", role, SETLIST_NAME)));
    }

    println!("\nGenerated {} files:", paths.len());
    for path in &paths {
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        println!("  {} ({:.1} KB)", path.file_name().unwrap().to_string_lossy(), size as f64 / 1024.0);
    }

    // ── 5. Verify shell copies have correct structure ────────────────
    println!("\nVerifying shell copies:");
    for role in roles {
        let filename = format!("{} - {}.RPP", role, SETLIST_NAME);
        let path = output_dir.join(&filename);
        assert!(path.exists(), "Missing: {}", filename);

        let shell_text = std::fs::read_to_string(&path).unwrap();
        // Basic sanity checks
        assert!(shell_text.contains("TEMPOENVEX"), "{} should have tempo envelope", role);
        assert!(shell_text.contains("RULERLANE"), "{} should have ruler lanes", role);
        assert!(shell_text.contains(&format!("NAME {:?}", role)), "{} should have role folder", role);
        println!("  {} ✓", role);
    }

    // Verify master
    let master_filename = format!("Tracks - {}.RPP", SETLIST_NAME);
    let master_path = output_dir.join(&master_filename);
    assert!(master_path.exists(), "Missing master: {}", master_filename);
    println!("  Tracks (master) ✓");
}
