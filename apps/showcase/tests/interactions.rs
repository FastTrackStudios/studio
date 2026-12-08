//! Every interaction clip is a test: it runs through real pointer and
//! modifier events on the arrangement (Studio theme), and what it left
//! (the selection, the time selection, every item's place) is a committed
//! snapshot in `tests/snapshots/interactions/`. The gestures the view
//! can't do yet are listed: closing one shows up here.

use showcase::interactions::{SETS, done, film};
use showcase_kit::runner::Filming;

/// The clips that don't do what they show yet, by view: each a gap.
const NOT_YET: &[&str] = &[];

#[test]
fn every_clip_leaves_what_its_snapshot_says() {
    let filming = Filming {
        frames: false,
        ..Filming::default()
    };
    let mut not_yet = Vec::new();
    for set in &SETS {
        for interaction in set.interactions().interactions {
            let filmed = film(&interaction, set.view, "studio", &filming).expect("the clip runs");
            headless_window::assert_snapshot(&set.snapshot(&interaction.name), &filmed.outcome);
            if let Err(why) = done(&filmed) {
                not_yet.push(format!("{}: {why}", interaction.name));
            }
        }
    }
    assert_eq!(
        not_yet, NOT_YET,
        "the gestures not done yet changed: update NOT_YET (and the report)"
    );
}

/// A clip's frames show the window: where the structure says the item is,
/// the frame has the item's pixels (not the backdrop, not black).
#[test]
fn a_clips_frame_shows_the_item_where_the_structure_says_it_is() {
    use headless_window::Picture;
    use showcase::interactions::Fast;
    use showcase_kit::{diff, film, runner::Window as _};
    let mut fast = Fast::open("song", "studio", (1280, 800)).expect("the arrangement opens");
    let tree = fast.tree();
    let item = showcase::vocabulary()
        .element("the item Bass Intro", &tree, (1280, 800))
        .expect("the item is on screen")
        .clone();
    let frame = fast.screen().pixels();
    let inside = film::crop(&frame, item.shown);
    let black = Picture {
        width: inside.width,
        height: inside.height,
        rgba: [0, 0, 0, 255].repeat((inside.width * inside.height) as usize),
    };
    let drawn = diff::changed_share(&black, &inside);
    assert!(
        drawn > 0.9,
        "the item's box is drawn, not black: {:.0}% of it differs from black",
        drawn * 100.0
    );
}
