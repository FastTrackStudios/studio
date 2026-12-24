//! When what's built is used as it is, and when cargo is asked.

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use crate::built::{Made, current, given_in, made_from, mark};

/// A `target/<profile>` holding one program made from one source, the
/// source changed `after` seconds after the program was made.
struct Folder {
    root: PathBuf,
    made: SystemTime,
}

const SCAN: Made<'static> = Made::Program("scan");

impl Folder {
    fn new(name: &str, after: i64) -> Folder {
        let root = std::env::temp_dir().join(format!("fts-test-plugins-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a crate/src")).unwrap();
        let folder = Folder {
            root,
            made: SystemTime::now() + Duration::from_secs(3_600),
        };
        let source = folder.source();
        std::fs::write(&source, "fn main() {}").unwrap();
        std::fs::write(folder.root.join("a crate/Cargo.toml"), "").unwrap();
        std::fs::write(folder.root.join(SCAN.file()), "a program").unwrap();
        std::fs::write(
            folder.root.join("scan.d"),
            format!("/target/scan: {}\n", source.display().to_string().replace(' ', "\\ ")),
        )
        .unwrap();
        folder.date(&folder.root.join(SCAN.file()), 0);
        folder.date(&source, after);
        folder
    }

    fn source(&self) -> PathBuf {
        self.root.join("a crate/src/main.rs")
    }

    fn date(&self, file: &Path, after: i64) {
        let by = Duration::from_secs(after.unsigned_abs());
        let at = if after < 0 { self.made - by } else { self.made + by };
        std::fs::File::options().append(true).open(file).unwrap().set_modified(at).unwrap();
    }

    fn is_current(&self) -> bool {
        current(&self.root, &[SCAN]).is_some()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_program_newer_than_its_sources_is_used_without_cargo() {
    let folder = Folder::new("newer", -10);
    assert_eq!(current(&folder.root, &[SCAN]), Some(vec![folder.root.join(SCAN.file())]));
    // Its package's manifest counts as a source.
    folder.date(&folder.root.join("a crate/Cargo.toml"), 5);
    assert!(!folder.is_current());
}

#[test]
fn a_source_changed_since_or_gone_asks_cargo() {
    let folder = Folder::new("older", 10);
    assert!(!folder.is_current());
    // Cargo said it's current, asked after the change; then changed again.
    mark(&folder.root, SCAN, folder.made + Duration::from_secs(20)).unwrap();
    assert!(folder.is_current());
    folder.date(&folder.source(), 30);
    assert!(!folder.is_current());
    std::fs::remove_file(folder.source()).unwrap();
    assert!(!folder.is_current(), "a source is gone");
}

#[test]
fn nothing_built_or_no_list_of_sources_asks_cargo() {
    let folder = Folder::new("missing", -10);
    assert_eq!(current(&folder.root, &[SCAN, Made::Example("synth")]), None);
    std::fs::remove_file(folder.root.join("scan.d")).unwrap();
    assert!(!folder.is_current());
}

/// A folder given is used however old it is, and says what it lacks.
#[test]
fn a_folder_given_is_used_as_it_is() {
    let folder = Folder::new("given", 10);
    assert_eq!(given_in(&folder.root, &[SCAN]), Ok(vec![folder.root.join(SCAN.file())]));
    let why = given_in(&folder.root, &[SCAN, Made::Library("signal_clap")]).unwrap_err();
    assert!(why.contains("signal_clap"), "{why}");
}

#[test]
fn a_space_in_a_sources_name_is_kept() {
    assert_eq!(
        made_from("/t/scan: /a/b.rs /my\\ disk/c.rs\n\n/a/b.rs:\n"),
        [PathBuf::from("/a/b.rs"), PathBuf::from("/my disk/c.rs")]
    );
    assert!(made_from("").is_empty());
}

/// Every test asking for a helper gets the one build.
#[test]
#[ignore = "integration: builds the plug-in scan's helper"]
fn many_threads_asking_get_one_program() {
    let found: Vec<PathBuf> = std::thread::scope(|scope| {
        let asking: Vec<_> = (0..20).map(|_| scope.spawn(|| crate::binary("clap-host", "clap-scan"))).collect();
        asking.into_iter().map(|one| one.join().unwrap()).collect()
    });
    assert!(found[0].is_file() && found.iter().all(|one| *one == found[0]));
}
