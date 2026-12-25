//! A followed show in another set than the one open here.

use setlist::SetlistId;

use crate::host::{in_another_set, set_to_open};

fn show(setlist: Option<&str>, entry: u64) -> follower::Followed {
    follower::Followed {
        entry: Some(entry),
        setlist: setlist.map(str::to_owned),
        seconds: 1.0,
        playing: true,
        section: None,
        nth: 1,
        rate: 1.0,
        looping: None,
    }
}

#[test]
fn a_show_in_another_set_has_that_set_opened_once_a_song() {
    let sunday = SetlistId("sunday".to_owned());
    assert!(!in_another_set(&show(Some("sunday"), 2), Some(&sunday)));
    assert!(!in_another_set(&show(None, 2), Some(&sunday)), "it doesn't say: the one open");
    assert!(in_another_set(&show(Some("monday"), 2), Some(&sunday)));

    let monday = Some(SetlistId("monday".to_owned()));
    let mut led = None;
    assert_eq!(set_to_open(&show(Some("monday"), 2), &mut led), monday);
    assert_eq!(set_to_open(&show(Some("monday"), 2), &mut led), None, "another can be looked at");
    assert_eq!(set_to_open(&show(Some("monday"), 3), &mut led), monday, "its next song");
}
