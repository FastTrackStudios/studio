//! A lighting item drawn as what it does: its **colour strip** (#1144), a
//! picture along the item of every fixture it lights, one row each in
//! stage order (left to right, then down), each pixel column the colour and
//! level they show at that moment. Worked out by the evaluator the engine
//! plays the show with (`show_cook::live_items`, every lighting item
//! together, as they stack) and read off its frame the way the stage reads
//! the wire (`stage_picture`): a chase is stripes, a fade a ramp, a hit a
//! flash, always what plays.
//!
//! The show is sampled once per zoom level on a grid along the whole
//! timeline (`2^level` seconds a column, [`TILE`] columns a chunk) and
//! kept: every item reads its rows from the same columns, so a screen of
//! 260 items costs the columns on screen, not 260 evaluators. The
//! arrangement draws an item in tiles ([`Picture::tile`]: the item's
//! columns at a level, a row's height), made off the window thread by
//! [`Pictures`]' workers; asked for, a tile is there or is being made.
//!
//! - [`Show`]: the show's evaluator and its fixtures; a column.
//! - [`rows`]: which fixtures an item lights.
//! - [`tile`]: an item's tile from the show's columns.
//! - [`Pictures`]: the workers and what they've made; a [`Picture`] an item.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};

use fixture::ChanId;
use item::ItemId;
use lighting_item::LaneId;
use project::ProjectState;
use show_cook::Stage;
use show_cook::live_items::{ItemLights, PlayingItems};
use time::{SampleRate, Seconds};

/// A tile as the canvas draws it.
pub use peniko::ImageData;

/// Columns a tile, and a chunk of the show's grid, holds.
pub const TILE: usize = 256;

/// The most rows a strip draws: fixtures past it are merged.
pub const MOST_ROWS: usize = 64;

/// How many workers make tiles.
const WORKERS: usize = 3;

/// The DMX frame rate the evaluator is built at.
const HZ: u32 = 40;

/// How many tiles are kept before the oldest are let go: about 64 MB at a
/// 64-pixel row.
const KEPT_TILES: usize = 1024;

/// One tile's pixels: RGBA, row after row, `width` columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The show, playable at any time: every lighting item together, and the
/// fixtures in the order a column lists them.
pub struct Show {
    lights: ItemLights,
    /// The project the show plays in: a layer's, that layer alone.
    project: Arc<ProjectState>,
    /// The rig the show plays on: the paired venue's patch and fixture
    /// types (a paired session holds none of its own), else the session's.
    patch: patch::Patch,
    fixtures: fixture::FixtureLibrary,
    stage: Arc<Stage>,
    /// Every patched fixture, in the order [`Show::column`] lists them.
    chans: Vec<ChanId>,
    /// Where each is on the stage, seen from above (metres across and
    /// downstage), in the same order.
    places: Vec<(f64, f64)>,
    frames: u64,
}

impl Show {
    /// `project`'s lighting, every item.
    #[must_use]
    pub fn of(project: Arc<ProjectState>) -> Show {
        // On the paired venue's rig (features/lighting/WIRING.md).
        let rig = show_import::pairing::rig(&project);
        let stage = Arc::new(Stage::from_project(&rig.patch, &rig.fixtures, &rig.show));
        // Where a pinned clip's recording is now, and the cues a list's steps
        // come to, as the engine plays them.
        let around = lighting_item::Around {
            items: &project.items,
            tempo: &project.tempo,
            lists: &project.show.lists,
        };
        let items: Vec<item::Item> = project
            .items
            .all()
            .iter()
            .filter(|i| i.kind == lighting_item::KIND)
            .map(|i| lighting_item::resolved(i, around).into_owned())
            .collect();
        let lists = show_cook::items::lists(&project.show.lists);
        let lights = ItemLights::build_growing(&PlayingItems {
            stage: stage.clone(),
            lists: &lists,
            items: &items,
            tempo: &project.tempo,
            rate: SampleRate::constant(48_000),
            hz: HZ,
            hand: None,
        });
        // Where each fixture is and what it shows, from the same rig: the
        // session's own patch is empty once it's paired, and every column
        // was black (the arrangement's lighting items drew dark strips).
        let (patch, fixtures) = (rig.patch.into_owned(), rig.fixtures.into_owned());
        let placed = stage_picture::picture(&patch, &fixtures, |_| None).fixtures;
        let chans = placed.iter().map(|f| f.chan).collect();
        let places = placed.iter().map(|f| (f.x, f.y)).collect();
        Show {
            lights,
            project,
            patch,
            fixtures,
            stage,
            chans,
            places,
            frames: 0,
        }
    }

    /// Every fixture's colour at `at` seconds on the timeline, at its level
    /// (black when dark), in [`Show`]'s order.
    pub fn column(&mut self, at: f64, out: &mut Vec<[u8; 3]>) {
        out.clear();
        self.frames += 1;
        let frame = self.lights.evaluate_at(self.frames, Seconds(at), 0.0);
        let picture = stage_picture::picture(&self.patch, &self.fixtures, |n| frame.universe(n));
        out.extend(picture.fixtures.iter().map(|f| {
            let level = f.intensity.clamp(0.0, 1.0);
            f.colour.map(|c| (f32::from(c) * level).round() as u8)
        }));
    }

    /// Where `chan` is in a column.
    fn index(&self, chan: ChanId) -> Option<usize> {
        self.chans.iter().position(|c| *c == chan)
    }
}

/// The fixtures `item` lights, as indices into the show's columns, in stage
/// order: every chan its lanes' and clips' targets name (every fixture, for
/// a clip that names none on a lane with none).
#[must_use]
pub fn rows(show: &Show, item: &item::Item) -> Vec<usize> {
    let Some(read) = lighting_item::LightingItem::from_data(&item.data) else {
        return Vec::new();
    };
    let stage = &show.stage;
    let mut chans: HashSet<ChanId> = HashSet::new();
    for clip in read.clips.values() {
        let lane = read
            .lanes
            .iter()
            .find(|lane| lane.id == clip.lane)
            .and_then(|lane| lane.target.as_ref());
        match clip.target.as_ref().or(lane) {
            Some(target) => chans.extend(light_patch::selection::resolve_with(
                &target.selection(),
                &stage.groups,
                &stage.rig,
                &stage.roles,
            )),
            None => chans.extend(show.chans.iter().copied()),
        }
    }
    let places = stage_picture::picture(&show.patch, &show.fixtures, |_| None);
    let mut rows: Vec<(f64, f64, ChanId)> = places
        .fixtures
        .iter()
        .filter(|f| chans.contains(&f.chan))
        .map(|f| (f.x, f.y, f.chan))
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
    rows.into_iter().filter_map(|(_, _, chan)| show.index(chan)).collect()
}

/// A column of the show: every fixture's colour, in [`Show`]'s order.
pub type Column = Vec<[u8; 3]>;

/// [`TILE`] columns of the show, one after another.
pub type Chunk = Arc<Vec<Column>>;

/// The show's columns at one level, a chunk at a time: column `c` is the
/// show at `(c + ½) · 2^level` seconds.
#[derive(Default)]
pub struct Grid {
    chunks: HashMap<(i32, usize), Chunk>,
}

impl Grid {
    /// Chunk `g` at `level`: kept, or worked out now.
    pub fn chunk(&mut self, show: &mut Show, level: i32, g: usize) -> Chunk {
        self.chunks.entry((level, g)).or_insert_with(|| columns(show, level, g)).clone()
    }
}

/// Chunk `g` of the show's columns at `level`, worked out.
fn columns(show: &mut Show, level: i32, g: usize) -> Chunk {
    let step = 2f64.powi(level);
    let mut columns = Vec::with_capacity(TILE);
    let mut column = Vec::new();
    for c in 0..TILE {
        show.column(((g * TILE + c) as f64 + 0.5) * step, &mut column);
        columns.push(column.clone());
    }
    Arc::new(columns)
}

/// How many pixel rows an item's tiles have: a row per fixture it lights
/// (merged past [`MOST_ROWS`]), drawn stretched to the row's height.
#[must_use]
pub fn height_of(rows: &[usize]) -> u32 {
    rows.len().clamp(1, MOST_ROWS) as u32
}

/// Tile `n` of `item` at `level`, `height` pixels: its column `c` is the
/// show's column nearest `position + (n · TILE + c + ½) · 2^level` seconds
/// (from `chunk`, which hands chunk `g` of the show's grid at a level),
/// its pixel rows the item's [`rows`] (merged past [`MOST_ROWS`]). Columns
/// past the item's end are clear.
pub fn tile(chunk: &mut dyn FnMut(i32, usize) -> Chunk, item: &item::Item, rows: &[usize], (level, n, height): (i32, usize, u32)) -> Tile {
    let height = height.max(1);
    let mut rgba = vec![0u8; TILE * height as usize * 4];
    if rows.is_empty() {
        return Tile {
            width: TILE as u32,
            height,
            rgba,
        };
    }
    let step = 2f64.powi(level);
    let shown = rows.len().min(MOST_ROWS);
    for c in 0..TILE {
        let into = ((n * TILE + c) as f64 + 0.5) * step;
        if into >= item.length {
            break;
        }
        let at = item.position + into;
        let global = (at / step - 0.5).round().max(0.0) as usize;
        let columns = chunk(level, global / TILE);
        let Some(column) = columns.get(global % TILE) else { continue };
        for y in 0..height as usize {
            // The row this pixel row shows; the fixtures merged into it averaged.
            let row = y * shown / height as usize;
            let (first, last) = (
                row * rows.len() / shown,
                ((row + 1) * rows.len() / shown).max(row * rows.len() / shown + 1),
            );
            let mut sum = [0u32; 3];
            let mut count = 0;
            for &index in &rows[first..last.min(rows.len())] {
                if let Some(colour) = column.get(index) {
                    for (s, v) in sum.iter_mut().zip(colour) {
                        *s += u32::from(*v);
                    }
                    count += 1;
                }
            }
            let at = (y * TILE + c) * 4;
            for (i, s) in sum.iter().enumerate() {
                rgba[at + i] = (s / count.max(1)) as u8;
            }
            rgba[at + 3] = 255;
        }
    }
    Tile {
        width: TILE as u32,
        height,
        rgba,
    }
}

impl Tile {
    /// As an image a canvas draws (RGBA, straight alpha).
    #[must_use]
    pub fn image(self) -> peniko::ImageData {
        peniko::ImageData {
            data: peniko::Blob::new(Arc::new(self.rgba)),
            format: peniko::ImageFormat::Rgba8,
            alpha_type: peniko::ImageAlphaType::Alpha,
            width: self.width,
            height: self.height,
        }
    }
}

/// Frames a second an item's stage moves at ([`stage_frame`]).
pub const MOVING_FPS: f64 = 15.0;

/// A stage frame's size, pixels: small, at an item's left (#1144's rule:
/// 9 KB each, 15 a second, 8 items at most).
pub const STAGE_SIZE: (u32, u32) = (64, 36);

/// Frame `frame` of `item` moving ([`MOVING_FPS`] a second from its start):
/// the stage seen from above, every fixture a dot in its place, the ones
/// the item lights (`rows`) in the colour and level they show then, the
/// rest faint.
pub fn stage_frame(show: &mut Show, item: &item::Item, rows: &[usize], frame: u64) -> Tile {
    let (w, h) = STAGE_SIZE;
    let mut rgba = [12u8, 12, 14, 235].repeat((w * h) as usize);
    let mut column = Vec::new();
    let into = (frame as f64 / MOVING_FPS).min(item.length.max(0.0));
    show.column(item.position + into, &mut column);
    let (mut x0, mut x1, mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for (x, y) in &show.places {
        (x0, x1, y0, y1) = (x0.min(*x), x1.max(*x), y0.min(*y), y1.max(*y));
    }
    let margin = 4.0;
    let across = |x: f64| margin + (x - x0) / (x1 - x0).max(1e-6) * (f64::from(w) - 2.0 * margin);
    let down = |y: f64| margin + (y - y0) / (y1 - y0).max(1e-6) * (f64::from(h) - 2.0 * margin);
    let mut dot = |(cx, cy): (f64, f64), radius: f64, colour: [u8; 3]| {
        for py in 0..h {
            for px in 0..w {
                let (dx, dy) = (f64::from(px) + 0.5 - cx, f64::from(py) + 0.5 - cy);
                if dx * dx + dy * dy <= radius * radius {
                    let at = ((py * w + px) * 4) as usize;
                    rgba[at..at + 3].copy_from_slice(&colour);
                    rgba[at + 3] = 255;
                }
            }
        }
    };
    let lit: HashSet<usize> = rows.iter().copied().collect();
    for (index, (x, y)) in show.places.iter().enumerate() {
        if !lit.contains(&index) {
            dot((across(*x), down(*y)), 1.0, [48, 48, 54]);
        }
    }
    for &index in rows {
        let Some((x, y)) = show.places.get(index) else { continue };
        let colour = column.get(index).copied().unwrap_or_default();
        // Dark: its place, a ring's grey.
        let colour = if colour.iter().all(|v| *v < 24) { [70, 70, 78] } else { colour };
        dot((across(*x), down(*y)), 2.2, colour);
    }
    Tile { width: w, height: h, rgba }
}

/// What a tile is kept by: the show's key (a layer's own, for a layer), the
/// item's key, its level, its index.
type TileKey = (u64, u64, i32, usize);

/// A tile asked for: its key, and the project and item it's of, whole or
/// one lane of it.
type Asked = (TileKey, Arc<ProjectState>, (ItemId, Option<LaneId>));

/// How many layers' evaluators a worker keeps beside the show's: one takes
/// some 60 ms to build, and a row of layers is asked for tile by tile.
const KEPT_LAYERS: usize = 6;

/// How many shows' grids are kept: the one drawn now, and the one before
/// it (tiles of it still asked for while an edit's are made).
const KEPT_GRIDS: usize = 2;

/// One show's grid of chunks, by place.
type ShowGrid = HashMap<(i32, usize), Chunk>;

#[derive(Default)]
struct Shared {
    /// Tiles made, by key, each with when it was last asked for.
    made: HashMap<TileKey, (peniko::ImageData, u64)>,
    /// The newest tile made of each item's place (its id, level, index):
    /// what's drawn while an edited item's tile is made again.
    latest: HashMap<(ItemId, Option<LaneId>, i32, usize), TileKey>,
    /// Tiles asked for and not made yet; the newest asked is made first.
    asked: Vec<Asked>,
    waiting: HashSet<TileKey>,
    /// The shows' grids the workers share, by show key, newest last.
    grids: Vec<(u64, ShowGrid)>,
    /// Chunks a worker is working out now: the others wait for them.
    making: HashSet<(u64, i32, usize)>,
    /// Counts up as tiles are made: what a view watches to draw again.
    version: u64,
    /// Tiles made of each picture (its show key and item key).
    made_of: HashMap<(u64, u64), u64>,
    /// The level each picture was last asked for at: a tile asked for at
    /// another level (the view zoomed on) is let go, not made.
    level_now: HashMap<(u64, u64, ItemId), i32>,
    /// Counts up as tiles are asked for: their age.
    asks: u64,
    /// Each moving item's newest stage frames made (its picture's keys and
    /// id), a few, by frame.
    frames: HashMap<FrameOf, Vec<(u64, peniko::ImageData)>>,
    /// Stage frames asked for, newest last: made before any tile.
    frames_asked: Vec<(FrameOf, u64, Arc<ProjectState>)>,
    frames_waiting: HashSet<(FrameOf, u64)>,
    /// The newest frame asked of each item: older ones asked are let go.
    frame_now: HashMap<FrameOf, u64>,
    stopping: bool,
}

/// Whose stage frames: a picture's show key, item key and item.
type FrameOf = (u64, u64, ItemId);

/// How many of an item's stage frames are kept.
const KEPT_FRAMES: usize = 4;

/// A worker's next job: a stage frame or a tile.
enum Job {
    Frame(FrameOf, u64, Arc<ProjectState>),
    Tile(Asked),
}

/// Makes lighting items' colour strips off the caller's thread and keeps
/// their tiles. Cheap to clone; its workers stop when the last is dropped.
#[derive(Clone)]
pub struct Pictures {
    inner: Arc<Inner>,
}

struct Inner {
    shared: Mutex<Shared>,
    wake: Condvar,
}

impl Inner {
    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.lock().stopping = true;
        self.wake.notify_all();
    }
}

impl Default for Pictures {
    fn default() -> Self {
        Pictures::new()
    }
}

impl Pictures {
    /// Workers started, nothing made.
    #[must_use]
    pub fn new() -> Pictures {
        let inner = Arc::new(Inner {
            shared: Mutex::new(Shared::default()),
            wake: Condvar::new(),
        });
        for n in 0..WORKERS {
            let weak = Arc::downgrade(&inner);
            std::thread::Builder::new()
                .name(format!("lighting pictures {n}"))
                .spawn(move || work(&weak))
                .expect("a thread starts");
        }
        Pictures { inner }
    }

    /// Item `item` of `project` as a picture: its tiles kept under
    /// `show_key` (what the whole show is drawn from: every lighting item,
    /// the show, the patch, the tempo map) and `item_key` (the item's
    /// fields), the caller's, so a change is another picture.
    #[must_use]
    pub fn picture(&self, project: Arc<ProjectState>, item: ItemId, (show_key, item_key): (u64, u64)) -> Option<Picture> {
        let found = project.items.get(item)?;
        (found.kind == lighting_item::KIND).then(|| Picture {
            pictures: self.clone(),
            length: found.length,
            project: project.clone(),
            item,
            lane: None,
            show_key,
            item_key,
        })
    }

    /// Counts up each time a tile is made.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.inner.lock().version
    }

    /// Every tile and stage frame asked for made (or let go), waiting at
    /// most `limit`: for tests and headless pictures, which want the
    /// picture, not a stand-in.
    ///
    /// # Errors
    /// What was still waiting when `limit` ran out (tiles and stage frames
    /// asked for and not made), said for a test's failure.
    pub fn settle_within(&self, limit: std::time::Duration) -> Result<(), String> {
        let until = std::time::Instant::now() + limit;
        let mut shared = self.inner.lock();
        while !shared.waiting.is_empty() || !shared.frames_waiting.is_empty() {
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                let mut frames: Vec<u64> = shared.frames_waiting.iter().map(|(_, frame)| *frame).collect();
                frames.sort_unstable();
                return Err(format!(
                    "after {limit:?}, still waiting for {} tiles and stage frames {frames:?} ({} frame jobs and {} tile jobs queued)",
                    shared.waiting.len(),
                    shared.frames_asked.len(),
                    shared.asked.len()
                ));
            }
            shared = self.inner.wake.wait_timeout(shared, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        Ok(())
    }
}

/// What a worker keeps of the show it last made tiles of: its key, its
/// evaluator (an evaluator plays on one thread), each item's rows.
type Kept = (u64, Show, HashMap<(u64, ItemId), Vec<usize>>);

/// A worker: the newest tile asked for made and kept, until told to stop.
fn work(inner: &Weak<Inner>) {
    // Pictures can wait; the window's frames and the audio can't (three
    // workers at the window's priority cost Out of the Black's frames 1.5 ms
    // a frame while they ran).
    let _ = realtime_thread::lower_current();
    // A colour a fixture holds is solved once, not once a column (the solve
    // was 85% of an evaluation).
    light_colour::color::memoize_on_this_thread();
    let mut kept: Option<Kept> = None;
    let mut layers: Vec<KeptLayer> = Vec::new();
    loop {
        let Some(strong) = inner.upgrade() else { return };
        let job = {
            let mut shared = strong.lock();
            loop {
                if shared.stopping {
                    return;
                }
                if let Some((of, frame, project)) = shared.frames_asked.pop() {
                    if shared.frame_now.get(&of).is_some_and(|now| *now > frame) {
                        // Let go: whoever waits for every frame (`settle_within`) hears it.
                        shared.frames_waiting.remove(&(of, frame));
                        strong.wake.notify_all();
                        continue;
                    }
                    break Job::Frame(of, frame, project);
                }
                if let Some(job) = shared.asked.pop() {
                    let ((show_key, item_key, level, _), _, (item, _)) = &job;
                    if shared.level_now.get(&(*show_key, *item_key, *item)).is_some_and(|now| now != level) {
                        // Let go: whoever waits for every tile hears it.
                        shared.waiting.remove(&job.0);
                        strong.wake.notify_all();
                        continue;
                    }
                    break Job::Tile(job);
                }
                shared = strong.wake.wait(shared).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let job = match job {
            Job::Frame(of, frame, project) => {
                let (show_key, item_key, item) = of;
                if kept.as_ref().is_none_or(|(k, ..)| *k != show_key) {
                    kept = Some((show_key, Show::of(project.clone()), HashMap::new()));
                }
                let Some((_, show, all_rows)) = kept.as_mut() else { continue };
                let made = project.items.get(item).map(|found| {
                    let rows = all_rows.entry((item_key, item)).or_insert_with(|| rows(show, found)).clone();
                    stage_frame(show, found, &rows, frame).image()
                });
                let mut shared = strong.lock();
                shared.frames_waiting.remove(&(of, frame));
                if let Some(made) = made {
                    let kept_frames = shared.frames.entry(of).or_default();
                    kept_frames.push((frame, made));
                    kept_frames.sort_by_key(|(at, _)| *at);
                    if kept_frames.len() > KEPT_FRAMES {
                        kept_frames.remove(0);
                    }
                    shared.version += 1;
                    *shared.made_of.entry((show_key, item_key)).or_default() += 1;
                }
                drop(shared);
                strong.wake.notify_all();
                continue;
            }
            Job::Tile(job) => job,
        };
        let (key, project, (item, lane)) = job;
        let (show_key, item_key, level, n) = key;
        if let Some(lane) = lane {
            let made = layer_tile(&mut layers, &project, (item, lane), key);
            keep_tile(&strong, key, (item, Some(lane)), made);
            continue;
        }
        if kept.as_ref().is_none_or(|(k, ..)| *k != show_key) {
            kept = Some((show_key, Show::of(project.clone()), HashMap::new()));
        }
        let Some((_, show, all_rows)) = kept.as_mut() else { continue };
        let made = match project.items.get(item) {
            Some(found) => {
                let rows = all_rows.entry((item_key, item)).or_insert_with(|| rows(show, found)).clone();
                tile(
                    &mut |level, g| shared_chunk(&strong, show, show_key, (level, g)),
                    found,
                    &rows,
                    (level, n, height_of(&rows)),
                )
            }
            None => clear(),
        };
        keep_tile(&strong, key, (item, None), made);
    }
}

/// Tile `made` kept as `key`, and whoever waits for it told.
fn keep_tile(inner: &Inner, key: TileKey, (item, lane): (ItemId, Option<LaneId>), made: Tile) {
    let (show_key, item_key, level, n) = key;
    let mut shared = inner.lock();
    let age = shared.asks;
    shared.made.insert(key, (made.image(), age));
    shared.latest.insert((item, lane, level, n), key);
    shared.waiting.remove(&key);
    shared.version += 1;
    *shared.made_of.entry((show_key, item_key)).or_default() += 1;
    if shared.made.len() > KEPT_TILES {
        // The least recently asked for let go, a quarter at a time.
        let mut ages: Vec<u64> = shared.made.values().map(|(_, age)| *age).collect();
        ages.sort_unstable();
        let cut = ages[ages.len() / 4];
        shared.made.retain(|_, (_, age)| *age > cut);
        let Shared { made, latest, .. } = &mut *shared;
        latest.retain(|_, key| made.contains_key(key));
    }
    drop(shared);
    inner.wake.notify_all();
}

/// A layer's evaluator as a worker keeps it: its key (the layer's show key
/// and the item's), the layer alone, the rows it lights, its columns.
struct KeptLayer {
    key: (u64, u64),
    show: Show,
    rows: Vec<usize>,
    grid: Grid,
}

/// The tile `key` of lane `lane` of `item` played alone: no other item, and
/// none of its other lanes.
fn layer_tile(layers: &mut Vec<KeptLayer>, project: &Arc<ProjectState>, (item, lane): (ItemId, LaneId), key: TileKey) -> Tile {
    let (show_key, item_key, level, n) = key;
    let own = (show_key, item_key);
    let at = match layers.iter().position(|layer| layer.key == own) {
        Some(at) => at,
        None => {
            let Some(alone) = alone(project, item, lane) else { return clear() };
            let show = Show::of(Arc::new(alone));
            let rows = show.project.items.get(item).map(|item| rows(&show, item)).unwrap_or_default();
            if layers.len() >= KEPT_LAYERS {
                layers.remove(0);
            }
            layers.push(KeptLayer {
                key: own,
                show,
                rows,
                grid: Grid::default(),
            });
            layers.len() - 1
        }
    };
    // The last used stays longest.
    let layer = layers.remove(at);
    layers.push(layer);
    let Some(KeptLayer { show, rows, grid, .. }) = layers.last_mut() else {
        return clear();
    };
    let project = show.project.clone();
    let Some(found) = project.items.get(item) else { return clear() };
    tile(&mut |level, g| grid.chunk(show, level, g), found, rows, (level, n, height_of(rows)))
}

/// `project` with nothing on its timeline but lane `lane` of `item`.
fn alone(project: &ProjectState, item: ItemId, lane: LaneId) -> Option<ProjectState> {
    let found = project.items.get(item)?;
    let mut lights = lighting_item::LightingItem::from_data(&found.data)?;
    lights.lanes.retain(|own| own.id == lane);
    lights.clips.retain(|_, clip| clip.lane == lane);
    let only = item::Item {
        data: lights.to_data(),
        ..found.clone()
    };
    Some(ProjectState {
        items: item::Items::from_items([only]),
        ..project.clone()
    })
}

/// A tile with nothing on it.
fn clear() -> Tile {
    Tile {
        width: TILE as u32,
        height: 1,
        rgba: vec![0; TILE * 4],
    }
}

/// Chunk `g` at `level` of show `show_key`'s grid, shared by the workers:
/// kept, being worked out by another worker (waited for), or worked out
/// now with `show`.
fn shared_chunk(inner: &Inner, show: &mut Show, show_key: u64, (level, g): (i32, usize)) -> Chunk {
    let mut shared = inner.lock();
    loop {
        if let Some((_, chunks)) = shared.grids.iter().find(|(k, _)| *k == show_key)
            && let Some(chunk) = chunks.get(&(level, g))
        {
            return chunk.clone();
        }
        if !shared.making.contains(&(show_key, level, g)) {
            break;
        }
        shared = inner.wake.wait(shared).unwrap_or_else(PoisonError::into_inner);
    }
    shared.making.insert((show_key, level, g));
    drop(shared);
    let made = columns(show, level, g);
    let mut shared = inner.lock();
    shared.making.remove(&(show_key, level, g));
    if !shared.grids.iter().any(|(k, _)| *k == show_key) {
        shared.grids.push((show_key, HashMap::new()));
        if shared.grids.len() > KEPT_GRIDS {
            shared.grids.remove(0);
        }
    }
    if let Some((_, chunks)) = shared.grids.iter_mut().find(|(k, _)| *k == show_key) {
        chunks.insert((level, g), made.clone());
    }
    drop(shared);
    inner.wake.notify_all();
    made
}

/// One lighting item's colour strip, as the arrangement asks for it.
#[derive(Clone)]
pub struct Picture {
    pictures: Pictures,
    project: Arc<ProjectState>,
    item: ItemId,
    /// One lane of it alone, or the whole.
    lane: Option<LaneId>,
    show_key: u64,
    item_key: u64,
    length: f64,
}

impl Picture {
    /// Lane `lane` of it alone: that lane's clips on what they light, with
    /// nothing under or over them, not even its fellow lanes.
    #[must_use]
    pub fn layer(&self, lane: LaneId) -> Picture {
        // What it's drawn from: the show, and which lane.
        let apart = (u64::from(lane.0) + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        Picture {
            lane: Some(lane),
            show_key: self.show_key.rotate_left(11) ^ apart,
            ..self.clone()
        }
    }

    /// What it's drawn from, as a number.
    #[must_use]
    pub fn key(&self) -> u64 {
        self.show_key ^ self.item_key.rotate_left(29)
    }

    /// The item's length, seconds.
    #[must_use]
    pub fn length(&self) -> f64 {
        self.length
    }

    /// Counts up each time one of its tiles is made.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.pictures
            .inner
            .lock()
            .made_of
            .get(&(self.show_key, self.item_key))
            .copied()
            .unwrap_or(0)
    }

    /// Stage frame `frame` of it moving ([`stage_frame`], [`MOVING_FPS`] a
    /// second from its start): made (true), or asked for (with the one
    /// after it, so it's ready on time) and the item's newest made before it
    /// drawn meanwhile (false), or nothing yet. Quick: the window asks as
    /// it draws.
    #[must_use]
    pub fn frame(&self, frame: u64) -> Option<(peniko::ImageData, bool)> {
        let of = (self.show_key, self.item_key, self.item);
        let mut shared = self.pictures.inner.lock();
        // The newest asked: older ones still waiting are let go (a loop back
        // to the start is newest too).
        shared.frame_now.insert(of, frame);
        let kept = shared.frames.get(&of);
        if let Some((_, image)) = kept.and_then(|kept| kept.iter().find(|(at, _)| *at == frame)) {
            let image = image.clone();
            self.ask_frame(&mut shared, of, frame + 1);
            return Some((image, true));
        }
        let before = kept
            .and_then(|kept| kept.iter().rev().find(|(at, _)| *at < frame).or_else(|| kept.last()))
            .map(|(_, image)| image.clone());
        self.ask_frame(&mut shared, of, frame);
        self.ask_frame(&mut shared, of, frame + 1);
        drop(shared);
        self.pictures.inner.wake.notify_all();
        before.map(|image| (image, false))
    }

    /// Frame `frame` asked for, unless it's made or asked already; a
    /// worker woken for it (the frame asked ahead of a frame found made
    /// too: without this it waited for the next miss, and a sleeping
    /// worker never made it).
    fn ask_frame(&self, shared: &mut Shared, of: FrameOf, frame: u64) {
        let made = shared.frames.get(&of).is_some_and(|kept| kept.iter().any(|(at, _)| *at == frame));
        if !made && shared.frames_waiting.insert((of, frame)) {
            self.pictures.inner.wake.notify_all();
            // Newest last; the frame after this one under it, so this one's made first.
            shared.frames_asked.push((of, frame, self.project.clone()));
            let n = shared.frames_asked.len();
            if n >= 2 && shared.frames_asked[n - 2].1 == frame + 1 && shared.frames_asked[n - 2].0 == of {
                shared.frames_asked.swap(n - 1, n - 2);
            }
        }
    }

    /// Tile `n` at `level` ([`TILE`] columns, a pixel row per fixture):
    /// made (true), or asked for and the newest made of this place before
    /// the item or the show changed (false), or nothing yet. Quick: the
    /// window asks as it draws.
    #[must_use]
    pub fn tile(&self, level: i32, n: usize) -> Option<(peniko::ImageData, bool)> {
        let key = (self.show_key, self.item_key, level, n);
        let mut shared = self.pictures.inner.lock();
        shared.asks += 1;
        shared.level_now.insert((self.show_key, self.item_key, self.item), level);
        let age = shared.asks;
        if let Some((tile, asked)) = shared.made.get_mut(&key) {
            *asked = age;
            return Some((tile.clone(), true));
        }
        if shared.waiting.insert(key) {
            shared.asked.push((key, self.project.clone(), (self.item, self.lane)));
            self.pictures.inner.wake.notify_all();
        }
        let before = shared.latest.get(&(self.item, self.lane, level, n)).copied()?;
        shared.made.get(&before).map(|(tile, _)| (tile.clone(), false))
    }
}

#[cfg(test)]
mod tests;
