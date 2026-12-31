//! The painting, as functions of what's drawn and where it's looked at
//! from: onto any canvas of Frame's.

use audio_editor::{Camera, Drawn};
use frame::theme::runtime::Canvas;
use kurbo::{Affine, BezPath, Point, Rect, Shape as _, Stroke};
use peniko::{Brush, Color, Fill};
use tempo_map::{BarPosition, TempoMap};
use time::{Beats, Seconds};

use crate::sheet::{Hit, Inks, Lane, Live, Marked, Move, Piece, Sheet, Standing};
use crate::trace::{Traces, level_for, step_of};

/// The ruler's height: bars over seconds.
pub const RULER: f64 = 34.0;
/// A hit row's, one a class.
pub const HIT_ROW: f64 = 20.0;

/// How far down the lanes begin, over `classes` hit rows.
#[must_use]
pub fn head_height(classes: usize) -> f64 {
    RULER + classes as f64 * HIT_ROW
}

/// What a frame did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Painted {
    pub pieces: usize,
    pub hits: usize,
    /// Columns read from peaks or samples, not kept from before.
    pub read: usize,
}

fn fill(canvas: &mut dyn Canvas, at: Affine, color: Color, shape: &BezPath) {
    canvas.fill(at, Fill::NonZero, &Brush::Solid(color), None, shape);
}

fn rect(canvas: &mut dyn Canvas, at: Affine, color: Color, rect: Rect) {
    fill(canvas, at, color, &rect.to_path(0.1));
}

/// A rectangle added to a path: many drawn as one shape.
fn add(path: &mut BezPath, rect: Rect) {
    path.extend(rect.path_elements(0.1));
}

/// `sheet` where `camera` looks, in a box `size`, `at` its place and scale.
pub fn paint(sheet: &Sheet, camera: &Camera, traces: &mut Traces, size: (f64, f64), at: Affine, canvas: &mut dyn Canvas) -> Painted {
    let (width, height) = size;
    let head = head_height(sheet.classes.len());
    let inks = &sheet.inks;
    let mut painted = Painted::default();
    rect(canvas, at, inks.ground, Rect::new(0.0, 0.0, width, height));

    let lanes = Rect::new(0.0, head, width, height.max(head));
    canvas.push_clip(at, &lanes.to_path(0.1));
    let lanes_at = at * Affine::translate((0.0, head));
    let deep = lanes.height();
    let on_screen: Vec<(usize, &Lane)> = sheet
        .lanes
        .iter()
        .enumerate()
        .filter(|(n, _)| camera.y_of(*n) < deep && camera.y_of(n + 1) > 0.0)
        .collect();
    let mut grounds = BezPath::new();
    for (n, _) in &on_screen {
        let y = camera.y_of(*n);
        add(&mut grounds, Rect::new(0.0, y, width, y + camera.lane - 1.0));
    }
    fill(canvas, lanes_at, inks.lane, &grounds);
    grid(sheet, camera, (width, deep), lanes_at, canvas);
    for (n, lane) in &on_screen {
        painted.pieces += pieces(lane, sheet, camera, traces, (width, camera.y_of(*n)), lanes_at, canvas);
    }
    painted.hits = hit_lines(sheet, camera, (width, deep), lanes_at, canvas);
    moves(sheet, camera, (width, deep), lanes_at, canvas);
    canvas.pop();

    rect(canvas, at, inks.head, Rect::new(0.0, 0.0, width, head));
    ruler(sheet, camera, width, at, canvas);
    hit_rows(sheet, camera, width, at, canvas);
    painted.read = traces.take_read();
    painted
}

/// Where each bar or beat on screen starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beat {
    pub at: f64,
    /// Its number when it starts a bar.
    pub bar: Option<i32>,
}

/// The bars (every 1, 2, 4… so labels have `least` pixels) and, where
/// there's room, the beats between them.
#[must_use]
pub fn beats(tempo: &TempoMap, camera: &Camera, width: f64, least: f64) -> Vec<Beat> {
    let (from, to) = camera.shown(width);
    let first = tempo.bar_at(Seconds(from.max(0.0)));
    let start_of = |bar: i32| {
        tempo
            .seconds_at_bar(BarPosition {
                bar,
                beat: 1,
                fraction: 0.0,
            })
            .0
    };
    let bar_px = ((start_of(first.bar + 1) - start_of(first.bar)) * camera.zoom).max(1e-6);
    let mut every = 1i32;
    while f64::from(every) * bar_px < least && every < 1 << 20 {
        every *= 2;
    }
    let mut out = Vec::new();
    let mut bar = (first.bar - 1).div_euclid(every) * every + 1;
    loop {
        let at = start_of(bar);
        if at > to {
            return out;
        }
        out.push(Beat { at, bar: Some(bar) });
        let count = tempo.signature_at(Seconds(at)).numerator.max(1);
        if every == 1 && bar_px / f64::from(count) >= 14.0 {
            for beat in 2..=count as i32 {
                out.push(Beat {
                    at: tempo.seconds_at_bar(BarPosition { bar, beat, fraction: 0.0 }).0,
                    bar: None,
                });
            }
        }
        bar += every;
    }
}

/// The bars, beats and grid lines behind the waveforms.
fn grid(sheet: &Sheet, camera: &Camera, (width, height): (f64, f64), at: Affine, canvas: &mut dyn Canvas) {
    let (mut bars, mut lines) = (BezPath::new(), BezPath::new());
    let line = |path: &mut BezPath, second: f64| {
        let x = camera.x_of(second).round();
        if x >= 0.0 && x <= width {
            add(path, Rect::new(x, 0.0, x + 1.0, height));
        }
    };
    for beat in beats(&sheet.tempo, camera, width, 48.0) {
        line(if beat.bar.is_some() { &mut bars } else { &mut lines }, beat.at);
    }
    if let Some(step) = sheet.grid.filter(|step| *step > 0.0) {
        let (from, to) = camera.shown(width);
        let (first, last) = (
            sheet.tempo.beats_at(Seconds(from.max(0.0))).0,
            sheet.tempo.beats_at(Seconds(to.max(0.0))).0,
        );
        if (last - first) / step * 10.0 <= width {
            let mut n = (first / step).floor();
            while n * step <= last {
                line(&mut lines, sheet.tempo.seconds_at(Beats(n * step)).0);
                n += 1.0;
            }
        }
    }
    fill(canvas, at, sheet.inks.rule, &lines);
    fill(canvas, at, sheet.inks.bar, &bars);
}

/// How much bigger `lane` is drawn than it is: a quiet mic's hits as tall
/// as a loud one's. All its recordings count, on screen or not, so a scroll
/// or a cut never changes it.
pub(crate) fn fit(lane: &Lane, traces: &mut Traces) -> f64 {
    let loudest = lane
        .pieces
        .iter()
        .filter_map(|piece| Some(f64::from(traces.loudness(piece.trace.as_deref()?)?) * piece.gain.abs()))
        .fold(0.0, f64::max);
    // Under -70 dB there's nothing to see but noise.
    if loudest > 3e-4 { (0.85 / loudest).clamp(0.5, 100.0) } else { 1.0 }
}

/// A lane's pieces on screen: their grounds, waveforms, fades and edges.
fn pieces(
    lane: &Lane,
    sheet: &Sheet,
    camera: &Camera,
    traces: &mut Traces,
    (width, y): (f64, f64),
    at: Affine,
    canvas: &mut dyn Canvas,
) -> usize {
    let (from, to) = camera.shown(width);
    let tall = camera.lane - 1.0;
    let first = lane.pieces.partition_point(|piece| piece.to <= from).saturating_sub(1);
    let shown: Vec<&Piece> = lane.pieces[first..]
        .iter()
        .take_while(|piece| piece.from < to)
        .filter(|piece| piece.to > from)
        .collect();
    let place = at * Affine::translate((0.0, y));
    let (inks, drawn) = (&sheet.inks, sheet.spectral.drawn);
    let gain = camera.gain * fit(lane, traces);
    let (mut ground, mut picked, mut quiet, mut edges, mut fades) =
        (BezPath::new(), BezPath::new(), BezPath::new(), BezPath::new(), BezPath::new());
    let (mut wave, mut line, mut still) = (BezPath::new(), BezPath::new(), BezPath::new());
    for piece in &shown {
        let (x0, x1) = (camera.x_of(piece.from), camera.x_of(piece.to));
        let body = Rect::new(x0.max(-2.0), 0.0, x1.min(width + 2.0), tall);
        add(
            if piece.muted {
                &mut quiet
            } else if piece.selected {
                &mut picked
            } else {
                &mut ground
            },
            body,
        );
        // Its start and end, a pixel each, once they're worth telling apart.
        if x1 - x0 >= 4.0 {
            add(&mut edges, Rect::new(x0.round(), 0.0, x0.round() + 1.0, tall));
            add(&mut edges, Rect::new(x1.round() - 1.0, 0.0, x1.round(), tall));
        }
        if drawn.waveform() {
            waveform(
                piece,
                camera,
                gain,
                traces,
                (width, tall),
                if piece.muted { &mut still } else { &mut wave },
                &mut line,
            );
        }
        fade_shapes(piece, camera, tall, &mut fades);
    }
    fill(canvas, place, lane.ink.multiply_alpha(0.08), &ground);
    fill(canvas, place, lane.ink.multiply_alpha(0.17), &picked);
    fill(canvas, place, lane.ink.multiply_alpha(0.05), &quiet);
    if drawn.spectrum() && tall > 2.0 {
        for piece in &shown {
            let strength = if piece.muted { 0.35 } else { 1.0 };
            let ink = lane.ink.multiply_alpha(strength);
            traces
                .pictures
                .draw(piece, &sheet.spectral, (ink, inks), camera, (width, tall), place, canvas);
        }
    }
    // Over its frequencies, in an ink that isn't theirs.
    let (over, thin) = if drawn == Drawn::Both { (inks.text, 0.45) } else { (lane.ink, 1.0) };
    // Under full strength: a hit's line in the same colour reads over it.
    fill(canvas, place, over.multiply_alpha(0.62 * thin), &wave);
    fill(canvas, place, over.multiply_alpha(0.22 * thin), &still);
    canvas.stroke(place, &Stroke::new(1.25), &Brush::Solid(over), &line);
    fill(canvas, place, Color::BLACK.multiply_alpha(0.35), &fades);
    fill(canvas, place, lane.ink.multiply_alpha(0.55), &edges);
    for piece in &shown {
        labels(piece, camera, width, tall, inks, place, canvas);
    }
    shown.len()
}

/// How loud `piece` plays `into` seconds after it starts: its gain and fades.
fn level(piece: &Piece, into: f64) -> f64 {
    let (fade_in, fade_out) = (piece.fade_in, piece.fade_out);
    let mut level = piece.gain;
    if into < fade_in.seconds {
        level *= fade_in.shape.bent(into / fade_in.seconds, fade_in.curve);
    }
    let left = piece.to - piece.from - into;
    if left < fade_out.seconds {
        level *= fade_out.shape.bent(left / fade_out.seconds, fade_out.curve);
    }
    level
}

/// `piece`'s waveform as heard, added to `body` (a shape as tall as the
/// audio goes each pixel) or, where samples are pixels apart, to `line`.
fn waveform(
    piece: &Piece,
    camera: &Camera,
    gain: f64,
    traces: &mut Traces,
    (width, tall): (f64, f64),
    body: &mut BezPath,
    line: &mut BezPath,
) {
    let Some(trace) = piece.trace.as_deref() else { return };
    let (mid, half) = (tall / 2.0, tall / 2.0 - 2.0);
    if half <= 1.0 || piece.rate <= 0.0 {
        return;
    }
    let (from, to) = camera.shown(width);
    let (from, to) = (from.max(piece.from), to.min(piece.to));
    let into_trace = |at: f64| piece.heard_from + (at - piece.from) * piece.rate;
    let pixels = camera.zoom / piece.rate;
    let column = level_for(pixels, trace.sample());
    // A column wider than two pixels is a sample: a line through them.
    let drawn_as_line = step_of(column) * pixels > 2.0;
    let mut under: Vec<Point> = Vec::new();
    let mut begun = false;
    traces.each(trace, column, (into_trace(from), into_trace(to)), |second, low, high| {
        let at = (piece.from + (second - piece.heard_from) / piece.rate).clamp(piece.from, piece.to);
        let scale = level(piece, at - piece.from) * gain * half;
        let y = |value: f32| mid - (f64::from(value) * scale).clamp(-half, half);
        let x = camera.x_of(at);
        let path = if drawn_as_line { &mut *line } else { &mut *body };
        let point = if drawn_as_line {
            Point::new(x, y(high))
        } else {
            Point::new(x, y(high).min(y((low + high) / 2.0) - 0.5))
        };
        if begun {
            path.line_to(point);
        } else {
            path.move_to(point);
            begun = true;
        }
        if !drawn_as_line {
            under.push(Point::new(x, y(low).max(y((low + high) / 2.0) + 0.5)));
        }
    });
    if !under.is_empty() {
        for point in under.into_iter().rev() {
            body.line_to(point);
        }
        body.close_path();
    }
}

/// What each fade takes away, as shapes over the corners.
fn fade_shapes(piece: &Piece, camera: &Camera, tall: f64, into: &mut BezPath) {
    let mut corner = |edge: f64, inwards: f64, fade: item::Fade| {
        let wide = fade.seconds * camera.zoom;
        if wide < 3.0 {
            return;
        }
        into.move_to((edge, 0.0));
        into.line_to((edge, tall));
        for step in 1..=12 {
            let x = f64::from(step) / 12.0;
            into.line_to((edge + inwards * wide * x, tall * (1.0 - fade.shape.bent(x, fade.curve))));
        }
        into.close_path();
    };
    corner(camera.x_of(piece.from), 1.0, piece.fade_in);
    corner(camera.x_of(piece.to), -1.0, piece.fade_out);
}

/// How far a stretched piece is stretched, when there's room to say it.
/// Local bounds of a selected clip's FX button, shared with hit testing.
/// Keep the trim handles and the stretch label clear.
pub fn fx_badge(camera: &Camera, width: f64, from: f64, to: f64) -> Option<(f64, f64, f64, f64)> {
    let (left, right) = (camera.x_of(from).max(0.), camera.x_of(to).min(width));
    (right - left >= 56. && camera.lane >= 36.).then_some((left + 10., 4., left + 44., 28.))
}

fn labels(piece: &Piece, camera: &Camera, width: f64, tall: f64, inks: &Inks, at: Affine, canvas: &mut dyn Canvas) {
    if piece.selected
        && let Some((x, y, right, bottom)) = fx_badge(camera, width, piece.from, piece.to)
    {
        rect(canvas, at, inks.accent, Rect::new(x, y, right, bottom));
        theme::pages::text(canvas, at, (x + 8., y + 4.), 12., inks.ground, "FX");
    }
    let Some(rate) = piece.stretched else { return };
    let (x0, x1) = (camera.x_of(piece.from).max(0.0), camera.x_of(piece.to).min(width));
    if x1 - x0 >= 44.0 && tall >= 28.0 {
        theme::pages::text(
            canvas,
            at,
            (x0 + 5.0, tall - 15.0),
            10.0,
            inks.text,
            &format!("{:.0} %", rate * 100.0),
        );
    }
}

/// The hits on screen: those from `from` to `to`.
fn between<T>(list: &[T], at: impl Fn(&T) -> f64, (from, to): (f64, f64)) -> &[T] {
    let first = list.partition_point(|one| at(one) < from);
    let last = list.partition_point(|one| at(one) <= to);
    &list[first..last.max(first)]
}

/// How strong a hit's line is by how sure it is.
fn strength(hit: &Hit) -> f32 {
    match hit.standing {
        Standing::Found => 0.75,
        Standing::Locked => 1.0,
        Standing::Unsure => 0.45,
        Standing::Ghost => 0.35,
    }
}

/// Every hit a line through all the lanes: faint across them, strong on
/// the ones its class is heard on; dashed when it isn't sure.
fn hit_lines(sheet: &Sheet, camera: &Camera, (width, height): (f64, f64), at: Affine, canvas: &mut dyn Canvas) -> usize {
    let hits = between(&sheet.hits, |hit| hit.at, camera.shown(width));
    // Lines nearer than a few pixels say nothing apart: fainter together.
    let crowd = (width / (hits.len().max(1) as f64) / 6.0).clamp(0.12, 1.0) as f32;
    for (n, class) in sheet.classes.iter().enumerate() {
        for standing in [Standing::Ghost, Standing::Unsure, Standing::Found, Standing::Locked] {
            // Those picked in the text's ink, the rest in the drum's.
            let mut plain = (BezPath::new(), BezPath::new());
            let mut picked = (BezPath::new(), BezPath::new());
            let mut ink = 0.0;
            for hit in hits.iter().filter(|hit| hit.class == n && hit.standing == standing) {
                let x = camera.x_of(hit.at).round();
                ink = strength(hit);
                let (faint, strong) = if hit.selected { &mut picked } else { &mut plain };
                add(faint, Rect::new(x, 0.0, x + 1.0, height));
                for lane in &class.lanes {
                    let y = camera.y_of(*lane);
                    if y > height || y + camera.lane < 0.0 {
                        continue;
                    }
                    if standing == Standing::Unsure {
                        let mut dash = y;
                        while dash < y + camera.lane - 1.0 {
                            add(strong, Rect::new(x, dash, x + 2.0, (dash + 5.0).min(y + camera.lane - 1.0)));
                            dash += 9.0;
                        }
                    } else {
                        add(
                            strong,
                            Rect::new(
                                x,
                                y,
                                x + if standing == Standing::Locked { 2.0 } else { 1.5 },
                                y + camera.lane - 1.0,
                            ),
                        );
                    }
                }
            }
            fill(canvas, at, class.ink.multiply_alpha(0.28 * ink * crowd), &plain.0);
            fill(canvas, at, class.ink.multiply_alpha(ink * crowd.max(0.35)), &plain.1);
            fill(canvas, at, sheet.inks.text.multiply_alpha(0.55 * crowd), &picked.0);
            fill(canvas, at, sheet.inks.text.multiply_alpha(crowd.max(0.6)), &picked.1);
        }
    }
    hits.len()
}

/// A quantise's moves, on the drum's own lanes: a bright line where each hit
/// would play, and the way there from where it plays now.
fn moves(sheet: &Sheet, camera: &Camera, (width, height): (f64, f64), at: Affine, canvas: &mut dyn Canvas) {
    let (from, to) = camera.shown(width);
    let shown: Vec<&Move> = sheet
        .moves
        .iter()
        .filter(|m| m.from.max(m.to) >= from && m.from.min(m.to) <= to)
        .collect();
    let crowd = (width / (shown.len().max(1) as f64) / 12.0).clamp(0.15, 1.0) as f32;
    for (n, class) in sheet.classes.iter().enumerate() {
        let (mut targets, mut ways) = (BezPath::new(), BezPath::new());
        for m in shown.iter().filter(|m| m.class == n) {
            let (a, b) = (camera.x_of(m.from).round(), camera.x_of(m.to).round());
            for y in class
                .lanes
                .iter()
                .map(|lane| camera.y_of(*lane))
                .filter(|y| *y < height && *y + camera.lane > 0.0)
            {
                let deep = y + camera.lane - 1.0;
                add(&mut targets, Rect::new(b, y, b + 1.5, deep));
                add(&mut ways, Rect::new(a.min(b), y, a.max(b), deep));
            }
        }
        fill(canvas, at, class.ink.multiply_alpha(0.22 * crowd), &ways);
        fill(canvas, at, sheet.inks.text.multiply_alpha(0.85 * crowd), &targets);
    }
}

/// The ruler: bars and beats over seconds.
fn ruler(sheet: &Sheet, camera: &Camera, width: f64, at: Affine, canvas: &mut dyn Canvas) {
    let inks = &sheet.inks;
    let half = RULER / 2.0;
    let (mut bars, mut small) = (BezPath::new(), BezPath::new());
    for beat in beats(&sheet.tempo, camera, width, 48.0) {
        let x = camera.x_of(beat.at).round();
        match beat.bar {
            Some(bar) => {
                add(&mut bars, Rect::new(x, 3.0, x + 1.0, half));
                theme::pages::text(canvas, at, (x + 4.0, 3.0), 11.0, inks.text, &bar.to_string());
            }
            None => add(&mut small, Rect::new(x, half - 5.0, x + 1.0, half)),
        }
    }
    let step = seconds_step(80.0 / camera.zoom);
    let (from, to) = camera.shown(width);
    let mut n = (from.max(0.0) / step).floor();
    while n * step <= to {
        let x = camera.x_of(n * step).round();
        add(&mut small, Rect::new(x, RULER - 5.0, x + 1.0, RULER));
        theme::pages::text(canvas, at, (x + 4.0, half + 2.0), 10.0, inks.text_dim, &clock(n * step, step));
        n += 1.0;
    }
    fill(canvas, at, inks.text_dim, &bars);
    fill(canvas, at, inks.text_dim.multiply_alpha(0.6), &small);
    rect(canvas, at, inks.bar, Rect::new(0.0, RULER - 1.0, width, RULER));
}

/// The roundest step of seconds no shorter than `least`.
pub(crate) fn seconds_step(least: f64) -> f64 {
    const LONG: [f64; 8] = [10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0];
    if least > 5.0 {
        return LONG.into_iter().find(|step| *step >= least).unwrap_or(3600.0);
    }
    let decade = 10f64.powf(least.max(1e-6).log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|n| n * decade)
        .find(|step| *step >= least * 0.999)
        .unwrap_or(10.0 * decade)
}

/// `at` as a clock, with as many decimals as `step` needs.
pub(crate) fn clock(at: f64, step: f64) -> String {
    let places = (-step.log10()).ceil().clamp(0.0, 5.0) as usize;
    let minutes = (at / 60.0 + 1e-9).floor();
    let seconds = (at - minutes * 60.0).max(0.0);
    let wide = if places == 0 { 2 } else { places + 3 };
    format!("{minutes:.0}:{seconds:0wide$.places$}")
}

/// A row a class over the lanes, each hit a mark in it.
fn hit_rows(sheet: &Sheet, camera: &Camera, width: f64, at: Affine, canvas: &mut dyn Canvas) {
    let hits = between(&sheet.hits, |hit| hit.at, camera.shown(width));
    for (n, class) in sheet.classes.iter().enumerate() {
        let y = RULER + n as f64 * HIT_ROW;
        rect(canvas, at, sheet.inks.rule, Rect::new(0.0, y + HIT_ROW - 1.0, width, y + HIT_ROW));
        let (mut full, mut hollow, mut faint, mut picked) = (BezPath::new(), BezPath::new(), BezPath::new(), BezPath::new());
        for hit in hits.iter().filter(|hit| hit.class == n) {
            let x = camera.x_of(hit.at);
            let mark = |by: f64| diamond((x, y + HIT_ROW / 2.0 - 0.5), by);
            match hit.standing {
                _ if hit.selected => picked.extend(mark(6.0)),
                Standing::Locked => add(&mut full, Rect::new(x - 3.5, y + 3.5, x + 3.5, y + HIT_ROW - 4.5)),
                Standing::Found => full.extend(mark(4.5)),
                Standing::Unsure => hollow.extend(mark(4.5)),
                Standing::Ghost => faint.extend(mark(3.0)),
            }
        }
        fill(canvas, at, class.ink, &full);
        fill(canvas, at, class.ink.multiply_alpha(0.6), &faint);
        canvas.stroke(at, &Stroke::new(1.25), &Brush::Solid(class.ink), &hollow);
        fill(canvas, at, sheet.inks.text, &picked);
    }
}

fn diamond((x, y): (f64, f64), by: f64) -> BezPath {
    let mut path = BezPath::new();
    path.move_to((x, y - by));
    path.line_to((x + by, y));
    path.line_to((x, y + by));
    path.line_to((x - by, y));
    path.close_path();
    path
}

/// How far in from a lane's edges its line stays, pixels: a point at the
/// top is all there to take hold of.
const INSET: f64 = 6.0;

/// How far down a lane `tall` pixels high a line at `height` (0 to 1) is.
#[must_use]
pub fn line_y(height: f64, tall: f64) -> f64 {
    INSET + (1.0 - height) * (tall - 2.0 * INSET).max(1.0)
}

/// The height (0 to 1) `y` pixels down a lane is at.
#[must_use]
pub fn line_height(y: f64, tall: f64) -> f64 {
    (1.0 - (y - INSET) / (tall - 2.0 * INSET).max(1.0)).clamp(0.0, 1.0)
}

/// The items' lines and points, where the sound is pinned, the comp's parts
/// of the take lanes.
fn marked(marked: &Marked, inks: &Inks, camera: &Camera, head: f64, (width, height): (f64, f64), at: Affine, canvas: &mut dyn Canvas) {
    let tall = camera.lane - 1.0;
    let top = |lane: usize| head + camera.y_of(lane);
    let shown = |lane: usize| top(lane) + tall > head && top(lane) < height;
    let across = |from: f64, to: f64| (camera.x_of(from).clamp(0.0, width), camera.x_of(to).clamp(0.0, width));
    let part = |(lane, from, to): (usize, f64, f64)| {
        let (a, b) = across(from.min(to), from.max(to));
        (b > a && shown(lane)).then(|| Rect::new(a, top(lane).max(head), b, (top(lane) + tall).min(height)))
    };
    for used in marked.used.iter().copied().filter_map(part) {
        rect(canvas, at, inks.accent.multiply_alpha(0.22), used);
        rect(canvas, at, inks.accent, Rect::new(used.x0, used.y0, used.x1, used.y0 + 2.0));
    }
    if let Some(swiped) = marked.swiped.and_then(part) {
        rect(canvas, at, inks.accent.multiply_alpha(0.4), swiped);
    }
    let (mut pins, mut flags) = (BezPath::new(), BezPath::new());
    for (lane, second) in marked.pins.iter().copied().filter(|(lane, _)| shown(*lane)) {
        let x = camera.x_of(second).round();
        if (-6.0..=width + 6.0).contains(&x) {
            add(
                &mut pins,
                Rect::new(x, top(lane).max(head), x + 1.0, (top(lane) + tall).min(height)),
            );
            if top(lane) >= head {
                flags.extend(diamond((x + 0.5, top(lane) + 7.0), 5.0));
            }
        }
    }
    fill(canvas, at, inks.accent.multiply_alpha(0.8), &pins);
    fill(canvas, at, inks.accent, &flags);
    let (from, to) = camera.shown(width);
    for ridden in marked.lines.iter().filter(|one| shown(one.lane) && one.to > from && one.from < to) {
        let y = |up: f64| (top(ridden.lane) + line_y(up, tall)).clamp(head, height);
        let mut path = BezPath::new();
        // One each side of what's shown, so the line goes off its edges.
        let first = ridden.line.partition_point(|(second, _)| *second < from).saturating_sub(1);
        let last = (ridden.line.partition_point(|(second, _)| *second <= to) + 1).min(ridden.line.len());
        for (n, (second, up)) in ridden.line[first.min(last)..last].iter().enumerate() {
            let point = Point::new(camera.x_of(*second), y(*up));
            if n == 0 {
                path.move_to(point);
            } else {
                path.line_to(point);
            }
        }
        let ink = if ridden.off { inks.text_dim } else { inks.text };
        canvas.stroke(at, &Stroke::new(3.5), &Brush::Solid(inks.ground.multiply_alpha(0.7)), &path);
        canvas.stroke(at, &Stroke::new(1.5), &Brush::Solid(ink), &path);
        let (mut points, mut picked) = (BezPath::new(), BezPath::new());
        for (second, up, is) in ridden.points.iter().filter(|(second, ..)| (from..=to).contains(second)) {
            let place = (camera.x_of(*second), y(*up));
            (if *is { &mut picked } else { &mut points }).extend(diamond(place, if *is { 6.0 } else { 5.0 }));
        }
        fill(canvas, at, ink, &points);
        fill(canvas, at, inks.accent, &picked);
    }
    if let Some((second, down, said)) = &marked.said {
        let wide = said.chars().count() as f64 * 7.0 + 12.0;
        let x = (camera.x_of(*second) + 10.0).min(width - wide).max(0.0);
        let y = (down - 26.0).clamp(head.min(height - 20.0), height - 20.0);
        rect(canvas, at, inks.head, Rect::new(x, y, x + wide, y + 18.0));
        theme::pages::text(canvas, at, (x + 6.0, y + 3.0), 11.0, inks.text, said);
    }
}

/// What moves over the lanes: the stretch auditioned, the rubber band, the
/// line under the pointer, the playhead.
pub fn paint_over(live: &Live, camera: &Camera, head: f64, (width, height): (f64, f64), at: Affine, canvas: &mut dyn Canvas) {
    let Some(inks) = &live.inks else { return };
    let across = |from: f64, to: f64| (camera.x_of(from).clamp(0.0, width), camera.x_of(to).clamp(0.0, width));
    if let Some((from, to)) = live.looped {
        let (a, b) = across(from, to);
        rect(canvas, at, inks.accent.multiply_alpha(0.7), Rect::new(a, RULER - 4.0, b, RULER));
        rect(canvas, at, inks.accent.multiply_alpha(0.06), Rect::new(a, RULER, b, height));
    }
    if let Some(band) = live.marquee {
        let (a, b) = across(band.from.min(band.to), band.from.max(band.to));
        let shape = Rect::new(a, band.top.min(band.bottom).max(RULER), b, band.top.max(band.bottom).min(height));
        rect(canvas, at, inks.accent.multiply_alpha(0.16), shape);
        canvas.stroke(at, &Stroke::new(1.0), &Brush::Solid(inks.accent), &shape.to_path(0.1));
    }
    marked(&live.marked.0, inks, camera, head, (width, height), at, canvas);
    let mut carried = BezPath::new();
    for (second, class) in &live.carried {
        let x = camera.x_of(*second);
        if (0.0..=width).contains(&x) {
            add(&mut carried, Rect::new(x.round(), head, x.round() + 2.0, height));
            carried.extend(diamond((x, RULER + (*class as f64 + 0.5) * HIT_ROW - 0.5), 6.0));
        }
    }
    fill(canvas, at, inks.accent, &carried);
    if let Some((second, lane)) = live.line {
        let x = camera.x_of(second).round();
        let (top, bottom) = lane.map_or((head, height), |lane| (head + camera.y_of(lane), head + camera.y_of(lane + 1)));
        rect(canvas, at, inks.accent, Rect::new(x, top.max(head), x + 1.0, bottom.min(height)));
    }
    let x = camera.x_of(live.playhead).round();
    if (0.0..=width).contains(&x) {
        rect(canvas, at, inks.playhead, Rect::new(x, 0.0, x + 1.5, height));
    }
}
