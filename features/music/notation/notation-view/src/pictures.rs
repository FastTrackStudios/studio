//! The chart's pages made off the window's thread: the chart engraved for
//! the room the view has, each page painted once (the look's paper, the
//! music in its slot) into a recording the renderer keeps encoded, and
//! handed back finished. The window only places them: it never engraves,
//! formats SVG or replays a page (a music stand playing draws its pages
//! the frame they're ready and never again until they change).
//!
//! - [`Drawer`]: the thread, asked for the newest chart and room; what it
//!   finishes is awaited ([`Drawer::drawn`]).
//! - [`draw`]: one ask's work, on whichever thread runs it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::task::{Poll, Waker};

use ::theme::look::Look;
use ::theme::pages::{Canvas as _, Values, paint_of};
use anyrender::Scene;
use anyrender::recording::RenderCommand;
use frame::theme::runtime::AnyRender;
use kurbo::{Affine, Rect, Shape as _};

use crate::engraving::{self, Engraved, Room, engrave};

/// A page's picture: what it draws, recorded once and shared (the renderer
/// keeps its encoding by identity, so placing it again costs a copy).
pub type Picture = Arc<Vec<RenderCommand>>;

/// How the view wants the chart fitted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fit {
    /// Laid out for this room.
    Room(Room),
    /// A music stand `width` × `height` pixels: a whole page and the first
    /// line of the next fill its height ([`engraving::standing_zoom`]).
    Stand { width: f64, height: f64, margin: f64 },
}

/// What the view asks drawn: the chart's text at a revision, fitted, in a
/// look.
#[derive(Clone)]
pub struct Ask {
    /// The song it is: what's drawn says which, so a view on another song
    /// by now never shows it.
    pub song: Arc<str>,
    pub text: Arc<str>,
    pub revision: u64,
    pub fit: Fit,
    pub look: Arc<Look>,
}

/// An ask finished: the engraving (or why it doesn't read) and each
/// page's picture.
#[derive(Clone)]
pub struct Drawn {
    /// Which ask it answers (the view's count), and the song asked.
    pub asked: u64,
    pub song: Arc<str>,
    pub engraved: Result<Arc<Engraved>, String>,
    pub pictures: Arc<[Picture]>,
}

/// Pages painted, by every drawer: what a test reads to see that playing
/// paints none.
// layout:allow(static) a count of chart pages painted, read by tests to prove a frame paints none
static PAINTED: AtomicU64 = AtomicU64::new(0);

/// How many chart pages have been painted, on any thread.
pub fn painted() -> u64 {
    PAINTED.load(Ordering::Relaxed)
}

/// `ask` drawn in `room` (its fit, [`room`]): the chart engraved and its
/// pages painted. A page drawn as it was `before` (in the same look) keeps
/// its picture: an edit paints the pages it changed.
pub fn draw(asked: u64, ask: &Ask, room: Result<Room, String>, before: Option<(&Arc<Look>, &Drawn)>) -> Drawn {
    let engraved = room.and_then(|room| engrave(&ask.text, ask.revision, room)).map(Arc::new);
    let before = before
        .filter(|(look, _)| Arc::ptr_eq(look, &ask.look) || ***look == *ask.look)
        .and_then(|(_, drawn)| Some((drawn.engraved.as_ref().ok()?, &drawn.pictures)));
    let kept = |n: usize, sheet: &engraving::Page| {
        before.and_then(|(was, pictures)| was.pages.get(n).filter(|page| page.drawn_as(sheet)).and(pictures.get(n)).cloned())
    };
    let pictures = match &engraved {
        // A browser places each page's SVG (the view's `Sheet`): nothing to paint.
        #[cfg(target_arch = "wasm32")]
        Ok(engraved) => engraved
            .pages
            .iter()
            .enumerate()
            .map(|(n, sheet)| kept(n, sheet).unwrap_or_default())
            .collect(),
        #[cfg(not(target_arch = "wasm32"))]
        Ok(engraved) => engraved
            .pages
            .iter()
            .enumerate()
            .map(|(n, sheet)| kept(n, sheet).unwrap_or_else(|| picture(&ask.look, sheet, engraved.painted.as_deref())))
            .collect(),
        Err(_) => Arc::from([]),
    };
    Drawn {
        asked,
        song: ask.song.clone(),
        engraved,
        pictures,
    }
}

/// The room `ask` is engraved for: a stand's page zoomed to fill its height
/// (rounded: a pixel's resize engraves nothing again). `full` keeps a
/// stand's page at 100% between asks (a resize measures the page again
/// without engraving it again).
pub fn room(ask: &Ask, full: &mut Option<(Arc<str>, u64, Arc<Engraved>)>) -> Result<Room, String> {
    let Fit::Stand { width, height, margin } = ask.fit else {
        let Fit::Room(room) = ask.fit else { unreachable!() };
        return Ok(room);
    };
    let page = match full {
        Some((text, revision, page)) if *revision == ask.revision && *text == ask.text => page.clone(),
        _ => {
            let page = Arc::new(engrave(&ask.text, ask.revision, Room::FULL)?);
            *full = Some((ask.text.clone(), ask.revision, page.clone()));
            page
        }
    };
    let zoom = (engraving::standing_zoom(&page, width, height, margin) * 1000.0).round() / 1000.0;
    Ok(Room::Page { zoom })
}

/// One page: the look's paper (`notation.paper`) with the page's music
/// painted in its slot `engraving`; a white sheet with the music when no
/// pack draws the paper.
#[cfg_attr(target_arch = "wasm32", allow(dead_code, reason = "a browser places the page's SVG"))]
fn picture(look: &Look, sheet: &engraving::Page, painted: Option<&Scene>) -> Picture {
    PAINTED.fetch_add(1, Ordering::Relaxed);
    let (x, y, w, h) = sheet.area;
    let area = Rect::new(x, y, x + w, y + h);
    // Only what falls on this page: every page recorded whole would have
    // the renderer clip the chart away page after page.
    let music = painted.map(|scene| on(scene, area));
    let mut scene = Scene::new();
    let mut filled = false;
    let drawn = look.pages.paint(
        "notation.paper",
        (sheet.width, sheet.height),
        &Values::new(),
        &mut AnyRender(&mut scene),
        Affine::IDENTITY,
        paint_of(look.chrome.text),
        &mut |canvas, slot| {
            if slot.name == "engraving"
                && let Some(music) = &music
            {
                engraving_canvas::paint_in(music, area, canvas, slot.rect, slot.at);
                filled = true;
            }
        },
    );
    if !(drawn && filled) {
        scene = Scene::new();
        let whole = Rect::new(0.0, 0.0, sheet.width, sheet.height);
        let mut canvas = AnyRender(&mut scene);
        canvas.fill(
            Affine::IDENTITY,
            peniko::Fill::NonZero,
            &peniko::Brush::Solid(peniko::Color::WHITE),
            None,
            &whole.to_path(0.1),
        );
        if let Some(music) = &music {
            engraving_canvas::paint_in(music, area, &mut canvas, whole, Affine::IDENTITY);
        }
    }
    let picture = Arc::new(scene.flattened());
    // Encoded for the GPU here, so the frame that first places it only
    // copies the encoding.
    #[cfg(not(target_arch = "wasm32"))]
    anyrender_vello::encode_shared(&picture);
    picture
}

/// `marked` (a highlight in scene points, [`engraving::highlight`]) on
/// `sheet`, placed exactly as [`picture`] places the page's music: the look's
/// paper page is asked where its slot is and nothing of the paper is kept.
/// What's laid over a page to show a selection.
#[must_use]
pub fn overlay(look: &Look, sheet: &engraving::Page, marked: &Scene) -> Picture {
    let (x, y, w, h) = sheet.area;
    let area = Rect::new(x, y, x + w, y + h);
    let music = on(marked, area);
    // Where the paper puts its music, found by painting it somewhere thrown away.
    let mut placed = None;
    let mut scratch = Scene::new();
    look.pages.paint(
        "notation.paper",
        (sheet.width, sheet.height),
        &Values::new(),
        &mut AnyRender(&mut scratch),
        Affine::IDENTITY,
        paint_of(look.chrome.text),
        &mut |_, slot| {
            if slot.name == "engraving" {
                placed = Some((slot.rect, slot.at));
            }
        },
    );
    let (slot, at) = placed.unwrap_or((Rect::new(0.0, 0.0, sheet.width, sheet.height), Affine::IDENTITY));
    let mut scene = Scene::new();
    engraving_canvas::paint_in(&music, area, &mut AnyRender(&mut scene), slot, at);
    let picture = Arc::new(scene.flattened());
    #[cfg(not(target_arch = "wasm32"))]
    anyrender_vello::encode_shared(&picture);
    picture
}

/// The commands of `scene` that draw on `area` (scene points): the layers
/// kept whole, anything drawn wholly outside it dropped.
fn on(scene: &Scene, area: Rect) -> Scene {
    // A little over: a stroke's join, a glyph's overhang.
    let area = area.inflate(4.0, 4.0);
    let meets = |bounds: Rect| bounds.x0 <= area.x1 && bounds.x1 >= area.x0 && bounds.y0 <= area.y1 && bounds.y1 >= area.y0;
    let commands = scene
        .flattened()
        .into_iter()
        .filter(|command| match command {
            RenderCommand::Fill(fill) => meets(fill.transform.transform_rect_bbox(fill.shape.bounding_box())),
            RenderCommand::Stroke(stroke) => {
                let half = stroke.style.width / 2.0;
                meets(
                    stroke
                        .transform
                        .transform_rect_bbox(stroke.shape.bounding_box().inflate(half, half)),
                )
            }
            RenderCommand::GlyphRun(run) => {
                let size = f64::from(run.font_size);
                let (mut low, mut high) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
                for glyph in &run.glyphs {
                    let (x, y) = (f64::from(glyph.x), f64::from(glyph.y));
                    low = (low.0.min(x), low.1.min(y));
                    high = (high.0.max(x), high.1.max(y));
                }
                run.glyphs.is_empty()
                    || meets(
                        run.transform
                            .transform_rect_bbox(Rect::new(low.0 - size, low.1 - size, high.0 + size, high.1 + size)),
                    )
            }
            _ => true,
        })
        .collect();
    Scene {
        tolerance: scene.tolerance,
        commands,
        ..Scene::default()
    }
}

/// The thread that draws the chart's pages, asked for the newest drawing
/// wanted; dropped, it stops after what it's drawing.
pub struct Drawer {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    asks: Mutex<Asks>,
    wake: Condvar,
    /// The newest drawing finished and not yet taken, and who waits for it.
    done: Mutex<(Option<Drawn>, Option<Waker>)>,
    /// What was drawn last, and in which look: the pages an edit leaves as
    /// they were are kept from it.
    #[cfg(target_arch = "wasm32")]
    last: Mutex<Option<(Arc<Look>, Drawn)>>,
}

#[derive(Default)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code, reason = "a browser draws when asked: nothing is queued"))]
struct Asks {
    next: Option<(u64, Ask)>,
    stop: bool,
}

impl Default for Drawer {
    fn default() -> Self {
        Drawer::new()
    }
}

impl Drawer {
    /// A drawer, its thread started (none on the web: there it draws when
    /// asked).
    #[must_use]
    pub fn new() -> Drawer {
        let shared = Arc::new(Shared::default());
        #[cfg(not(target_arch = "wasm32"))]
        {
            let working = shared.clone();
            // No thread, no drawing: the view shows the chart's text problem
            // rather than taking the window down.
            let _ = std::thread::Builder::new().name("chart-pages".into()).spawn(move || work(&working));
        }
        Drawer { shared }
    }

    /// From now on, `ask` (the view's `asked`th) is what's wanted: an ask
    /// not yet started is dropped for it.
    pub fn ask(&self, asked: u64, ask: Ask) {
        #[cfg(target_arch = "wasm32")]
        {
            let mut last = self.shared.last.lock().unwrap_or_else(PoisonError::into_inner);
            let drawn = draw(asked, &ask, room(&ask, &mut None), last.as_ref().map(|(look, drawn)| (look, drawn)));
            *last = Some((ask.look, drawn.clone()));
            finish(&self.shared, drawn);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.shared.asks.lock().unwrap_or_else(PoisonError::into_inner).next = Some((asked, ask));
            self.shared.wake.notify_one();
        }
    }

    /// The next drawing finished (the newest, when several finished since).
    pub async fn drawn(&self) -> Drawn {
        std::future::poll_fn(|cx| {
            let mut done = self.shared.done.lock().unwrap_or_else(PoisonError::into_inner);
            match done.0.take() {
                Some(drawn) => Poll::Ready(drawn),
                None => {
                    done.1 = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
        .await
    }
}

impl Drop for Drawer {
    fn drop(&mut self) {
        self.shared.asks.lock().unwrap_or_else(PoisonError::into_inner).stop = true;
        self.shared.wake.notify_one();
    }
}

/// `drawn` left for the view, and the view woken.
fn finish(shared: &Shared, drawn: Drawn) {
    let waker = {
        let mut done = shared.done.lock().unwrap_or_else(PoisonError::into_inner);
        done.0 = Some(drawn);
        done.1.take()
    };
    if let Some(waker) = waker {
        waker.wake();
    }
}

/// What was drawn last: its text, revision, room and look, and the drawing.
#[cfg(not(target_arch = "wasm32"))]
type Last = (Arc<str>, u64, Result<Room, String>, Arc<Look>, Drawn);

/// The thread's work: the newest ask drawn, unless it's what was drawn last
/// (a stand resized by a pixel: the same room).
#[cfg(not(target_arch = "wasm32"))]
fn work(shared: &Shared) {
    let mut full = None;
    let mut last: Option<Last> = None;
    loop {
        let (asked, ask) = {
            let mut asks = shared.asks.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if asks.stop {
                    return;
                }
                if let Some(next) = asks.next.take() {
                    break next;
                }
                asks = shared.wake.wait(asks).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let room = room(&ask, &mut full);
        let drawn = match &last {
            Some((text, revision, was, look, drawn))
                if *revision == ask.revision
                    && *was == room
                    && *text == ask.text
                    && (Arc::ptr_eq(look, &ask.look) || **look == *ask.look) =>
            {
                Drawn {
                    asked,
                    song: ask.song.clone(),
                    ..drawn.clone()
                }
            }
            before => draw(
                asked,
                &ask,
                room.clone(),
                before.as_ref().map(|(_, _, _, look, drawn)| (look, drawn)),
            ),
        };
        last = Some((ask.text, ask.revision, room, ask.look, drawn.clone()));
        finish(shared, drawn);
    }
}
