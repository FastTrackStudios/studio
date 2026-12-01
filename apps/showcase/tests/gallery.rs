//! Every gallery shot is a test: its structural snapshot (the elements
//! with their boxes and texts, no colours) is committed once per shot in
//! `tests/snapshots/` and compared here; it must be the same in every
//! theme (a theme changes colours, never structure). The PNGs aren't
//! committed as snapshots: `just gallery --check` says which look changed.
//! A shot that can't be taken yet is listed, so closing a gap shows up here.

use showcase::{NotTaken, gallery, take};
use showcase_kit::{chrome::LOOKS, gallery::file_name};

/// The shots that can't be taken yet, and why: each is a gap to close.
const NOT_YET: &[&str] = &[
    "Arrangement with automation",
    "Arrangement with tempo and time-signature changes",
    "MIDI editor",
];

#[test]
fn every_shot_is_taken_with_the_same_structure_in_every_theme() {
    let mut not_yet = Vec::new();
    for shot in &gallery().shots {
        let mut first: Option<String> = None;
        for look in LOOKS {
            match take(shot, look.name) {
                Ok((_, tree)) => {
                    let text = tree.snapshot();
                    match &first {
                        None => {
                            view_test::assert_snapshot(&file_name(&shot.name), &text);
                            first = Some(text);
                        }
                        Some(first) => assert_eq!(first, &text, "{} in {} has another structure", shot.name, look.name),
                    }
                }
                Err(NotTaken::NeedsTheApp) => {}
                // An outside pack that isn't here: its shots are skipped, said.
                Err(NotTaken::Skipped(why)) => println!("{}, {}: {why}", shot.name, look.name),
                Err(NotTaken::NotYet(_)) => {
                    if !not_yet.contains(&shot.name) {
                        not_yet.push(shot.name.clone());
                    }
                }
            }
        }
    }
    assert_eq!(not_yet, NOT_YET, "the shots not taken yet changed: update NOT_YET (and the report)");
}
