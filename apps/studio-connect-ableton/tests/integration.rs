//! The program itself, as a friend runs it, on a home of the test's own:
//! it installs, says the last step, installs again keeping the first, and
//! uninstalls.

use std::process::Command;

fn run(home: &std::path::Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_studio-connect-ableton"))
        .args(args)
        .arg("--no-pause")
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("APPDATA", home.join("AppData/Roaming"))
        .env("OTEL_SDK_DISABLED", "true")
        .output()
        .expect("it runs");
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).expect("text")
}

#[test]
fn it_installs_says_the_last_step_and_uninstalls() {
    let home = tempfile::tempdir().expect("a home");
    let said = run(home.path(), &[]);
    let library = if cfg!(windows) {
        home.path().join("Documents/Ableton/User Library")
    } else {
        home.path().join("Music/Ableton/User Library")
    };
    let script = library.join("Remote Scripts/Studio_Link");
    assert!(
        script.join("studio_link.py").is_file() && script.join("__init__.py").is_file(),
        "{said}"
    );
    assert!(
        said.contains("pick \"Studio Link\"") && said.contains("studio connect-ableton"),
        "{said}"
    );
    let again = run(home.path(), &[]);
    assert!(again.contains("the earlier install is kept in"), "{again}");
    let removed = run(home.path(), &["--uninstall"]);
    assert!(removed.contains("removed Studio Link") && !script.exists(), "{removed}");
    assert_eq!(std::fs::read_dir(library.join("Studio Link backups")).expect("kept").count(), 2);
}
