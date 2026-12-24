//! The engine runs its plug-in scan's helper (`clap-scan`) from beside its
//! own program (`studio_engine`'s `scan_helper`: beside it, or one folder
//! up): every recipe that runs the engine or the app builds it there, and
//! cargo's layout puts it in the same folder as the engine.

use std::path::{Path, PathBuf};

const RECIPES_THAT_RUN_IT: [&str; 3] = ["engine", "studio", "studio-headless"];

fn checkout() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// A recipe's header line: `name …:` and what it depends on after the colon.
fn depends(justfile: &str, recipe: &str) -> Option<String> {
    justfile.lines().find_map(|line| {
        let (head, after) = line.split_once(':')?;
        (head.split_whitespace().next() == Some(recipe) && !line.starts_with(' ')).then(|| after.to_string())
    })
}

#[test]
#[ignore = "integration: the real engine binary, serving on a free port (follow also needs a virtual MIDI port)"]
fn every_recipe_that_runs_the_engine_or_the_app_builds_the_scan_helper_first() {
    let justfile = std::fs::read_to_string(checkout().join("justfile")).expect("the justfile");
    let helpers = justfile.split("\nhelpers:").nth(1).expect("a `helpers` recipe");
    assert!(
        helpers.lines().nth(1).is_some_and(|line| line.contains("--bin clap-scan")),
        "`helpers` builds clap-scan"
    );
    for recipe in RECIPES_THAT_RUN_IT {
        let after = depends(&justfile, recipe).unwrap_or_else(|| panic!("a `{recipe}` recipe"));
        assert!(
            after.split_whitespace().any(|word| word == "helpers"),
            "`{recipe}` builds the helpers first: {after}"
        );
    }
}

#[test]
#[ignore = "integration: the real engine binary, serving on a free port (follow also needs a virtual MIDI port)"]
fn cargo_puts_the_scan_helper_beside_the_engine() {
    // What the recipes build, built the same way (this profile, this target folder).
    let engine = PathBuf::from(env!("CARGO_BIN_EXE_engine"));
    let helper = test_plugins::binary("clap-host", "clap-scan");
    // CLAP plug-ins run sandboxed: the child program beside the tests.
    test_plugins::binary("sandboxed-plugin", "sandboxed-plugin");
    assert_eq!(
        helper.parent(),
        engine.parent(),
        "clap-scan beside the engine: {} and {}",
        helper.display(),
        engine.display()
    );
    assert!(helper.exists());
}
