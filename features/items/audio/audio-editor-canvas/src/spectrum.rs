//! A recording's frequencies under or instead of its waveform: its tiles
//! coloured once each, laid where they're heard.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use audio_editor::{Camera, Drawn, SpectralRange};
use frame::theme::runtime::Canvas;
use kurbo::{Affine, Rect, Shape as _};
use peniko::{Blob, Brush, Color, Fill, ImageAlphaType, ImageBrush, ImageData, ImageFormat, ImageQuality};
use spectrum_dsp::{COLUMNS, Scale, Tile};

use crate::sheet::{Inks, Piece};

/// A picture's rows: as many as a tall lane has on a small screen.
const ROWS: usize = 256;
/// Pictures kept: 256 KB each.
const KEPT: usize = 384;

/// A recording's spectrum, as far as it's been measured.
pub trait Spectra {
    /// What it's drawn from, as a number.
    fn key(&self) -> u64;

    /// Its own rate, Hz, and how long it is, s; none until that's known.
    fn length(&self) -> Option<(u32, f64)>;

    /// Tile `n` of `level`; `None` while it's on its way, or past its end.
    fn tile(&self, level: u32, n: u64) -> Option<Tile>;
}

/// A stretch of an item that plays its recording at one speed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    /// Project seconds.
    pub from: f64,
    pub to: f64,
    /// The second of the recording heard at `from`, and how many of them
    /// pass in one: under nothing, backwards.
    pub heard_from: f64,
    pub rate: f64,
}

/// An item's spectrum: what it's of, and how it's played.
#[derive(Clone)]
pub struct Heard {
    pub of: Rc<dyn Spectra>,
    pub runs: Rc<[Run]>,
    /// It starts again where it ends.
    pub looped: bool,
}

/// What of the spectrum is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Spectral {
    pub drawn: Drawn,
    pub range: SpectralRange,
}

impl Spectral {
    #[must_use]
    pub fn scale(&self) -> Scale {
        Scale {
            low: self.range.low_hz,
            high: self.range.high_hz,
        }
    }
}

/// Whose, which tile, and how it's coloured.
type Place = (u64, u32, u64, u64);

/// The pictures made so far.
#[derive(Default)]
pub(crate) struct Pictures(HashMap<Place, ImageData>);

impl Pictures {
    /// `piece`'s spectrum, in a lane `tall` pixels high at `at`.
    pub(crate) fn draw(
        &mut self,
        piece: &Piece,
        spectral: &Spectral,
        inks: (Color, &Inks),
        camera: &Camera,
        (width, tall): (f64, f64),
        at: Affine,
        canvas: &mut dyn Canvas,
    ) {
        let Some(heard) = &piece.spectrum else { return };
        let Some((rate, length)) = heard.of.length().filter(|(rate, length)| *rate > 0 && *length > 0.0) else {
            return;
        };
        let (from, to) = camera.shown(width);
        for run in heard.runs.iter().filter(|run| run.from < to && run.to > from && run.rate != 0.0) {
            let (from, to) = (run.from.max(from), run.to.min(to));
            let level = spectrum_dsp::level_for(rate, camera.zoom / run.rate.abs());
            let column = spectrum_dsp::column_seconds(rate, level);
            let tile = column * COLUMNS as f64;
            let (a, b) = (run.heard(from), run.heard(to));
            let (first, last) = (a.min(b), a.max(b));
            let laps = if heard.looped {
                (first / length).floor() as i64..=(last / length).floor() as i64
            } else {
                0..=0
            };
            for lap in laps {
                let start = lap as f64 * length;
                let (first, last) = ((first - start).max(0.0), (last - start).min(length));
                if last <= first {
                    continue;
                }
                for n in (first / tile).floor() as u64..=(last / tile).floor() as u64 {
                    let Some(image) = self.of(heard.of.as_ref(), rate, level, n, spectral, inks) else {
                        continue;
                    };
                    let begins = n as f64 * tile;
                    let x_of = |second: f64| camera.x_of(run.from + (second + start - run.heard_from) / run.rate);
                    let (x, end) = (x_of(begins), x_of(begins + tile));
                    // To whole pixels: two tiles sharing one would each half cover it.
                    let (left, right) = (x_of(begins.max(first)).round(), x_of((begins + tile).min(last)).round());
                    let part = Rect::new(left.min(right), 0.0, left.max(right), tall);
                    // Backwards, its first column is the furthest right.
                    let laid = Affine::new([(end - x) / COLUMNS as f64, 0.0, 0.0, tall / ROWS as f64, x, 0.0]);
                    let brush = ImageBrush::new(image).with_quality(ImageQuality::Medium);
                    canvas.fill(at, Fill::NonZero, &Brush::Image(brush), Some(laid), &part.to_path(0.1));
                }
            }
        }
    }

    fn of(&mut self, of: &dyn Spectra, rate: u32, level: u32, n: u64, spectral: &Spectral, inks: (Color, &Inks)) -> Option<ImageData> {
        let place = (of.key(), level, n, coloured(spectral, inks));
        if let Some(image) = self.0.get(&place) {
            return Some(image.clone());
        }
        let image = picture(&of.tile(level, n)?, rate, spectral, inks);
        if self.0.len() >= KEPT {
            self.0.clear();
        }
        self.0.insert(place, image.clone());
        Some(image)
    }
}

impl Run {
    /// The second of the recording heard at `at`.
    #[must_use]
    pub fn heard(&self, at: f64) -> f64 {
        self.heard_from + (at - self.from) * self.rate
    }
}

fn coloured(spectral: &Spectral, (ink, inks): (Color, &Inks)) -> u64 {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    let SpectralRange { low_hz, high_hz, floor_db } = spectral.range;
    [low_hz, high_hz, floor_db].map(f64::to_bits).hash(&mut hasher);
    for color in [ink, inks.text] {
        color.to_rgba8().to_u8_array().hash(&mut hasher);
    }
    hasher.finish()
}

/// What each level is drawn in: from nothing at the floor through the lane's
/// own colour to the theme's brightest.
fn palette(floor: f32, (ink, inks): (Color, &Inks)) -> [[u8; 4]; 256] {
    let (ink, bright) = (ink.to_rgba8(), inks.text.to_rgba8());
    let mix = |a: u8, b: u8, way: f32| (f32::from(a) + (f32::from(b) - f32::from(a)) * way).round() as u8;
    std::array::from_fn(|level| {
        let Some(db) = spectrum_dsp::db(level as u8) else { return [0; 4] };
        let loud = ((db - floor) / -floor).clamp(0.0, 1.0);
        // The upper half goes from the colour to the brightest.
        let way = ((loud - 0.5) * 2.0).max(0.0);
        let alpha = (loud * 2.0).min(1.0) * f32::from(ink.a) / 255.0;
        [
            mix(ink.r, bright.r, way),
            mix(ink.g, bright.g, way),
            mix(ink.b, bright.b, way),
            (alpha * 255.0).round() as u8,
        ]
    })
}

pub(crate) fn picture(tile: &Tile, rate: u32, spectral: &Spectral, inks: (Color, &Inks)) -> ImageData {
    let palette = palette(spectral.range.floor_db as f32, inks);
    let rows = spectral.scale().rows(rate, ROWS);
    let mut pixels = vec![0_u8; COLUMNS * ROWS * 4];
    for x in 0..COLUMNS {
        let column = tile.column(x);
        for (y, row) in rows.iter().enumerate() {
            let to = (y * COLUMNS + x) * 4;
            pixels[to..to + 4].copy_from_slice(&palette[usize::from(row.of(column))]);
        }
    }
    ImageData {
        data: Blob::new(Arc::new(pixels)),
        format: ImageFormat::Rgba8,
        alpha_type: ImageAlphaType::Alpha,
        width: COLUMNS as u32,
        height: ROWS as u32,
    }
}
