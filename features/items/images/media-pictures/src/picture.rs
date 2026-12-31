//! Pictures made small, and image files read.

use std::io::{BufRead, Seek};
use std::path::Path;
use std::sync::Arc;

use image::{AnimationDecoder, DynamicImage, ImageDecoder as _, ImageFormat, ImageReader, RgbaImage, imageops};
use image_item::ImageInfo;

/// The most frames of an animated image that are kept.
pub const MOST_FRAMES: usize = 16;

/// The widest and tallest an image is read at, pixels a side, and the most
/// memory reading one takes.
const MOST_SIDE: u32 = 16_384;
const MOST_MEMORY: u64 = 512 * 1024 * 1024;

/// A frame that says it's shown for no time is shown this long, as browsers
/// have it.
const SHORTEST: f64 = 100.0;

/// A picture made small: RGBA, straight alpha, rows top first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Small {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Small {
    fn of(image: RgbaImage) -> Small {
        Small {
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        }
    }

    /// `pixels` (`0xRRGGBBAA`, twice `width` across and twice `height`
    /// down), each four averaged.
    #[must_use]
    pub fn halved(pixels: &[u32], (width, height): (u32, u32)) -> Small {
        let across = width as usize * 2;
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height as usize {
            for x in 0..width as usize {
                let at = y * 2 * across + x * 2;
                let four = [at, at + 1, at + across, at + across + 1].map(|at| pixels[at].to_be_bytes());
                for channel in 0..4 {
                    let sum: u16 = four.iter().map(|pixel| u16::from(pixel[channel])).sum();
                    rgba.push(((sum + 2) / 4) as u8);
                }
            }
        }
        Small { width, height, rgba }
    }

    /// It, `height` pixels tall.
    #[must_use]
    pub fn at_height(&self, height: u32) -> Small {
        if height == self.height {
            return self.clone();
        }
        let width = (f64::from(self.width) * f64::from(height) / f64::from(self.height))
            .round()
            .max(1.0) as u32;
        match RgbaImage::from_raw(self.width, self.height, self.rgba.clone()) {
            Some(own) => Small::of(imageops::thumbnail(&own, width, height)),
            None => self.clone(),
        }
    }

    /// As an image a canvas draws.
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

/// An image file as it was read.
pub struct Read {
    pub info: ImageInfo,
    /// Its frames, each with when it starts: one for a still.
    pub frames: Vec<(f64, Small)>,
}

/// What the image at `path` is.
///
/// # Errors
/// Why it can't be read.
pub fn info(path: &Path) -> Result<ImageInfo, String> {
    read(path, super::HEIGHTS[0]).map(|read| read.info)
}

/// The image at `path`, its frames at most `height` pixels tall.
///
/// # Errors
/// Why it can't be read.
pub fn read(path: &Path, height: u32) -> Result<Read, String> {
    let open = || {
        let mut reader = ImageReader::open(path)
            .and_then(ImageReader::with_guessed_format)
            .map_err(|why| why.to_string())?;
        reader.limits(limits());
        Ok::<_, String>(reader)
    };
    let said = |why: image::ImageError| why.to_string();
    let reader = open()?;
    match reader.format() {
        Some(ImageFormat::Gif) => {
            let mut decoder = image::codecs::gif::GifDecoder::new(reader.into_inner()).map_err(said)?;
            decoder.set_limits(limits()).map_err(said)?;
            animated(decoder, height)
        }
        Some(ImageFormat::Png) => match apng(reader.into_inner()).map_err(said)? {
            Some(decoder) => animated(decoder, height),
            None => still(open()?, height),
        },
        Some(ImageFormat::Jpeg) => still(reader, height),
        _ => Err("isn’t a PNG, JPEG or GIF".into()),
    }
}

fn limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MOST_SIDE);
    limits.max_image_height = Some(MOST_SIDE);
    limits.max_alloc = Some(MOST_MEMORY);
    limits
}

/// The PNG in `file` as an animated one, if it is.
fn apng<R: BufRead + Seek>(file: R) -> image::ImageResult<Option<image::codecs::png::ApngDecoder<R>>> {
    let decoder = image::codecs::png::PngDecoder::with_limits(file, limits())?;
    if decoder.is_apng()? { decoder.apng().map(Some) } else { Ok(None) }
}

fn small(image: &RgbaImage, height: u32) -> Small {
    let height = height.min(image.height()).max(1);
    let width = (f64::from(image.width()) * f64::from(height) / f64::from(image.height()))
        .round()
        .max(1.0) as u32;
    Small::of(imageops::thumbnail(image, width, height))
}

fn still(reader: ImageReader<impl BufRead + Seek>, height: u32) -> Result<Read, String> {
    let said = |why: image::ImageError| why.to_string();
    let mut decoder = reader.into_decoder().map_err(said)?;
    // A phone's photo says which way up it is.
    let turned = decoder.orientation().map_err(said)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(said)?;
    image.apply_orientation(turned);
    let image = image.into_rgba8();
    let info = ImageInfo {
        width: image.width(),
        height: image.height(),
        seconds: 0.0,
    };
    Ok(Read {
        info,
        frames: vec![(0.0, small(&image, height))],
    })
}

/// An animation's frames as they're read, at most [`MOST_FRAMES`] of them
/// kept: past that every other is let go, and from there on only each
/// second one kept, and so on, so they stay spread over it however long it
/// is.
fn animated<'a>(decoder: impl AnimationDecoder<'a>, height: u32) -> Result<Read, String> {
    let mut frames: Vec<(f64, Small)> = Vec::new();
    // In milliseconds, as they are written: tenths of a second added up
    // come out a hair past the whole they make.
    let (mut at, mut every, mut size) = (0.0, 1, (0, 0));
    for (n, frame) in decoder.into_frames().enumerate() {
        let frame = match frame {
            Ok(frame) => frame,
            // Cut short: what was read of it.
            Err(_) if !frames.is_empty() => break,
            Err(why) => return Err(why.to_string()),
        };
        let (numerator, denominator) = frame.delay().numer_denom_ms();
        let shown = f64::from(numerator) / f64::from(denominator.max(1));
        let image = frame.into_buffer();
        size = (image.width(), image.height());
        if n % every == 0 {
            if frames.len() == MOST_FRAMES {
                let mut kept = 0;
                frames.retain(|_| {
                    kept += 1;
                    kept % 2 == 1
                });
                every *= 2;
            }
            if n % every == 0 {
                frames.push((at / 1000.0, small(&image, height)));
            }
        }
        at += if shown > 0.0 { shown } else { SHORTEST };
    }
    if frames.is_empty() {
        return Err("has no pictures in it".into());
    }
    Ok(Read {
        info: ImageInfo {
            width: size.0,
            height: size.1,
            seconds: if frames.len() > 1 { at / 1000.0 } else { 0.0 },
        },
        frames,
    })
}
