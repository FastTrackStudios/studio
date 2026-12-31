//! What a show is run from, with files missing and no sound card: the bar
//! says so, and nothing lies over a button.

#[cfg(not(feature = "phone"))]
use std::path::Path;

use headless_window::Headless;

#[cfg(not(feature = "phone"))]
use crate::harness::{Harness, Options, script};

/// Of `window`'s elements marked `mark`, those that can be seen: each one's
/// value, and whether a press in its middle is its own.
pub(super) fn presses(window: &Headless, mark: &str) -> Vec<(String, bool)> {
    let document = window.document();
    let document = document.borrow();
    let own = |at: (f32, f32), value: &str| {
        let mut under = document.hit(at.0, at.1).map(|hit| hit.node_id);
        while let Some(node) = under.and_then(|id| document.get_node(id)) {
            let attrs = node.element_data().map(|element| element.attrs()).unwrap_or_default();
            if attrs.iter().any(|attr| &*attr.name.local == mark && &*attr.value == value) {
                return true;
            }
            under = node.parent;
        }
        false
    };
    let tree = window.tree();
    let seen = tree.elements.iter().filter(|one| one.shown.2 >= 8.0 && one.shown.3 >= 8.0);
    seen.filter_map(|one| {
        let (x, y, width, height) = one.shown;
        let value = one.attr(mark)?;
        Some((value.to_owned(), own((x + width / 2.0, y + height / 2.0), value)))
    })
    .collect()
}

/// Every one of `most` is there to be pressed, and nothing marked `mark` is
/// under something else.
pub(super) fn all_pressable(window: &Headless, mark: &str, most: &[&str]) {
    let all = presses(window, mark);
    for name in most {
        assert!(all.iter().any(|(one, _)| one == name), "{name} is in sight: {all:?}");
    }
    let under: Vec<_> = all.iter().filter(|(_, own)| !own).collect();
    assert!(under.is_empty(), "under something else: {under:?}");
}

#[cfg(not(feature = "phone"))]
#[test]
fn nothing_lies_over_what_a_show_is_run_from() {
    for size in [(1440, 900), (402, 874)] {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/harness-test/uncovered-{}", size.0));
        let (songs, setlists) = super::harness::two_songs(&base);
        let options = Options {
            size,
            ..Options::default()
        };
        let mut harness = Harness::open(&songs.join("One"), options).expect("the session opens");
        let folders = (songs.display().to_string(), setlists.display().to_string());
        harness.setlist(&folders.0, &folders.1, "set").expect("the setlist opens");
        harness.join("Cody").expect("a window");
        harness.frames(200);
        let said = harness.people[0].window.tree();
        let said = headless_window::find_in(&said, "[data-testid=status-notices]", size).expect("the bar says what's wrong");
        assert!(
            said.text.contains("No audio device") && said.text.contains("missing"),
            "{}",
            said.text
        );
        for (panel, mark, most) in [
            (
                "performer",
                "data-perform",
                &["vamp", "repeat", "skip", "cancel", "call", "play"][..],
            ),
            ("show", "data-show", &["enter", "check", "record", "marker", "with-show"][..]),
            ("show_buttons", "data-show-learn", &["perform.play_setlist"][..]),
        ] {
            let toggle = format!(r#"Cody: do {{"action": "command.toggle_{panel}"}}"#);
            script(&mut harness, &toggle, &base).expect("opens");
            harness.frames(60);
            if panel == "show" {
                // What the check finds is said above the rest, which goes
                // further down the more there is.
                all_pressable(&harness.people[0].window, mark, most);
                let window = &harness.people[0].window;
                let at = window.middle("[data-show=check]").expect("the check");
                harness.point_at("Cody", at).expect("over it");
                harness.press("Cody").expect("pressed");
                harness.release("Cody").expect("let go");
                let mut frames = 0;
                while harness.people[0].window.find("[data-show-checked]").is_none() {
                    harness.frames(10);
                    frames += 10;
                    assert!(frames < 2_000, "{size:?}: what the check found is never said");
                }
            }
            if let Some(folder) = std::env::var_os("STUDIO_SHOTS") {
                let to = Path::new(&folder).join(format!("a59-{panel}-{}.png", size.0));
                harness.shot("Cody", &to).expect("a picture");
            }
            let window = &harness.people[0].window;
            assert!(
                window.find("[data-testid=status-list]").is_none(),
                "{panel}: opened by a press alone"
            );
            all_pressable(window, mark, if panel == "show" { &["enter", "check"] } else { most });
            if panel == "show_buttons" {
                names_are_whole(window);
            }
            script(&mut harness, &toggle, &base).expect("closes");
            harness.frames(10);
        }
    }
}

#[cfg(not(feature = "phone"))]
fn names_are_whole(window: &Headless) {
    let tree = window.tree();
    let names: Vec<_> = tree.elements.iter().filter(|one| one.attr("data-show-words").is_some()).collect();
    assert_eq!(names.len(), 17);
    for name in names.iter().filter(|name| name.shown.3 >= 8.0) {
        assert!(name.shown.2 >= name.rect.2 - 0.5, "{} is cut: {name:?}", name.text);
    }
}
