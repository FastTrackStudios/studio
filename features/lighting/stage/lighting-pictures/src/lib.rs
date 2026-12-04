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
use project::ProjectState;
use show_cook::Stage;
use show_cook::live_items::{ItemLights, PlayingItems};
use time::{SampleRate, Seconds};

/// Columns a tile, and a chunk of the show's grid, holds.
pub const TILE: usize = 256;

/// The most rows a strip draws: fixtures past it are merged.
pub const MOST_ROWS: usize = 64;

/// How many workers make tiles.
const WORKERS: usize = 2;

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
    project: Arc<ProjectState>,
    stage: Arc<Stage>,
    /// Every patched fixture, in the order [`Show::column`] lists them.
    chans: Vec<ChanId>,
    frames: u64,
}

impl Show {
    /// `project`'s lighting, every item.
    #[must_use]
    pub fn of(project: Arc<ProjectState>) -> Show {
        let stage = Arc::new(Stage::from_project(&project.patch, &project.fixtures, &project.show));
        let items: Vec<item::Item> = project.items.all().iter().filter(|i| i.kind == lighting_item::KIND).cloned().collect();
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
        let chans = stage_picture::picture(&project.patch, &project.fixtures, |_| None).fixtures.iter().map(|f| f.chan).collect();
        Show { lights, project, stage, chans, frames: 0 }
    }

    /// Every fixture's colour at `at` seconds on the timeline, at its level
    /// (black when dark), in [`Show`]'s order.
    pub fn column(&mut self, at: f64, out: &mut Vec<[u8; 3]>) {
        out.clear();
        self.frames += 1;
        let frame = self.lights.evaluate_at(self.frames, Seconds(at), 0.0);
        let picture = stage_picture::picture(&self.project.patch, &self.project.fixtures, |n| frame.universe(n));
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
    let Some(read) = lighting_item::LightingItem::from_data(&item.data) else { return Vec::new() };
    let stage = &show.stage;
    let mut chans: HashSet<ChanId> = HashSet::new();
    for clip in read.clips.values() {
        let lane = read.lanes.iter().find(|lane| lane.id == clip.lane).and_then(|lane| lane.target.as_ref());
        match clip.target.as_ref().or(lane) {
            Some(target) => chans.extend(light_patch::selection::resolve_with(&target.selection(), &stage.groups, &stage.rig, &stage.roles)),
            None => chans.extend(show.chans.iter().copied()),
        }
    }
    let places = stage_picture::picture(&show.project.patch, &show.project.fixtures, |_| None);
    let mut rows: Vec<(f64, f64, ChanId)> = places.fixtures.iter().filter(|f| chans.contains(&f.chan)).map(|f| (f.x, f.y, f.chan)).collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
    rows.into_iter().filter_map(|(_, _, chan)| show.index(chan)).collect()
}

/// The show's columns at one level, a chunk at a time: column `c` is the
/// show at `(c + ½) · 2^level` seconds.
#[derive(Default)]
pub struct Grid {
    chunks: HashMap<(i32, usize), Arc<Vec<Vec<[u8; 3]>>>>,
}

impl Grid {
    /// Chunk `g` at `level`: kept, or worked out now.
    pub fn chunk(&mut self, show: &mut Show, level: i32, g: usize) -> Arc<Vec<Vec<[u8; 3]>>> {
        self.chunks
            .entry((level, g))
            .or_insert_with(|| {
                let step = 2f64.powi(level);
                let mut columns = Vec::with_capacity(TILE);
                let mut column = Vec::new();
                for c in 0..TILE {
                    show.column(((g * TILE + c) as f64 + 0.5) * step, &mut column);
                    columns.push(column.clone());
                }
                Arc::new(columns)
            })
            .clone()
    }
}

/// Tile `n` of `item` at `level`, `height` pixels: its column `c` is the
/// show's column nearest `position + (n · TILE + c + ½) · 2^level` seconds,
/// its pixel rows the item's [`rows`] (merged past [`MOST_ROWS`]). Columns
/// past the item's end are clear.
pub fn tile(show: &mut Show, grid: &mut Grid, item: &item::Item, rows: &[usize], (level, n, height): (i32, usize, u32)) -> Tile {
    let height = height.max(1);
    let mut rgba = vec![0u8; TILE * height as usize * 4];
    if rows.is_empty() {
        return Tile { width: TILE as u32, height, rgba };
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
        let chunk = grid.chunk(show, level, global / TILE);
        let Some(column) = chunk.get(global % TILE) else { continue };
        for y in 0..height as usize {
            // The row this pixel row shows; the fixtures merged into it averaged.
            let row = y * shown / height as usize;
            let (first, last) = (row * rows.len() / shown, ((row + 1) * rows.len() / shown).max(row * rows.len() / shown + 1));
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
    Tile { width: TILE as u32, height, rgba }
}

/// What a tile is kept by: the show's key, the item's key, its level, its
/// index, its height.
type TileKey = (u64, u64, i32, usize, u32);

/// A tile asked for: its key, and the project and item it's of.
type Asked = (TileKey, Arc<ProjectState>, ItemId);

#[derive(Default)]
struct Shared {
    /// Tiles made, by key, each with when it was last asked for.
    made: HashMap<TileKey, (Arc<Tile>, u64)>,
    /// Tiles asked for and not made yet, oldest first.
    asked: Vec<Asked>,
    waiting: HashSet<TileKey>,
    /// Counts up as tiles are made: what a view watches to draw again.
    version: u64,
    /// Counts up as tiles are asked for: their age.
    asks: u64,
    stopping: bool,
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

impl Drop for Inner {
    fn drop(&mut self) {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).stopping = true;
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
        let inner = Arc::new(Inner { shared: Mutex::new(Shared::default()), wake: Condvar::new() });
        for n in 0..WORKERS {
            let weak = Arc::downgrade(&inner);
            std::thread::Builder::new().name(format!("lighting pictures {n}")).spawn(move || work(&weak)).expect("a thread starts");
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
        (found.kind == lighting_item::KIND).then(|| Picture { pictures: self.clone(), length: found.length, project: project.clone(), item, show_key, item_key })
    }

    /// Counts up each time a tile is made.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.inner.shared.lock().unwrap_or_else(PoisonError::into_inner).version
    }

    /// Every tile asked for made: for tests and headless pictures, which
    /// want the picture, not a stand-in.
    pub fn settle(&self) {
        let mut shared = self.inner.shared.lock().unwrap_or_else(PoisonError::into_inner);
        while !shared.waiting.is_empty() {
            shared = self.inner.wake.wait(shared).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// A worker: the oldest tile asked for made and kept, until told to stop.
/// Each worker keeps its own evaluator and grid of the show it last made
/// tiles of (an evaluator plays on one thread).
fn work(inner: &Weak<Inner>) {
    let mut kept: Option<(u64, Show, Grid, HashMap<(u64, ItemId), Vec<usize>>)> = None;
    loop {
        let Some(strong) = inner.upgrade() else { return };
        let job = {
            let mut shared = strong.shared.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if shared.stopping {
                    return;
                }
                if !shared.asked.is_empty() {
                    break shared.asked.remove(0);
                }
                shared = strong.wake.wait(shared).unwrap_or_else(PoisonError::into_inner);
            }
        };
        drop(strong);
        let (key, project, item) = job;
        let (show_key, item_key, level, n, height) = key;
        if kept.as_ref().is_none_or(|(k, ..)| *k != show_key) {
            kept = Some((show_key, Show::of(project.clone()), Grid::default(), HashMap::new()));
        }
        let Some((_, show, grid, all_rows)) = kept.as_mut() else { continue };
        let made = match project.items.get(item) {
            Some(found) => {
                let rows = all_rows.entry((item_key, item)).or_insert_with(|| rows(show, found)).clone();
                tile(show, grid, found, &rows, (level, n, height))
            }
            None => Tile { width: TILE as u32, height: height.max(1), rgba: vec![0; TILE * height.max(1) as usize * 4] },
        };
        let Some(strong) = inner.upgrade() else { return };
        let mut shared = strong.shared.lock().unwrap_or_else(PoisonError::into_inner);
        let age = shared.asks;
        shared.made.insert(key, (Arc::new(made), age));
        shared.waiting.remove(&key);
        shared.version += 1;
        if shared.made.len() > KEPT_TILES {
            // The least recently asked for let go, a quarter at a time.
            let mut ages: Vec<u64> = shared.made.values().map(|(_, age)| *age).collect();
            ages.sort_unstable();
            let cut = ages[ages.len() / 4];
            shared.made.retain(|_, (_, age)| *age > cut);
        }
        drop(shared);
        strong.wake.notify_all();
    }
}

/// One lighting item's colour strip, as the arrangement asks for it.
#[derive(Clone)]
pub struct Picture {
    pictures: Pictures,
    project: Arc<ProjectState>,
    item: ItemId,
    show_key: u64,
    item_key: u64,
    length: f64,
}

impl Picture {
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

    /// Tile `n` at `level`, `height` pixels: made, or asked for and `None`.
    /// Quick: the window asks as it draws.
    #[must_use]
    pub fn tile(&self, level: i32, n: usize, height: u32) -> Option<Arc<Tile>> {
        let key = (self.show_key, self.item_key, level, n, height);
        let mut shared = self.pictures.inner.shared.lock().unwrap_or_else(PoisonError::into_inner);
        shared.asks += 1;
        let age = shared.asks;
        if let Some((tile, asked)) = shared.made.get_mut(&key) {
            *asked = age;
            return Some(tile.clone());
        }
        if shared.waiting.insert(key) {
            shared.asked.push((key, self.project.clone(), self.item));
            drop(shared);
            self.pictures.inner.wake.notify_one();
        }
        None
    }
}
