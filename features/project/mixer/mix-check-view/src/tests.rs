use std::{cell::RefCell, rc::Rc};

use headless_window::Headless;
use mix_checking::Fix;
use serde_json::json;

use super::*;

fn finding(key: &str, kind: Kind, track: u64) -> Finding {
    Finding {
        key: key.into(),
        kind,
        tracks: vec![TrackId(track)],
        slot: None,
        what: format!("Track {track} is {key}"),
        why: "It was seen.".into(),
        fix: None,
        intended: false,
    }
}

fn report(findings: Vec<Finding>) -> Report {
    Report {
        findings,
        intended: 0,
        not_checked: Vec::new(),
        notes: vec!["Can't tell which kit".into()],
    }
}

const PART: Span = Span { from: 30.0, to: 50.0 };

#[test]
fn what_was_heard_stays_until_the_next_listening() {
    let mut said = Said {
        listening: Some(PART),
        ..Said::default()
    };
    said.take(
        Some(PART),
        report(vec![
            finding("muted", Kind::NotHeard, 1),
            finding("shut", Kind::SilencedByEffects, 2),
        ]),
    );
    assert_eq!(said.listening, None);
    // Unmuted: read again, with nobody listening.
    said.take(None, report(vec![]));
    let keys = |said: &Said| said.findings(|_| false).into_iter().map(|one| one.key).collect::<Vec<_>>();
    assert_eq!(keys(&said), ["shut"]);
    said.take(Some(PART), report(vec![]));
    assert!(keys(&said).is_empty());
}

#[test]
fn what_is_intended_is_the_songs_to_say() {
    let mut said = Said::default();
    said.take(None, report(vec![finding("a", Kind::Doubled, 1), finding("b", Kind::NotHeard, 2)]));
    let found = said.findings(|key| key == "a");
    let read: Vec<_> = found.iter().map(|one| (one.key.as_str(), one.intended)).collect();
    assert_eq!(read, [("b", false), ("a", true)], "the worst first");
}

#[test]
fn only_a_stretch_that_can_be_listened_to_is() {
    assert_eq!(to_hear(Some(PART)), Ok(PART));
    assert!(to_hear(None).is_err());
    assert!(to_hear(Some(Span { from: 3.0, to: 3.0 })).is_err());
    assert!(to_hear(Some(Span { from: 0.0, to: 121.0 })).is_err());
    assert_eq!(from_to(Span { from: 5.0, to: 65.4 }), "0:05 to 1:05");
}

#[derive(Clone, Default)]
struct Wishes(Rc<RefCell<Vec<Wish>>>);

impl PartialEq for Wishes {
    fn eq(&self, other: &Wishes) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Bench(said: Said, intended: String, wishes: Wishes) -> Element {
    rsx! {
        div { style: "width:760px; height:500px; display:flex;",
            MixCheck {
                findings: said.findings(|key| key == intended),
                said,
                selected: Some(PART),
                wish: move |wish| wishes.0.borrow_mut().push(wish),
            }
        }
    }
}

#[test]
fn each_finding_says_why_and_its_presses_ask_for_one_thing_each() {
    let unmute = json!({"action": "mixer.set_mute", "id": 1, "muted": false});
    let muted = Finding {
        fix: Some(Fix {
            does: "Unmute Track 1".into(),
            actions: vec![unmute.clone()],
        }),
        ..finding("muted", Kind::NotHeard, 1)
    };
    let mut said = Said::default();
    said.take(
        None,
        report(vec![
            muted,
            finding("bypassed", Kind::BypassedEffects, 2),
            finding("twice", Kind::Doubled, 3),
        ]),
    );
    let wishes = Wishes::default();
    let vdom = VirtualDom::new_with_props(
        Bench,
        BenchProps {
            said,
            intended: "twice".into(),
            wishes: wishes.clone(),
        },
    );
    let mut window = Headless::new(vdom, (760, 500), 0.0);
    window.settle(0.0);
    let tree = window.tree().snapshot();
    assert!(
        tree.contains("2 to look at · 1 intended") && tree.contains("It was seen."),
        "{tree}"
    );
    assert!(window.find("[data-finding=\"twice\"]").is_none(), "intended: quiet");
    assert!(
        window.find("[data-finding=\"bypassed\"] [data-press=\"fix\"]").is_none(),
        "nothing offers to take an effect away"
    );
    let mut at = 0.0;
    for (on, asked) in [
        ("[data-finding=\"muted\"] [data-press=\"fix\"]", Wish::Fix(vec![unmute])),
        (
            "[data-finding=\"muted\"] [data-press=\"show\"]",
            Wish::Show {
                tracks: vec![TrackId(1)],
                effect: false,
            },
        ),
        (
            "[data-finding=\"bypassed\"] [data-press=\"intend\"]",
            Wish::Intend {
                key: "bypassed".into(),
                intended: true,
            },
        ),
        ("[data-press=\"listen\"]", Wish::Listen(PART)),
    ] {
        at += 600.0;
        let place = window.middle(on).unwrap_or_else(|| panic!("{on}"));
        window.down(place, at);
        window.up(place, at + 10.0);
        assert_eq!(wishes.0.take(), [asked], "{on}");
    }
}
