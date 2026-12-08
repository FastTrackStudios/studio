//! Opening the golden session as the app does, timed: a session folder
//! holding only the text, opened by `session-history` (the text imported
//! into the Loro document, kept), then the project read back from it.
//!
//! `cargo run --release -p golden-session --example open -- <empty scratch folder>`

use std::time::Instant;

fn main() {
    let folder = std::path::PathBuf::from(std::env::args().nth(1).expect("an empty scratch folder"));
    let folder = folder.join("unbreakable");
    std::fs::create_dir_all(&folder).expect("the folder");
    assert!(
        std::fs::read_dir(&folder).expect("reads").next().is_none(),
        "{} must be empty",
        folder.display()
    );
    std::fs::copy(
        golden_session::fixture_folder().join(golden_session::SESSION_FILE),
        folder.join("unbreakable.session"),
    )
    .expect("the text");
    let history = session_history::SessionHistory::new(1);
    let started = Instant::now();
    let opened = history.open(&folder).expect("it opens");
    println!("open: {:?} in {:.2?}", opened, started.elapsed());
    let started = Instant::now();
    let state = history.state();
    println!("state(): {} items in {:.2?}", state.items.all().len(), started.elapsed());
}
