//! Pictures into files: shrink, crop, put side by side, draw the pointer,
//! and write a still (PNG) or a clip (GIF, APNG).
//!
//! **GIF** (crate `gif`, MIT or Apache-2.0; palette by `color_quant`'s
//! NeuQuant, MIT): one palette for the whole clip, learnt from a sample of
//! its frames, and **no dithering**. A window is flat fills, lines and text;
//! dithering would scatter noise over every flat fill, which costs bytes on
//! every frame and looks worse. Each frame after the first stores only the
//! box that changed, with the unchanged pixels inside it transparent, so a
//! fader moving costs the fader's box.
//!
//! **APNG** (crate `png`, MIT or Apache-2.0): every colour exact, each
//! frame the changed box only. Bigger than the GIF; for a closer look.

use std::collections::HashMap;
use std::io::Write;

use headless_window::Picture;

/// `picture` shrunk by a whole `factor`, each pixel the mean of its box.
pub fn shrink(picture: &Picture, factor: u32) -> Picture {
    if factor <= 1 {
        return picture.clone();
    }
    let (w, h) = (picture.width / factor, picture.height / factor);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let n = factor * factor;
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            for dy in 0..factor {
                let row = ((y * factor + dy) * picture.width + x * factor) as usize * 4;
                for dx in 0..factor as usize {
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += u32::from(picture.rgba[row + dx * 4 + c]);
                    }
                }
            }
            let at = ((y * w + x) * 4) as usize;
            for c in 0..4 {
                rgba[at + c] = (sum[c] / n) as u8;
            }
        }
    }
    Picture { width: w, height: h, rgba }
}

/// The box `(x, y, w, h)` of `picture`, clamped to it.
pub fn crop(picture: &Picture, (x, y, w, h): (f32, f32, f32, f32)) -> Picture {
    let x0 = (x.max(0.0) as u32).min(picture.width);
    let y0 = (y.max(0.0) as u32).min(picture.height);
    let x1 = ((x + w).ceil().max(0.0) as u32).min(picture.width);
    let y1 = ((y + h).ceil().max(0.0) as u32).min(picture.height);
    let (cw, ch) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    let mut rgba = Vec::with_capacity((cw * ch * 4) as usize);
    for row in y0..y1 {
        let start = ((row * picture.width + x0) * 4) as usize;
        rgba.extend_from_slice(&picture.rgba[start..start + (cw * 4) as usize]);
    }
    Picture {
        width: cw,
        height: ch,
        rgba,
    }
}

/// How several windows share one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrange {
    /// In a row.
    SideBySide,
    /// The first full width, the others in a row under it.
    OneAbove,
}

const GAP: u32 = 6;
const BACKDROP: [u8; 4] = [18, 18, 22, 255];

/// `pictures` in one frame.
pub fn compose(pictures: &[Picture], arrange: Arrange) -> Picture {
    let place = |canvas: &mut Picture, p: &Picture, ox: u32, oy: u32| {
        for row in 0..p.height {
            let from = (row * p.width * 4) as usize;
            let to = (((oy + row) * canvas.width + ox) * 4) as usize;
            canvas.rgba[to..to + (p.width * 4) as usize].copy_from_slice(&p.rgba[from..from + (p.width * 4) as usize]);
        }
    };
    let blank = |width: u32, height: u32| Picture {
        width,
        height,
        rgba: BACKDROP.repeat((width * height) as usize),
    };
    match (arrange, pictures) {
        (_, []) => blank(1, 1),
        (_, [one]) => one.clone(),
        (Arrange::SideBySide, many) => {
            let width = many.iter().map(|p| p.width).sum::<u32>() + GAP * (many.len() as u32 - 1);
            let height = many.iter().map(|p| p.height).max().unwrap_or(1);
            let mut canvas = blank(width, height);
            let mut x = 0;
            for p in many {
                place(&mut canvas, p, x, 0);
                x += p.width + GAP;
            }
            canvas
        }
        (Arrange::OneAbove, [first, rest @ ..]) => {
            let shrunk: Vec<Picture> = rest.iter().map(|p| shrink(p, rest.len() as u32)).collect();
            let row = compose(&shrunk, Arrange::SideBySide);
            let width = first.width.max(row.width);
            let mut canvas = blank(width, first.height + GAP + row.height);
            place(&mut canvas, first, (width - first.width) / 2, 0);
            place(&mut canvas, &row, (width - row.width) / 2, first.height + GAP);
            canvas
        }
    }
}

/// An arrow pointer at `at`, `colour` edged in black: where a client's
/// person is pointing, since a headless window draws no pointer of its own.
pub fn draw_pointer(picture: &mut Picture, at: (f32, f32), colour: [u8; 3], pressed: bool) {
    // A 12-row arrow: row r spans 0..=r/1.5 pixels.
    for r in 0..14i32 {
        let span = (r * 2 / 3).min(8);
        for c in 0..=span {
            let edge = c == 0 || c == span || r == 13;
            let rgb = if edge {
                [0, 0, 0]
            } else if pressed {
                [255, 255, 255]
            } else {
                colour
            };
            let (x, y) = (at.0 as i32 + c, at.1 as i32 + r);
            if x >= 0 && y >= 0 && (x as u32) < picture.width && (y as u32) < picture.height {
                let i = ((y as u32 * picture.width + x as u32) * 4) as usize;
                picture.rgba[i..i + 3].copy_from_slice(&rgb);
                picture.rgba[i + 3] = 255;
            }
        }
    }
}

/// A frame's box that differs from `before`: `(x, y, w, h)`, none when equal.
pub fn changed(before: &Picture, after: &Picture) -> Option<(u32, u32, u32, u32)> {
    if (before.width, before.height) != (after.width, after.height) {
        return Some((0, 0, after.width, after.height));
    }
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (n, (a, b)) in before.rgba.as_chunks::<4>().0.iter().zip(after.rgba.as_chunks::<4>().0).enumerate() {
        if a != b {
            let (x, y) = (n as u32 % after.width, n as u32 / after.width);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
    }
    (x0 != u32::MAX).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

/// A still, as PNG bytes: RGB when every pixel is opaque (a window always
/// is: a quarter less to store), each row filtered as suits it best.
pub fn png(picture: &Picture) -> Vec<u8> {
    let opaque = picture.rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 255);
    let rgb: Vec<u8>;
    let (colour, data) = if opaque {
        rgb = picture
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[1], px[2]])
            .collect();
        (png::ColorType::Rgb, &rgb[..])
    } else {
        (png::ColorType::Rgba, &picture.rgba[..])
    };
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, picture.width, picture.height);
        encoder.set_color(colour);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Best);
        encoder.set_adaptive_filter(png::AdaptiveFilterType::Adaptive);
        let mut writer = encoder.write_header().expect("a PNG header writes to memory");
        writer.write_image_data(data).expect("pixels of the size given");
    }
    bytes
}

/// A PNG read back (RGB or RGBA), as RGBA, for a check against what was
/// written.
pub fn read_png(bytes: &[u8]) -> Option<Picture> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().ok()?;
    let mut rgba = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut rgba).ok()?;
    rgba.truncate(info.buffer_size());
    match info.color_type {
        png::ColorType::Rgba => Some(Picture {
            width: info.width,
            height: info.height,
            rgba,
        }),
        png::ColorType::Rgb => Some(Picture {
            width: info.width,
            height: info.height,
            rgba: rgba.as_chunks::<3>().0.iter().flat_map(|px| [px[0], px[1], px[2], 255]).collect(),
        }),
        _ => None,
    }
}

/// One palette for a clip: up to 255 colours learnt from a sample of
/// `frames` (index 255 is transparent), with a lookup cache.
struct Palette {
    quant: color_quant::NeuQuant,
    rgb: Vec<u8>,
    cache: HashMap<[u8; 3], u8>,
}

impl Palette {
    fn learn(frames: &[Picture]) -> Palette {
        // Every 8th frame (and the last), every 3rd pixel: enough for a UI's colours.
        let mut sample = Vec::new();
        let picks = frames.iter().step_by(8).chain(frames.last());
        for frame in picks {
            for px in frame.rgba.as_chunks::<4>().0.iter().step_by(3) {
                sample.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        let quant = color_quant::NeuQuant::new(10, 255, &sample);
        let mut rgb = quant.color_map_rgb();
        rgb.resize(256 * 3, 0);
        Palette {
            quant,
            rgb,
            cache: HashMap::new(),
        }
    }

    fn index(&mut self, px: &[u8]) -> u8 {
        let key = [px[0], px[1], px[2]];
        let quant = &self.quant;
        *self
            .cache
            .entry(key)
            .or_insert_with(|| quant.index_of(&[key[0], key[1], key[2], 255]) as u8)
    }
}

const TRANSPARENT: u8 = 255;

/// `frames`, each shown `delay_cs` hundredths of a second, as a GIF that loops.
pub fn gif(frames: &[Picture], delay_cs: u16) -> Vec<u8> {
    let mut bytes = Vec::new();
    let Some(first) = frames.first() else { return bytes };
    let mut palette = Palette::learn(frames);
    {
        let mut encoder = gif::Encoder::new(&mut bytes, first.width as u16, first.height as u16, &palette.rgb.clone())
            .expect("a GIF header writes to memory");
        encoder.set_repeat(gif::Repeat::Infinite).expect("a loop writes to memory");
        let mut before: Option<&Picture> = None;
        let mut held = 0u16;
        let mut pending: Option<gif::Frame<'static>> = None;
        for frame in frames {
            let region = match before {
                None => Some((0, 0, frame.width, frame.height)),
                Some(before) => changed(before, frame),
            };
            match region {
                // Nothing changed: the frame before stays up longer.
                None => held += delay_cs,
                Some((x, y, w, h)) => {
                    if let Some(mut out) = pending.take() {
                        out.delay = held;
                        encoder.write_frame(&out).expect("a frame writes to memory");
                    }
                    let mut indexed = Vec::with_capacity((w * h) as usize);
                    for row in y..y + h {
                        for col in x..x + w {
                            let i = ((row * frame.width + col) * 4) as usize;
                            let px = &frame.rgba[i..i + 4];
                            let same = before.is_some_and(|b| &b.rgba[i..i + 4] == px);
                            indexed.push(if same { TRANSPARENT } else { palette.index(px) });
                        }
                    }
                    let mut out = gif::Frame::from_indexed_pixels(w as u16, h as u16, indexed, before.map(|_| TRANSPARENT));
                    (out.left, out.top) = (x as u16, y as u16);
                    out.dispose = gif::DisposalMethod::Keep;
                    pending = Some(out);
                    held = delay_cs;
                }
            }
            before = Some(frame);
        }
        if let Some(mut out) = pending {
            out.delay = held;
            encoder.write_frame(&out).expect("a frame writes to memory");
        }
    }
    bytes
}

/// `frames` as an animated PNG, each `delay_ms` long.
pub fn apng(frames: &[Picture], delay_ms: u16) -> Vec<u8> {
    let mut bytes = Vec::new();
    let Some(first) = frames.first() else { return bytes };
    // Runs of equal frames are one frame shown longer.
    let mut runs: Vec<(&Picture, u16)> = Vec::new();
    for frame in frames {
        match runs.last_mut() {
            Some((last, n)) if *last == frame => *n += 1,
            _ => runs.push((frame, 1)),
        }
    }
    {
        let mut encoder = png::Encoder::new(&mut bytes, first.width, first.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_animated(runs.len() as u32, 0).expect("frames to come");
        let mut writer = encoder.write_header().expect("a PNG header writes to memory");
        let mut before: Option<&Picture> = None;
        for (frame, n) in &runs {
            let (x, y, w, h) = before.and_then(|b| changed(b, frame)).unwrap_or((0, 0, frame.width, frame.height));
            writer.set_frame_dimension(w, h).expect("inside the image");
            writer.set_frame_position(x, y).expect("inside the image");
            writer.set_frame_delay(delay_ms.saturating_mul(*n), 1000).expect("a delay");
            writer.set_dispose_op(png::DisposeOp::None).expect("a dispose op");
            writer.set_blend_op(png::BlendOp::Source).expect("a blend op");
            let mut rgb = Vec::with_capacity((w * h * 3) as usize);
            for row in y..y + h {
                for col in x..x + w {
                    let i = ((row * frame.width + col) * 4) as usize;
                    rgb.extend_from_slice(&frame.rgba[i..i + 3]);
                }
            }
            writer.write_image_data(&rgb).expect("a frame writes to memory");
            before = Some(frame);
        }
        writer.finish().expect("the image ends");
    }
    bytes
}

/// Write `bytes` to `path`, making its folder.
pub fn write(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::File::create(path)?.write_all(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, rgb: [u8; 3]) -> Picture {
        Picture {
            width,
            height,
            rgba: [rgb[0], rgb[1], rgb[2], 255].repeat((width * height) as usize),
        }
    }

    #[test]
    fn shrinking_averages_each_box() {
        let mut p = solid(4, 2, [0, 0, 0]);
        p.rgba[0..4].copy_from_slice(&[200, 200, 200, 255]);
        let small = shrink(&p, 2);
        assert_eq!((small.width, small.height), (2, 1));
        assert_eq!(&small.rgba[0..4], &[50, 50, 50, 255]);
    }

    #[test]
    fn side_by_side_is_as_wide_as_both_and_the_gap() {
        let out = compose(&[solid(10, 5, [255, 0, 0]), solid(10, 8, [0, 255, 0])], Arrange::SideBySide);
        assert_eq!((out.width, out.height), (20 + GAP, 8));
        assert_eq!(&out.rgba[0..3], &[255, 0, 0]);
    }

    #[test]
    fn the_changed_box_is_the_smallest_holding_every_change() {
        let a = solid(8, 8, [0, 0, 0]);
        let mut b = a.clone();
        assert_eq!(changed(&a, &b), None);
        b.rgba[((2 * 8 + 3) * 4) as usize] = 9;
        b.rgba[((5 * 8 + 6) * 4) as usize] = 9;
        assert_eq!(changed(&a, &b), Some((3, 2, 4, 4)));
    }

    #[test]
    fn a_gif_holds_one_frame_per_change_and_a_png_reads_back() {
        let a = solid(16, 16, [10, 20, 30]);
        let mut b = a.clone();
        b.rgba[0..3].copy_from_slice(&[250, 250, 250]);
        let bytes = gif(&[a.clone(), a.clone(), b.clone()], 10);
        let mut decoder = gif::DecodeOptions::new().read_info(std::io::Cursor::new(&bytes)).expect("a GIF");
        let mut delays = Vec::new();
        while let Some(frame) = decoder.read_next_frame().expect("frames") {
            delays.push((frame.delay, frame.width));
        }
        assert_eq!(
            delays,
            [(20, 16), (10, 1)],
            "the still frame held twice as long, then only the changed pixel"
        );
        assert_eq!(read_png(&png(&b)), Some(b.clone()));
        assert!(apng(&[a.clone(), a, b], 100).starts_with(b"\x89PNG"));
    }
}

#[cfg(test)]
mod png_tests {
    use super::*;

    #[test]
    fn a_still_reads_back_as_it_was_opaque_or_not() {
        let opaque = Picture {
            width: 3,
            height: 2,
            rgba: [10, 20, 30, 255].repeat(6),
        };
        let bytes = png(&opaque);
        assert_eq!(read_png(&bytes), Some(opaque.clone()), "stored as RGB, read back as RGBA");
        let clear = Picture {
            width: 3,
            height: 2,
            rgba: [10, 20, 30, 128].repeat(6),
        };
        assert_eq!(read_png(&png(&clear)), Some(clear));
    }
}
