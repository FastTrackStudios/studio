//! Every interaction clip is a test: it runs through real pointer and
//! modifier events on the arrangement (Studio theme), and what it left
//! (the selection, the time selection, every item's place) is a committed
//! snapshot in `tests/snapshots/interactions/`. The gestures the view
//! can't do yet are listed: closing one shows up here.

use showcase::interactions::{done, film, interactions};
use showcase_kit::{gallery::file_name, runner::Filming};

/// The clips that don't do what they show yet: each a gap in the view.
const NOT_YET: &[&str] = &[
    "marquee selection",
    "time selection",
    "razor area",
    "razor areas added",
    "razor move",
    "razor copy",
    "item copy-drag",
    "item trim start",
    "item trim end",
    "fade in",
    "item add to selection",
    "scroll",
    "track reorder",
    "envelope point add",
    "envelope point drag",
    "comp swipe",
];

#[test]
fn every_clip_leaves_what_its_snapshot_says() {
    let filming = Filming { frames: false, ..Filming::default() };
    let mut not_yet = Vec::new();
    for interaction in interactions().interactions {
        let filmed = film(&interaction, "studio", &filming).expect("the clip runs");
        view_test::assert_snapshot(&format!("interactions/{}", file_name(&interaction.name)), &filmed.outcome);
        if done(&filmed).is_err() {
            not_yet.push(interaction.name.clone());
        }
    }
    assert_eq!(not_yet, NOT_YET, "the gestures not done yet changed: update NOT_YET (and the report)");
}
