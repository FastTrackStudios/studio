//! The canvas: what a frame places, and what it costs on a big session at
//! 5120×1440 (old Studio's bench: 1.06 ms a scroll, 0.71 ms a zoom; the
//! budget at 240 fps is 4.17 ms for everything).

use std::time::Instant;

use arrangement_canvas::{Camera, Dot, Lanes, Layer, Painter, Plan, Row, Shown};
use theme::pages::{Pages, Values};

/// 103 tracks of 70 px; 40 items each over four minutes; a bar every 2 s.
fn session() -> Lanes {
    let mut lanes = Lanes::empty(Pages::fts());
    for track in 0..103u64 {
        lanes.rows.push(Row { top: track as f64 * 71.0, height: 70.0, page: "lane.track", values: Values::new().flag("lane.alt", track % 2 == 1), key: track % 2, fill: None, head: None, layers: Vec::new(), follow: None, scales: true });
        for n in 0..40u64 {
            let label = format!("Take {n}");
            lanes.items.push(Shown {
                row: track as usize,
                start: n as f64 * 6.0,
                length: 5.0,
                page: "item.audio",
                values: Values::new().text("item.name", &label).flag("item.labelled", true),
                fades: (0.1, 0.5),
                key: track << 16 | n,
                fill: None,
                band: None,
            });
        }
    }
    lanes.bars = (0..120).map(|n| n as f64 * 2.0).collect();
    (lanes.ruler, lanes.top) = (26.0, 66.0);
    lanes.edit = Some(12.0);
    lanes
}

fn camera(scroll: f64, zoom: f64) -> Camera {
    Camera { scroll, zoom, top: 0.0, width: 5120.0 - 280.0, height: 1440.0 - 54.0, rows: 1.0 }
}

#[test]
fn a_frame_places_only_what_is_on_screen() {
    let lanes = session();
    let mut painter = Painter::new();
    let mut scene = anyrender::Scene::new();
    // 20 s across at 242 px/s: about 4 items a row, 19 rows down.
    let painted = painter.paint(&lanes, &camera(0.0, 242.0), Some((5.0, 90.0)), 1.0, &mut scene);
    let rows = lanes.rows_between(0.0, 1320.0).len();
    assert_eq!(rows, 19);
    // Each row's ground and its 4 or 5 items, and the ruler's ticks: ten
    // 484 px bars, each with its line, 3 beats and 12 quarter-beats.
    let ticks = arrangement_canvas::ruler::ticks(&lanes.bars, 4, (-1.0, 20.0), 242.0).len();
    assert!(ticks < 200 && painted.placed < rows * 6 + ticks + 60, "{painted:?}, {ticks} ticks");
    // The same frame again records nothing.
    let mut again = anyrender::Scene::new();
    assert_eq!(painter.paint(&lanes, &camera(0.0, 242.0), Some((5.0, 90.0)), 1.0, &mut again).recorded, 0);
}

#[test]
fn a_scroll_records_nothing_new_and_a_frame_fits_the_budget() {
    let lanes = session();
    let mut painter = Painter::new();
    let time = |painter: &mut Painter, camera: Camera| {
        let started = Instant::now();
        let mut scene = anyrender::Scene::new();
        let painted = painter.paint(&lanes, &camera, Some((5.0, 90.0)), 1.0, &mut scene);
        (started.elapsed().as_secs_f64() * 1e3, painted)
    };
    let (cold, _) = time(&mut painter, camera(0.0, 60.0));
    // Warm the cache across the song at this zoom, then scroll it.
    for step in 0..60 {
        time(&mut painter, camera(f64::from(step) * 2.0, 60.0));
    }
    let mut worst_scroll = 0.0f64;
    for step in 0..120 {
        let (ms, painted) = time(&mut painter, camera(f64::from(step), 60.0));
        assert_eq!(painted.recorded, 0, "a scroll records nothing");
        worst_scroll = worst_scroll.max(ms);
    }
    // A zoom records the items it shows at their new widths, as many as
    // a frame has time for; the rest stand in stretched until it settles.
    let mut worst_zoom = 0.0f64;
    for step in 0..60 {
        let (ms, _) = time(&mut painter, camera(10.0, 60.0 * 1.02f64.powi(step)));
        worst_zoom = worst_zoom.max(ms);
    }
    let settled = camera(10.0, 60.0 * 1.02f64.powi(59));
    let mut frames = 0;
    while time(&mut painter, settled).1.pending > 0 {
        frames += 1;
        assert!(frames < 10, "a settled zoom is drawn exactly within a few frames");
    }
    eprintln!("cold {cold:.2} ms, scroll worst {worst_scroll:.3} ms, zoom worst {worst_zoom:.2} ms");
    if cfg!(not(debug_assertions)) {
        assert!(worst_scroll < 1.0, "a scroll frame {worst_scroll:.3} ms");
        assert!(worst_zoom < 4.17, "a zoom frame {worst_zoom:.2} ms");
    }
}

/// One envelope lane at 0, its curve handed the camera; a track's row at
/// 71 with two take lanes, a comp area on the second, and an item.
fn lanes_with_takes_and_an_envelope(seen: std::rc::Rc<std::cell::RefCell<Vec<f64>>>) -> Lanes {
    let mut lanes = Lanes::empty(Pages::fts());
    let follow: arrangement_canvas::Follow = std::rc::Rc::new(move |_canvas, _slot, camera: &Camera| seen.borrow_mut().push(camera.scroll));
    let envelope = Values::new().text("lane.name", "Volume");
    lanes.rows.push(Row { top: 0.0, height: 70.0, page: "lane.envelope", values: envelope, key: 1, fill: None, head: None, layers: Vec::new(), follow: Some(follow), scales: false });
    let take = |n: usize| Layer { top: 35.0 * n as f64, height: 35.0, page: "lane.take", values: Values::new().num("take.index", n as f64).num("take.count", 2.0), key: n as u64 };
    lanes.rows.push(Row { top: 71.0, height: 70.0, page: "lane.track", values: Values::new(), key: 2, fill: None, head: None, layers: vec![take(0), take(1)], follow: None, scales: true });
    let span = |start: f64, page: &'static str, band: Option<(f64, f64)>| Shown { row: 1, start, length: 4.0, page, values: Values::new(), fades: (0.0, 0.0), key: start as u64, fill: None, band };
    lanes.under.push(span(2.0, "comp.area", Some((35.0, 35.0))));
    lanes.items.push(span(1.0, "item.audio", None));
    // Envelope points: one on screen, one far off it.
    for at in [3.0, 500.0] {
        lanes.dots.push(Dot { row: 0, at, down: 0.5, size: (7.0, 7.0), page: "envelope.point", values: Values::new(), key: 9 });
    }
    lanes
}

#[test]
fn a_rows_moving_slots_are_drawn_for_where_the_view_is_and_kept_while_it_stays() {
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let lanes = lanes_with_takes_and_an_envelope(seen.clone());
    let mut painter = Painter::new();
    let mut paint = |scroll: f64| painter.paint(&lanes, &camera(scroll, 100.0), None, 1.0, &mut anyrender::Scene::new());
    paint(0.0);
    paint(2.5);
    assert_eq!(*seen.borrow(), [0.0, 2.5], "the curve is handed each view it's drawn for");
    assert_eq!(paint(2.5).recorded, 0, "and nothing is recorded again while the view stays");
    assert_eq!(seen.borrow().len(), 2);
}

#[test]
fn take_lanes_comp_areas_and_points_are_placed_and_points_off_screen_are_not() {
    let lanes = lanes_with_takes_and_an_envelope(std::rc::Rc::default());
    let mut painter = Painter::new();
    let painted = painter.paint(&lanes, &camera(0.0, 100.0), None, 1.0, &mut anyrender::Scene::new());
    // Two grounds, two take lanes, the comp area, the item, one point.
    assert_eq!(painted.placed, 7, "{painted:?}");
    // Scrolled past the item and the area: the grounds, the lanes, no point.
    let painted = painter.paint(&lanes, &camera(100.0, 100.0), None, 1.0, &mut anyrender::Scene::new());
    assert_eq!(painted.placed, 4, "{painted:?}");
}

#[test]
fn a_heads_meter_is_two_bars_from_its_strips_levels() {
    let mut lanes = Lanes::empty(Pages::fts());
    lanes.panel = 280.0;
    let meter = arrangement_canvas::MeterSlot { rect: kurbo::Rect::new(270.0, 2.0, 274.0, 68.0), ink: peniko::Color::WHITE, strip: "7".into() };
    let head = arrangement_canvas::Head { page: "tcp.row", values: Values::new(), key: 7, meter: Some(meter) };
    lanes.rows.push(Row { top: 0.0, height: 71.0, page: "lane.track", values: Values::new(), key: 1, fill: None, head: Some(head), layers: Vec::new(), follow: None, scales: true });
    let levels = arrangement_canvas::Levels::new();
    let mut painter = Painter::new();
    painter.show_levels(levels.clone());
    let commands = |painter: &mut Painter| {
        let mut scene = anyrender::Scene::new();
        painter.paint(&lanes, &camera(0.0, 100.0), None, 1.0, &mut scene);
        scene.commands.len()
    };
    let silent = commands(&mut painter);
    levels.set("7", (0.5, 0.25));
    assert_eq!(commands(&mut painter), silent + 2, "left and right, each a bar");
    levels.set("7", (0.0, 0.0));
    assert_eq!(commands(&mut painter), silent, "nothing at silence");
}

#[test]
fn the_overlays_pages_on_screen_are_placed_and_the_rest_are_not() {
    let lanes = lanes_with_takes_and_an_envelope(std::rc::Rc::default());
    let mut painter = Painter::new();
    let base = painter.paint(&lanes, &camera(0.0, 100.0), None, 1.0, &mut anyrender::Scene::new()).placed;
    let overlay = arrangement_canvas::Overlay::new();
    painter.show_overlay(overlay.clone());
    let span = |start: f64, full_width: bool| arrangement_canvas::Over { page: "selection.item", values: Values::new(), key: 1, start, end: Some(start + 2.0), width: 2.0, top: 71.0, height: 67.0, full_width, layer: 8 };
    overlay.set(0, vec![span(1.0, false), span(500.0, false), span(500.0, true)]);
    let painted = painter.paint(&lanes, &camera(0.0, 100.0), None, 1.0, &mut anyrender::Scene::new());
    assert_eq!(painted.placed, base + 2, "the span on screen and the row-wide one; not the one at 500 s");
}

/// A rows' zoom moved since the lanes were laid out is drawn at once: a
/// track's row as many times taller (less the pixel under it), an envelope
/// lane as tall as it was, every row after moved down by as much, and what's
/// in a row at the same share of it.
#[test]
fn a_rows_zoom_moved_since_the_lanes_were_laid_out_is_drawn_at_once() {
    let mut lanes = Lanes::empty(Pages::fts());
    let row = |top, height, scales| Row { top, height, page: "lane.track", values: Values::new(), key: 0, fill: None, head: None, layers: Vec::new(), follow: None, scales };
    lanes.rows = vec![row(0.0, 71.0, true), row(71.0, 41.0, false), row(112.0, 71.0, true)];
    let plan = Plan::of(&lanes, 2.0);
    assert_eq!((plan.span(0), plan.span(1), plan.span(2)), ((0.0, 141.0), (141.0, 41.0), (182.0, 141.0)));
    assert_eq!(plan.height(), 323.0);
    assert_eq!(plan.y(35.5), 70.5, "halfway down the first track: halfway down it, drawn");
    assert_eq!(plan.y(80.0), 150.0, "in the envelope lane: as far down it");
    assert_eq!(plan.between(150.0, 160.0), 1..2);
    // As laid out: as they are.
    let same = Plan::of(&lanes, 1.0);
    assert_eq!((same.span(2), same.height(), same.y(80.0)), ((112.0, 71.0), 183.0, 80.0));

    // The session twice as tall: half the rows on screen, drawn at once.
    let lanes = session();
    let mut painter = Painter::new();
    let mut scene = anyrender::Scene::new();
    let as_laid = painter.paint(&lanes, &camera(0.0, 100.0), None, 1.0, &mut scene).placed;
    let mut scene = anyrender::Scene::new();
    let taller = painter.paint(&lanes, &Camera { rows: 2.0, ..camera(0.0, 100.0) }, None, 1.0, &mut scene).placed;
    // 19 rows of 71 px on screen as laid out, 10 of 141 twice as tall: 9
    // rows fewer, each its ground and 8 items.
    assert!(as_laid - taller >= 9 * 9, "fewer rows on screen: {taller} placed, {as_laid} as laid out");
}
