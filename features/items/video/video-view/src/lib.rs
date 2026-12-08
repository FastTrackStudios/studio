//! The video panel: the picture showing now, filling the panel at its own
//! aspect, black around it.
//!
//! A host (the app's window, the view bench) works out the [`Picture`] at
//! each display refresh (the engine's frame in effect at the clock frame
//! being heard: `video_outlet`'s rule) and sets the panel's signal only
//! when it's a different frame, so the panel redraws at most once per
//! picture. A picture is drawn as a PNG in an SVG `image`: Blitz draws
//! SVG, and a picture changes as a whole.

use std::rc::Rc;

use dioxus::prelude::*;
use video::{FrameHandle, FramePool};

/// A picture to show: which frame it is, and its pixels as a PNG `data:` URL.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// What its writer said it is (a source frame's index).
    pub index: u64,
    /// The pool frame it was read from.
    pub frame: FrameHandle,
    pub width: u32,
    pub height: u32,
    pub url: Rc<str>,
}

/// The frame `frame` of `pool` as a picture, if it's still that frame.
pub fn picture_of(pool: &FramePool, frame: FrameHandle) -> Option<Picture> {
    let (width, height) = pool.size();
    let mut pixels = vec![0u32; width as usize * height as usize];
    let index = pool.read(frame, |read| {
        read.copy_to(&mut pixels);
        read.index
    })?;
    let mut rgba = Vec::with_capacity(pixels.len() * 4);
    for pixel in pixels {
        rgba.extend_from_slice(&pixel.to_be_bytes());
    }
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&rgba).ok()?;
    }
    Some(Picture {
        index,
        frame,
        width,
        height,
        url: format!("data:image/png;base64,{}", base64(&png)).into(),
    })
}

/// Standard base64, padded.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for (k, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(if k <= chunk.len() {
                ALPHABET[(n >> shift) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    out
}

/// The panel. `picture` is what shows: none draws black.
#[component]
pub fn VideoPanel(picture: ReadSignal<Option<Picture>>) -> Element {
    let shown = picture();
    let index = shown.as_ref().map_or_else(String::new, |picture| picture.index.to_string());
    rsx! {
        div {
            "data-video": "panel",
            "data-video-frame": "{index}",
            style: "position:relative; width:100%; height:100%; min-width:0; min-height:0; background:#000; overflow:hidden;",
            if let Some(picture) = shown {
                svg {
                    style: "position:absolute; left:0; top:0; width:100%; height:100%; display:block;",
                    view_box: "0 0 {picture.width} {picture.height}",
                    preserve_aspect_ratio: "xMidYMid meet",
                    xmlns: "http://www.w3.org/2000/svg",
                    image {
                        href: "{picture.url}",
                        x: "0",
                        y: "0",
                        width: "{picture.width}",
                        height: "{picture.height}",
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_the_standard_alphabet_padded() {
        assert_eq!(
            [base64(b""), base64(b"f"), base64(b"fo"), base64(b"foo"), base64(b"foob")],
            ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]
        );
    }

    #[test]
    fn a_frame_becomes_a_png_picture_and_a_gone_one_none() {
        let pool = FramePool::new(1, 4, 2);
        let writing = pool.take().unwrap();
        writing.fill(video::rgba(10, 20, 30, 255));
        let frame = writing.finish(9);
        let picture = picture_of(&pool, frame).expect("a picture");
        assert_eq!((picture.index, picture.width, picture.height), (9, 4, 2));
        assert!(picture.url.starts_with("data:image/png;base64,iVBORw0KGgo"), "a PNG");
        pool.release(frame);
        pool.take().unwrap().finish(10);
        assert_eq!(picture_of(&pool, frame), None);
    }
}
