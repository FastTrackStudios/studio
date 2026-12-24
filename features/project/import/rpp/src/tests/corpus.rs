//! Every `.rpp` in the tree, read as a whole: the reader is deterministic
//! (the same file twice gives the same project, compared in serde's form,
//! where a map's order and a list's order both show).

use std::path::{Path, PathBuf};

/// Every `.rpp` file in the tree's fixtures: this crate's resources and
/// tests, and the reference sessions; and, when `RPP_CORPUS` names a
/// folder, every one in it (old Studio's corpus, say, kept outside the tree).
pub fn corpus() -> Vec<PathBuf> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut roots = vec![
        here.join("resources"),
        here.join("tests/fixtures"),
        here.join("../../../../reference/6985ad98f/sessions"),
    ];
    roots.extend(std::env::var_os("RPP_CORPUS").map(PathBuf::from));
    let mut files = Vec::new();
    for root in roots {
        walk(&root, &mut files);
    }
    files.sort();
    files
}

fn walk(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, files);
        } else if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("rpp")) {
            files.push(path);
        }
    }
}

#[test]
fn every_fixture_reads_the_same_twice() {
    let files = corpus();
    assert!(files.len() >= 20, "the fixtures: {files:?}");
    for file in files {
        let text = std::fs::read_to_string(&file).expect("readable");
        let (Ok(first), Ok(second)) = (crate::parse_project_text(&text), crate::parse_project_text(&text)) else {
            panic!("{} doesn't read", file.display());
        };
        assert_eq!(first, second, "{}", file.display());
        let form = |project: &crate::ReaperProject| serde_json::to_string(project).expect("serializes");
        assert_eq!(form(&first), form(&second), "{}: the same order", file.display());
    }
}

/// The typed writer writes what the reader read: parse → write → parse
/// gives the same project, by == and in serde's form.
#[test]
fn every_fixture_reads_back_the_same_after_the_typed_writer() {
    use crate::RppSerialize as _;
    for file in corpus() {
        let text = std::fs::read_to_string(&file).expect("readable");
        let read = crate::parse_project_text(&text).unwrap_or_else(|why| panic!("{}: {why}", file.display()));
        let written = read.to_rpp_string();
        let back =
            crate::parse_project_text(&written).unwrap_or_else(|why| panic!("{}: what was written doesn't read: {why}", file.display()));
        assert_eq!(read, back, "{}", file.display());
        let form = |project: &crate::ReaperProject| serde_json::to_string(project).expect("serializes");
        assert_eq!(form(&read), form(&back), "{}: the same order", file.display());
    }
}
