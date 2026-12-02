//! The canvas: what a frame places, and what it costs on a big session at
//! 5120×1440 (old Studio's bench: 1.06 ms a scroll, 0.71 ms a zoom; the
//! budget at 240 fps is 4.17 ms for everything).

use std::time::Instant;

use arrangement_canvas::{Camera, Lanes, Painter, Row, Shown};
use theme::pages::{Pages, Values};

/// 103 tracks of 70 px; 40 items each over four minutes; a bar every 2 s.
fn session() -> Lanes {
    let mut lanes = Lanes::empty(Pages::fts());
    for track in 0..103u64 {
        lanes.rows.push(Row { top: track as f64 * 71.0, height: 70.0, page: "lane.track", values: Values::new().flag("lane.alt", track % 2 == 1), key: track % 2, fill: None, head: None });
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
            });
        }
    }
    lanes.bars = (0..120).map(|n| n as f64 * 2.0).collect();
    (lanes.ruler, lanes.top) = (26.0, 66.0);
    lanes.edit = Some(12.0);
    lanes
}

fn camera(scroll: f64, zoom: f64) -> Camera {
    Camera { scroll, zoom, top: 0.0, width: 5120.0 - 280.0, height: 1440.0 - 54.0 }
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
