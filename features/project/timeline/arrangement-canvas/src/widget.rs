//! The canvas in a window: a Blitz custom widget on an `<object>`, painting
//! [`Lanes`] as the [`Camera`] sees them each time Blitz asks.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use dioxus_native_dom::CustomWidgetAttr;

use crate::model::{Camera, Lanes};
use crate::paint::Painter;

/// Where the view is, shared with whatever moves it: a scroll sets it
/// between renders, and the next frame paints from it (no render needed).
#[derive(Clone, Default)]
pub struct Aim(Rc<Cell<Option<Camera>>>);

impl PartialEq for Aim {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Aim {
    #[must_use]
    pub fn new() -> Aim {
        Aim::default()
    }

    /// The view now.
    pub fn set(&self, camera: Camera) {
        self.0.set(Some(camera));
    }

    /// The view, when it's been set.
    #[must_use]
    pub fn get(&self) -> Option<Camera> {
        self.0.get()
    }
}

/// A frame of the lanes painted: what it was drawn from (the lanes by
/// identity, held: an address alone is handed to the next lanes made once
/// these are freed, and those were never drawn; the camera), at what size
/// in device pixels, and the scene.
type Frame = ((Rc<Lanes>, Camera, u64), (u32, u32), anyrender::Scene);

/// A frame of what moves painted: what it was drawn from (the lanes frame
/// it's over, the camera, the play cursor, the meters' and the overlay's
/// change counts), its size, and the scene.
type MovingFrame = ((u64, Camera, Option<(f64, f64)>, u64, u64, u64, u64), (u32, u32), anyrender::Scene);

/// Which layer a [`Widget`] is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Layer {
    /// The lanes: grounds, grid, items, ruler and bands across.
    Lanes,
    /// The track panel: the rows' heads, its foot, its column over the ruler.
    Panel,
}

/// The lanes, or the track panel: everything that stays put while the song
/// plays, each painted only when what it shows of the view, or what's drawn,
/// changes (a horizontal scroll or zoom never repaints the panel).
struct Widget {
    layer: Layer,
    lanes: Rc<RefCell<Option<Rc<Lanes>>>>,
    aim: Aim,
    painter: Rc<RefCell<Painter>>,
    kept: Option<Frame>,
    /// Items the last frame placed stretched: another frame records them.
    pending: bool,
    /// The size it was laid out at, logical pixels, and who to tell when it
    /// changes (a window resized: the view's own box follows).
    size: Rc<Cell<(f64, f64)>>,
    resized: Told,
    /// Told of each frame, when someone measures the canvas.
    meter: Option<crate::Meter>,
    /// When the view last moved: frames are asked for at every refresh
    /// for [`KEEP_MOVING`] after.
    moved: Option<web_time::Instant>,
    /// Which items are selected, for the accessibility tree.
    selected: Option<crate::Selected>,
}

/// How long after the view last moved a frame is asked for at every
/// refresh (old Studio's 4 ms ticker, "while anything moves"): asked only
/// when an event changes something, a refresh now and then found no frame
/// waiting, and a scroll ran at about 120 frames a second on a 144 Hz
/// screen. A frame where nothing changed is the kept page and the kept
/// scene, under a millisecond.
const KEEP_MOVING: std::time::Duration = std::time::Duration::from_millis(150);

/// How far a full trail reaches behind the play cursor, pixels.
const TRAIL: f64 = 90.0;

/// Who a widget tells that its size changed (set by its component).
type Told = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

impl Widget {
    /// What the next frame would be drawn from, at `size` logical pixels:
    /// for the panel, the view with nothing across in it.
    fn wanted(&self, size: (f64, f64)) -> Option<(Rc<Lanes>, Camera)> {
        let lanes = self.lanes.borrow().clone()?;
        let camera = self.aim.get()?;
        let width = (size.0 - lanes.panel).max(0.0);
        Some((
            lanes,
            self.seen(Camera {
                width,
                height: size.1,
                ..camera
            }),
        ))
    }

    /// Keeps `scene`, painted from `lanes` as `camera` sees them at `size`
    /// device pixels: drawn again only when one of them changes.
    fn keep(&mut self, lanes: &Rc<Lanes>, camera: Camera, size: (u32, u32), scene: anyrender::Scene) {
        self.kept = Some(((lanes.clone(), camera, self.painter.borrow().turns()), size, scene));
    }

    /// What of `camera` this layer shows: the panel, only down.
    fn seen(&self, camera: Camera) -> Camera {
        match self.layer {
            Layer::Lanes => camera,
            Layer::Panel => Camera {
                scroll: 0.0,
                zoom: 1.0,
                width: 0.0,
                ..camera
            },
        }
    }
}

impl blitz_dom::Widget for Widget {
    fn paint(
        &mut self,
        _ctx: &mut dyn anyrender::RenderContext,
        _styles: &blitz_dom::node::ComputedStyles,
        width: u32,
        height: u32,
        scale: f64,
    ) -> anyrender::Scene {
        let logical = (f64::from(width) / scale, f64::from(height) / scale);
        if self.size.replace(logical) != logical
            && let Some(told) = self.resized.borrow().clone()
        {
            told();
        }
        let Some((lanes, camera)) = self.wanted(logical) else {
            return anyrender::Scene::new();
        };
        if let Some(((was, seen, turns), size, scene)) = &self.kept
            && (self.layer != Layer::Panel || *turns == self.painter.borrow().turns())
            && !self.pending
            && Rc::ptr_eq(was, &lanes)
            && *seen == camera
            && *size == (width, height)
        {
            if let Some(meter) = &self.meter {
                meter.reused();
            }
            return scene.clone();
        }
        if self.kept.as_ref().is_none_or(|(from, _, _)| from.1 != camera) {
            self.moved = Some(web_time::Instant::now());
        }
        // Only the lanes' meter says what the canvas costs (the panel's
        // frames are fewer and small).
        let meter = if self.layer == Layer::Lanes { self.meter.clone() } else { None };
        let mut scene = anyrender::Scene::new();
        let started = web_time::Instant::now();
        let span = tracing::info_span!(
            "arrangement.paint",
            layer = match self.layer {
                Layer::Lanes => "lanes",
                Layer::Panel => "panel",
            },
            moving = tracing::field::Empty,
            placed = tracing::field::Empty,
            recorded = tracing::field::Empty,
            fitted = tracing::field::Empty,
            undrawn = tracing::field::Empty,
            stood_in = tracing::field::Empty,
            runs = tracing::field::Empty,
            columns = tracing::field::Empty,
        );
        let _painting = span.enter();
        // While the view moves, a frame keeps to its time; still, it's whole.
        // (Moving: the view changed since the last frame; the frame after a
        // move finishes what it left.)
        let moving = self.kept.as_ref().is_some_and(|(from, _, _)| from.1 != camera);
        self.painter.borrow_mut().set_hurry(moving);
        // The play cursor, the meters and presence are the moving layer's.
        let painted = match self.layer {
            Layer::Lanes => self.painter.borrow_mut().paint_lanes(&lanes, &camera, scale, &mut scene),
            Layer::Panel => self.painter.borrow_mut().paint_panel(&lanes, &camera, scale, &mut scene),
        };
        span.record("moving", moving);
        span.record("placed", painted.placed);
        span.record("recorded", painted.recorded);
        span.record("fitted", painted.fitted);
        span.record("undrawn", painted.pending);
        span.record("stood_in", painted.stood_in);
        span.record("runs", painted.runs);
        span.record("columns", painted.columns);
        if let Some(meter) = &meter {
            meter.painted(&painted, started.elapsed());
        }
        self.pending = painted.pending > 0;
        self.keep(&lanes, camera, (width, height), scene.clone());
        scene
    }

    fn accessible_children(&self) -> Vec<blitz_dom::AccessibleChild> {
        // The lanes say what they draw; the panel's heads are the rows'.
        if self.layer != Layer::Lanes {
            return Vec::new();
        }
        let selected = self.selected.clone().unwrap_or_default();
        self.wanted(self.size.get()).map_or_else(Vec::new, |(lanes, camera)| {
            crate::accessible::accessible(&lanes, &camera, &selected.now())
        })
    }

    fn needs_redraw(&self) -> bool {
        // Items still to record exactly, or the view moved since the last
        // frame (a scroll between renders).
        let lanes = self.lanes.borrow().clone();
        self.requires_redraw()
            || self.pending
            || self.moved.is_some_and(|at| at.elapsed() < KEEP_MOVING)
            || self
                .kept
                .as_ref()
                .zip(self.aim.get().map(|camera| self.seen(camera)))
                .is_some_and(|((from, _, _), camera)| {
                    // New lanes (an edit), or the view moved since the last frame.
                    (self.layer == Layer::Panel && from.2 != self.painter.borrow().turns())
                        || lanes.as_ref().is_none_or(|lanes| !Rc::ptr_eq(&from.0, lanes))
                        || (from.1.scroll, from.1.zoom, from.1.top, from.1.rows) != (camera.scroll, camera.zoom, camera.top, camera.rows)
                })
    }
}

/// What moves over the lanes (the play cursor, the heads' meters, the
/// pages for the people here): its own layer, a small scene painted every
/// frame while any of it moves, the lanes under it kept.
struct Moving {
    lanes: Rc<RefCell<Option<Rc<Lanes>>>>,
    aim: Aim,
    painter: Rc<RefCell<Painter>>,
    kept: Option<MovingFrame>,
    play: Option<crate::cursor::Play>,
    levels: Option<crate::Levels>,
    overlay: Option<crate::Overlay>,
    edits: Option<crate::cursor::Edits>,
    /// The play cursor's jumps as last painted: a new one is painted at once.
    painted_jumps: u64,
}

impl Moving {
    fn wanted(&self, size: (f64, f64)) -> Option<(Rc<Lanes>, Camera)> {
        let lanes = self.lanes.borrow().clone()?;
        let camera = self.aim.get()?;
        let width = (size.0 - lanes.panel).max(0.0);
        Some((
            lanes,
            Camera {
                width,
                height: size.1,
                ..camera
            },
        ))
    }
}

impl Moving {
    fn scene(&mut self, width: u32, height: u32, scale: f64) -> anyrender::Scene {
        let logical = (f64::from(width) / scale, f64::from(height) / scale);
        let Some((lanes, camera)) = self.wanted(logical) else {
            return anyrender::Scene::new();
        };
        let play = self.play.as_ref().map(|play| play.at(web_time::Instant::now(), camera.zoom, TRAIL));
        let generation = self.painter.borrow().generation;
        let drawn = (
            generation,
            camera,
            play,
            self.levels.as_ref().map_or(0, crate::Levels::changes),
            self.overlay.as_ref().map_or(0, crate::Overlay::changes),
            self.edits.as_ref().map_or(0, crate::cursor::Edits::changes),
            self.painter.borrow().motion_frame(),
        );
        // A first stopped report can arrive after we already drew that
        // position. A reused scene satisfies that report too.
        // The play cursor put somewhere new, first painted: how long since.
        if let Some(play) = &self.play {
            let (jumps, at) = play.jumps();
            if jumps != self.painted_jumps {
                self.painted_jumps = jumps;
                if let Some(at) = at {
                    tracing::info!(shown_ms = at.elapsed().as_secs_f64() * 1e3, jumps, "arrangement.play_shown");
                }
            }
        }
        // Someone's pointer on its way: drawn again however alike.
        let gliding = self.overlay.as_ref().is_some_and(|overlay| overlay.on_the_way(camera.zoom));
        if let Some((from, size, scene)) = &self.kept
            && *from == drawn
            && *size == (width, height)
            && !gliding
        {
            return scene.clone();
        }
        // A new edit cursor or time selection, first painted: how long since it was set.
        if let Some(edits) = &self.edits
            && self.kept.as_ref().is_none_or(|((.., edited, _), _, _)| *edited != edits.changes())
            && let Some(at) = edits.changed_at()
        {
            tracing::info!(
                shown_ms = at.elapsed().as_secs_f64() * 1e3,
                changes = edits.changes(),
                "arrangement.edit_shown"
            );
        }
        let mut scene = anyrender::Scene::new();
        let span = tracing::info_span!("arrangement.paint", layer = "moving", placed = tracing::field::Empty);
        let _painting = span.enter();
        let painted = self.painter.borrow_mut().paint_moving(&lanes, &camera, play, scale, &mut scene);
        span.record("placed", painted.placed);
        self.kept = Some((drawn, (width, height), scene.clone()));
        scene
    }
}

impl blitz_dom::Widget for Moving {
    fn paint(
        &mut self,
        _ctx: &mut dyn anyrender::RenderContext,
        _styles: &blitz_dom::node::ComputedStyles,
        width: u32,
        height: u32,
        scale: f64,
    ) -> anyrender::Scene {
        self.scene(width, height, scale)
    }

    fn needs_redraw(&self) -> bool {
        self.requires_redraw()
            || self
                .kept
                .as_ref()
                .is_some_and(|((generation, camera, _, metered, over, edited, _), _, _)| {
                    *generation != self.painter.borrow().generation
                        || self.aim.get().is_some_and(|now| {
                            (now.scroll, now.zoom, now.top, now.rows) != (camera.scroll, camera.zoom, camera.top, camera.rows)
                        })
                        || self.levels.as_ref().is_some_and(|levels| levels.changes() != *metered)
                        || self.overlay.as_ref().is_some_and(|overlay| overlay.changes() != *over)
                        || self.edits.as_ref().is_some_and(|edits| edits.changes() != *edited)
                })
            || self.play.as_ref().is_some_and(|play| play.jumps().0 != self.painted_jumps)
    }

    /// Frames at the display's rate while the play cursor moves (or its
    /// trail catches up after a stop).
    fn requires_redraw(&self) -> bool {
        self.play.as_ref().is_some_and(|play| play.moving(web_time::Instant::now()))
            // Someone's pointer gliding to where they are.
            || self.overlay.as_ref().is_some_and(|overlay| overlay.on_the_way(self.aim.get().map_or(100.0, |camera| camera.zoom)))
            // Lighting items' effects moving (each frame drawn once, when due).
            || self.painter.borrow().animating()
    }
}

/// The lanes, painted by themselves into the box `style` gives them, as
/// `aim` says the view is. `lanes` is compared by identity: hand a new one
/// when what's drawn changes, the same one when only the view moves.
///
/// `moved` is bumped by whoever moves `aim` between renders (a scroll):
/// only this leaf renders again, and the next frame paints the new view.
/// `onsize` is told the size layout gave it, when that changes.
/// Given by a host that draws frame for frame (a scripted run that must
/// draw the same every time): pages are fitted on the frame that wants
/// them, never on threads (whose fits land on whichever frame they're done).
#[derive(Clone, Copy, Debug, Default)]
pub struct FitInPlace;

#[component]
pub fn Canvas(
    lanes: ReadSignal<Rc<Lanes>>,
    aim: Aim,
    #[props(default)] moved: Option<ReadSignal<u64>>,
    #[props(default)] onsize: Option<EventHandler<(f64, f64)>>,
    /// Where the play cursor is (fed from the transport); none: no cursor.
    #[props(default)]
    play: Option<crate::cursor::Play>,
    /// The strips' levels, for the heads' meters (fed from the meters).
    #[props(default)]
    levels: Option<crate::Levels>,
    /// The pages over the lanes for the people here (fed by presence).
    #[props(default)]
    overlay: Option<crate::Overlay>,
    /// The edit cursor and time selection (fed by the view as they change):
    /// drawn on the moving layer. None: from the lanes.
    #[props(default)]
    edits: Option<crate::cursor::Edits>,
    /// How many times the edit cursor or the time selection changed
    /// (`Edits::changes`): a change re-renders this leaf and tells Blitz
    /// to paint the moving layer again, as a click that moves the edit
    /// cursor wants seen at once, with nothing else asking for a frame.
    #[props(default)]
    edits_changed: u64,
    /// How many times the play cursor jumped (a seek while stopped): read
    /// here so a jump re-renders this leaf and repaints the moving layer.
    #[props(default)]
    play_jumps: Option<ReadSignal<u64>>,
    /// Told of each frame, for whoever reports what the canvas costs.
    #[props(default)]
    meter: Option<crate::Meter>,
    /// Which items are selected (fed by presence): what the accessibility
    /// tree says of each.
    #[props(default)]
    selected: Option<crate::Selected>,
    #[props(default)] style: String,
) -> Element {
    let shared = use_hook(|| Rc::new(RefCell::new(None::<Rc<Lanes>>)));
    let size = use_hook(|| Rc::new(Cell::new((0.0, 0.0))));
    let resized: Told = use_hook(|| Rc::new(RefCell::new(None::<Rc<dyn Fn()>>)));
    // The size, told from paint (outside a render): back through the
    // runtime, so the handler runs as an event would.
    let mut told = use_signal(|| (0.0f64, 0.0f64));
    {
        let schedule = dioxus::dioxus_vdom::schedule_update_any();
        let scope = dioxus::dioxus_vdom::current_scope_id();
        *resized.borrow_mut() = Some(Rc::new(move || schedule(scope)));
        let now = size.get();
        if now != *told.peek() && now.0 > 0.0 {
            told.set(now);
            if let Some(onsize) = onsize {
                onsize.call(now);
            }
        }
    }
    // Read, so a move between renders that wants this leaf drawn again can
    // say so (none does: the widget asks for its own frames).
    let _ = moved.map(|moved| *moved.read());
    // How many times what it draws has changed: the attribute that tells
    // Blitz to paint it again.
    let drawn = use_hook(|| Rc::new(Cell::new(0u64)));
    let lanes = lanes.read().clone();
    if shared.borrow().as_ref().is_none_or(|held| !Rc::ptr_eq(held, &lanes)) {
        *shared.borrow_mut() = Some(lanes);
        drawn.set(drawn.get() + 1);
    }
    // One painter for both layers: the moving one paints over what the
    // lanes' last frame laid out (the heads' meters where they were put).
    // The items drawn instanced on the GPU, over what vello drew of the
    // lanes (where there's a GPU; else into the lanes' scene).
    let instanced = use_hook(|| Rc::new(RefCell::new(crate::instanced::Instanced::new())));
    let in_place = try_consume_context::<FitInPlace>().is_some();
    #[cfg(target_arch = "wasm32")]
    let _ = in_place; // no threads to fit on: always in place
    let painter = use_hook({
        let (levels, overlay, edits, instanced) = (levels.clone(), overlay.clone(), edits.clone(), instanced.clone());
        move || {
            let mut painter = Painter::new();
            painter.draw_instanced(instanced);
            // Pages fitted on threads of their own, where there are threads
            // (unless the host draws frame for frame: [`FitInPlace`]).
            #[cfg(not(target_arch = "wasm32"))]
            if !in_place {
                painter.fit_on(crate::fits::Fitters::new(
                    std::thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(2).clamp(1, 8)),
                ));
            }
            if let Some(edits) = &edits {
                painter.show_edits(edits.clone());
            }
            if let Some(levels) = &levels {
                painter.show_levels(levels.clone());
            }
            if let Some(overlay) = &overlay {
                painter.show_overlay(overlay.clone());
            }
            Rc::new(RefCell::new(painter))
        }
    });
    #[cfg(not(target_arch = "wasm32"))]
    let widget = use_hook({
        let (shared, aim, size, resized, meter, painter, instanced) = (
            shared.clone(),
            aim.clone(),
            size.clone(),
            resized.clone(),
            meter.clone(),
            painter.clone(),
            instanced.clone(),
        );
        let selected = selected.clone();
        // In a texture of its own: a scroll or a zoom (the aim moved, no
        // element changed) repaints this alone, over the page Blitz kept;
        // the items drawn into it instanced, after vello's drawing.
        move || {
            // Made once a rasteriser, on the device of the window it paints
            // in: nothing made on another device is kept.
            let passes: fts_audio_ui::widget::PostPasses = Rc::new(move || {
                instanced.borrow_mut().on_new_device();
                let instanced = instanced.clone();
                Box::new(move |device, queue, target, format, size| instanced.borrow_mut().render(device, queue, target, format, size))
            });
            CustomWidgetAttr::new(
                fts_audio_ui::widget::Rasterized::new(Widget {
                    layer: Layer::Lanes,
                    lanes: shared,
                    aim,
                    painter,
                    kept: None,
                    pending: false,
                    size,
                    resized,
                    meter,
                    moved: None,
                    selected,
                })
                .with_post_pass(passes),
            )
        }
    });
    // In a browser, each layer in a canvas of its own (`web_canvas`), painted
    // on the CPU: no textures, the items drawn into the lanes' scene.
    #[cfg(target_arch = "wasm32")]
    let widget = use_hook({
        let (shared, aim, size, resized, meter, painter, selected) = (
            shared.clone(),
            aim.clone(),
            size.clone(),
            resized.clone(),
            meter.clone(),
            painter.clone(),
            selected.clone(),
        );
        move || {
            web_canvas::Hosted::new(Widget {
                layer: Layer::Lanes,
                lanes: shared,
                aim,
                painter,
                kept: None,
                pending: false,
                size,
                resized,
                meter,
                moved: None,
                selected,
            })
        }
    });
    #[cfg(target_arch = "wasm32")]
    let _ = &instanced;
    // The track panel, in a texture of its own beside the lanes': a scroll
    // or zoom across repaints the lanes alone, the panel kept.
    #[cfg(not(target_arch = "wasm32"))]
    let panel = use_hook({
        let (shared, aim, painter) = (shared.clone(), aim.clone(), painter.clone());
        // Its size isn't the view's: nobody is told of it.
        move || {
            CustomWidgetAttr::new(fts_audio_ui::widget::Rasterized::new(Widget {
                layer: Layer::Panel,
                lanes: shared,
                aim,
                painter,
                kept: None,
                pending: false,
                size: Rc::default(),
                resized: Rc::default(),
                meter: None,
                moved: None,
                selected: None,
            }))
        }
    });
    #[cfg(target_arch = "wasm32")]
    let panel = use_hook({
        let (shared, aim, painter) = (shared.clone(), aim.clone(), painter.clone());
        move || {
            web_canvas::Hosted::new(Widget {
                layer: Layer::Panel,
                lanes: shared,
                aim,
                painter,
                kept: None,
                pending: false,
                size: Rc::default(),
                resized: Rc::default(),
                meter: None,
                moved: None,
                selected: None,
            })
        }
    });
    let panel_w = shared.borrow().as_ref().map_or(0.0, |lanes| lanes.panel);
    // What moves, in a texture of its own over the lanes': the song playing
    // repaints this small layer alone, never the lanes.
    #[cfg(not(target_arch = "wasm32"))]
    let moving = use_hook({
        let (shared, aim, painter) = (shared.clone(), aim.clone(), painter.clone());
        move || {
            CustomWidgetAttr::new(fts_audio_ui::widget::Rasterized::new(Moving {
                lanes: shared,
                aim,
                painter,
                kept: None,
                play,
                levels,
                overlay,
                edits,
                painted_jumps: 0,
            }))
        }
    });
    #[cfg(target_arch = "wasm32")]
    let moving = use_hook({
        let (shared, aim, painter) = (shared.clone(), aim.clone(), painter.clone());
        move || {
            web_canvas::Hosted::new(Moving {
                lanes: shared,
                aim,
                painter,
                kept: None,
                play,
                levels,
                overlay,
                edits,
                painted_jumps: 0,
            })
        }
    });
    #[cfg(target_arch = "wasm32")]
    return rsx! {
        web_canvas::WidgetCanvas {
            widget,
            style: "display:block; pointer-events:none; {style}",
        }
        web_canvas::WidgetCanvas {
            widget: panel,
            style: "display:block; pointer-events:none; position:absolute; left:0; top:0; width:{panel_w}px; height:100%;",
        }
        web_canvas::WidgetCanvas {
            widget: moving,
            style: "display:block; pointer-events:none; position:absolute; left:0; top:0; width:100%; height:100%;",
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    rsx! {
        object {
            "data-drawn": "{drawn.get()}",
            "data-lanes-canvas": "",
            data: widget,
            style: "display:block; pointer-events:none; {style}",
        }
        object {
            "data-lanes-panel": "",
            data: panel,
            style: "display:block; pointer-events:none; position:absolute; left:0; top:0; width:{panel_w}px; height:100%;",
        }
        object {
            "data-lanes-moving": "",
            "data-edits": "{edits_changed}",
            "data-play": "{play_jumps.map_or(0, |jumps| jumps())}",
            data: moving,
            style: "display:block; pointer-events:none; position:absolute; left:0; top:0; width:100%; height:100%;",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blitz_dom::Widget as _;

    fn widget(lanes: &Rc<RefCell<Option<Rc<Lanes>>>>, aim: &Aim) -> Widget {
        Widget {
            layer: Layer::Lanes,
            lanes: lanes.clone(),
            aim: aim.clone(),
            painter: Rc::new(RefCell::new(Painter::new())),
            kept: None,
            pending: false,
            size: Rc::default(),
            resized: Rc::default(),
            meter: None,
            moved: None,
            selected: None,
        }
    }

    #[test]
    fn first_stopped_report_on_the_drawn_position_does_not_loop() {
        let play = crate::cursor::Play::new();
        let aim = Aim::new();
        aim.set(Camera {
            scroll: 0.,
            zoom: 100.,
            top: 0.,
            width: 800.,
            height: 400.,
            rows: 1.,
        });
        let mut layer = Moving {
            lanes: Rc::new(RefCell::new(Some(Rc::new(Lanes::empty(theme::pages::Pages::fts()))))),
            aim,
            painter: Rc::new(RefCell::new(Painter::new())),
            kept: None,
            play: Some(play.clone()),
            levels: None,
            overlay: None,
            edits: None,
            painted_jumps: 0,
        };
        let _ = layer.scene(800, 400, 1.);
        assert!(play.report_playing(0., false, web_time::Instant::now()));
        assert!(layer.needs_redraw());
        let _ = layer.scene(800, 400, 1.);
        assert!(!layer.needs_redraw(), "a cached frame has already shown this position");
        assert!(play.report_playing(2., false, web_time::Instant::now()));
        assert!(layer.needs_redraw(), "a real seek still draws");
    }

    /// A song opened after the window: the first, empty lanes painted and
    /// dropped, the song's made where they were (the allocator hands the
    /// freed place back). The window drew the empty lanes on for good.
    #[test]
    fn a_knob_invalidates_the_panel_but_keeps_the_lanes() {
        let lanes = Rc::new(Lanes::empty(theme::pages::Pages::fts()));
        let shared = Rc::new(RefCell::new(Some(lanes.clone())));
        let aim = Aim::new();
        let camera = Camera {
            scroll: 0.,
            zoom: 100.,
            top: 0.,
            width: 800.,
            height: 400.,
            rows: 1.,
        };
        aim.set(camera);
        let levels = crate::Levels::new();
        let mut items = widget(&shared, &aim);
        items.painter.borrow_mut().show_levels(levels.clone());
        let mut panel = widget(&shared, &aim);
        panel.layer = Layer::Panel;
        panel.painter = items.painter.clone();
        items.keep(&lanes, camera, (800, 400), anyrender::Scene::new());
        panel.keep(&lanes, panel.seen(camera), (800, 400), anyrender::Scene::new());
        assert!(!panel.needs_redraw());
        levels.hold([("5".into(), crate::Knob::Pan(0.3))].into());
        assert!(panel.needs_redraw());
        assert!(!items.needs_redraw());
        panel.keep(&lanes, panel.seen(camera), (800, 400), anyrender::Scene::new());
        levels.hold(Default::default());
        assert!(panel.needs_redraw());
        assert!(!items.needs_redraw());
    }

    #[test]
    fn new_lanes_where_the_painted_ones_were_are_painted() {
        let (shared, aim) = (Rc::new(RefCell::new(None)), Aim::new());
        let camera = Camera {
            scroll: 0.0,
            zoom: 100.0,
            top: 0.0,
            width: 800.0,
            height: 400.0,
            rows: 1.0,
        };
        aim.set(camera);
        let mut widget = widget(&shared, &aim);
        let empty = Rc::new(Lanes::empty(theme::pages::Pages::fts()));
        *shared.borrow_mut() = Some(empty.clone());
        widget.keep(&empty, camera, (800, 400), anyrender::Scene::new());
        assert!(!widget.needs_redraw(), "the same lanes, the same view: kept");

        let mut song = Lanes::empty(theme::pages::Pages::fts());
        song.bars = vec![0.0, 2.8, 5.6];
        // The view's new lanes in: the empty ones gone everywhere but the frame kept.
        *shared.borrow_mut() = None;
        drop(empty);
        *shared.borrow_mut() = Some(Rc::new(song));
        assert!(widget.needs_redraw(), "new lanes must be painted, wherever they were made");
    }
}
