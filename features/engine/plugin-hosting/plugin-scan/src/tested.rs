//! A test never reads the plug-ins installed on the machine it runs on.
//!
//! An engine opened by a test is Studio's own, so it looked where Studio
//! looks: the person's plug-in folders, and the cache their Studio reads.
//! A suite opens hundreds. What a test may read is instead what tests make:
//! folders in the system's temporary folder or in cargo's `target`. A test
//! of the installed plug-ins themselves (always `#[ignore]`d) is run with
//! [`INSTALLED_SETTING`] set.

use std::path::{Path, PathBuf};

/// Set (to anything), a test reads the installed plug-ins after all.
pub const INSTALLED_SETTING: &str = "FTS_TEST_INSTALLED_PLUGINS";

/// Whether this program is a test, or was started by one, and hasn't been
/// told to read the installed plug-ins.
pub fn in_a_test() -> bool {
    let set = std::env::vars_os()
        .filter_map(|(name, _)| name.into_string().ok())
        .collect::<Vec<_>>();
    is_a_test(std::env::current_exe().ok().as_deref(), &set)
}

/// Cargo puts the programs of tests in `target/<profile>/deps`, and tells an
/// integration test, by variables what it starts is given too, where the
/// programs it may start are. (`cargo run` does neither.)
fn is_a_test(program: Option<&Path>, set: &[String]) -> bool {
    let in_deps = program.and_then(Path::parent).is_some_and(|folder| folder.ends_with("deps"));
    let started = set.iter().any(|name| name.starts_with("CARGO_BIN_EXE_"));
    (in_deps || started) && !set.iter().any(|name| name == INSTALLED_SETTING)
}

/// The folders of `folders` this program may look for plug-ins in: all of
/// them, or in a test those a test makes.
#[must_use]
pub fn readable(folders: Vec<PathBuf>) -> Vec<PathBuf> {
    if in_a_test() {
        made_by_tests(folders, &std::env::temp_dir())
    } else {
        folders
    }
}

fn made_by_tests(mut folders: Vec<PathBuf>, temporary: &Path) -> Vec<PathBuf> {
    folders.retain(|folder| folder.starts_with(temporary) || folder.components().any(|part| part.as_os_str() == "target"));
    folders
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_and_what_it_starts_are_told_from_the_app() {
        let test = Some(Path::new("/work/target/debug/deps/studio_engine-d93b"));
        let app = Some(Path::new("/work/target/debug/session"));
        let set = |names: &[&str]| names.iter().map(|name| (*name).to_string()).collect::<Vec<_>>();
        assert!(is_a_test(test, &[]));
        assert!(is_a_test(app, &set(&["HOME", "CARGO_BIN_EXE_session"])), "started by a test");
        assert!(!is_a_test(app, &set(&["HOME", "CARGO_MANIFEST_DIR"])), "`cargo run`");
        assert!(!is_a_test(Some(Path::new("/usr/bin/session")), &[]));
        assert!(!is_a_test(test, &set(&[INSTALLED_SETTING])), "asked for the installed ones");
        assert!(in_a_test(), "this is one");
    }

    #[test]
    fn a_test_reads_only_folders_tests_make() {
        let folders = [
            "/home/me/.vst3",
            "/usr/lib/vst3",
            "/tmp/x/Plug-ins",
            "/work/target/debug/test-plugins",
        ]
        .map(PathBuf::from)
        .to_vec();
        assert_eq!(
            made_by_tests(folders, Path::new("/tmp")),
            ["/tmp/x/Plug-ins", "/work/target/debug/test-plugins"].map(PathBuf::from)
        );
    }
}
