//! The harness's promise: a script run against the real session, three
//! people joined over the network, ends with every copy the engine's, and
//! run again ends the same (state and pictures). The golden session's
//! 25,000 items make it a minute's run: ignored, run by hand,
//! `cargo test -p studio --features showcase --profile release-fast --test harness -- --ignored`.

use std::path::Path;

fn run(out: &Path) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let folder = studio::bench::stage(&root.join("features/ui/bench/golden-session/fixture"), &out.join("session")).expect("a fresh copy of the fixture");
    let script = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("harness/together.harness")).expect("the script");
    let mut harness = studio::harness::Harness::open(&folder, studio::harness::Options::default()).expect("the session opens");
    studio::harness::script(&mut harness, &script, out).expect("every step done, every expectation met");
    assert!(harness.differences().is_empty(), "every copy the engine's: {:?}", harness.differences());
    harness.state()
}

#[test]
#[ignore = "a minute's run on the golden session: by hand"]
fn a_script_run_twice_ends_the_same() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test");
    let (first, second) = (base.join("first"), base.join("second"));
    for out in [&first, &second] {
        std::fs::create_dir_all(out).expect("a folder for the run");
    }
    assert_eq!(run(&first), run(&second), "the same state");
    for shot in ["cody.png", "sam.png"] {
        assert_eq!(std::fs::read(first.join(shot)).expect("pictured"), std::fs::read(second.join(shot)).expect("pictured"), "{shot} the same");
    }
}
