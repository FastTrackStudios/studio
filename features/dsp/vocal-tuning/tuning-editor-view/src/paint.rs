//! The painting, as functions of what's drawn and where it's looked at from:
//! onto any canvas of Frame's.

use std::rc::Rc;

use audio_editor_canvas::beats;
use frame::theme::runtime::Canvas;
use kurbo::{Affine, BezPath, Rect, Shape as _, Stroke};
use peniko::{Brush, Color, Fill};
use tempo_map::TempoMap;
use tuning_editor::{Blob, Camera, Picked, Take};
use vocal_tuning::{Scale, note_name};

/// How wide the keys down the left are.
pub const KEYS: f64 = 52.0;
/// Half a blob's height where the voice is quietest, and what the loudest
/// adds, in semitones.
const THIN: f64 = 0.13;
const LOUD: f64 = 0.33;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inks {
    /// Where nothing plays.
    pub ground: Color,
    /// A row of the scale, and one outside it.
    pub row: Color,
    pub outside: Color,
    pub rule: Color,
    pub bar: Color,
    pub text: Color,
    pub text_dim: Color,
    pub accent: Color,
    pub caution: Color,
    /// The voice's track's.
    pub voice: Color,
}

/// What's drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    pub inks: Inks,
    pub tempo: Rc<TempoMap>,
    /// The arrangement's grid, quarter notes a line; none, by the zoom.
    pub grid: Option<f64>,
    pub scale: Scale,
    pub takes: Rc<Vec<Take>>,
    /// Each take's pitch curve as its notes ask for it.
    pub asked: Vec<Rc<Vec<f32>>>,
    pub blobs: Rc<Vec<Blob>>,
    pub picked: Picked,
}

fn fill(canvas: &mut dyn Canvas, at: Affine, color: Color, shape: &BezPath) {
    canvas.fill(at, Fill::NonZero, &Brush::Solid(color), None, shape);
}

fn line(canvas: &mut dyn Canvas, at: Affine, wide: f64, color: Color, shape: &BezPath) {
    canvas.stroke(at, &Stroke::new(wide), &Brush::Solid(color), shape);
}

fn add(path: &mut BezPath, rect: Rect) {
    path.extend(rect.path_elements(0.1));
}

/// The semitones on screen, from the lowest.
fn rows(camera: &Camera, height: f64) -> std::ops::RangeInclusive<i32> {
    (camera.pitch_at(height) - 0.5).floor().max(0.0) as i32..=(camera.pitch_at(0.0) + 0.5).ceil().min(127.0) as i32
}

fn row_of(camera: &Camera, note: i32) -> (f64, f64) {
    let middle = camera.y_of(f64::from(note));
    (middle - camera.row / 2.0, middle + camera.row / 2.0)
}

/// `score` where `camera` looks, in a box `size`: how many notes were drawn.
pub fn paint(score: &Score, camera: &Camera, (width, height): (f64, f64), at: Affine, canvas: &mut dyn Canvas) -> usize {
    let whole = Rect::new(0.0, 0.0, width, height);
    canvas.push_clip(at, &whole.to_path(0.1));
    fill(canvas, at, score.inks.ground, &whole.to_path(0.1));
    grid(score, camera, (width, height), at, canvas);
    let (from, to) = camera.shown_in(width);
    let shown: Vec<&Blob> = score.blobs.iter().filter(|blob| blob.to > from && blob.from < to).collect();
    for blob in &shown {
        note(score, blob, camera, width, at, canvas);
    }
    canvas.pop();
    shown.len()
}

trait Shown {
    fn shown_in(&self, width: f64) -> (f64, f64);
}

impl Shown for Camera {
    /// The seconds a box `width` wide shows.
    fn shown_in(&self, width: f64) -> (f64, f64) {
        (self.from, self.time_at(width))
    }
}

/// The scale's rows where the takes play, the lines between them, the bars.
fn grid(score: &Score, camera: &Camera, (width, height): (f64, f64), at: Affine, canvas: &mut dyn Canvas) {
    let inks = &score.inks;
    let (mut inside, mut outside, mut lines) = (BezPath::new(), BezPath::new(), BezPath::new());
    for take in score.takes.iter() {
        let (x0, x1) = (camera.x_of(take.from).max(0.0), camera.x_of(take.to).min(width));
        if x1 <= x0 {
            continue;
        }
        for note in rows(camera, height) {
            let (top, foot) = row_of(camera, note);
            add(
                if score.scale.has(note) { &mut inside } else { &mut outside },
                Rect::new(x0, top, x1, foot),
            );
        }
    }
    for note in rows(camera, height) {
        let (_, foot) = row_of(camera, note);
        add(&mut lines, Rect::new(0.0, foot.round(), width, foot.round() + 1.0));
    }
    fill(canvas, at, inks.outside, &outside);
    fill(canvas, at, inks.row, &inside);
    fill(canvas, at, inks.rule.multiply_alpha(0.5), &lines);
    let looking = audio_editor::Camera {
        from: camera.from,
        zoom: camera.zoom,
        top: 0.0,
        lane: 1.0,
        gain: 1.0,
    };
    let (mut bars, mut small, mut fine) = (BezPath::new(), BezPath::new(), BezPath::new());
    for line in crate::grid::lines(&score.tempo, score.grid, camera.zoom, camera.shown_in(width)) {
        let x = camera.x_of(line).round();
        if (0.0..=width).contains(&x) {
            add(&mut fine, Rect::new(x, 0.0, x + 1.0, height));
        }
    }
    for beat in beats(&score.tempo, &looking, width, 48.0) {
        let x = camera.x_of(beat.at).round();
        if (0.0..=width).contains(&x) {
            add(
                if beat.bar.is_some() { &mut bars } else { &mut small },
                Rect::new(x, 0.0, x + 1.0, height),
            );
        }
    }
    fill(canvas, at, inks.rule.multiply_alpha(0.5), &fine);
    fill(canvas, at, inks.rule, &small);
    fill(canvas, at, inks.bar, &bars);
}

/// One note: its loudness as a blob about its pitch, where it was sung if
/// it has moved, the pitch as it plays through it, its name.
fn note(score: &Score, blob: &Blob, camera: &Camera, width: f64, at: Affine, canvas: &mut dyn Canvas) {
    let inks = &score.inks;
    let take = &score.takes[blob.take];
    let held = &blob.note;
    let picked = score.picked.contains(&blob.key);
    let bypassed = take.tuning.as_ref().is_some_and(|tuning| tuning.bypass);
    let pitch = if bypassed { held.sung } else { held.pitch() };
    let (x0, x1) = (camera.x_of(blob.from), camera.x_of(blob.to));
    let middle = camera.y_of(pitch);

    // Where each moment of it as sung is drawn: it may play longer, or
    // elsewhere.
    let (from, to) = if bypassed { (held.start, held.end) } else { held.plays() };
    let x_of = |second: f64| camera.x_of(take.plays_at(from + (to - from) * (second - held.start) / held.seconds()));
    let sung = take.sung.as_deref();
    let points = sung.map(|sung| sung.points(held.start, held.end)).unwrap_or_default();
    // No finer than half a pixel.
    let step = sung.map_or(1, |sung| ((0.5 / (sung.hop * camera.zoom)) as usize).max(1));
    let moments: Vec<(f64, usize)> = sung.map_or(Vec::new(), |sung| {
        points
            .clone()
            .step_by(step)
            .map(|n| (x_of(n as f64 * sung.hop), n))
            .filter(|(x, _)| *x >= x0.max(0.0) - 2.0 && *x <= x1.min(width) + 2.0)
            .collect()
    });

    let half = |level: f64| (THIN + LOUD * level) * camera.row;
    let mut body = BezPath::new();
    match (sung, moments.len() > 2) {
        (Some(sung), true) => {
            let loud = |n: usize| {
                let end = (n + step).min(sung.level.len());
                half(sung.level[n..end].iter().copied().fold(0.0, f32::max).into())
            };
            body.move_to((moments[0].0, middle));
            moments.iter().for_each(|(x, n)| body.line_to((*x, middle - loud(*n))));
            body.line_to((moments[moments.len() - 1].0, middle));
            moments.iter().rev().for_each(|(x, n)| body.line_to((*x, middle + loud(*n))));
            body.close_path();
        }
        // Until its curve is here, as loud as any.
        _ => {
            body = Rect::new(x0, middle - half(0.5), x1.max(x0 + 1.0), middle + half(0.5))
                .to_rounded_rect(3.0)
                .to_path(0.1)
        }
    }
    let doubtful = blob.doubt.is_some();
    let ink = if bypassed { inks.text_dim } else { inks.voice };
    fill(
        canvas,
        at,
        ink.multiply_alpha(if picked {
            0.95
        } else if doubtful {
            0.32
        } else {
            0.66
        }),
        &body,
    );
    if picked {
        line(canvas, at, 1.5, inks.text, &body);
    } else if doubtful {
        line(canvas, at, 1.25, inks.caution, &body);
    }

    if (pitch - held.sung).abs() * camera.row >= 2.0 {
        let y = camera.y_of(held.sung);
        let mut was = BezPath::new();
        add(&mut was, Rect::new(x0, y - 0.75, x1, y + 0.75));
        fill(canvas, at, inks.text_dim.multiply_alpha(0.7), &was);
    }
    let curve: Option<&[f32]> = match score.asked.get(blob.take) {
        Some(asked) if !bypassed => Some(asked),
        _ => sung.map(|sung| &sung.pitch[..]),
    };
    if let Some(curve) = curve {
        let mut path = BezPath::new();
        let mut begun = false;
        for (x, n) in &moments {
            let pitch = curve.get(*n).copied().unwrap_or(f32::NAN);
            if pitch.is_nan() {
                begun = false;
                continue;
            }
            let point = (*x, camera.y_of(pitch.into()));
            if begun {
                path.line_to(point)
            } else {
                path.move_to(point)
            }
            begun = true;
        }
        line(canvas, at, 1.25, inks.text.multiply_alpha(if picked { 1.0 } else { 0.85 }), &path);
    }

    if x1 - x0 >= 40.0 && camera.row >= 11.0 {
        let color = if picked { inks.text } else { inks.text_dim };
        let top = middle - half(1.0) - 14.0;
        theme::pages::text(
            canvas,
            at,
            (x0.max(0.0) + 2.0, top),
            10.0,
            color,
            &tuning_editor::gesture::said(pitch),
        );
    }
}

/// The keys down the left: black and white, the scale's named.
pub fn paint_keys(camera: &Camera, scale: Scale, inks: &Inks, (width, height): (f64, f64), at: Affine, canvas: &mut dyn Canvas) {
    let whole = Rect::new(0.0, 0.0, width, height).to_path(0.1);
    canvas.push_clip(at, &whole);
    fill(canvas, at, inks.row, &whole);
    let (mut black, mut lines, mut root) = (BezPath::new(), BezPath::new(), BezPath::new());
    for note in rows(camera, height) {
        let (top, foot) = row_of(camera, note);
        if [1, 3, 6, 8, 10].contains(&note.rem_euclid(12)) {
            add(&mut black, Rect::new(0.0, top, width * 0.55, foot));
        }
        if note.rem_euclid(12) == i32::from(scale.root) && scale != Scale::CHROMATIC {
            add(&mut root, Rect::new(width - 3.0, top + 1.0, width, foot - 1.0));
        }
        add(&mut lines, Rect::new(0.0, foot.round(), width, foot.round() + 1.0));
    }
    fill(canvas, at, inks.ground, &black);
    fill(canvas, at, inks.rule.multiply_alpha(0.7), &lines);
    fill(canvas, at, inks.accent, &root);
    for note in rows(camera, height) {
        let named = if camera.row >= 12.0 {
            scale.has(note)
        } else {
            note.rem_euclid(12) == 0
        };
        if named {
            let color = if note.rem_euclid(12) == i32::from(scale.root) {
                inks.text
            } else {
                inks.text_dim
            };
            theme::pages::text(
                canvas,
                at,
                (width - 24.0, camera.y_of(f64::from(note)) - 6.5),
                10.0,
                color,
                &note_name(note),
            );
        }
    }
    canvas.pop();
}
