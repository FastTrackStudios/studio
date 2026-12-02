//! A frame of the lanes: each page instance recorded once at its size and
//! placed by reference.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use anyrender::PaintScene as _;
use anyrender::recording::RenderCommand;
use kurbo::{Affine, Rect};

use crate::model::{Camera, Fill, Lanes};

/// A recording, kept by reference.
type Recorded = Arc<Vec<RenderCommand>>;

/// How many recordings it keeps before it starts again: several screens'
/// worth (a zoom records every visible item at each new width).
const KEPT: usize = 16_384;

/// How far outside the view an item cut to the view reaches, pixels: its
/// edge never shows.
const MARGIN: f64 = 64.0;

/// How long a frame may spend recording, seconds; past it, items stand in
/// stretched (2 ms, old Studio's `FINE_BUDGET`).
const BUDGET: f64 = 0.002;

/// How far an item cut to the view is recorded past it either way, pixels.
const STEP: f64 = 512.0;

/// The canvas's memory between frames: every page instance recorded, by
/// what it depends on.
#[derive(Default)]
pub struct Painter {
    kept: HashMap<(u64, &'static str, u32, u32), Recorded>,
    /// Each item's last whole recording and its width: what stands in,
    /// stretched, for one there was no time to record.
    latest: HashMap<(u64, &'static str), (u32, Recorded)>,
    /// The pages it recorded with: another look starts again.
    pages: Option<theme::pages::Pages>,
}

/// What a frame took: how many instances it placed and how many it had to
/// record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Painted {
    pub placed: usize,
    pub recorded: usize,
    /// Items placed stretched, to be recorded exactly on a later frame:
    /// another frame is wanted.
    pub pending: usize,
}

impl Painter {
    #[must_use]
    pub fn new() -> Painter {
        Painter::default()
    }

    /// The lanes as the camera sees them, at `scale` device pixels a
    /// logical one, into `scene`.
    pub fn paint(&mut self, lanes: &Lanes, camera: &Camera, scale: f64, scene: &mut anyrender::Scene) -> Painted {
        if self.pages.as_ref() != Some(&lanes.pages) {
            self.kept.clear();
            self.latest.clear();
            self.pages = Some(lanes.pages.clone());
        }
        if self.kept.len() > KEPT {
            self.kept.clear();
        }
        let mut painted = Painted::default();
        let started = Instant::now();
        let device = Affine::scale(scale);
        let view = Rect::new(0.0, 0.0, camera.width, camera.height);
        scene.push_clip_layer(peniko::Fill::NonZero, device, &view);
        let rows = lanes.rows_between(camera.top, camera.top + camera.height);
        let (left_s, right_s) = camera.seconds();

        // Each row's ground, at the view's width: it doesn't scroll across.
        for index in rows.clone() {
            let row = &lanes.rows[index];
            let size = (camera.width, row.height);
            let recorded = self.recorded(lanes, row.key, row.page, size, &row.values, row.fill.as_ref(), &mut painted);
            scene.append_shared(&recorded, device * Affine::translate((0.0, row.top - camera.top)));
            painted.placed += 1;
        }

        // The grid over the grounds, a line each, one recording per kind.
        let ground = lanes.height().min(camera.top + camera.height) - camera.top;
        if ground > 0.0 {
            let lines = lanes.grid.partition_point(|(at, _)| *at < left_s)..lanes.grid.partition_point(|(at, _)| *at <= right_s);
            let shown = lanes.grid[lines.clone()].iter().enumerate().map(|(n, line)| (lines.start + n, line));
            for (n, &(at, bar)) in shown {
                // A beat line only where beats are 12 px apart (old
                // Studio's grid: `grid/mod.rs` `fit`).
                let gap = lanes.grid.get(n + 1).map_or(f64::INFINITY, |(next, _)| next - at) * camera.zoom;
                if !bar && gap < 12.0 {
                    continue;
                }
                let page = if bar { "grid.bar" } else { "grid.beat" };
                let values = theme::pages::Values::new().flag("tick.bar", bar);
                let recorded = self.recorded(lanes, u64::from(bar), page, (1.0, ground), &values, None, &mut painted);
                scene.append_shared(&recorded, device * Affine::translate((camera.x_of(at).floor(), 0.0)));
                painted.placed += 1;
            }
        }

        // The items over the grid, culled by row and time.
        for index in rows {
            let row = &lanes.rows[index];
            for item in &lanes.items[lanes.items_on(index)] {
                let end = item.start + item.length;
                if end < left_s || item.start > right_s {
                    continue;
                }
                let (x0, x1) = (camera.x_of(item.start), camera.x_of(end).max(camera.x_of(item.start) + 2.0));
                // Much longer than the view: recorded from a step before
                // the view to a step past it, the step moving in whole
                // steps, so a scroll records it again once a step.
                let (from, to) = if x1 - x0 > camera.width + 2.0 * STEP {
                    let skipped = ((-x0 - MARGIN) / STEP).floor().max(0.0) * STEP;
                    (x0 + skipped, (x0 + skipped + camera.width + 2.0 * STEP + MARGIN).min(x1))
                } else {
                    (x0, x1)
                };
                let width = (to - from).round().max(1.0);
                let height = (row.height - 3.0).max(1.0);
                let key = if (from, to) == (x0, x1) { item.key } else { item.key ^ (((from - x0).round() as u64) << 32) ^ ((x1 - to).round() as u64) };
                let at = device * Affine::translate((from.round(), row.top - camera.top + 1.0));
                let exact = (key, item.page, width as u32, (height * 4.0).round() as u32);
                // Out of this frame's time to record: the item's last
                // recording stretched to its width now, recorded exactly on
                // a later frame (old Studio's zoom, `FINE_BUDGET`).
                if !self.kept.contains_key(&exact)
                    && started.elapsed().as_secs_f64() > BUDGET
                    && let Some((drawn, recorded)) = self.latest.get(&(item.key, item.page)).cloned()
                {
                    scene.append_shared(&recorded, at * Affine::scale_non_uniform(width / f64::from(drawn.max(1)), 1.0));
                    painted.pending += 1;
                    painted.placed += 1;
                    continue;
                }
                let recorded = if let Some(recorded) = self.kept.get(&exact) {
                    recorded.clone()
                } else {
                    let values = item.values.clone().num("item.fade_in", item.fades.0 * camera.zoom).num("item.fade_out", item.fades.1 * camera.zoom);
                    self.recorded(lanes, key, item.page, (width, height), &values, item.fill.as_ref(), &mut painted)
                };
                if (from, to) == (x0, x1) {
                    self.latest.insert((item.key, item.page), (width as u32, recorded.clone()));
                }
                scene.append_shared(&recorded, at);
                painted.placed += 1;
            }
        }

        // The edit cursor, then the playhead over it.
        let tall = lanes.height().max(camera.height);
        for (at, page) in [(lanes.edit, "cursor.edit"), (lanes.play, "cursor.play")] {
            let Some(at) = at.filter(|at| (left_s..=right_s).contains(at)) else { continue };
            let recorded = self.recorded(lanes, 0, page, (2.0, tall.min(camera.height)), &theme::pages::Values::new(), None, &mut painted);
            scene.append_shared(&recorded, device * Affine::translate((camera.x_of(at).floor(), 0.0)));
            painted.placed += 1;
        }
        scene.pop_layer();
        painted
    }

    /// Page `page` at `size` with `values` (`key` naming them), recorded
    /// once.
    #[allow(clippy::too_many_arguments)]
    fn recorded(&mut self, lanes: &Lanes, key: u64, page: &'static str, size: (f64, f64), values: &theme::pages::Values, fill: Option<&Fill>, painted: &mut Painted) -> Recorded {
        let at = (key, page, size.0.round() as u32, (size.1 * 4.0).round() as u32);
        if let Some(recorded) = self.kept.get(&at) {
            return recorded.clone();
        }
        let mut recording = anyrender::Scene::new();
        lanes.pages.paint(page, size, values, &mut frame::theme::runtime::AnyRender(&mut recording), Affine::IDENTITY, lanes.ink, &mut |canvas, slot| {
            if let Some(fill) = fill {
                fill(canvas, slot);
            }
        });
        painted.recorded += 1;
        let recorded = Arc::new(recording.flattened());
        self.kept.insert(at, recorded.clone());
        recorded
    }
}
