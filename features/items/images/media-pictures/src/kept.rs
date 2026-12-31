//! A video's stills kept on disk, beside its peaks:
//! `Media/Clip.mov` → `Media/Peaks/Clip.mov.sessionthumbs`. Made again
//! whenever it's gone or the video is another, so it's safe to delete.
//!
//! The file is its head (`FTSTHUMB`, a version, the video's size in bytes
//! and when it was written, and what the video is), then the stills one
//! after another, each its height, its frame and a JPEG. A still is added
//! at the end; one cut short by a crash is the end of the file.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use image::ImageEncoder as _;
use video::FrameRate;
use video_item::VideoInfo;

use crate::picture::Small;

/// What the file is called after the video's own name.
pub const EXTENSION: &str = "sessionthumbs";

const MAGIC: &[u8; 8] = b"FTSTHUMB";
const VERSION: u32 = 1;
const HEAD: usize = 8 + 4 + 8 + 8 + 4 * 4 + 8 + 8 + 1;
/// A still's own head: its height, frame and length.
const EACH: usize = 4 + 8 + 4;
/// A still is never more: what a broken length can't pass for.
const MOST: u32 = 1024 * 1024;
const QUALITY: u8 = 82;

/// Where `media`'s stills go.
#[must_use]
pub fn path_of(media: &Path) -> Option<PathBuf> {
    let peaks = media::peaks_path(media.to_str()?)?;
    Some(Path::new(&peaks).with_extension(EXTENSION))
}

/// One video's stills on disk.
pub struct Kept {
    path: Option<PathBuf>,
    /// The video as it is now: its size and when it was written.
    stamp: Option<(u64, u64)>,
    info: Option<VideoInfo>,
    /// Each still's height and frame, and where its JPEG is.
    places: HashMap<(u32, u64), (u64, u32)>,
    /// Where the next goes: after the last whole one.
    end: u64,
}

fn stamp(media: &Path) -> Option<(u64, u64)> {
    let about = std::fs::metadata(media).ok()?;
    let written = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((about.len(), u64::try_from(written.as_nanos()).ok()?))
}

impl Kept {
    /// What's kept of the video at `media`: nothing, when it was made of
    /// another file under that name.
    #[must_use]
    pub fn open(media: &Path) -> Kept {
        let mut kept = Kept {
            path: path_of(media),
            stamp: stamp(media),
            info: None,
            places: HashMap::new(),
            end: 0,
        };
        let _ = kept.read();
        kept
    }

    /// What the video is, as it was when its stills were made.
    #[must_use]
    pub fn info(&self) -> Option<VideoInfo> {
        self.info
    }

    fn read(&mut self) -> Option<()> {
        let mut file = File::open(self.path.as_ref()?).ok()?;
        let whole = file.metadata().ok()?.len();
        let mut head = [0; HEAD];
        file.read_exact(&mut head).ok()?;
        let info = read_head(&head, self.stamp?)?;
        self.info = Some(info);
        self.end = HEAD as u64;
        let mut each = [0; EACH];
        while file.read_exact(&mut each).is_ok() {
            let height = u32::from_le_bytes(each[..4].try_into().ok()?);
            let frame = u64::from_le_bytes(each[4..12].try_into().ok()?);
            let length = u32::from_le_bytes(each[12..].try_into().ok()?);
            let start = self.end + EACH as u64;
            if length > MOST || start + u64::from(length) > whole {
                break;
            }
            self.places.insert((height, frame), (start, length));
            self.end = start + u64::from(length);
            file.seek(SeekFrom::Start(self.end)).ok()?;
        }
        Some(())
    }

    /// The still of `frame`, `height` pixels tall, if it's kept.
    #[must_use]
    pub fn still(&self, height: u32, frame: u64) -> Option<Small> {
        let (start, length) = *self.places.get(&(height, frame))?;
        let mut file = File::open(self.path.as_ref()?).ok()?;
        file.seek(SeekFrom::Start(start - EACH as u64)).ok()?;
        // Still the one it was: another program of ours may have written here.
        let mut each = [0; EACH];
        file.read_exact(&mut each).ok()?;
        if each != each_head(height, frame, length) {
            return None;
        }
        let mut jpeg = vec![0; length as usize];
        file.read_exact(&mut jpeg).ok()?;
        let read = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
            .ok()?
            .into_rgba8();
        (read.height() == height).then(|| Small {
            width: read.width(),
            height,
            rgba: read.into_raw(),
        })
    }

    /// Keep `small`, `frame` of the video, which is `info`.
    ///
    /// # Errors
    /// The folder can't be written, or the video has gone.
    pub fn keep(&mut self, info: &VideoInfo, frame: u64, small: &Small) -> std::io::Result<()> {
        let gone = || std::io::Error::from(std::io::ErrorKind::NotFound);
        let (path, stamp) = (self.path.as_ref().ok_or_else(gone)?, self.stamp.ok_or_else(gone)?);
        let rgb: Vec<u8> = small
            .rgba
            .chunks_exact(4)
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect();
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, QUALITY)
            .write_image(&rgb, small.width, small.height, image::ExtendedColorType::Rgb8)
            .map_err(std::io::Error::other)?;
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut file = OpenOptions::new().create(true).write(true).truncate(false).open(path)?;
        let mut end = self.end;
        if self.info.as_ref() != Some(info) || end == 0 {
            // Another video's, an older version's or none: begun again.
            file.set_len(0)?;
            file.write_all(&head_of(info, stamp))?;
            self.places.clear();
            self.info = Some(*info);
            end = HEAD as u64;
        }
        let length = u32::try_from(jpeg.len()).map_err(std::io::Error::other)?;
        let mut whole = Vec::with_capacity(EACH + jpeg.len());
        whole.extend_from_slice(&each_head(small.height, frame, length));
        whole.extend_from_slice(&jpeg);
        // What a crash left half written goes.
        file.set_len(end)?;
        file.seek(SeekFrom::Start(end))?;
        file.write_all(&whole)?;
        self.places.insert((small.height, frame), (end + EACH as u64, length));
        self.end = end + whole.len() as u64;
        Ok(())
    }
}

fn each_head(height: u32, frame: u64, length: u32) -> [u8; EACH] {
    let mut head = [0; EACH];
    head[..4].copy_from_slice(&height.to_le_bytes());
    head[4..12].copy_from_slice(&frame.to_le_bytes());
    head[12..].copy_from_slice(&length.to_le_bytes());
    head
}

fn head_of(info: &VideoInfo, (bytes, written): (u64, u64)) -> Vec<u8> {
    let mut head = Vec::with_capacity(HEAD);
    head.extend_from_slice(MAGIC);
    head.extend_from_slice(&VERSION.to_le_bytes());
    head.extend_from_slice(&bytes.to_le_bytes());
    head.extend_from_slice(&written.to_le_bytes());
    for number in [info.rate.frames, info.rate.per, info.width, info.height] {
        head.extend_from_slice(&number.to_le_bytes());
    }
    head.extend_from_slice(&info.pixel_aspect.to_le_bytes());
    head.extend_from_slice(&info.frames.to_le_bytes());
    head.push(u8::from(info.has_audio));
    head
}

/// What the video is by `head`, if it was made of the file `stamp` says and
/// by this version.
fn read_head(head: &[u8; HEAD], stamp: (u64, u64)) -> Option<VideoInfo> {
    let mut at = 0;
    let mut take = |length: usize| {
        at += length;
        &head[at - length..at]
    };
    let same = take(8) == MAGIC && take(4) == VERSION.to_le_bytes();
    let made_of = take(8) == stamp.0.to_le_bytes() && take(8) == stamp.1.to_le_bytes();
    if !same || !made_of {
        return None;
    }
    let mut number = || Some(u32::from_le_bytes(take(4).try_into().ok()?));
    let (frames, per, width, height) = (number()?, number()?, number()?, number()?);
    let info = VideoInfo {
        rate: FrameRate::new(frames, per),
        width,
        height,
        pixel_aspect: f64::from_le_bytes(take(8).try_into().ok()?),
        frames: u64::from_le_bytes(take(8).try_into().ok()?),
        has_audio: take(1) == [1],
    };
    info.is_valid().then_some(info)
}
