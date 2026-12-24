//! `just golden`: rebuild the golden fixture from its source on a machine
//! that has it. The source is only read (copied into `target/golden-build`
//! and opened there). Writes the session text and the played
//! files' peaks into `fixture/`; the same source writes the same bytes.
//!
//! `GOLDEN_SOURCE` names the source session (default: where the owner's
//! machines keep it).

#[path = "../rebuild/mod.rs"]
mod rebuild;

use std::path::Path;

fn main() {
    let source = rebuild::source();
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../target/golden-build");
    let started = std::time::Instant::now();
    let built = match rebuild::rebuild(&source, &target) {
        Ok(built) => built,
        Err(why) => {
            eprintln!("golden: {why}");
            // The orchestra needs only the committed scores: made even so.
            write_orchestra();
            std::process::exit(1);
        }
    };
    let folder = golden_session::fixture_folder();
    let session = folder.join(golden_session::SESSION_FILE);
    std::fs::create_dir_all(&folder).expect("the fixture folder");
    std::fs::write(&session, &built.text).expect("the session file");
    std::fs::write(folder.join(rebuild::harmony::FILE), &built.harmony).expect("the harmony file");
    std::fs::write(folder.join(rebuild::GOING_HOME), &built.going_home).expect("Going Home, without its lyrics");
    let mut peak_bytes = 0;
    for (id, bytes) in &built.peaks {
        let path = golden_session::peaks_path(&folder, id);
        std::fs::create_dir_all(path.parent().expect("a peaks folder")).expect("the peaks folder");
        std::fs::write(&path, bytes).expect("a peak file");
        peak_bytes += bytes.len();
    }
    // Peak files a rebuild no longer makes are listed, not removed.
    let mut stale = Vec::new();
    let mut stack = vec![folder.join(golden_session::PEAKS_FOLDER)];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if !built.peaks.keys().any(|id| golden_session::peaks_path(&folder, id) == path) {
                stale.push(path.display().to_string());
            }
        }
    }
    let project = &built.project;
    println!("golden: {} in {:.1?}", source.display(), started.elapsed());
    println!("  {} tracks, {} items", project.tracks.all().len(), project.items.all().len());
    println!("  session text {} bytes ({})", built.text.len(), session.display());
    println!("  peaks of {} played files, {peak_bytes} bytes", built.peaks.len());
    println!("  not carried: {:?}", built.not_carried);
    println!(
        "  harmony {}",
        if built.harmony_heard {
            "read from the bass's audio"
        } else {
            "as kept (no audio here)"
        }
    );
    for (score, parts) in &built.left_out {
        println!("  {score}: parts with no orchestra track: {parts:?}");
    }
    if !stale.is_empty() {
        println!("  peak files no longer made (remove them by hand):\n    {}", stale.join("\n    "));
    }
    write_orchestra();
}

/// The orchestra session, from the scores as the fixture now keeps them
/// (Going Home as this run wrote it).
fn write_orchestra() {
    let project = rebuild::orchestra_session::from_fixture(&golden_session::fixture_folder()).unwrap_or_else(|why| {
        eprintln!("golden: the orchestra: {why}");
        std::process::exit(1);
    });
    let folder = golden_session::orchestra_folder();
    std::fs::create_dir_all(&folder).expect("the orchestra folder");
    let path = folder.join(golden_session::ORCHESTRA_FILE);
    let text = session_text::to_text(&project);
    std::fs::write(&path, &text).expect("the orchestra session");
    println!(
        "orchestra: {} tracks, {} items, {} bytes ({})",
        project.tracks.all().len(),
        project.items.all().len(),
        text.len(),
        path.display()
    );
}
