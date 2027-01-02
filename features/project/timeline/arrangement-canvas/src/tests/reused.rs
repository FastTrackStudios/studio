//! A list built where a dropped one was is drawn, not taken for it.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use anyrender::{ImageRenderer as _, PaintScene as _};
use theme::pages::{Pages, Values};

use crate::instanced::Instanced;
use crate::{Camera, Hit, Lanes, Painter, Row, Shown};

/// One row with an item a second long at each of `starts`.
fn lanes(starts: &[f64]) -> Lanes {
    let mut lanes = Lanes::empty(Pages::fts());
    lanes.rows.push(Row {
        top: 0.0,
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
    let item = |start: &f64| Shown {
        row: 0,
        start: *start,
        length: 1.0,
        page: "item.audio",
        values: Values::new(),
        fades: (0.0, 0.0),
        key: 9,
        fill: None,
        band: None,
        wave: None,
        detail: None,
        run: None,
        plays: true,
        look: None,
        name: Arc::from(""),
        id: Arc::from(""),
    };
    lanes.items = Arc::new(starts.iter().map(item).collect());
    lanes.join_runs();
    lanes
}

fn hits(at: &[f64]) -> Vec<Hit> {
    at.iter()
        .map(|at| Hit {
            band: None,
            quiet: false,
            row: 0,
            at: *at,
            ink: peniko::Color::WHITE,
            auto: true,
            hand: false,
            quantized: false,
            unsure: false,
            selected: None,
            ghost: false,
            strength: None,
        })
        .collect()
}

const VIEW: Camera = Camera {
    scroll: 0.0,
    zoom: 50.0,
    top: 0.0,
    width: 600.0,
    height: 100.0,
    rows: 1.0,
};

/// `new` at `freed`, where the list just dropped was, if the place can be had:
/// the places before it are taken until it comes up.
fn put_at<T: Clone>(freed: *const Vec<T>, new: &[T]) -> Arc<Vec<T>> {
    let mut before = Vec::new();
    loop {
        let list = Arc::new(new.to_vec());
        if Arc::as_ptr(&list) == freed || before.len() == 1_000 {
            return list;
        }
        before.push(list);
    }
}

/// What's drawn, a view that stands still painted until nothing's left over.
fn pixels(painter: &mut Painter, lanes: &Lanes) -> Vec<u8> {
    let mut pixels = Vec::new();
    for _ in 0..3 {
        let mut scene = anyrender::Scene::new();
        painter.paint_lanes(lanes, &VIEW, 1.0, &mut scene);
        let mut renderer = anyrender_vello_cpu::VelloCpuImageRenderer::new(600, 100);
        pixels.clear();
        renderer.render_to_vec(|to| to.append_scene(scene, kurbo::Affine::IDENTITY), &mut pixels);
    }
    pixels
}

/// How many primitives are placed on the GPU.
fn placed(painter: &mut Painter, instanced: &RefCell<Instanced>, lanes: &Lanes) -> usize {
    for _ in 0..3 {
        painter.paint_lanes(lanes, &VIEW, 1.0, &mut anyrender::Scene::new());
    }
    instanced.borrow().len()
}

fn on_the_gpu() -> (Painter, Rc<RefCell<Instanced>>) {
    let instanced = Rc::new(RefCell::new(Instanced::new()));
    instanced.borrow_mut().as_if = true;
    let mut painter = Painter::new();
    painter.draw_instanced(instanced.clone());
    (painter, instanced)
}

/// `song` with `after`'s items, put where its own were.
fn with_items_of(mut song: Lanes, after: &Lanes) -> Lanes {
    let new = after.items.to_vec();
    let freed = Arc::as_ptr(&song.items);
    song.items = Arc::default();
    song.items = put_at(freed, &new);
    song.runs = after.runs.clone();
    song
}

#[test]
fn new_items_where_dropped_ones_were_are_placed() {
    let (one, three) = (lanes(&[1.0]), lanes(&[1.0, 4.0, 7.0]));
    let (mut fresh, on_fresh) = on_the_gpu();
    let wanted = placed(&mut fresh, &on_fresh, &three);
    let (mut painter, instanced) = on_the_gpu();
    assert!(placed(&mut painter, &instanced, &one) < wanted);
    let after = with_items_of(one, &three);
    assert_eq!(placed(&mut painter, &instanced, &after), wanted, "the items from before stayed");
}

#[test]
fn new_hits_where_dropped_ones_were_are_placed() {
    let mut song = lanes(&[1.0]);
    song.hits = Arc::new(hits(&[1.1]));
    let (mut painter, instanced) = on_the_gpu();
    let one = placed(&mut painter, &instanced, &song);
    let freed = Arc::as_ptr(&song.hits);
    song.hits = Arc::default();
    song.hits = put_at(freed, &hits(&[1.1, 1.5, 1.9]));
    assert!(placed(&mut painter, &instanced, &song) > one, "the hits from before stayed");
}

#[test]
fn new_items_where_dropped_ones_were_are_recorded_in_chunks() {
    let (one, three) = (lanes(&[1.0]), lanes(&[1.0, 4.0, 7.0]));
    let wanted = pixels(&mut Painter::new(), &three);
    let mut painter = Painter::new();
    painter.set_chunked(true);
    assert_ne!(pixels(&mut painter, &one), wanted);
    let after = with_items_of(one, &three);
    assert!(pixels(&mut painter, &after) == wanted, "the chunks from before stayed");
}

/// The same items and hits, still: nothing is placed again.
#[test]
fn a_still_view_places_nothing_again() {
    let mut song = lanes(&[1.0, 4.0]);
    song.hits = Arc::new(hits(&[1.1]));
    let (mut painter, instanced) = on_the_gpu();
    placed(&mut painter, &instanced, &song);
    let mut again = song.clone();
    // Built again with its rows alone changed: the lists are the same ones.
    again.edit = Some(2.0);
    painter.paint_lanes(&again, &VIEW, 1.0, &mut anyrender::Scene::new());
    assert!(!painter.placed_again(), "a still view was placed again");
    // Two builds without a hit aren't two lists of them.
    song.hits = Arc::default();
    painter.paint_lanes(&song, &VIEW, 1.0, &mut anyrender::Scene::new());
    assert!(painter.placed_again(), "the hit's gone");
    song.hits = Arc::default();
    painter.paint_lanes(&song, &VIEW, 1.0, &mut anyrender::Scene::new());
    assert!(!painter.placed_again(), "no hits, and still none");
}
