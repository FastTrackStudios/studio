//! A flick never shows a hole: whatever isn't drawn yet has something of its
//! own colour where it goes.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use anyrender::{ImageRenderer as _, PaintScene as _};
use theme::pages::{Pages, Values};

use crate::instanced::Instanced;
use crate::{Camera, Lanes, Painted, Painter, Row, Shown};

const ROWS: usize = 60;
const ROW: f64 = 40.0;
const WIDTH: u32 = 390;
const HEIGHT: u32 = 400;

/// A row a track, each its own colour (so none looks like one drawn before),
/// with an item right across the view on each; or the rows alone.
fn song(items: bool) -> Lanes {
    let mut lanes = Lanes::empty(Pages::fts());
    for row in 0..ROWS {
        lanes.rows.push(Row {
            top: row as f64 * ROW,
            height: ROW,
            page: "lane.track",
            values: Values::new(),
            key: 0,
            fill: None,
            head: None,
            layers: Vec::new(),
            follow: None,
            scales: true,
        });
    }
    let item = |row: usize| Shown {
        row,
        start: 0.0,
        length: 8.0,
        page: "item.audio",
        values: Values::new()
            .color(
                "item.color",
                theme::look::Color::rgba(120 + row as u8 * 2, 200, 255 - row as u8 * 2, 255),
            )
            .flag("item.labelled", true),
        fades: (0.0, 0.0),
        key: row as u64,
        fill: None,
        band: None,
        wave: None,
        detail: None,
        run: None,
        plays: true,
        look: Some(row as u64),
        name: Arc::from("Take"),
        id: Arc::from(""),
    };
    if items {
        lanes.items = Arc::new((0..ROWS).map(item).collect());
    }
    lanes.join_runs();
    lanes
}

fn view(top: f64) -> Camera {
    Camera {
        scroll: 0.0,
        zoom: 50.0,
        top,
        width: f64::from(WIDTH),
        height: f64::from(HEIGHT),
        rows: 1.0,
    }
}

fn frame(painter: &mut Painter, lanes: &Lanes, top: f64) -> (Painted, Vec<u8>) {
    let mut scene = anyrender::Scene::new();
    let painted = painter.paint_lanes(lanes, &view(top), 1.0, &mut scene);
    let mut pixels = Vec::new();
    anyrender_vello_cpu::VelloCpuImageRenderer::new(WIDTH, HEIGHT)
        .render_to_vec(|to| to.append_scene(scene, kurbo::Affine::IDENTITY), &mut pixels);
    (painted, pixels)
}

/// A flick down the song, half a screen a frame.
fn flick() -> impl Iterator<Item = f64> {
    (0..=8).map(|step| f64::from(step) * f64::from(HEIGHT) / 2.0)
}

#[test]
fn every_pixel_row_of_an_item_is_covered_while_its_page_is_still_being_fitted() {
    let (full, bare) = (song(true), song(false));
    let mut painter = Painter::new();
    painter.fit_on(crate::fits::Fitters::stuck());
    painter.set_hurry(true);
    let mut empty = Painter::new();
    for top in flick() {
        let (painted, drawn) = frame(&mut painter, &full, top);
        let (_, ground) = frame(&mut empty, &bare, top);
        assert!(
            painted.stood_in > 0 && painted.pending >= painted.stood_in,
            "another frame draws them: {painted:?}"
        );
        // Down the middle, where nothing but the item's body is.
        let at = |pixels: &[u8], y: u32| {
            let from = ((y * WIDTH + WIDTH / 2) * 4) as usize;
            pixels[from..from + 4].to_vec()
        };
        for y in 0..HEIGHT {
            // Off the pixels between one row's item and the next's.
            let in_row = (f64::from(y) + top) % ROW;
            if (2.0..ROW - 3.0).contains(&in_row) {
                assert_ne!(at(&drawn, y), at(&ground, y), "a hole at {y} px, scrolled to {top}");
            }
        }
    }
}

#[test]
fn an_item_still_being_fitted_is_a_block_on_the_gpu_too() {
    let full = song(true);
    let instanced = Rc::new(RefCell::new(Instanced::new()));
    instanced.borrow_mut().as_if = true;
    let mut painter = Painter::new();
    painter.draw_instanced(instanced.clone());
    painter.fit_on(crate::fits::Fitters::stuck());
    for top in flick() {
        let painted = painter.paint_lanes(&full, &view(top), 1.0, &mut anyrender::Scene::new());
        let shown = full.rows_between(top, top + f64::from(HEIGHT)).len();
        assert_eq!(painted.stood_in, shown);
        assert_eq!(instanced.borrow().len(), shown, "a block an item, scrolled to {top}");
    }
}

#[test]
fn a_block_gives_way_to_the_item_itself() {
    let full = song(true);
    let (_, wanted) = frame(&mut Painter::new(), &full, 0.0);
    let mut painter = Painter::new();
    painter.fit_on(crate::fits::Fitters::new(2));
    let (first, _) = frame(&mut painter, &full, 0.0);
    assert!(first.stood_in > 0, "{first:?}");
    let settled = (0..1_000_000).find_map(|_| {
        std::thread::yield_now();
        let painted = painter.paint_lanes(&full, &view(0.0), 1.0, &mut anyrender::Scene::new());
        (painted.pending == 0).then_some(painted)
    });
    assert_eq!(settled.expect("the threads fit them").stood_in, 0);
    let (_, drawn) = frame(&mut painter, &full, 0.0);
    assert!(drawn == wanted, "drawn as if there had been no block");
}
