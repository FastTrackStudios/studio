use super::*;

use track::TrackId;

fn track(i: u32, name: &str) -> Track {
    Track::new(TrackId(u64::from(i) + 1), i, name)
}

fn tracks(names: &[&str]) -> Vec<Track> {
    names
        .iter()
        .enumerate()
        .map(|(i, n)| track(u32::try_from(i).unwrap_or(0), n))
        .collect()
}

/// The tree as text: `Folder[child, child]`, a bare name for a strip.
fn shape(nodes: &[MixNode]) -> Vec<String> {
    nodes
        .iter()
        .map(|n| match n {
            MixNode::Leaf(t) => t.name.clone(),
            MixNode::Folder(f) => format!("{}[{}]", f.name, shape(&f.children).join(", ")),
        })
        .collect()
}

// Old studio-ui's three tests here were the native organizer's
// (dynamic-template's sort and `with_homes`), which isn't on rewrite; these
// are the classifier's, which every target now takes.

#[test]
fn the_mixer_opens_on_the_reference_and_groups_by_instrument() {
    let tree = organize(&tracks(&["Kick", "Snare", "Bass", "Original Track"]));
    let shape = shape(&tree);
    assert_eq!(shape.first().map(String::as_str), Some("Reference[Original Track]"), "{shape:?}");
    assert!(shape.iter().any(|node| node == "Drums[Kick, Snare]"), "{shape:?}");
}

#[test]
fn a_lone_track_of_its_kind_stays_a_bare_strip() {
    let shape = shape(&organize(&tracks(&["Kick", "Snare", "Bass"])));
    assert!(shape.iter().any(|node| node == "Bass"), "{shape:?}");
}
