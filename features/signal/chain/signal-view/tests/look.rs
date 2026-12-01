//! The three chain fixtures drawn headless, each a pixel snapshot.

use view_shell::View;
use view_test::Mounted;

fn drawn(name: &'static str) {
    let mut view = Mounted::sized(View::Signal, view_fixtures::named(name).unwrap(), (1600, 1000));
    view.tick(16.0);
    headless_window::assert_pixels(&format!("signal-{name}"), view.pixels(), 0.01);
}

#[test]
fn the_guitar_rig_looks_as_its_picture() {
    drawn("guitar");
}

#[test]
fn the_vocal_chain_looks_as_its_picture() {
    drawn("vocal");
}

#[test]
fn the_synth_looks_as_its_picture() {
    drawn("synth");
}
