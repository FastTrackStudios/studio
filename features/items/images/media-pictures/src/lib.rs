//! Video and image items as pictures along the arrangement (#1144): a
//! strip of stills, each what the item shows where it stands.
//!
//! - A **video's** stills are its frames, read by the `video-decoder` this
//!   is given, made small and kept: in memory while they're drawn, and on
//!   disk beside the video's peaks ([`kept`]), so a song opened again draws
//!   them without decoding anything.
//! - An **image's** are the picture, and an animated one's frames, at most
//!   [`MOST_FRAMES`] of them spread over its length.
//!
//! One worker reads and decodes ([`Pictures`]), as a background thread; the
//! window only asks ([`Picture::still`]), and is told what's there, what's
//! being made, and what never will be (a file that isn't here, or no decoder
//! on this platform).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};

use image_item::{ImageInfo, ImageItem};
use item::Item;
use media::MediaId;
use video::FramePool;
use video_decoder::{FrameReader, VideoDecoderRef};
use video_item::{VideoInfo, VideoItem};

pub mod kept;
pub mod picture;

pub use peniko::ImageData;
pub use picture::{MOST_FRAMES, Small, info};

/// The heights stills are made at, pixels: the least that covers the row.
pub const HEIGHTS: [u32; 3] = [36, 72, 144];

/// The widest a still is, of its height: past it a panorama is squeezed.
const WIDEST: f64 = 4.0;

/// Stills kept in memory before the oldest are let go: some 40 MB at 72
/// pixels tall.
const KEPT: usize = 1024;

/// Stills waiting to be made: past it the oldest asked is let go (the
/// window asks again for what it still draws).
const WAITING: usize = 256;

/// Frames a second an animated image moves at in the arrangement.
pub const MOVING_FPS: f64 = 15.0;

/// What there is of a still asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Still {
    Made(ImageData),
    /// It's being made; this is one nearby, to draw meanwhile.
    Meanwhile(ImageData),
    Waiting,
    /// There's none to come: the file isn't here or can't be read.
    Never,
}

/// Which of a file's pictures: a video's frame, or an image's (which of the
/// frames kept of it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Which {
    height: u32,
    frame: u64,
}

/// A file pictures are made of.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Of {
    Video(PathBuf),
    Image(PathBuf),
}

/// What's known of a file.
enum Known {
    /// Asked for, and not looked at yet.
    Asked,
    Video(VideoInfo),
    /// What it is, and when each frame kept of it starts.
    Image(ImageInfo, Arc<[f64]>),
    /// It can't be read, as it was then.
    Broken(Stamp),
}

/// A file as it was when it was looked at: its size and when it was
/// written; none, it wasn't there.
type Stamp = Option<(u64, std::time::SystemTime)>;

fn stamp(path: &Path) -> Stamp {
    let about = std::fs::metadata(path).ok()?;
    Some((about.len(), about.modified().ok()?))
}

#[derive(Default)]
struct Shared {
    known: HashMap<Of, Known>,
    /// Files to look at, newest last.
    looks: Vec<Of>,
    made: HashMap<(Of, Which), (ImageData, u64)>,
    /// Stills that failed: never asked again while this runs.
    failed: HashSet<(Of, Which)>,
    /// The stills asked for, newest last.
    asked: Vec<(Of, Which)>,
    /// What the worker is making now, and whether it's looking at a file.
    making: Option<(Of, Which)>,
    looking: bool,
    /// Counts up as stills are asked for: their age.
    asks: u64,
    /// Counts up as each file's stills are made or fail.
    versions: HashMap<Of, u64>,
    stopping: bool,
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

/// Makes video and image items' stills off the caller's thread and keeps
/// them. Cheap to clone; its worker stops when the last is dropped.
#[derive(Clone)]
pub struct Pictures {
    inner: Arc<Inner>,
    /// Stops the worker with the last of them.
    _held: Arc<Held>,
}

struct Held(Arc<Inner>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.lock().stopping = true;
        self.0.wake.notify_all();
    }
}

impl Pictures {
    /// Its worker started, reading videos with `decoder`.
    ///
    /// # Errors
    /// The thread didn't start.
    pub fn new(decoder: VideoDecoderRef) -> std::io::Result<Pictures> {
        let inner = Arc::new(Inner {
            shared: Mutex::default(),
            wake: Condvar::new(),
        });
        let weak = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("media pictures".into())
            .spawn(move || work(&weak, &decoder))?;
        Ok(Pictures {
            _held: Arc::new(Held(inner.clone())),
            inner,
        })
    }

    /// `item`'s picture, its file found in the song's `folder`; none for an
    /// item that is neither a video nor an image.
    #[must_use]
    pub fn picture(&self, item: &Item, folder: &Path) -> Option<Picture> {
        let of = if let Some(video) = VideoItem::of(item) {
            Of::Video(folder.join(video.source.0))
        } else {
            Of::Image(folder.join(ImageItem::of(item)?.source.0))
        };
        Some(Picture {
            pictures: self.clone(),
            of,
            offset: item.offset,
            rate: item.rate,
            item: Arc::new(item.clone()),
        })
    }

    /// Every still asked for made or failed, waiting at most `limit`: for
    /// tests, which want the picture, not what's drawn meanwhile. Whether
    /// it was.
    #[must_use]
    pub fn settle_within(&self, limit: std::time::Duration) -> bool {
        let busy = |shared: &mut Shared| !shared.looks.is_empty() || !shared.asked.is_empty() || shared.looking || shared.making.is_some();
        let (_shared, waited) = self
            .inner
            .wake
            .wait_timeout_while(self.inner.lock(), limit, busy)
            .unwrap_or_else(PoisonError::into_inner);
        !waited.timed_out()
    }
}

/// One item's picture, as the arrangement asks for its stills.
#[derive(Clone)]
pub struct Picture {
    pictures: Pictures,
    of: Of,
    offset: f64,
    rate: f64,
    item: Arc<Item>,
}

impl Picture {
    /// What it draws now, as a number: another once a still of its file
    /// arrives.
    #[must_use]
    pub fn key(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.of.hash(&mut hasher);
        (self.offset.to_bits(), self.rate.to_bits()).hash(&mut hasher);
        self.pictures.inner.lock().versions.get(&self.of).hash(&mut hasher);
        hasher.finish()
    }

    /// How wide it's shown, of its height; none until its file has been
    /// looked at (which this asks for) and for one that can't be read.
    #[must_use]
    pub fn aspect(&self) -> Option<f64> {
        let mut shared = self.pictures.inner.lock();
        match shared.known.get(&self.of) {
            Some(Known::Video(info)) => Some(video_aspect(info)),
            Some(Known::Image(info, _)) => Some(aspect(f64::from(info.width) / f64::from(info.height))),
            Some(Known::Asked) => None,
            Some(Known::Broken(was)) => {
                // Looked at again once the file is another (it arrived).
                if *was != stamp(self.of.path()) {
                    self.look(&mut shared);
                }
                None
            }
            None => {
                self.look(&mut shared);
                None
            }
        }
    }

    /// Whether its file can't be read: nothing will ever be drawn of it as
    /// it is.
    #[must_use]
    pub fn never(&self) -> bool {
        matches!(self.pictures.inner.lock().known.get(&self.of), Some(Known::Broken(_)))
    }

    fn look(&self, shared: &mut Shared) {
        shared.known.insert(self.of.clone(), Known::Asked);
        shared.looks.push(self.of.clone());
        self.pictures.inner.wake.notify_all();
    }

    /// The still shown `into` seconds into the item, of a strip of them
    /// `every` seconds apart, for a row `tall` pixels. Quick: the window
    /// asks as it draws.
    ///
    /// A video's is the frame at the last whole step of its own time, a step
    /// the power of two seconds at or under `every`: so items cut from one
    /// video, and zooms close to each other, draw the same frames.
    #[must_use]
    pub fn still(&self, into: f64, every: f64, tall: f64) -> Still {
        let height = HEIGHTS.into_iter().find(|height| f64::from(*height) >= tall).unwrap_or(HEIGHTS[2]);
        let mut shared = self.pictures.inner.lock();
        let frame = match shared.known.get(&self.of) {
            Some(Known::Video(info)) => {
                let step = 2f64.powi((every * self.rate).max(1e-3).log2().floor() as i32);
                let at = ((self.offset + into * self.rate) / step).floor() * step;
                u64::try_from(info.rate.frame_at(at))
                    .unwrap_or(0)
                    .min(info.frames.saturating_sub(1))
            }
            Some(Known::Image(info, starts)) => {
                let at = ImageItem::into_loop(&self.item, into, info.seconds);
                starts.partition_point(|start| *start <= at).saturating_sub(1) as u64
            }
            Some(Known::Broken(_)) => return Still::Never,
            Some(Known::Asked) => return Still::Waiting,
            None => {
                self.look(&mut shared);
                return Still::Waiting;
            }
        };
        let which = Which { height, frame };
        shared.asks += 1;
        let age = shared.asks;
        let key = (self.of.clone(), which);
        if let Some((image, asked)) = shared.made.get_mut(&key) {
            *asked = age;
            return Still::Made(image.clone());
        }
        if shared.failed.contains(&key) {
            return Still::Never;
        }
        if shared.making.as_ref() != Some(&key) && !shared.asked.contains(&key) {
            if shared.asked.len() >= WAITING {
                shared.asked.remove(0);
            }
            shared.asked.push(key);
            self.pictures.inner.wake.notify_all();
        }
        // The same frame at another height: what was drawn before the row
        // was made taller.
        HEIGHTS
            .into_iter()
            .find_map(|height| shared.made.get(&(self.of.clone(), Which { height, frame })))
            .map_or(Still::Waiting, |(image, _)| Still::Meanwhile(image.clone()))
    }

    /// How many frames a second it moves at: an animated image does.
    #[must_use]
    pub fn moving_fps(&self) -> f64 {
        match self.pictures.inner.lock().known.get(&self.of) {
            Some(Known::Image(_, starts)) if starts.len() > 1 => MOVING_FPS,
            _ => 0.0,
        }
    }
}

impl Of {
    fn path(&self) -> &Path {
        match self {
            Of::Video(path) | Of::Image(path) => path,
        }
    }
}

fn aspect(of: f64) -> f64 {
    of.clamp(1.0 / WIDEST, WIDEST)
}

fn video_aspect(info: &VideoInfo) -> f64 {
    aspect(f64::from(info.width) * info.pixel_aspect / f64::from(info.height))
}

/// A still's size at `height` pixels tall.
fn size(aspect: f64, height: u32) -> (u32, u32) {
    ((f64::from(height) * aspect).round().max(1.0) as u32, height)
}

/// The worker's next job.
enum Job {
    Look(Of),
    Still(Of, Which),
}

/// What the worker keeps open: the video read last, so frames asked for in
/// order cost no seek, and the stills of it on disk.
struct Open {
    path: PathBuf,
    info: VideoInfo,
    /// Opened when a frame isn't kept on disk.
    reader: Option<Box<dyn FrameReader>>,
    kept: kept::Kept,
}

fn work(inner: &Weak<Inner>, decoder: &VideoDecoderRef) {
    // Pictures can wait; the window's frames and the audio can't.
    let _ = realtime_thread::lower_current();
    let mut open: Option<Open> = None;
    // The images read, small, at the tallest a still is.
    let mut images: HashMap<PathBuf, Vec<Small>> = HashMap::new();
    loop {
        let Some(strong) = inner.upgrade() else { return };
        let Some(job) = next(&strong) else { return };
        match job {
            Job::Look(of) => {
                let was = stamp(of.path());
                let known = look(&of, decoder, &mut images).unwrap_or(Known::Broken(was));
                let mut shared = strong.lock();
                // Another file under its name: none of its stills stand.
                shared.failed.retain(|(failed, _)| *failed != of);
                shared.made.retain(|(made, _), _| *made != of);
                shared.known.insert(of.clone(), known);
                shared.looking = false;
                *shared.versions.entry(of).or_default() += 1;
            }
            Job::Still(of, which) => {
                let made = match &of {
                    Of::Video(path) => frame(path, which, &strong, decoder, &mut open),
                    Of::Image(path) => images
                        .get(path)
                        .and_then(|frames| frames.get(usize::try_from(which.frame).ok()?))
                        .map(|small| small.at_height(which.height)),
                };
                let mut shared = strong.lock();
                shared.making = None;
                let age = shared.asks;
                match made {
                    Some(small) => {
                        shared.made.insert((of.clone(), which), (small.image(), age));
                    }
                    None => {
                        shared.failed.insert((of.clone(), which));
                    }
                }
                *shared.versions.entry(of).or_default() += 1;
                if shared.made.len() > KEPT {
                    // The least recently asked for let go, a quarter at a time.
                    let mut ages: Vec<u64> = shared.made.values().map(|(_, age)| *age).collect();
                    ages.sort_unstable();
                    let cut = ages[ages.len() / 4];
                    shared.made.retain(|_, (_, age)| *age > cut);
                }
            }
        }
        strong.wake.notify_all();
    }
}

/// What to do next, waited for: files looked at first, then the file asked
/// for last, its frames in order (a video is read forward). None: stop.
fn next(inner: &Inner) -> Option<Job> {
    let mut shared = inner.lock();
    loop {
        if shared.stopping {
            return None;
        }
        if let Some(of) = shared.looks.pop() {
            shared.looking = true;
            return Some(Job::Look(of));
        }
        if let Some((of, _)) = shared.asked.last().cloned() {
            let next = (0..shared.asked.len())
                .filter(|n| shared.asked[*n].0 == of)
                .min_by_key(|n| shared.asked[*n].1)
                .expect("the last one is its own");
            let (of, which) = shared.asked.remove(next);
            shared.making = Some((of.clone(), which));
            return Some(Job::Still(of, which));
        }
        shared = inner.wake.wait(shared).unwrap_or_else(PoisonError::into_inner);
    }
}

/// What a file is, looked at now.
fn look(of: &Of, decoder: &VideoDecoderRef, images: &mut HashMap<PathBuf, Vec<Small>>) -> Option<Known> {
    match of {
        Of::Video(path) => {
            // What its stills say of it first: they're drawn where there's no
            // decoder too (made on another computer).
            if let Some(info) = kept::Kept::open(path).info() {
                return Some(Known::Video(info));
            }
            let info = decoder.probe(&MediaId(path.to_str()?.into())).ok()?;
            info.is_valid().then_some(Known::Video(info))
        }
        Of::Image(path) => {
            let read = picture::read(path, HEIGHTS[2]).ok()?;
            let starts: Vec<f64> = read.frames.iter().map(|(start, _)| *start).collect();
            images.insert(path.clone(), read.frames.into_iter().map(|(_, small)| small).collect());
            Some(Known::Image(read.info, starts.into()))
        }
    }
}

/// Frame `which` of the video at `path`: kept on disk, or read, made small
/// and kept.
fn frame(path: &Path, which: Which, inner: &Inner, decoder: &VideoDecoderRef, open: &mut Option<Open>) -> Option<Small> {
    let info = match inner.lock().known.get(&Of::Video(path.to_owned())) {
        Some(Known::Video(info)) => *info,
        _ => return None,
    };
    if open.as_ref().is_none_or(|open| open.path != path || open.info != info) {
        *open = Some(Open {
            path: path.to_owned(),
            info,
            reader: None,
            kept: kept::Kept::open(path),
        });
    }
    let open = open.as_mut()?;
    let (width, height) = size(video_aspect(&info), which.height);
    if let Some(small) = open.kept.still(which.height, which.frame) {
        return Some(small);
    }
    if open.reader.is_none() {
        open.reader = Some(decoder.open(&MediaId(path.to_str()?.into())).ok()?);
    }
    // Read at twice the size and averaged down: a reader takes the nearest pixel.
    let pool = FramePool::new(1, width * 2, height * 2);
    let writing = pool.take()?;
    open.reader.as_mut()?.frame(which.frame, &writing).ok()?;
    let mut pixels = vec![0u32; (width * height * 4) as usize];
    pool.read(writing.finish(which.frame), |read| read.copy_to(&mut pixels))?;
    let small = Small::halved(&pixels, (width, height));
    // A folder that can't be written draws all the same.
    let _ = open.kept.keep(&info, which.frame, &small);
    Some(small)
}

#[cfg(test)]
mod tests;
