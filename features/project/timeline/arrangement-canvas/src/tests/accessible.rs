//! What the lanes show an accessibility client: rows and items where they
//! are drawn, named for a person, cut to what is on screen.

use crate::{Camera, Head, Lanes, Row, Shown, accessible};
use theme::pages::{Pages, Values};

/// Two tracks of 70 px under a 40 px ruler, a 200 px panel; an item on the
/// first from 1 s to 3 s, selected, and one on the second far off screen.
fn two_tracks() -> Lanes {
    let mut lanes = Lanes::empty(Pages::fts());
    (lanes.panel, lanes.top) = (200.0, 40.0);
    for (n, name) in ["Kick", "Snare"].into_iter().enumerate() {
        let head = Some(Head {
            page: "tcp.row",
            values: Values::new().text("track.name", name),
            key: n as u64,
            meter: None,
        });
        lanes.rows.push(Row {
            top: n as f64 * 71.0,
            height: 70.0,
            page: "lane.track",
            values: Values::new(),
            key: n as u64,
            fill: None,
            head,
            layers: Vec::new(),
            follow: None,
            scales: true,
        });
    }
    let item = |row: usize, start: f64, selected: bool, name: &str| Shown {
        row,
        start,
        length: 2.0,
        page: "item.audio",
        values: Values::new().flag("item.selected", selected),
        fades: (0.0, 0.0),
        key: row as u64,
        fill: None,
        band: None,
        wave: None,
        detail: None,
        run: None,
        plays: true,
        look: None,
        name: std::sync::Arc::from(name),
    };
    let items = std::sync::Arc::make_mut(&mut lanes.items);
    items.push(item(0, 1.0, true, "Kick In"));
    items.push(item(1, 500.0, false, ""));
    lanes
}

/// The view from 0 s at 100 px a second, 800 by 300 px of lanes.
fn view() -> Camera {
    Camera {
        scroll: 0.0,
        zoom: 100.0,
        top: 0.0,
        width: 800.0,
        height: 300.0,
        rows: 1.0,
    }
}

#[test]
fn a_row_and_its_item_are_where_they_are_drawn() {
    let shown = accessible(&two_tracks(), &view());
    let labels: Vec<&str> = shown.iter().map(|child| child.label.as_str()).collect();
    assert_eq!(
        labels,
        ["Kick", "Kick In, Kick, 0:01.000 to 0:03.000", "Snare"],
        "the item off screen is left out"
    );

    let (kick, item) = (&shown[0], &shown[1]);
    assert_eq!(kick.role, "row");
    assert_eq!(
        (kick.bounds.x, kick.bounds.y, kick.bounds.width, kick.bounds.height),
        (200.0, 40.0, 800.0, 70.0)
    );
    assert_eq!(item.role, "gridcell");
    assert_eq!(item.parent, Some(kick.key), "the item sits in its track's row");
    assert_eq!(item.selected, Some(true));
    assert_eq!(item.name.as_deref(), Some("Kick@1.000"));
    // 1 s to 3 s at 100 px a second, right of the panel; a pixel below the
    // row's top to three above its bottom.
    assert_eq!(
        (item.bounds.x, item.bounds.y, item.bounds.width, item.bounds.height),
        (300.0, 41.0, 200.0, 67.0)
    );
}

/// Scrolled, what is cut by the view's edges is only what is on screen, so
/// a click at a child's middle always lands on it.
#[test]
fn what_is_partly_off_screen_is_cut_to_the_view() {
    let camera = Camera {
        scroll: 2.0,
        top: 30.0,
        ..view()
    };
    let shown = accessible(&two_tracks(), &camera);
    let item = shown
        .iter()
        .find(|child| child.role == "gridcell")
        .expect("half the item is on screen");
    assert_eq!(
        (item.bounds.x, item.bounds.width),
        (200.0, 100.0),
        "its first second is left of the view"
    );
    assert_eq!(item.bounds.y, 40.0, "its top is under the ruler");
    assert_eq!(shown[0].bounds.y, 40.0, "and its row's");
}

/// An item keeps its key when it is selected, so a client's handle on it
/// survives the click that selected it.
#[test]
fn selecting_an_item_keeps_its_key() {
    let before = accessible(&two_tracks(), &view())[1].key;
    let mut lanes = two_tracks();
    std::sync::Arc::make_mut(&mut lanes.items)[0].values = Values::new().flag("item.selected", false);
    assert_eq!(accessible(&lanes, &view())[1].key, before);
}
