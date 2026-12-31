//! The canvas: what a frame places, and what it costs on a big session at
//! 5120×1440 (old Studio's bench: 1.06 ms a scroll, 0.71 ms a zoom; the
//! budget at 240 fps is 4.17 ms for everything).

use std::time::Instant;

use crate::{Camera, Dot, Lanes, Layer, Painter, Plan, Row, Shown};
use theme::pages::{Pages, Values};

/// 103 tracks of 70 px; 40 items each over four minutes; a bar every 2 s.
fn session() -> Lanes {
    fixture(103, 40, 6.0)
}

fn fixture(tracks: u64, items: u64, spacing: f64) -> Lanes {
    let mut lanes = Lanes::empty(Pages::fts());
    for track in 0..tracks {
        lanes.rows.push(Row {
            top: track as f64 * 71.0,
            height: 70.0,
            page: "lane.track",
            values: Values::new().flag("lane.alt", track % 2 == 1),
            key: track % 2,
            fill: None,
            head: None,
            layers: Vec::new(),
            follow: None,
            scales: true,
        });
        for n in 0..items {
            let label = format!("Take {n}");
            std::sync::Arc::make_mut(&mut lanes.items).push(Shown {
                row: track as usize,
                start: n as f64 * spacing,
                length: 5.0,
                page: "item.audio",
                values: Values::new().text("item.name", &label).flag("item.labelled", true),
                fades: (0.1, 0.5),
                key: track << 16 | n,
                fill: None,
                band: None,
                wave: None,
                detail: None,
                run: None,
                plays: true,
                look: None,
                name: std::sync::Arc::from(""),
                id: std::sync::Arc::from(""),
            });
        }
    }
    lanes.bars = (0..120).map(|n| n as f64 * 2.0).collect();
    (lanes.ruler, lanes.top) = (26.0, 66.0);
    lanes.edit = Some(12.0);
    lanes
}

fn camera(scroll: f64, zoom: f64) -> Camera {
    Camera {
        scroll,
        zoom,
        top: 0.0,
        width: 5120.0 - 280.0,
        height: 1440.0 - 54.0,
        rows: 1.0,
    }
}

#[test]
fn the_ruler_draws_its_loop_range_its_changes_and_hatches_past_the_end() {
    use crate::{Cycle, Pin, RulerMarks, Sign};
    let mut lanes = Lanes::empty(Pages::fts());
    lanes.bars = (0..60).map(|n| n as f64 * 2.0).collect();
    (lanes.ruler, lanes.top) = (20.0, 20.0);
    let camera = Camera {
        scroll: 0.0,
        zoom: 50.0,
        top: 0.0,
        width: 1000.0,
        height: 400.0,
        rows: 1.0,
    };
    let bare = Painter::new()
        .paint(&lanes, &camera, None, 1.0, &mut anyrender::Scene::new())
        .placed;
    lanes.ruler_marks = RulerMarks {
        signs: vec![Sign {
            at: 4.0,
            numerator: "12".into(),
            denominator: "8".into(),
        }],
        cycle: Some(Cycle {
            start: 2.0,
            end: 6.0,
            on: true,
        }),
        end: Some(16.0),
        // Two in sight, one of them a range, and one past the window.
        pins: [(0.0, None), (3.0, Some(5.0)), (40.0, None)]
            .map(|(at, until)| Pin {
                at,
                until,
                ink: peniko::Color::WHITE,
            })
            .to_vec(),
    };
    let painted = Painter::new().paint(&lanes, &camera, None, 1.0, &mut anyrender::Scene::new());
    // 800 px to 1000 px past the end: 25 tiles; the loop range; the meter
    // (and no tick under its stack: none falls there at 50 px a second).
    let hatch = crate::ruler::hatch_tiles(800.0, 1000.0).len();
    let pins = 2;
    assert_eq!(painted.placed, bare + hatch + 1 + 1 + pins, "{painted:?}");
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
    let ticks = crate::ruler::ticks(&lanes.bars, &[4], (-1.0, 20.0), 242.0).len();
    // The numbers over them, and the grid's line at each of those beats.
    let numbers = crate::ruler::labels(&lanes.bars, &[4], (-1.0, 20.0), 242.0).len();
    assert!(
        ticks < 200 && numbers < 60 && painted.placed < rows * 6 + ticks + 2 * numbers + 10,
        "{painted:?}, {ticks} ticks, {numbers} numbers"
    );
    // The same frame again records nothing.
    let mut again = anyrender::Scene::new();
    assert_eq!(
        painter
            .paint(&lanes, &camera(0.0, 242.0), Some((5.0, 90.0)), 1.0, &mut again)
            .recorded,
        0
    );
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
fn lanes_with_takes_and_an_envelope(seen: std::sync::Arc<std::sync::Mutex<Vec<f64>>>) -> Lanes {
    let mut lanes = Lanes::empty(Pages::fts());
    let follow: crate::Follow =
        std::sync::Arc::new(move |_canvas, _slot, camera: &Camera| seen.lock().expect("not poisoned").push(camera.scroll));
    let envelope = Values::new().text("lane.name", "Volume");
    lanes.rows.push(Row {
        top: 0.0,
        height: 70.0,
        page: "lane.envelope",
        values: envelope,
        key: 1,
        fill: None,
        head: None,
        layers: Vec::new(),
        follow: Some(follow),
        scales: false,
    });
    let take = |n: usize| Layer {
        label: format!("T{}", n + 1),
        top: 35.0 * n as f64,
        height: 35.0,
        page: "lane.take",
        values: Values::new().num("take.index", n as f64).num("take.count", 2.0),
        key: n as u64,
    };
    lanes.rows.push(Row {
        top: 71.0,
        height: 70.0,
        page: "lane.track",
        values: Values::new(),
        key: 2,
        fill: None,
        head: None,
        layers: vec![take(0), take(1)],
        follow: None,
        scales: true,
    });
    let span = |start: f64, page: &'static str, band: Option<(f64, f64)>| Shown {
        row: 1,
        start,
        length: 4.0,
        page,
        values: Values::new(),
        fades: (0.0, 0.0),
        key: start as u64,
        fill: None,
        band,
        wave: None,
        detail: None,
        run: None,
        plays: true,
        look: None,
        name: std::sync::Arc::from(""),
        id: std::sync::Arc::from(""),
    };
    lanes.under.push(span(2.0, "comp.area", Some((35.0, 35.0))));
    std::sync::Arc::make_mut(&mut lanes.items).push(span(1.0, "item.audio", None));
    // Envelope points: one on screen, one far off it.
    for at in [3.0, 500.0] {
        lanes.dots.push(Dot {
            row: 0,
            at,
            down: 0.5,
            size: (7.0, 7.0),
            page: "envelope.point",
            values: Values::new(),
            key: 9,
        });
    }
    lanes
}

/// An envelope lane's page is recorded once for its size; its curve is
/// drawn into its slot for each frame's view (old Studio's curves, replayed
/// under the view), so a scroll or a zoom records nothing.
#[test]
fn a_rows_moving_slots_are_drawn_for_each_view_and_its_page_recorded_once() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let lanes = lanes_with_takes_and_an_envelope(seen.clone());
    let mut painter = Painter::new();
    let mut paint = |scroll: f64, zoom: f64| painter.paint(&lanes, &camera(scroll, zoom), None, 1.0, &mut anyrender::Scene::new());
    paint(0.0, 100.0);
    assert_eq!(paint(2.5, 100.0).recorded, 0, "a scroll records nothing");
    let zoomed = paint(2.5, 150.0);
    assert_eq!(
        (zoomed.recorded, zoomed.fitted),
        (0, 2),
        "a zoom records nothing: the item and the comp area are drawn from their pages fitted over a new span of widths, the lane at the view's width"
    );
    assert_eq!(paint(2.5, 160.0).fitted, 0, "a zoom within that span fits nothing either");
    assert_eq!(
        *seen.lock().expect("not poisoned"),
        [0.0, 2.5, 2.5, 2.5],
        "the curve is handed each frame's view"
    );
}

#[test]
fn take_lanes_comp_areas_and_points_are_placed_and_points_off_screen_are_not() {
    let lanes = lanes_with_takes_and_an_envelope(std::sync::Arc::default());
    let mut painter = Painter::new();
    let painted = painter.paint(&lanes, &camera(0.0, 100.0), None, 1.0, &mut anyrender::Scene::new());
    // Two grounds, two take lanes, the comp area, the item, one point.
    assert_eq!(painted.placed, 7, "{painted:?}");
    // Scrolled past the item and the area: the grounds, the lanes, no point.
    let painted = painter.paint(&lanes, &camera(100.0, 100.0), None, 1.0, &mut anyrender::Scene::new());
    assert_eq!(painted.placed, 4, "{painted:?}");
}

/// One row `height` tall in a panel `panel` wide, its head drawn by `page`
/// with a meter, and a painter that has been told its levels.
fn metered(page: &'static str, values: Values, (panel, height): (f64, f64)) -> (Lanes, Painter, crate::Levels) {
    let mut lanes = Lanes::empty(Pages::fts());
    lanes.panel = panel;
    let meter = crate::MeterSlot {
        rect: kurbo::Rect::new(270.0, 2.0, 274.0, 68.0),
        ink: peniko::Color::WHITE,
        strip: "7".into(),
    };
    let head = crate::Head {
        strip: None,
        page,
        values,
        key: 7,
        meter: Some(meter),
        at_height: None,
    };
    lanes.rows.push(Row {
        top: 0.0,
        height: height + 1.0,
        page: "lane.track",
        values: Values::new(),
        key: 1,
        fill: None,
        head: Some(head),
        layers: Vec::new(),
        follow: None,
        scales: true,
    });
    let levels = crate::Levels::new();
    let mut painter = Painter::new();
    painter.show_levels(levels.clone());
    // The lanes laid out (where each head's meter is), then the moving
    // layer over them: the meters are drawn there, never in the lanes.
    painter.paint(&lanes, &camera(0.0, 100.0), None, 1.0, &mut anyrender::Scene::new());
    (lanes, painter, levels)
}

#[test]
fn a_meter_tick_draws_the_louder_side_across_or_both_sides_upright() {
    // The track fader shares one horizontal meter. A page without a meter
    // slot uses the tall stereo rectangle supplied by the head.
    for (page, fingers, size, bars) in [
        ("tcp.row", false, (280., 70.), 1),
        ("tcp.row", true, (402., 72.), 1),
        ("lane.track", false, (280., 70.), 2),
    ] {
        let (lanes, mut painter, levels) = metered(page, Values::new().flag("ui.fingers", fingers), size);
        let commands = |painter: &mut Painter| {
            let mut scene = anyrender::Scene::new();
            painter.paint_moving(&lanes, &camera(0.0, 100.0), None, 1.0, &mut scene);
            scene.commands.len()
        };
        let silent = commands(&mut painter);
        for pair in [(0.5, 0.0), (0.0, 0.5)] {
            levels.set("7", pair);
            assert_eq!(commands(&mut painter), silent + 1, "{page}, {pair:?}");
        }
        levels.set("7", (0.5, 0.25));
        assert_eq!(commands(&mut painter), silent + bars, "{page}, fingers={fingers}");
        levels.set("7", (0.0, 0.0));
        assert_eq!(commands(&mut painter), silent, "nothing at silence");
    }
}

/// A phone's page: three named tracks, two sections over the bar numbers.
fn narrow() -> Lanes {
    let mut lanes = Lanes::empty(Pages::fts());
    lanes.narrow = true;
    (lanes.ruler, lanes.top) = (50.0, 50.0);
    lanes.bands = vec![crate::Band {
        top: 0.0,
        height: 28.0,
        values: Values::new(),
        key: 1,
    }];
    for (n, name) in ["Verse", "Chorus"].into_iter().enumerate() {
        lanes.marks.push(crate::BandMark {
            band: 0,
            start: n as f64 * 8.0,
            nudge: 0.0,
            end: Some(n as f64 * 8.0 + 8.0),
            width: 0.0,
            page: "band.region",
            values: Values::new().text("marker.label", name),
            key: n as u64,
            yields: false,
        });
    }
    for (n, name) in ["Kick", "Bass", "Voice"].into_iter().enumerate() {
        let head = crate::Head {
            strip: None,
            page: "tcp.row",
            values: Values::new().text("row.name", name),
            key: n as u64,
            meter: None,
            at_height: None,
        };
        lanes.rows.push(Row {
            top: n as f64 * 71.0,
            height: 71.0,
            page: "lane.track",
            values: Values::new(),
            key: 1,
            fill: None,
            head: Some(head),
            layers: Vec::new(),
            follow: None,
            scales: true,
        });
    }
    lanes
}

#[test]
fn a_narrow_page_names_its_lanes_without_repeating_the_section() {
    let lanes = narrow();
    let camera = Camera {
        scroll: 0.0,
        zoom: 20.0,
        top: 0.0,
        width: 402.0,
        height: 600.0,
        rows: 1.0,
    };
    let mut painter = Painter::new();
    let mut moving = |lanes: &Lanes, camera: &Camera, play| {
        let mut scene = anyrender::Scene::new();
        let placed = painter.paint_moving(lanes, camera, play, 1.0, &mut scene).placed;
        (placed, scene.commands.len())
    };
    let (names, still) = moving(&lanes, &camera, None);
    assert_eq!(names, 3, "each track's name on its lane");
    let (lit, playing) = moving(&lanes, &camera, Some((3.0, 0.0)));
    assert_eq!(lit, 3, "the section is drawn only once");
    assert!(playing > still, "what's to come veiled, and the knob");
    assert_eq!(moving(&lanes, &camera, Some((17.0, 0.0))).0, 3, "past the last section none is lit");
    let thin = Camera { rows: 0.2, ..camera };
    assert_eq!(moving(&lanes, &thin, None).0, 0, "no name on a row too low for one");
    let wide = Lanes {
        narrow: false,
        ..lanes.clone()
    };
    assert_eq!(
        moving(&wide, &camera, Some((3.0, 0.0))).0,
        0,
        "a window's lanes have the panel for that"
    );
}

/// A cut take all selected: with the whole song in view its slices are too
/// narrow to tell apart, and one box stands for them; near, each has its own.
#[test]
fn selected_slices_too_narrow_to_tell_apart_are_drawn_as_one_box() {
    let lanes = lanes_with_takes_and_an_envelope(std::sync::Arc::default());
    let mut painter = Painter::new();
    let overlay = crate::Overlay::new();
    painter.show_overlay(overlay.clone());
    let slices = |each: f64, top: f64| {
        (0..100_u32).map(move |n| crate::Over {
            page: "selection.item",
            values: Values::new(),
            key: 1,
            start: f64::from(n) * each,
            end: Some(f64::from(n + 1) * each),
            width: 1.0,
            top,
            height: 30.0,
            full_width: false,
            layer: 8,
            glide: None,
        })
    };
    let mut placed = |each: f64| {
        overlay.set(0, slices(each, 0.0).chain(slices(each, 35.0)).collect());
        painter.paint(&lanes, &camera(0.0, 100.0), None, 1.0, &mut anyrender::Scene::new());
        painter
            .paint_moving(&lanes, &camera(0.0, 100.0), None, 1.0, &mut anyrender::Scene::new())
            .placed
    };
    assert_eq!(placed(0.02), 2, "2 pixels each: a box a row");
    assert_eq!(placed(0.05), 200, "5 pixels each: a box each");
}

#[test]
fn the_overlays_pages_on_screen_are_placed_and_the_rest_are_not() {
    let lanes = lanes_with_takes_and_an_envelope(std::sync::Arc::default());
    let mut painter = Painter::new();
    let overlay = crate::Overlay::new();
    painter.show_overlay(overlay.clone());
    let span = |start: f64, full_width: bool| crate::Over {
        page: "selection.item",
        values: Values::new(),
        key: 1,
        start,
        end: Some(start + 2.0),
        width: 2.0,
        top: 71.0,
        height: 67.0,
        full_width,
        layer: 8,
        glide: None,
    };
    overlay.set(0, vec![span(1.0, false), span(500.0, false), span(500.0, true)]);
    let lanes_frame = painter
        .paint(&lanes, &camera(0.0, 100.0), None, 1.0, &mut anyrender::Scene::new())
        .placed;
    let moving = painter.paint_moving(&lanes, &camera(0.0, 100.0), None, 1.0, &mut anyrender::Scene::new());
    assert_eq!(
        moving.placed, 2,
        "on the moving layer: the span on screen and the row-wide one; not the one at 500 s"
    );
    assert_eq!(
        painter
            .paint(&lanes, &camera(0.0, 100.0), None, 1.0, &mut anyrender::Scene::new())
            .placed,
        lanes_frame,
        "and none of them in the lanes"
    );
}

/// A rows' zoom moved since the lanes were laid out is drawn at once: a
/// track's row as many times taller (less the pixel under it), an envelope
/// lane as tall as it was, every row after moved down by as much, and what's
/// in a row at the same share of it.
#[test]
fn a_rows_zoom_moved_since_the_lanes_were_laid_out_is_drawn_at_once() {
    let mut lanes = Lanes::empty(Pages::fts());
    let row = |top, height, scales| Row {
        top,
        height,
        page: "lane.track",
        values: Values::new(),
        key: 0,
        fill: None,
        head: None,
        layers: Vec::new(),
        follow: None,
        scales,
    };
    lanes.rows = vec![row(0.0, 71.0, true), row(71.0, 41.0, false), row(112.0, 71.0, true)];
    let plan = Plan::of(&lanes, 2.0);
    assert_eq!(
        (plan.span(0), plan.span(1), plan.span(2)),
        ((0.0, 141.0), (141.0, 41.0), (182.0, 141.0))
    );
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
    // Drawn now, or (no time left this frame to fit its page) on the next.
    let shown = |painted: crate::Painted| painted.placed + painted.pending;
    let as_laid = shown(painter.paint(&lanes, &camera(0.0, 100.0), None, 1.0, &mut scene));
    let mut scene = anyrender::Scene::new();
    let taller = shown(painter.paint(
        &lanes,
        &Camera {
            rows: 2.0,
            ..camera(0.0, 100.0)
        },
        None,
        1.0,
        &mut scene,
    ));
    // 19 rows of 71 px on screen as laid out, 10 of 141 twice as tall: 9
    // rows fewer, each its ground and 8 items.
    assert!(
        as_laid - taller >= 9 * 9,
        "fewer rows on screen: {taller} placed, {as_laid} as laid out"
    );
}

/// What stands by a head's height (an icon, a number) is asked for at the
/// height the rows' zoom draws it at, not the one it was laid out at.
#[test]
fn a_zoomed_head_is_drawn_with_its_values_at_that_height() {
    let mut lanes = Lanes::empty(Pages::fts());
    lanes.panel = 280.0;
    let asked: std::sync::Arc<std::sync::Mutex<Vec<f64>>> = std::sync::Arc::default();
    let heights = asked.clone();
    let head = crate::Head {
        strip: None,
        page: "tcp.row",
        values: Values::new().text("track.name", "Kick"),
        key: 7,
        meter: None,
        at_height: Some(std::sync::Arc::new(move |values, height| {
            heights.lock().unwrap().push(height);
            values.num("row.icon_y", height / 2.0)
        })),
    };
    assert_eq!(head.values_at(90.0).num_of("row.icon_y"), Some(45.0));
    lanes.rows.push(Row {
        top: 0.0,
        height: 71.0,
        page: "lane.track",
        values: Values::new(),
        key: 1,
        fill: None,
        head: Some(head),
        layers: Vec::new(),
        follow: None,
        scales: true,
    });
    asked.lock().unwrap().clear();
    let mut painter = Painter::new();
    let twice = Camera {
        rows: 2.0,
        ..camera(0.0, 100.0)
    };
    painter.paint(&lanes, &twice, None, 1.0, &mut anyrender::Scene::new());
    assert!(asked.lock().unwrap().contains(&140.0), "70 px, twice as tall: {asked:?}");
}

/// A wave that counts what it's asked for: every column at half loudness,
/// once `here`.
struct Counted {
    asked: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    here: std::sync::Arc<std::sync::atomic::AtomicBool>,
    length: f64,
}

impl crate::Wave for Counted {
    fn key(&self) -> u64 {
        u64::from(self.here.load(std::sync::atomic::Ordering::Relaxed))
    }
    fn known_by_address(&self, _: &mut dyn FnMut(std::sync::Weak<dyn std::any::Any + Send + Sync>)) {}
    fn length(&self) -> f64 {
        self.length
    }
    fn columns(&self, _from: f64, _step: f64, out: &mut [f32]) -> bool {
        if !self.here.load(std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
        self.asked.fetch_add(out.len(), std::sync::atomic::Ordering::Relaxed);
        out.fill(0.5);
        true
    }
}

/// An item's waveform is kept as old Studio kept it: only the part on
/// screen is ever read, a zoom within a level and a scroll back read
/// nothing, a scroll on reads only what came on screen, and peaks that
/// arrive late are drawn once they're here.
#[test]
fn a_waveform_is_read_once_a_level_and_only_where_the_view_looks() {
    let (asked, here) = (
        std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    );
    let mut lanes = Lanes::empty(Pages::fts());
    lanes.rows.push(Row {
        top: 0.0,
        height: 70.0,
        page: "lane.track",
        values: Values::new(),
        key: 1,
        fill: None,
        head: None,
        layers: Vec::new(),
        follow: None,
        scales: true,
    });
    let wave: std::sync::Arc<dyn crate::Wave> = std::sync::Arc::new(Counted {
        asked: asked.clone(),
        here: here.clone(),
        length: 240.0,
    });
    let values = Values::new().text("item.name", "Take").flag("item.labelled", true);
    std::sync::Arc::make_mut(&mut lanes.items).push(Shown {
        row: 0,
        start: 0.0,
        length: 240.0,
        page: "item.audio",
        values,
        fades: (0.0, 0.0),
        key: 7,
        fill: None,
        band: None,
        wave: Some(wave),
        detail: None,
        run: None,
        plays: true,
        look: None,
        name: std::sync::Arc::from(""),
        id: std::sync::Arc::from(""),
    });
    let mut painter = Painter::new();
    let mut paint = |scroll: f64, zoom: f64| {
        painter.paint(&lanes, &camera(scroll, zoom), None, 1.0, &mut anyrender::Scene::new());
        asked.load(std::sync::atomic::Ordering::Relaxed)
    };
    assert_eq!(paint(0.0, 100.0), 0, "peaks not here: nothing read, nothing kept");
    here.store(true, std::sync::atomic::Ordering::Relaxed);
    // The item is recorded cut to the view and a step (512 px) either side,
    // 4,840 + 1,024 + 64 px: at 100 px a second and 1/128 s a column, about
    // 7,588 columns, a chunk either side at most; never the item's 30,720.
    let first = paint(0.0, 100.0);
    assert!(
        (7_588..=7_588 + 2 * 257).contains(&first),
        "{first} columns read for what's recorded"
    );
    assert_eq!(paint(0.0, 120.0), first, "a zoom within the level reads nothing");
    let scrolled = paint(10.0, 100.0);
    assert!(
        scrolled > first && scrolled - first <= 10 * 128 + 257,
        "a scroll on reads what came on screen: {}",
        scrolled - first
    );
    assert_eq!(paint(0.0, 100.0), scrolled, "and back reads nothing");
    assert!(paint(0.0, 400.0) > scrolled, "another level is read");
}

/// A drum edit's lane: `count` slices `length` seconds each, touching, drawn alike.
fn slices(count: u64, length: f64) -> Lanes {
    let mut lanes = Lanes::empty(Pages::fts());
    lanes.rows.push(Row {
        top: 0.0,
        height: 70.0,
        page: "lane.track",
        values: Values::new(),
        key: 1,
        fill: None,
        head: None,
        layers: Vec::new(),
        follow: None,
        scales: true,
    });
    for n in 0..count {
        std::sync::Arc::make_mut(&mut lanes.items).push(Shown {
            row: 0,
            start: n as f64 * length,
            length,
            page: "item.audio",
            values: Values::new().text("item.name", "Kick").flag("item.labelled", true),
            fades: (0.0, 0.0),
            key: n,
            fill: None,
            band: None,
            wave: None,
            detail: None,
            run: Some(1),
            plays: true,
            look: None,
            name: std::sync::Arc::from(""),
            id: std::sync::Arc::from(""),
        });
    }
    // One slice drawn differently (selected): a run of its own.
    std::sync::Arc::make_mut(&mut lanes.items)[5].run = Some(2);
    lanes
}

#[test]
fn touching_items_drawn_alike_join_into_runs_and_one_drawn_otherwise_breaks_them() {
    let mut lanes = slices(12, 0.25);
    // A gap past the seamless limit breaks a run too.
    for item in &mut std::sync::Arc::make_mut(&mut lanes.items)[9..] {
        item.start += 0.01;
    }
    lanes.join_runs();
    let runs: Vec<std::ops::Range<usize>> = lanes.runs.iter().map(|run| run.items.clone()).collect();
    assert_eq!(runs, vec![0..5, 5..6, 6..9, 9..12]);
    let first = &lanes.runs[0].shown;
    assert_eq!((first.start, first.length), (0.0, 1.25), "from the first's start to the last's end");
    assert_eq!(lanes.runs_on(0), 0..4);
}

#[test]
fn a_run_of_narrow_items_is_drawn_as_one_and_of_wide_ones_item_by_item() {
    let mut lanes = slices(400, 0.25);
    lanes.join_runs();
    let mut painter = Painter::new();
    // 50 px a second: a slice is 12.5 px, under the run width: two runs (and the one apart) on screen.
    let narrow = painter.paint(&lanes, &camera(0.0, 50.0), None, 1.0, &mut anyrender::Scene::new());
    assert_eq!(narrow.runs, 2, "{narrow:?}");
    let placed_narrow = narrow.placed;
    // 400 px a second: a slice is 100 px: each drawn.
    let wide = painter.paint(&lanes, &camera(0.0, 400.0), None, 1.0, &mut anyrender::Scene::new());
    assert_eq!(wide.runs, 0, "{wide:?}");
    assert!(
        wide.placed > placed_narrow,
        "{} items placed wide, {placed_narrow} narrow",
        wide.placed
    );
}

#[test]
fn a_runs_waveform_is_its_items_where_each_is() {
    struct Flat(f32, f64);
    impl crate::Wave for Flat {
        fn key(&self) -> u64 {
            self.0.to_bits().into()
        }
        fn known_by_address(&self, _: &mut dyn FnMut(std::sync::Weak<dyn std::any::Any + Send + Sync>)) {}
        fn length(&self) -> f64 {
            self.1
        }
        fn columns(&self, _: f64, _: f64, out: &mut [f32]) -> bool {
            out.fill(self.0);
            true
        }
    }
    let quiet: std::sync::Arc<dyn crate::Wave> = std::sync::Arc::new(Flat(0.25, 1.0));
    let loud: std::sync::Arc<dyn crate::Wave> = std::sync::Arc::new(Flat(0.75, 1.0));
    let joined = crate::Joined::new(vec![(0.0, quiet), (1.0, loud)], 2.0);
    let mut out = [0.0; 8];
    assert!(crate::Wave::columns(&joined, 0.0, 0.25, &mut out));
    assert_eq!(out, [0.25, 0.25, 0.25, 0.25, 0.75, 0.75, 0.75, 0.75]);
    assert_eq!(crate::Wave::length(&joined), 2.0);
}

/// One item's page on one row at `zoom` (`length` seconds long, named
/// `name`), drawn by the painter (from its fitted page) and by its page
/// recorded at that size, each rasterized: the largest difference in any
/// channel of any pixel, and how many pixels differ by more than a step.
fn fitted_against_recorded(name: &str, length: f64, zoom: f64, row: f64) -> (u8, usize) {
    use anyrender::{ImageRenderer as _, PaintScene as _};
    let values = Values::new()
        .text("item.name", name)
        .flag("item.labelled", true)
        .flag("item.folder", false)
        .flag("item.in_lane", false)
        .color("item.color", theme::look::Color::rgb(180, 60, 60));
    let mut lanes = Lanes::empty(Pages::fts());
    lanes.rows.push(Row {
        top: 0.0,
        height: row,
        page: "lane.track",
        values: Values::new(),
        key: 1,
        fill: None,
        head: None,
        layers: Vec::new(),
        follow: None,
        scales: true,
    });
    std::sync::Arc::make_mut(&mut lanes.items).push(Shown {
        row: 0,
        start: 0.0,
        length,
        page: "item.audio",
        values: values.clone(),
        fades: (0.0, 0.0),
        key: 9,
        fill: None,
        band: None,
        wave: None,
        detail: None,
        run: None,
        plays: true,
        look: None,
        name: std::sync::Arc::from(""),
        id: std::sync::Arc::from(""),
    });
    let (w, h) = (1200u32, (row as u32) + 4);
    let camera = Camera {
        scroll: 0.0,
        zoom,
        top: 0.0,
        width: f64::from(w),
        height: f64::from(h),
        rows: 1.0,
    };
    let paint = |draw: &mut dyn FnMut(&mut anyrender::Scene)| {
        let mut scene = anyrender::Scene::new();
        draw(&mut scene);
        let mut renderer = anyrender_vello_cpu::VelloCpuImageRenderer::new(w, h);
        let mut pixels = Vec::new();
        renderer.render_to_vec(|painter| painter.append_scene(scene, kurbo::Affine::IDENTITY), &mut pixels);
        pixels
    };
    // The painter: the row's ground, then the item from its fitted page.
    let mut painter = Painter::new();
    let fitted = paint(&mut |scene| {
        painter.paint(&lanes, &camera, None, 1.0, scene);
    });
    // The same, the item recorded at its size where the painter put it.
    let width = (length * zoom).round();
    let recorded = paint(&mut |scene| {
        let mut ground = Lanes::empty(Pages::fts());
        ground.rows = lanes.rows.clone();
        Painter::new().paint(&ground, &camera, None, 1.0, scene);
        let mut canvas = frame::theme::runtime::AnyRender(scene);
        lanes.pages.paint(
            "item.audio",
            (width, row - 3.0),
            &values.clone().num("item.fade_in", 0.0).num("item.fade_out", 0.0),
            &mut canvas,
            kurbo::Affine::translate((0.0, 1.0)),
            lanes.ink,
            &mut |_, _| {},
        );
    });
    // The row alone, to be sure the item is there to compare.
    let ground = paint(&mut |scene| {
        let mut ground = Lanes::empty(Pages::fts());
        ground.rows = lanes.rows.clone();
        Painter::new().paint(&ground, &camera, None, 1.0, scene);
    });
    let drawn = ground.chunks(4).zip(recorded.chunks(4)).filter(|(a, b)| a != b).count();
    assert!(
        drawn as f64 > width * (row - 6.0) * 0.5,
        "the item is drawn: {drawn} pixels of its {width} x {row}"
    );
    let worst = fitted.iter().zip(&recorded).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
    let off = fitted
        .chunks(4)
        .zip(recorded.chunks(4))
        .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 2))
        .count();
    (worst, off)
}

#[test]
fn an_item_drawn_from_its_fitted_page_is_its_page_recorded_at_that_size() {
    let long = "Kick In 260906_1808-01 (comp take 30)";
    // Widths across an octave and its edges, the name whole and cut, rows short and tall.
    for (length, zoom, row) in [
        (4.0, 100.0, 70.0),
        (4.0, 61.3, 70.0),
        (4.0, 33.0, 70.0),
        (1.0, 47.0, 70.0),
        (4.0, 100.0, 140.0),
        (2.0, 255.9, 96.0),
        (0.5, 40.0, 70.0),
    ] {
        let (worst, off) = fitted_against_recorded(long, length, zoom, row);
        assert!(
            off == 0,
            "{length} s at {zoom} px/s in a {row} px row: {off} pixels differ (worst {worst})"
        );
    }
}

/// The track panel and the lanes paint apart: the panel its heads (and
/// none of the lanes), the lanes their rows and items (and no head), so a
/// scroll or a zoom across repaints the lanes' layer alone.
#[test]
fn the_panel_and_the_lanes_paint_apart() {
    let mut lanes = Lanes::empty(Pages::fts());
    lanes.panel = 280.0;
    let head = |key| {
        Some(crate::Head {
            strip: None,
            page: "tcp.row",
            values: Values::new().text("track.name", "Kick"),
            key,
            meter: None,
            at_height: None,
        })
    };
    for n in 0..3u64 {
        lanes.rows.push(Row {
            top: n as f64 * 71.0,
            height: 70.0,
            page: "lane.track",
            values: Values::new(),
            key: n,
            fill: None,
            head: head(n),
            layers: Vec::new(),
            follow: None,
            scales: true,
        });
        std::sync::Arc::make_mut(&mut lanes.items).push(Shown {
            row: n as usize,
            start: 1.0,
            length: 2.0,
            page: "item.audio",
            values: Values::new(),
            fades: (0.0, 0.0),
            key: 100 + n,
            fill: None,
            band: None,
            wave: None,
            detail: None,
            run: None,
            plays: true,
            look: None,
            name: std::sync::Arc::from(""),
            id: std::sync::Arc::from(""),
        });
    }
    let mut painter = Painter::new();
    let both = painter
        .paint(&lanes, &camera(0.0, 100.0), None, 1.0, &mut anyrender::Scene::new())
        .placed;
    let panel = painter
        .paint_panel(&lanes, &camera(0.0, 100.0), 1.0, &mut anyrender::Scene::new())
        .placed;
    let lanes_only = painter
        .paint_lanes(&lanes, &camera(0.0, 100.0), 1.0, &mut anyrender::Scene::new())
        .placed;
    assert_eq!(panel, 3, "the three heads");
    assert_eq!(panel + lanes_only, both, "between them, what one frame of both draws");
}

/// Items alike (one look) share one fitted page, each drawn with its own
/// name and fades: the picture is each one's page recorded at its size.
#[test]
fn items_alike_drawn_from_one_shared_page_are_each_their_own_page() {
    use anyrender::{ImageRenderer as _, PaintScene as _};
    let (zoom, row) = (60.0, 70.0);
    let colour = theme::look::Color::rgb(60, 120, 180);
    let values = |name: &str| {
        Values::new()
            .text("item.name", name)
            .flag("item.labelled", true)
            .flag("item.folder", false)
            .flag("item.in_lane", false)
            .color("item.color", colour)
    };
    // (start, length, name, fades): one look, three names; the first two
    // with fades in the same octaves (one page between them), the third not.
    let items = [
        (0.5, 4.0, "Kick In 260906_1808-01 (comp take 30)", (0.25, 0.5)),
        (5.0, 3.4, "Snare", (0.2, 0.4)),
        (9.0, 3.0, "Tom", (0.1, 1.2)),
    ];
    let mut lanes = Lanes::empty(Pages::fts());
    lanes.rows.push(Row {
        top: 0.0,
        height: row,
        page: "lane.track",
        values: Values::new(),
        key: 1,
        fill: None,
        head: None,
        layers: Vec::new(),
        follow: None,
        scales: true,
    });
    for (n, (start, length, name, fades)) in items.iter().enumerate() {
        std::sync::Arc::make_mut(&mut lanes.items).push(Shown {
            row: 0,
            start: *start,
            length: *length,
            page: "item.audio",
            values: values(name),
            fades: *fades,
            key: 50 + n as u64,
            fill: None,
            band: None,
            wave: None,
            detail: None,
            run: None,
            plays: true,
            look: Some(7),
            name: std::sync::Arc::from(*name),
            id: std::sync::Arc::from(""),
        });
    }
    let (w, h) = (1000u32, row as u32 + 4);
    let camera = Camera {
        scroll: 0.0,
        zoom,
        top: 0.0,
        width: f64::from(w),
        height: f64::from(h),
        rows: 1.0,
    };
    let paint = |draw: &mut dyn FnMut(&mut anyrender::Scene)| {
        let mut scene = anyrender::Scene::new();
        draw(&mut scene);
        let mut renderer = anyrender_vello_cpu::VelloCpuImageRenderer::new(w, h);
        let mut pixels = Vec::new();
        renderer.render_to_vec(|painter| painter.append_scene(scene, kurbo::Affine::IDENTITY), &mut pixels);
        pixels
    };
    let mut painter = Painter::new();
    let shared = paint(&mut |scene| {
        let painted = painter.paint(&lanes, &camera, None, 1.0, scene);
        assert_eq!(painted.fitted, 2, "one page for the two alike, one for the third: {painted:?}");
    });
    let recorded = paint(&mut |scene| {
        let mut ground = Lanes::empty(Pages::fts());
        ground.rows = lanes.rows.clone();
        Painter::new().paint(&ground, &camera, None, 1.0, scene);
        let mut canvas = frame::theme::runtime::AnyRender(scene);
        for (start, length, name, fades) in items {
            let width = ((start + length) * zoom).round() - (start * zoom).round();
            let own = values(name)
                .num("item.fade_in", fades.0 * zoom)
                .num("item.fade_out", fades.1 * zoom);
            lanes.pages.paint(
                "item.audio",
                (width, row - 3.0),
                &own,
                &mut canvas,
                kurbo::Affine::translate(((start * zoom).round(), 1.0)),
                lanes.ink,
                &mut |_, _| {},
            );
        }
    });
    let off = shared
        .chunks(4)
        .zip(recorded.chunks(4))
        .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 2))
        .count();
    assert_eq!(off, 0, "{off} pixels differ");
}

/// A row's items drawn from chunks recorded once are the same picture as
/// drawn item by item: scrolled, and again after scrolling on (chunks kept).
#[test]
fn rows_drawn_from_chunks_are_the_rows_drawn_item_by_item() {
    use anyrender::{ImageRenderer as _, PaintScene as _};
    let lanes = session();
    let mut lanes = lanes;
    lanes.join_runs();
    let (w, h) = (1200u32, 500u32);
    let picture = |painter: &mut Painter, scroll: f64| {
        let camera = Camera {
            scroll,
            zoom: 37.0,
            top: 30.0,
            width: f64::from(w) - lanes.panel,
            height: f64::from(h),
            rows: 1.0,
        };
        let mut scene = anyrender::Scene::new();
        painter.paint(&lanes, &camera, None, 1.0, &mut scene);
        let mut renderer = anyrender_vello_cpu::VelloCpuImageRenderer::new(w, h);
        let mut pixels = Vec::new();
        renderer.render_to_vec(|p| p.append_scene(scene, kurbo::Affine::IDENTITY), &mut pixels);
        pixels
    };
    let mut chunked = Painter::new();
    chunked.set_chunked(true);
    let mut plain = Painter::new();
    for scroll in [3.3, 17.9, 18.2] {
        let (a, b) = (picture(&mut chunked, scroll), picture(&mut plain, scroll));
        let off = a
            .chunks(4)
            .zip(b.chunks(4))
            .filter(|(x, y)| x.iter().zip(*y).any(|(p, q)| p.abs_diff(*q) > 2))
            .count();
        assert_eq!(off, 0, "scrolled to {scroll} s: {off} pixels differ");
    }
}

/// A lighting item's effect, as the canvas asks to draw it moving: which
/// item and how far into it.
struct Moves {
    item: u64,
    seen: std::sync::Arc<std::sync::Mutex<Vec<(u64, f64)>>>,
}

impl crate::Detail for Moves {
    fn slot(&self) -> &str {
        "swatches"
    }
    fn key(&self) -> u64 {
        self.item
    }
    fn paint(&self, _: &mut dyn theme::pages::Canvas, _: &theme::pages::SlotAt<'_>, _: kurbo::Rect, _: f64) -> bool {
        true
    }
    fn moving_fps(&self) -> f64 {
        15.0
    }
    fn moving(&self, _: &mut dyn theme::pages::Canvas, _: kurbo::Affine, rect: kurbo::Rect, seconds: f64) -> bool {
        assert!(rect.width() > rect.height(), "a 16:9 box");
        self.seen.lock().unwrap().push((self.item, seconds));
        true
    }
}

/// Twelve lighting items on twelve rows, 10 s each from 0 s; the first
/// three also once more from 30 s, off screen. `selected` items selected.
fn lighting_lanes(selected: &[u64], seen: &std::sync::Arc<std::sync::Mutex<Vec<(u64, f64)>>>) -> Lanes {
    let mut lanes = Lanes::empty(Pages::fts());
    for row in 0..12u64 {
        lanes.rows.push(Row {
            top: row as f64 * 71.0,
            height: 70.0,
            page: "lane.track",
            values: Values::new(),
            key: 0,
            fill: None,
            head: None,
            layers: Vec::new(),
            follow: None,
            scales: true,
        });
        for (n, start) in [(0u64, 0.0), (100, 30.0)] {
            if n == 100 && row >= 3 {
                continue;
            }
            let item = row + n;
            std::sync::Arc::make_mut(&mut lanes.items).push(Shown {
                row: row as usize,
                start,
                length: 10.0,
                page: "item.lighting",
                values: Values::new().flag("item.selected", selected.contains(&item)),
                fades: (0.0, 0.0),
                key: item,
                fill: None,
                band: None,
                wave: None,
                detail: Some(std::sync::Arc::new(Moves { item, seen: seen.clone() })),
                run: None,
                plays: true,
                look: None,
                name: std::sync::Arc::from(""),
                id: std::sync::Arc::from(""),
            });
        }
    }
    (lanes.ruler, lanes.top) = (26.0, 66.0);
    lanes
}

/// The rule (#1144): items on screen move while the cursor plays through
/// them (at its time), selected ones loop their own length; eight at most,
/// the playing first; none off screen, none while stopped and unselected.
#[test]
fn items_move_while_played_or_selected_eight_at_most() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    // 20 s across: the items at 30 s are off screen.
    let camera = Camera {
        scroll: 0.0,
        zoom: 100.0,
        top: 0.0,
        width: 2000.0,
        height: 1400.0,
        rows: 1.0,
    };
    let mut painter = Painter::new();
    let moving = |painter: &mut Painter, lanes: &Lanes, play: Option<(f64, f64)>| {
        seen.lock().unwrap().clear();
        painter.paint_moving(lanes, &camera, play, 1.0, &mut anyrender::Scene::new());
        let mut drawn = seen.lock().unwrap().clone();
        drawn.sort_by_key(|(item, _)| *item);
        drawn
    };
    let still = lighting_lanes(&[], &seen);
    assert!(moving(&mut painter, &still, None).is_empty(), "stopped, none selected: still");
    assert!(!painter.animating());
    let played = moving(&mut painter, &still, Some((4.0, 1.0)));
    assert_eq!(played.len(), 8, "eight of the twelve playing");
    assert!(
        played.iter().all(|(item, at)| *item < 12 && (*at - 4.0).abs() < 1e-9),
        "at the cursor's time: {played:?}"
    );
    assert!(painter.animating());
    let selected = lighting_lanes(&[2, 5, 101], &seen);
    let looping = moving(&mut painter, &selected, None);
    assert_eq!(
        looping.iter().map(|(item, _)| *item).collect::<Vec<_>>(),
        vec![2, 5],
        "selected on screen (101 is off it)"
    );
    assert!(
        looping.iter().all(|(_, at)| (0.0..10.0).contains(at)),
        "within its own length: {looping:?}"
    );
}

/// A picture whose every frame is a new 64x36 image, made at once.
struct Frames;

impl crate::Tiles for Frames {
    fn key(&self) -> u64 {
        1
    }
    fn columns(&self) -> usize {
        256
    }
    fn tile(&self, _: i32, _: usize) -> Option<(peniko::ImageData, bool)> {
        None
    }
    fn moving_fps(&self) -> f64 {
        15.0
    }
    fn frame(&self, frame: u64) -> Option<(peniko::ImageData, bool)> {
        let pixels: Vec<u8> = [(frame % 255) as u8, 40, 200, 255].repeat(64 * 36);
        Some((
            peniko::ImageData {
                data: peniko::Blob::new(std::sync::Arc::new(pixels)),
                format: peniko::ImageFormat::Rgba8,
                alpha_type: peniko::ImageAlphaType::Alpha,
                width: 64,
                height: 36,
            },
            true,
        ))
    }
}

/// What eight items moving cost the window a frame (#1144's budget: under
/// 0.2 ms): `cargo nextest run -p arrangement-canvas --run-ignored only
/// --no-capture moving_cost`.
#[test]
#[ignore = "a measurement: prints, asserts nothing"]
fn moving_cost() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut lanes = lighting_lanes(&[], &seen);
    for shown in std::sync::Arc::make_mut(&mut lanes.items) {
        shown.detail = Some(std::sync::Arc::new(crate::PictureDetail::new(
            "swatches",
            std::sync::Arc::new(Frames),
            shown.length,
            None,
        )));
    }
    let camera = Camera {
        scroll: 0.0,
        zoom: 100.0,
        top: 0.0,
        width: 2000.0,
        height: 1400.0,
        rows: 1.0,
    };
    let mut painter = Painter::new();
    let mut costs = Vec::new();
    for n in 0..240 {
        let mut scene = anyrender::Scene::new();
        let started = Instant::now();
        // The moving layer's frame, the cursor moving through the items.
        painter.paint_moving(&lanes, &camera, Some((1.0 + f64::from(n) / 120.0, 1.0)), 1.0, &mut scene);
        costs.push(started.elapsed().as_secs_f64() * 1e3);
    }
    costs.sort_by(f64::total_cmp);
    let mean = costs.iter().sum::<f64>() / costs.len() as f64;
    println!(
        "eight items moving, the moving layer's frame: mean {mean:.3} ms, p99 {:.3} ms (the cursor and the layer's clip included)",
        costs[costs.len() * 99 / 100]
    );
}

#[test]
fn take_marks_stay_on_the_visible_part_of_their_lane() {
    use std::sync::{Arc, Mutex};
    let mut lanes = lighting_lanes(&[], &Arc::new(Mutex::new(Vec::new())));
    let item = &mut Arc::make_mut(&mut lanes.items)[0];
    item.id = "marked".into();
    item.band = Some((21., 18.));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let draws = seen.clone();
    lanes
        .overlays
        .insert(item.id.clone(), Arc::new(move |_, _, rect, _| draws.lock().unwrap().push(rect)));
    let camera = Camera {
        scroll: 8.,
        zoom: 100.,
        top: 0.,
        width: 500.,
        height: 300.,
        rows: 1.,
    };
    Painter::new().paint_lanes(&lanes, &camera, 1., &mut anyrender::Scene::new());
    assert_eq!(*seen.lock().unwrap(), [kurbo::Rect::new(0., 87., 200., 105.)]);
}

#[test]
fn a_frame_visits_only_runs_in_view() {
    let mut lanes = fixture(1_000, 50, 216.0);
    lanes.join_runs();
    assert_eq!(lanes.runs.len(), 50_000);
    let mut painter = Painter::new();
    let mut view = camera(5_400.0, 484.0);
    view.top = 500.0 * 71.0;
    let painted = painter.paint(&lanes, &view, None, 1.0, &mut anyrender::Scene::new());
    assert_eq!(painted.visited, 19, "one item in the ten seconds on each visible row");
}

#[test]
fn a_long_overlap_and_a_later_band_remain_in_view() {
    let mut lanes = fixture(2, 5, 10.0);
    let items = std::sync::Arc::make_mut(&mut lanes.items);
    items[0].length = 90.0;
    items[4].start = 20.0;
    items[4].band = Some((0.5, 0.5));
    lanes.join_runs();
    for row in 0..2 {
        for second in 0..100 {
            let left = f64::from(second);
            let right = left + 3.0;
            let visible = |runs: &[crate::model::Run]| {
                runs.iter()
                    .filter(|r| r.shown.start <= right && r.shown.start + r.shown.length >= left)
                    .map(|r| r.items.start)
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                visible(lanes.runs_between(row, left, right)),
                visible(&lanes.runs[lanes.runs_on(row)])
            );
        }
    }
}

/// Run with --release --ignored --nocapture in a quiet slot. Measures
/// scene preparation alone, before the renderer submits the frame.
#[test]
#[ignore = "release measurement"]
fn huge_arrangement_scroll_and_zoom() {
    let mut lanes = fixture(1_000, 50, 216.0);
    lanes.join_runs();
    let mut painter = Painter::new();
    for gesture in ["scroll", "zoom"] {
        let mut times = Vec::new();
        let mut visits = 0;
        for frame in 0..=200 {
            let mut view = camera(5400.0, 64.0);
            if gesture == "scroll" {
                view.top = f64::from(frame) * 12.0;
            } else {
                view.zoom *= 1.01_f64.powi(frame);
            }
            let mut scene = anyrender::Scene::new();
            let start = Instant::now();
            let painted = painter.paint(&lanes, &view, Some((5400.0 + f64::from(frame) / 60.0, 90.0)), 1.0, &mut scene);
            let elapsed = start.elapsed().as_secs_f64() * 1e3;
            if frame > 0 {
                times.push(elapsed);
                visits += painted.visited;
            }
        }
        times.sort_by(f64::total_cmp);
        eprintln!(
            "{gesture} runs={visits} median={:.3} p99={:.3} max={:.3} ms",
            times[99], times[197], times[199]
        );
    }
}

#[test]
fn fifty_thousand_items_visit_only_visible_runs_at_each_zoom() {
    let mut lanes = fixture(500, 100, 6.0);
    lanes.join_runs();
    assert_eq!(lanes.runs.len(), 50_000);
    let mut painter = Painter::new();
    for (left, seconds, count) in [(0.0, 600.0, 100), (300.0, 59.0, 10), (300.0, 1.0, 1)] {
        let mut view = camera(left, 4840.0 / seconds);
        for first in [0, 249, 250, 481] {
            view.top = f64::from(first) * 71.0;
            let painted = painter.paint(&lanes, &view, None, 1.0, &mut anyrender::Scene::new());
            assert_eq!(painted.visited, 19 * count, "{seconds}s from row {first}");
        }
    }
}

#[test]
fn a_marker_on_a_short_section_keeps_its_flag_and_never_borrows_the_track_below() {
    for phone in [false, true] {
        let mut lanes = narrow();
        lanes.narrow = phone;
        lanes.ruler = 20.;
        lanes.top = 40.;
        lanes.bands[0].top = 20.;
        lanes.bands[0].height = 20.;
        lanes.marks[0].values = Values::new().text("marker.label", "Verse").num("tag.width", 42.);
        lanes.marks.push(crate::BandMark {
            band: 0,
            start: 0.,
            nudge: 0.,
            end: None,
            width: 160.,
            page: "band.marker",
            values: Values::new()
                .text("marker.label", "SONGSTART")
                .flag("marker.hangs", true)
                .num("tag.width", 75.),
            key: 90,
            yields: false,
        });
        let placed = |lanes: &Lanes, zoom| {
            let mut view = camera(0., zoom);
            view.width = if phone { 402. } else { 1280. };
            Painter::new().paint_lanes(lanes, &view, 1., &mut anyrender::Scene::new()).placed
        };
        let flag_and_name = placed(&lanes, 20.);
        let flag = placed(&lanes, 5.);
        lanes.marks.pop();
        assert_eq!(flag, placed(&lanes, 5.) + 1);
        assert_eq!(flag_and_name, placed(&lanes, 20.) + 2);
    }
}
