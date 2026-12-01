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
];

/// Every shot is taken in every theme, each theme's structure its own
/// snapshot: a pack decides the shape of what it draws (a row's height,
/// where mute is), so the themes' structures differ by design, and each is
/// held to what it was.
#[test]
fn every_shot_is_taken_in_every_theme_as_it_was() {
    let mut not_yet = Vec::new();
    for shot in &gallery().shots {
        for (n, look) in LOOKS.iter().enumerate() {
            match take(shot, look.name) {
                Ok((_, tree)) => {
                    let name = if n == 0 { file_name(&shot.name) } else { format!("{}.{}", file_name(&shot.name), look.name) };
                    headless_window::assert_snapshot(&name, &tree.snapshot());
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
