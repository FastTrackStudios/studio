//! What the lanes show an accessibility client: rows and items where they
//! are drawn, named for a person, cut to what is on screen.

use std::collections::HashSet;
use std::sync::Arc;

use crate::{Camera, Head, Lanes, Row, Shown, accessible};
use theme::pages::{Pages, Values};

/// Two tracks of 70 px under a 40 px ruler, a 200 px panel; an item on the
/// first from 1 s to 3 s (guid 10), and one on the second far off screen.
fn two_tracks() -> Lanes {
    let mut lanes = Lanes::empty(Pages::fts());
    (lanes.panel, lanes.top) = (200.0, 40.0);
    for (n, name) in ["Kick", "Snare"].into_iter().enumerate() {
        let head = Some(Head {
            strip: None,
            page: "tcp.row",
            values: Values::new().text("track.name", name),
            key: n as u64,
            meter: None,
            at_height: None,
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
    let item = |row: usize, start: f64, id: &str, name: &str| Shown {
        row,
        start,
        length: 2.0,
        page: "item.audio",
        values: Values::new(),
        fades: (0.0, 0.0),
        key: row as u64,
        fill: None,
        band: None,
        wave: None,
        detail: None,
        run: None,
        plays: true,
        look: None,
        name: Arc::from(name),
        id: Arc::from(id),
    };
    let items = std::sync::Arc::make_mut(&mut lanes.items);
    items.push(item(0, 1.0, "10", "Kick In"));
    items.push(item(1, 500.0, "11", ""));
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
    let shown = accessible(&two_tracks(), &view(), &selected(&["10"]));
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
    let shown = accessible(&two_tracks(), &camera, &HashSet::new());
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
/// survives the click that selected it; and says it is.
#[test]
fn selecting_an_item_keeps_its_key_and_says_so() {
    let before = &accessible(&two_tracks(), &view(), &HashSet::new())[1];
    let after = &accessible(&two_tracks(), &view(), &selected(&["10"]))[1];
    assert_eq!((before.selected, after.selected), (Some(false), Some(true)));
    assert_eq!(after.key, before.key);
}

/// What isn't an item (a comp area) is never said to be selected or not.
#[test]
fn what_is_not_an_item_has_no_selection() {
    let mut lanes = two_tracks();
    Arc::make_mut(&mut lanes.items)[0].id = Arc::from("");
    assert_eq!(accessible(&lanes, &view(), &selected(&[""]))[1].selected, None);
}

/// Takes stacked on one place with one name are one key here: a client
/// still takes the page and reaches each.
#[test]
fn takes_stacked_on_one_place_are_each_read() {
    let mut lanes = two_tracks();
    let items = Arc::make_mut(&mut lanes.items);
    for id in ["12", "13"] {
        let again = Shown {
            id: Arc::from(id),
            ..items[0].clone()
        };
        items.insert(1, again);
    }
    let shown = accessible(&lanes, &view(), &HashSet::new());
    let read = read_by_a_client(shown);
    let takes = read.iter().filter(|label| label.starts_with("Kick In")).count();
    assert_eq!(takes, 3, "{read:?}");
}

/// A page that draws `children`, read as a platform's adapter reads it
/// (it panics on a tree that isn't one): the labels a client reaches.
fn read_by_a_client(children: Vec<blitz_dom::AccessibleChild>) -> Vec<String> {
    struct Draws(Vec<blitz_dom::AccessibleChild>);
    impl blitz_dom::Widget for Draws {
        fn accessible_children(&self) -> Vec<blitz_dom::AccessibleChild> {
            self.0.clone()
        }
    }
    let mut document = blitz_dom::BaseDocument::new(blitz_dom::DocumentConfig::default());
    let root = document.root_node().id;
    let mut edit = document.mutate();
    let shown = || blitz_dom::Attribute {
        name: blitz_dom::qual_name!("style"),
        value: "display:block".into(),
    };
    let html = edit.create_element(blitz_dom::qual_name!("html"), vec![shown()]);
    let canvas = edit.create_element(blitz_dom::qual_name!("div"), vec![shown()]);
    edit.append_children(html, &[canvas]);
    edit.append_children(root, &[html]);
    drop(edit);
    document.resolve(0.0);
    document.set_custom_widget(canvas, Box::new(Draws(children)));
    let tree = accesskit_consumer::Tree::new(document.build_accessibility_tree(), true);
    let mut labels = Vec::new();
    let mut left = vec![tree.state().root()];
    while let Some(node) = left.pop() {
        left.extend(node.children());
        labels.extend(node.label());
    }
    labels
}

fn selected(ids: &[&str]) -> HashSet<Arc<str>> {
    ids.iter().map(|id| Arc::from(*id)).collect()
}
