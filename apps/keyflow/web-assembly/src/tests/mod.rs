//! keyflow-web-assembly's tests: the demo set reads, and a join says why
//! a browser doesn't follow yet.

use keyflow_pages::KeyflowHost as _;
use keyflow_pages::model::{JoinCode, Link};

use crate::{NO_GATEWAY, Web, demo};

#[test]
fn the_demo_set_has_every_made_up_song_charted() {
    let library = demo();
    let set = library.sets.first().expect("the demo set");
    assert_eq!(set.songs.len(), library_bundle::MADE_UP.len());
    assert!(
        set.songs
            .iter()
            .all(|song| song.charts.first().is_some_and(|chart| !chart.page.sections.is_empty()))
    );
}

#[test]
fn a_join_in_a_browser_says_why_it_cant_follow_yet() {
    let web = Web::default();
    assert_eq!(web.following().link, Link::Off);
    web.join(&JoinCode {
        address: "stage.local:47711".into(),
        pass: "p".into(),
    });
    assert_eq!(
        web.following().link,
        Link::Failed {
            to: "stage.local:47711".into(),
            why: NO_GATEWAY.into()
        }
    );
    web.leave();
    assert_eq!(web.following().link, Link::Off);
}
