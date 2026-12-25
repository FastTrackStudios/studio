//! Media in a browser: every file is streamed, a chunk at a time.
//!
//! A browser has no disk to read on the audio thread's behalf, and the
//! worklet has no network. So the store keeps each file's decoded
//! **chunks** ([`CHUNK`] frames each, interleaved, at the engine's rate)
//! that the page's decoders hand it ([`WebMedia::land`]), and the windows
//! the players read (`media::Window`, the desktop's streaming design) are
//! filled from those chunks ([`WebMedia::pump`], before each block).
//!
//! What to fetch next is what the windows asked for and didn't find: a read
//! that runs into a chunk that isn't here asks for it ([`WebMedia::wants`]),
//! and every read asks for the [`AHEAD`] chunks after it too. The page
//! fetches those (a range request each, through the data-access trait in
//! `docs/web.md`), decodes them in a worker and lands them. A chunk not
//! here in time plays as silence and counts an underrun, as a slow disk
//! does on the desktop.
//!
//! Each file keeps at most [`KEPT`] chunks, the least recently read going
//! first but for where it was last jumped to (a loop's start, there at its
//! next turn), so a long set never fills the wasm memory (4 GB at most).

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, Mutex, PoisonError, Weak},
};

use media::{Availability, Decoded, Frames, MediaError, MediaId, MediaInfo, MediaStore, Shape, Way, Window};

/// Frames in a chunk: a third of a second at 48 kHz.
pub const CHUNK: u64 = 16_384;

/// Chunks asked for past the last one read.
pub const AHEAD: u64 = 3;

/// Chunks each file keeps: 64 is 22 seconds at 48 kHz, 8 MB of stereo.
pub const KEPT: usize = 64;

/// The places last jumped to whose first chunks are kept.
const BEGUN: usize = 3;

/// Reads after which a chunk isn't being read any more.
const RECENT: u64 = 256;

/// One file's decoded chunks, and the ones asked for.
struct Chunks {
    channels: usize,
    frames: u64,
    held: BTreeMap<u64, (Box<[f32]>, u64)>,
    /// Asked for and not handed out to the page yet.
    wanted: BTreeSet<u64>,
    /// Handed out, not landed yet.
    asked: BTreeSet<u64>,
    /// Counts reads: when each chunk was last read.
    tick: u64,
    /// Where reading last began, not going on from the chunk before.
    begun: Vec<u64>,
}

impl Chunks {
    fn count(&self) -> u64 {
        self.frames.div_ceil(CHUNK)
    }

    fn need(&mut self, chunk: u64) {
        if chunk < self.count() && !self.held.contains_key(&chunk) && !self.asked.contains(&chunk) {
            self.wanted.insert(chunk);
        }
    }

    /// Whether `chunk` was read just now.
    fn reading(&self, chunk: u64) -> bool {
        self.held.get(&chunk).is_some_and(|(_, used)| used + RECENT >= self.tick)
    }

    /// `chunk` is read: a place jumped to unless reading goes on into it.
    fn begin(&mut self, chunk: u64) {
        let goes_on = self.reading(chunk) || chunk.checked_sub(1).is_some_and(|before| self.reading(before));
        if goes_on || self.begun.last() == Some(&chunk) {
            return;
        }
        self.begun.retain(|begun| *begun != chunk);
        if self.begun.len() == BEGUN {
            self.begun.remove(0);
        }
        self.begun.push(chunk);
    }

    /// Frames from `from` into `into`, as far as the chunks here go.
    fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
        let channels = self.channels.max(1);
        let want = into.len() / channels;
        self.tick += 1;
        self.begin(from / CHUNK);
        let mut done = 0;
        while done < want {
            let frame = from + done as u64;
            if frame >= self.frames {
                break;
            }
            let chunk = frame / CHUNK;
            let Some((samples, used)) = self.held.get_mut(&chunk) else {
                self.need(chunk);
                break;
            };
            *used = self.tick;
            let offset = (frame - chunk * CHUNK) as usize;
            let here = samples.len() / channels - offset;
            let n = here.min(want - done);
            into[done * channels..(done + n) * channels].copy_from_slice(&samples[offset * channels..(offset + n) * channels]);
            done += n;
        }
        let next = (from + done as u64) / CHUNK;
        for chunk in next..next + AHEAD {
            self.need(chunk);
        }
        done
    }

    fn land(&mut self, chunk: u64, samples: Box<[f32]>) {
        self.asked.remove(&chunk);
        self.wanted.remove(&chunk);
        if samples.is_empty() {
            return; // a fetch that failed: asked again by the next read that misses it
        }
        self.held.insert(chunk, (samples, self.tick));
        while self.held.len() > KEPT {
            let begun = |chunk: &u64| self.begun.iter().any(|begun| (*begun..begun + AHEAD).contains(chunk));
            let loose = self.held.iter().filter(|(chunk, _)| !begun(chunk));
            let Some(oldest) = loose.min_by_key(|(_, (_, used))| *used).map(|(chunk, _)| *chunk) else {
                break;
            };
            self.held.remove(&oldest);
        }
    }
}

/// One file's chunks as a window's source.
struct Cached {
    info: MediaInfo,
    chunks: Arc<Mutex<Chunks>>,
}

impl Frames for Cached {
    fn channels(&self) -> usize {
        usize::from(self.info.channels)
    }

    fn rate(&self) -> u32 {
        self.info.rate
    }

    fn frames(&self) -> u64 {
        self.info.frames
    }

    fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
        self.chunks.lock().unwrap_or_else(PoisonError::into_inner).read(from, into)
    }
}

struct File {
    info: MediaInfo,
    chunks: Arc<Mutex<Chunks>>,
    windows: Vec<Weak<Window>>,
}

impl File {
    fn source(&self) -> Cached {
        Cached {
            info: self.info,
            chunks: self.chunks.clone(),
        }
    }
}

/// The browser's media store. See the module's notes.
pub struct WebMedia {
    rate: u32,
    files: Mutex<HashMap<MediaId, File>>,
    /// Where a window's samples are read on their way into it.
    scratch: Mutex<Vec<f32>>,
}

impl WebMedia {
    pub fn new(rate: u32) -> WebMedia {
        WebMedia {
            rate,
            files: Mutex::new(HashMap::new()),
            scratch: Mutex::new(Vec::new()),
        }
    }

    fn files(&self) -> std::sync::MutexGuard<'_, HashMap<MediaId, File>> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Say what `id` is: its channels and length in frames at the engine's
    /// rate (its decoder resamples), and its own rate. Whether that is new:
    /// saying it again with the same shape keeps what's landed. The engine
    /// says it ([`crate::WebEngine::describe`]), so what plays it is heard.
    pub fn describe(&self, id: MediaId, channels: u16, frames: u64, source_rate: u32) -> bool {
        let info = MediaInfo {
            source_rate,
            rate: self.rate,
            channels,
            frames,
        };
        let mut files = self.files();
        if files.get(&id).is_some_and(|file| file.info == info) {
            return false;
        }
        let chunks = Chunks {
            channels: usize::from(channels.max(1)),
            frames,
            held: BTreeMap::new(),
            wanted: BTreeSet::from([0]),
            asked: BTreeSet::new(),
            tick: 0,
            begun: Vec::with_capacity(BEGUN),
        };
        files.insert(
            id,
            File {
                info,
                chunks: Arc::new(Mutex::new(chunks)),
                windows: Vec::new(),
            },
        );
        true
    }

    /// Let go of `id` and all of it that landed: nothing plays it any more.
    pub fn forget(&self, id: &MediaId) {
        self.files().remove(id);
    }

    /// Chunk `chunk` of `id`, decoded: interleaved frames at the engine's
    /// rate, [`CHUNK`] of them (fewer for the last). Empty: its fetch
    /// failed, and it may be asked for again.
    pub fn land(&self, id: &MediaId, chunk: u64, samples: Box<[f32]>) {
        if let Some(file) = self.files().get(id) {
            file.chunks.lock().unwrap_or_else(PoisonError::into_inner).land(chunk, samples);
        }
    }

    /// The chunks asked for since the last call: what the page fetches next.
    pub fn wants(&self) -> Vec<(MediaId, u64)> {
        let files = self.files();
        let mut out = Vec::new();
        for (id, file) in files.iter() {
            let mut chunks = file.chunks.lock().unwrap_or_else(PoisonError::into_inner);
            let wanted = std::mem::take(&mut chunks.wanted);
            for chunk in wanted {
                chunks.asked.insert(chunk);
                out.push((id.clone(), chunk));
            }
        }
        out
    }

    /// Whether every chunk asked for has landed: nothing in flight.
    pub fn settled(&self) -> bool {
        self.files().values().all(|file| {
            let chunks = file.chunks.lock().unwrap_or_else(PoisonError::into_inner);
            chunks.wanted.is_empty() && chunks.asked.is_empty()
        })
    }

    /// Fill every window from what's landed, toward where its player
    /// wants. Before each block, on the worklet's one thread (the reader
    /// thread of the desktop's store).
    pub fn pump(&self) {
        let mut files = self.files();
        let mut scratch = self.scratch.lock().unwrap_or_else(PoisonError::into_inner);
        for file in files.values_mut() {
            file.windows.retain(|window| window.strong_count() > 0);
            let mut source = file.source();
            for window in file.windows.iter().filter_map(Weak::upgrade) {
                window.fill(&mut source, &mut scratch, Shape::seconds(self.rate).ring);
            }
        }
    }
}

impl MediaStore for WebMedia {
    fn load(&self, id: MediaId) -> Result<MediaInfo, MediaError> {
        self.files().get(&id).map(|file| file.info).ok_or(MediaError::NotFound { id })
    }

    /// Never resident: everything streams.
    fn audio(&self, _: MediaId) -> Option<Arc<Decoded>> {
        None
    }

    fn set_folder(&self, _: String) {}

    /// A window onto `id`, filled by [`WebMedia::pump`]. `None` for media
    /// nobody described yet: silent until it is ([`WebMedia::load_later`]).
    fn stream(&self, id: MediaId, from: u64, way: Way) -> Option<Arc<Window>> {
        let shape = Shape::seconds(self.rate);
        let mut files = self.files();
        let file = files.get_mut(&id)?;
        let window = Arc::new(Window::open_way(file.info, &mut file.source(), from, shape, way));
        file.windows.push(Arc::downgrade(&window));
        Some(window)
    }

    fn underruns(&self) -> u64 {
        self.files()
            .values()
            .flat_map(|file| file.windows.iter().filter_map(Weak::upgrade))
            .map(|window| window.underruns())
            .sum()
    }

    fn read(&self, id: MediaId) -> Result<Box<dyn Frames>, MediaError> {
        match self.files().get(&id) {
            Some(file) => Ok(Box::new(file.source())),
            None => Err(MediaError::NotFound { id }),
        }
    }

    fn availability(&self, id: MediaId) -> Availability {
        if self.files().contains_key(&id) {
            Availability::Here
        } else {
            Availability::Offline
        }
    }

    /// Not described yet is on its way, never failed: a player would time
    /// the failure with a clock `wasm32` hasn't.
    fn load_later(&self, id: MediaId) -> media::Loading {
        if self.files().contains_key(&id) {
            media::load_now(self, id)
        } else {
            media::Loading::Pending
        }
    }

    fn on_loaded(&self, _wake: std::sync::Arc<dyn Fn() + Send + Sync>) {}

    fn loads_pending(&self) -> usize {
        0
    }

    fn loads_ended(&self) -> u64 {
        0
    }

    fn wait_loaded(&self, _most: std::time::Duration) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_that_misses_asks_for_its_chunk_and_the_ones_after_and_plays_once_landed() {
        let media = WebMedia::new(48_000);
        let id = MediaId::from("a.wav");
        media.describe(id.clone(), 1, CHUNK * 10, 48_000);
        assert_eq!(media.wants(), vec![(id.clone(), 0)], "its first chunk, asked for as it's described");
        let mut source = media.read(id.clone()).unwrap();
        let mut into = vec![0.0; 8];
        assert_eq!(source.read(CHUNK * 2, &mut into), 0, "not here yet");
        let wants: Vec<u64> = media.wants().into_iter().map(|(_, chunk)| chunk).collect();
        assert_eq!(wants, vec![2, 3, 4], "the one it missed and the ones after");
        assert!(media.wants().is_empty(), "asked once");
        media.land(&id, 2, vec![0.5; CHUNK as usize].into_boxed_slice());
        assert_eq!(source.read(CHUNK * 3 - 4, &mut into), 4, "up to the chunk not here");
        assert_eq!(&into[..4], &[0.5; 4]);
        assert!(!media.settled(), "0, 3 and 4 still out");
    }

    #[test]
    fn a_file_keeps_its_most_recently_read_chunks() {
        let media = WebMedia::new(48_000);
        let id = MediaId::from("b.wav");
        media.describe(id.clone(), 1, CHUNK * 100, 48_000);
        for chunk in 0..(KEPT as u64 + 5) {
            media.land(&id, chunk, vec![chunk as f32; CHUNK as usize].into_boxed_slice());
        }
        let held = media.files().get(&id).unwrap().chunks.lock().unwrap().held.len();
        assert_eq!(held, KEPT);
    }

    /// A loop longer than what a file keeps was silent at every turn, until
    /// its start had been fetched again.
    #[test]
    fn a_loops_start_is_kept_while_the_rest_of_it_plays() {
        let media = WebMedia::new(48_000);
        let id = MediaId::from("c.wav");
        media.describe(id.clone(), 1, CHUNK * 200, 48_000);
        let mut source = media.read(id.clone()).unwrap();
        let mut into = vec![0.0; 4_096];
        let start = 10;
        for frame in (start * CHUNK..(start + KEPT as u64 + 20) * CHUNK).step_by(into.len()) {
            source.read(frame, &mut into);
            for (_, chunk) in media.wants() {
                media.land(&id, chunk, vec![1.0; CHUNK as usize].into_boxed_slice());
            }
        }
        for chunk in start..start + AHEAD {
            assert_eq!(source.read(chunk * CHUNK, &mut into), into.len(), "there at the turn");
        }
        assert_eq!(source.read((start + AHEAD) * CHUNK, &mut into), 0);
        assert_eq!(media.files().get(&id).unwrap().chunks.lock().unwrap().held.len(), KEPT);
    }

    #[test]
    fn media_nobody_described_is_on_its_way_and_forgotten_is_as_if_never_said() {
        let media = WebMedia::new(48_000);
        let id = MediaId::from("later.wav");
        let on_its_way = |media: &WebMedia| {
            media.stream(id.clone(), 0, Way::FORWARD).is_none() && media.load_later(id.clone()) == media::Loading::Pending
        };
        assert!(on_its_way(&media));
        assert!(media.describe(id.clone(), 1, CHUNK, 48_000));
        assert!(!media.describe(id.clone(), 1, CHUNK, 48_000), "said again");
        assert!(media.stream(id.clone(), 0, Way::FORWARD).is_some());
        media.forget(&id);
        assert!(on_its_way(&media));
    }
}
