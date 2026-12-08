//! Every gallery shot is a test: its structural snapshot (the elements
//! with their boxes and texts, no colours) is committed once per shot in
//! `tests/snapshots/` and compared here; it must be the same in every
//! theme (a theme changes colours, never structure). The PNGs aren't
//! committed as snapshots: `just gallery --check` says which look changed.
//! A shot that can't be taken yet is listed, so closing a gap shows up here.

use showcase::{NotTaken, gallery, take};
use showcase_kit::{chrome::LOOKS, gallery::file_name};

/// The shots that can't be taken yet, and why: each is a gap to close.
const NOT_YET: &[&str] = &[];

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
                    let name = if n == 0 {
                        file_name(&shot.name)
                    } else {
                        format!("{}.{}", file_name(&shot.name), look.name)
                    };
                    headless_window::assert_snapshot(&name, &tree.snapshot());
                    let boxes = headless_window::missing_glyphs(&tree);
                    assert!(
                        boxes.is_empty(),
                        "{}, {}: text the window's font can't draw (shown as boxes): {boxes:?}",
                        shot.name,
                        look.name
                    );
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

/// Every shot the gallery lists is published (`docs/showcase/gallery`):
/// a fast shot in every look, a script's shot in the Studio look. A shot
/// named here with no picture fails, so the gallery never lists one it
/// doesn't show.
#[test]
fn every_shot_the_gallery_lists_is_published() {
    let published = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/showcase/gallery");
    let mut missing = Vec::new();
    for shot in &gallery().shots {
        let looks: Vec<&str> = if shot.is_fast() {
            LOOKS.iter().map(|look| look.name).collect()
        } else {
            vec!["studio"]
        };
        for look in looks {
            let file = published.join(look).join(format!("{}.png", file_name(&shot.name)));
            if !file.exists() {
                missing.push(format!("{look}/{}.png", file_name(&shot.name)));
            }
        }
    }
    assert_eq!(
        missing,
        Vec::<String>::new(),
        "listed in the gallery, not published: `just gallery` (fast shots), `just showcase-shot <name>` (a script's)"
    );
}
