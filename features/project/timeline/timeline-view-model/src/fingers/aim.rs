//! What a finger means: the published geometry is made for a mouse, with
//! edges a few pixels wide, and a fingertip is wider than any of them. Each
//! answers with the place a mouse would press for it, in the lanes' own
//! coordinates.

use tool::{Along, Anchor, Geometry, Point, Rect};

/// How near a finger takes what it means, pixels: half a target of 44.
pub const REACH: f64 = 22.0;
/// What of an item is for its edges at most, either side.
const EDGES: f64 = 0.25;
/// How far a place is looked for off an item's level line, pixels.
const ASIDE: [f64; 7] = [0.0, 7.0, -7.0, 14.0, -14.0, 24.0, -24.0];

fn centre(rect: Rect) -> Point {
    Point {
        x: rect.x + rect.w / 2.0,
        y: rect.y + rect.h / 2.0,
    }
}

/// How far `at` is from `rect`, across and down; nothing inside it.
fn beside(rect: Rect, at: Point) -> (f64, f64) {
    let off = |at: f64, from: f64, long: f64| (from - at).max(at - from - long).max(0.0);
    (off(at.x, rect.x, rect.w), off(at.y, rect.y, rect.h))
}

/// Where a mouse would take hold of what's selected under a finger at `at`:
/// a fade's handle, an edge, or the item itself, clear of its level line.
/// None: nothing selected is there.
#[must_use]
pub fn held(geometry: &Geometry, at: Point) -> Option<Point> {
    let selected = || geometry.of_kind("item").filter(|item| item.flag("selected"));
    // Over the item itself, its edges are within it as far as a quarter;
    // outside it, as far as a finger is wide.
    let near = |item: &Anchor| {
        let (across, down) = beside(item.rect, at);
        across <= REACH && down == 0.0
    };
    let item = selected()
        .filter(|item| item.rect.contains(at))
        .last()
        .or_else(|| selected().find(|item| near(item)))?;
    let inside = REACH.min(item.rect.w * EDGES);
    let side = |start: bool| {
        let edge = if start { item.rect.x } else { item.rect.x + item.rect.w };
        let into = if start { at.x - edge } else { edge - at.x };
        into <= inside
    };
    let part = |kind: &str| geometry.children(&item.id).find(|part| part.kind == kind).map(|part| part.rect);
    // The handles are at the top: a finger in the upper half may mean one,
    // the nearer the more.
    let handle = ["item@fade-in", "item@fade-out"]
        .into_iter()
        .filter_map(part)
        .map(centre)
        .map(|at_handle| (at_handle, (at_handle.x - at.x).hypot(at_handle.y - at.y)))
        .filter(|(_, far)| *far <= REACH && at.y < item.rect.y + item.rect.h / 2.0)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((handle, _)) = handle {
        return Some(handle);
    }
    for (start, kind) in [(true, "item@start"), (false, "item@end")] {
        if side(start)
            && let Some(edge) = part(kind)
        {
            return Some(Point {
                x: centre(edge).x,
                y: edge.y + edge.h * 0.7,
            });
        }
    }
    item.rect.contains(at).then(|| body(geometry, item, at))
}

/// A place at `at` or just off it that is `item` and none of its parts.
fn body(geometry: &Geometry, item: &Anchor, at: Point) -> Point {
    const PARTS: [&str; 5] = ["item@gain", "item@fade-in", "item@fade-out", "item@start", "item@end"];
    ASIDE
        .into_iter()
        .map(|by| Point { y: at.y + by, ..at })
        .find(|at| {
            let under = geometry.at(*at);
            item.rect.contains(*at) && !under.iter().any(|part| PARTS.contains(&&*part.kind))
        })
        .unwrap_or(at)
}

/// The knobs of the track panel's row: turned by a drag, never by a tap.
const KNOBS: [&str; 2] = ["tcp-row@volume", "tcp-row@pan"];
/// How many times longer than thick a volume is to be a line across its
/// row, slid along; else it's a knob, turned up and down.
// The narrowest phone fader beside FX is 63 × 44. A knob is square.
const LINE: f64 = 1.4;

/// The track panel's row at `at`, and which of its parts are there.
fn on_row(geometry: &Geometry, at: Point) -> Option<(&Anchor, Vec<&Anchor>)> {
    let under = geometry.at(at);
    let row = under.iter().find(|anchor| anchor.kind == "tcp-row").copied()?;
    let parts = under.into_iter().filter(|part| part.kind.starts_with("tcp-row@")).collect();
    Some((row, parts))
}

/// `row`'s part `kind`, where it is.
fn part(geometry: &Geometry, row: &Anchor, kind: &str) -> Option<Rect> {
    geometry.children(&row.id).find(|part| part.kind == kind).map(|part| part.rect)
}

/// Where a finger at `at` takes hold of a knob of the track panel's row:
/// where it is, when it's on one.
#[must_use]
pub fn knob(geometry: &Geometry, at: Point) -> Option<Point> {
    let (_, parts) = on_row(geometry, at)?;
    let on = parts.iter().any(|part| KNOBS.contains(&&*part.kind));
    (on && level(geometry, at).is_none()).then_some(at)
}

/// A track's volume as a line across its row, under its name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    /// Where a mouse would press for it.
    pub on: Point,
    /// How long the line is, pixels.
    pub long: f64,
}

impl Level {
    /// How far up a mouse would drag the volume for a finger that went
    /// `along` the line, pixels: from end to end of it is from silence to
    /// the top, so the mark keeps to the finger.
    #[must_use]
    pub fn turned(self, along: f64) -> f64 {
        along * f64::from(mixer_view_model::gesture::Feel::DEFAULT.normal_pixels) / self.long.max(1.0)
    }
}

/// The volume a finger at `at` can slide: on its line, or on the name over
/// it, which are one to a finger. None where it's a knob.
#[must_use]
pub fn level(geometry: &Geometry, at: Point) -> Option<Level> {
    let (row, _) = on_row(geometry, at)?;
    let line = part(geometry, row, "tcp-row@volume").filter(|line| line.w > line.h * LINE)?;
    let name = part(geometry, row, "tcp-row@name")?;
    (line.x.min(name.x)..line.x + line.w).contains(&at.x).then(|| Level {
        on: centre(line),
        long: line.w,
    })
}

/// Where the right button is pressed for a finger resting at `at`: on a
/// track's level the name over it, for the track's own menu; else there.
#[must_use]
pub fn rested(geometry: &Geometry, at: Point) -> Point {
    let name = level(geometry, at)
        .and_then(|_| on_row(geometry, at))
        .and_then(|(row, _)| part(geometry, row, "tcp-row@name"));
    name.map_or(at, |name| Point {
        x: at.x.min(name.x + name.w - 1.0).max(name.x),
        y: centre(name).y,
    })
}

/// How a row of the track panel is taken, to drag its track.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grip {
    /// Where a mouse would press: on its name.
    pub on: Point,
    /// The row's left edge. How far across the panel a drag is says how deep
    /// in folders the track lands: from here, straight up and down puts it
    /// in none it wasn't dropped into.
    pub left: f64,
}

/// How a mouse would take the row a finger at `at` is on, whatever button
/// the finger is over.
#[must_use]
pub fn grip(geometry: &Geometry, at: Point) -> Option<Grip> {
    let (row, _) = on_row(geometry, at)?;
    Some(Grip {
        on: centre(part(geometry, row, "tcp-row@name")?),
        left: row.rect.x,
    })
}

/// The button of the track panel's row a finger at `at` means: the one
/// under it, else the nearest in the row a finger reaches. Where it is
/// itself, when there's none; on the number, which only drags, and on a
/// level the row's name. None on a knob: a tap turns nothing.
#[must_use]
pub fn control(geometry: &Geometry, at: Point) -> Option<Point> {
    let Some((row, parts)) = on_row(geometry, at) else {
        return Some(at);
    };
    if knob(geometry, at).is_some() {
        return None;
    }
    if level(geometry, at).is_some() || parts.iter().any(|part| part.kind == "tcp-row@number") {
        return Some(grip(geometry, at).map_or(at, |grip| grip.on));
    }
    let nearest = geometry
        .children(&row.id)
        // What's only to be dragged isn't what a tap means.
        .filter(|part| part.kind.starts_with("tcp-row@") && part.kind != "tcp-row@number" && !KNOBS.contains(&&*part.kind))
        .map(|part| {
            let (across, down) = beside(part.rect, at);
            (part, across.hypot(down))
        })
        .filter(|(_, far)| *far <= REACH)
        // Under a finger that's on two, the smaller: a button on the name.
        .min_by(|(a, near), (b, nearer)| near.total_cmp(nearer).then((a.rect.w * a.rect.h).total_cmp(&(b.rect.w * b.rect.h))));
    Some(nearest.map_or(at, |(part, far)| if far == 0.0 { at } else { centre(part.rect) }))
}

/// The time a finger at `at` means, seconds: on the sections and markers
/// over the lanes, where the one under it begins; else `snapped` where it is.
#[must_use]
pub fn time(geometry: &Geometry, at: Point, snapped: impl Fn(f64) -> f64) -> f64 {
    let seconds = |x: f64| geometry.to_unit(Along::X, "seconds", x).unwrap_or(0.0).max(0.0);
    if at.y >= 0.0 {
        return snapped(seconds(at.x));
    }
    let on = |anchor: &&Anchor| at.y >= anchor.rect.y && at.y < anchor.rect.y + anchor.rect.h;
    let marker = geometry
        .of_kind("marker")
        .filter(on)
        .map(|marker| (marker.rect.x, beside(marker.rect, at).0))
        .filter(|(_, far)| *far <= REACH / 2.0)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    let region = || {
        geometry
            .of_kind("region")
            .filter(on)
            .find(|region| region.rect.contains(at))
            .map(|region| region.rect.x)
    };
    marker
        .map(|(x, _)| x)
        .or_else(region)
        .map_or_else(|| snapped(seconds(at.x)), seconds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tool::{Axis, Value};

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    fn p(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    /// A lane with a selected item 200 px wide (its edges, a fade handle and
    /// its level line as the view publishes them) and one beside it that isn't.
    fn lanes() -> Geometry {
        let item =
            |id: &str, x: f64, selected: bool| Anchor::new(id, "item", rect(x, 100.0, 200.0, 60.0)).with("selected", Value::Flag(selected));
        let part = |id: &str, kind: &str, at: Rect| Anchor::new(format!("{id}@{kind}"), format!("item@{kind}"), at).inside(id);
        let row = |kind: &str, at: Rect| Anchor::new(format!("tcp:1@{kind}"), format!("tcp-row@{kind}"), at).inside("tcp:1");
        Geometry {
            view: "arrangement".into(),
            revision: 1,
            size: (2_000.0, 600.0),
            visible: rect(0.0, 0.0, 300.0, 500.0),
            anchors: vec![
                item("item:1", 100.0, true),
                part("item:1", "gain", rect(106.0, 127.0, 188.0, 6.0)),
                part("item:1", "start", rect(100.0, 100.0, 6.0, 60.0)),
                part("item:1", "end", rect(294.0, 100.0, 6.0, 60.0)),
                part("item:1", "fade-in", rect(140.0, 100.0, 8.0, 8.0)),
                item("item:2", 340.0, false),
                part("item:2", "start", rect(340.0, 100.0, 6.0, 60.0)),
                Anchor::new("region:1", "region", rect(100.0, -20.0, 200.0, 20.0)),
                Anchor::new("marker:1", "marker", rect(250.0, -20.0, 10.0, 20.0)),
                Anchor::new("tcp:1", "tcp-row", rect(-110.0, 100.0, 110.0, 60.0)),
                row("name", rect(-100.0, 104.0, 90.0, 20.0)),
                row("mute", rect(-60.0, 130.0, 20.0, 18.0)),
                row("solo", rect(-34.0, 130.0, 20.0, 18.0)),
                row("volume", rect(-100.0, 130.0, 20.0, 20.0)),
                row("number", rect(-110.0, 104.0, 10.0, 20.0)),
            ],
            axes: vec![Axis {
                along: Along::X,
                unit: "seconds".into(),
                points: vec![(0.0, 0.0), (100.0, 1.0)],
            }],
        }
    }

    #[test]
    fn a_finger_beside_an_edge_takes_the_edge_and_one_in_the_middle_the_item() {
        let lanes = lanes();
        assert_eq!(held(&lanes, p(84.0, 140.0)).map(|at| at.x), Some(103.0), "outside it");
        assert_eq!(held(&lanes, p(118.0, 150.0)).map(|at| at.x), Some(103.0), "inside it");
        assert_eq!(held(&lanes, p(312.0, 150.0)).map(|at| at.x), Some(297.0));
        assert_eq!(held(&lanes, p(200.0, 150.0)), Some(p(200.0, 150.0)));
    }

    #[test]
    fn a_finger_near_a_fades_handle_takes_the_handle() {
        assert_eq!(held(&lanes(), p(150.0, 112.0)), Some(p(144.0, 104.0)));
        assert_eq!(
            held(&lanes(), p(150.0, 150.0)),
            Some(p(150.0, 150.0)),
            "low on the item, it's the item"
        );
    }

    #[test]
    fn a_finger_on_the_level_line_holds_the_item_and_not_its_level() {
        let at = held(&lanes(), p(200.0, 130.0)).expect("it's on the item");
        let lanes = lanes();
        assert!(!lanes.at(at).iter().any(|part| part.kind == "item@gain"), "{at:?}");
        assert!(lanes.at(at).iter().any(|part| part.kind == "item"));
    }

    #[test]
    fn what_is_not_selected_is_never_held() {
        assert_eq!(held(&lanes(), p(420.0, 140.0)), None);
        assert_eq!(held(&lanes(), p(344.0, 140.0)), None, "nor its edge");
    }

    #[test]
    fn a_tap_between_two_buttons_presses_the_nearer_and_one_on_the_name_the_name() {
        let lanes = lanes();
        assert_eq!(control(&lanes, p(-36.0, 152.0)), Some(p(-24.0, 139.0)), "solo");
        assert_eq!(control(&lanes, p(-55.0, 156.0)), Some(p(-50.0, 139.0)), "mute");
        assert_eq!(
            control(&lanes, p(-50.0, 110.0)),
            Some(p(-50.0, 110.0)),
            "the name, where it was touched"
        );
        assert_eq!(
            control(&lanes, p(-90.0, 158.0)),
            Some(p(-90.0, 158.0)),
            "beside a knob, not the knob"
        );
        assert_eq!(control(&lanes, p(200.0, 130.0)), Some(p(200.0, 130.0)), "off the panel");
    }

    #[test]
    fn a_tap_on_a_knob_means_nothing_and_one_on_the_number_the_track() {
        let lanes = lanes();
        assert_eq!(control(&lanes, p(-90.0, 140.0)), None);
        assert_eq!(control(&lanes, p(-105.0, 110.0)), Some(p(-55.0, 114.0)), "its name");
    }

    #[test]
    fn a_finger_holds_a_knob_only_on_it_and_a_row_by_its_name() {
        let lanes = lanes();
        assert_eq!(knob(&lanes, p(-90.0, 140.0)), Some(p(-90.0, 140.0)));
        assert_eq!(knob(&lanes, p(-50.0, 139.0)), None, "mute");
        assert_eq!(knob(&lanes, p(200.0, 130.0)), None, "off the panel");
        let by_name = Some(Grip {
            on: p(-55.0, 114.0),
            left: -110.0,
        });
        assert_eq!(grip(&lanes, p(-50.0, 139.0)), by_name, "from mute");
        assert_eq!(grip(&lanes, p(-105.0, 158.0)), by_name, "from beside everything");
        assert_eq!(grip(&lanes, p(-50.0, 300.0)), None, "no row there");
    }

    /// A phone's row: the name over its level, then mute.
    fn phone(width: f64, height: f64) -> Geometry {
        let row = |kind: &str, at: Rect| Anchor::new(format!("tcp:1@{kind}"), format!("tcp-row@{kind}"), at).inside("tcp:1");
        let anchors = vec![
            Anchor::new("tcp:1", "tcp-row", rect(-400.0, 100.0, 400.0, 60.0)),
            row("name", rect(-380.0, 100.0, 200.0, 36.0)),
            row("volume", rect(-380.0, 136.0, width, height)),
            row("mute", rect(-88.0, 100.0, 44.0, 60.0)),
        ];
        Geometry { anchors, ..lanes() }
    }

    #[test]
    fn narrow_phone_faders_slide_horizontally() {
        for width in [63.0, 73.0, 88.0] {
            let row = phone(width, 44.0);
            let at = p(-350.0, 150.0);
            assert_eq!(level(&row, at).map(|line| line.long), Some(width));
            assert_eq!(knob(&row, at), None);
        }
    }

    #[test]
    fn a_name_and_the_level_under_it_are_one_to_a_finger() {
        let phone = phone(250.0, 24.0);
        let whole = Some(Level {
            on: p(-255.0, 148.0),
            long: 250.0,
        });
        for at in [p(-370.0, 110.0), p(-150.0, 110.0), p(-140.0, 150.0)] {
            assert_eq!(level(&phone, at), whole, "{at:?}");
            assert_eq!(knob(&phone, at), None, "{at:?}: no knob to hold");
            assert_eq!(control(&phone, at), Some(p(-280.0, 118.0)), "{at:?}: a tap is the name's");
            let menu = rested(&phone, at);
            assert!(phone.at(menu).iter().any(|part| part.kind == "tcp-row@name"), "{at:?}: {menu:?}");
        }
        assert_eq!(rested(&phone, p(-370.0, 150.0)), p(-370.0, 118.0), "the menu by the finger");
        let mute = p(-70.0, 130.0);
        assert_eq!(
            (level(&phone, mute), control(&phone, mute), rested(&phone, mute)),
            (None, Some(mute), mute)
        );
        assert_eq!(level(&lanes(), p(-90.0, 140.0)), None, "a knob is no line");
    }

    #[test]
    fn a_level_s_mark_goes_as_far_as_the_finger() {
        use mixer_view_model::{
            fader::fader_position,
            gesture::{Feel, drag_gain},
        };
        let level = level(&phone(250.0, 24.0), p(-300.0, 110.0)).expect("on the name");
        for (gain, along) in [(1.0, -50.0), (0.25, 50.0)] {
            let up = level.turned(along) as f32;
            let now = drag_gain(gain, 0.0, -up, false, Feel::DEFAULT);
            let went = (fader_position(now) - fader_position(gain)) * level.long;
            assert!((went - along).abs() < 0.01, "{went} of {along}");
        }
    }

    #[test]
    fn a_tap_on_a_section_or_a_marker_goes_to_where_it_begins() {
        let (lanes, snapped) = (lanes(), |at: f64| at.round());
        assert_eq!(time(&lanes, p(180.0, -10.0), snapped), 1.0, "the section");
        assert_eq!(time(&lanes, p(243.0, -10.0), snapped), 2.5, "the marker beside it");
        assert_eq!(time(&lanes, p(180.0, -30.0), snapped), 2.0, "the ruler, on the grid");
        assert_eq!(time(&lanes, p(180.0, 130.0), snapped), 2.0, "the lanes, on the grid");
    }
}
