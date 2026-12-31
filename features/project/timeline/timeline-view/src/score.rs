//! A MIDI item as notation (#1139): its staff engraved in its page's
//! `%staff` slot once it's zoomed in far enough to read, its notes as bars
//! below that, the one faded into the other between.
//!
//! - **How far is far enough**: a staff takes 10.5 staff spaces of its row
//!   (MuseScore's: the staff's 4 and 6.5 to the next), a grand staff 32 (including ledger lines); the
//!   music reads from about 3.2 px a space, and a quarter note needs about
//!   2.5 spaces across. Both are faded over a stretch, so a zoom never pops.
//! - **Off the window thread**: each item is engraved once for each zoom
//!   bucket (an eighth of an octave of pixels a second) and row height, on
//!   two threads of its own; one a bucket away is drawn stretched rather
//!   than another asked for, and while one is made its bars stand in
//!   (never one engraved far from this zoom, stretched: its glyphs keep
//!   their shape and part). Kept for the 384 most recent.
//! - **A long item a piece at a time**: an item of more than a dozen bars
//!   (a song's chart) is engraved in pieces of eight, each from a bar
//!   before its own (its clef, key and time there, cut off), and only the
//!   pieces in view are engraved and drawn.
//! - **What plays, lit**: the noteheads the engraving published, with the
//!   time each sounds, are where the look's `score.playing` page is drawn.
//! - **What it's made of, published** ([`ScoreDetail::parts`]): its staff,
//!   the bars on it and the notes in them, each inside the other and all
//!   inside the item, where tools and other people's marks find them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash as _, Hasher as _};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use ::theme::pages::{Canvas, SlotAt};
use kurbo::{Affine, Rect, Shape as _};
use score_items::{Engraved, Geometry, Inks, Staff};
use timeline_view_model::ScorePreview;

/// Staff spaces a staff's row takes, and a grand staff's.
const ROW_SPACES: f64 = 10.5;
const GRAND_SPACES: f64 = 32.0;
/// A chord chart's row: twice a staff's, its symbols above.
const CHART_SPACES: f64 = 21.0;

/// Zoom buckets an octave.
const BUCKETS: f64 = 8.0;

/// How many engravings are kept.
const KEPT: usize = 384;

/// Bars an item may have and be engraved whole; a longer one is engraved
/// in pieces of [`PIECE`] bars.
const WHOLE: usize = 12;
const PIECE: usize = 8;

/// Which engraving: the item's content, its zoom bucket, its height (2 px),
/// which piece of it ([`FORM`] set: a chart's form for it).
type Key = (Content, i32, i32, usize);

/// What's engraved, and the inks it's in: two of one music are laid out
/// the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Content {
    music: u64,
    inks: u64,
}

/// Set in a [`Key`]'s piece: the piece of a chart engraved as its form.
// The top bit, on any width (wasm32 is 32-bit): a piece number never reaches it.
const FORM: usize = 1 << (usize::BITS - 1);

/// One piece of an item: the bars engraved (`engraved`, from a bar before
/// its own after the first) and the bars it draws (`drawn`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Piece {
    engraved: (usize, usize),
    drawn: (usize, usize),
}

/// An item of `bars` bars in pieces.
fn pieces(bars: usize) -> Vec<Piece> {
    if bars <= WHOLE {
        return vec![Piece {
            engraved: (0, bars),
            drawn: (0, bars),
        }];
    }
    (0..bars)
        .step_by(PIECE)
        .map(|start| {
            let end = (start + PIECE).min(bars);
            Piece {
                engraved: (start.saturating_sub(1), end),
                drawn: (start, end),
            }
        })
        .collect()
}

struct Job {
    staff: Arc<Staff>,
    /// A chord chart's form, not its bars (`engrave_chart_form`).
    form: bool,
    /// The bars of it engraved.
    bars: (usize, usize),
    /// Transposing parts at concert pitch.
    concert: bool,
    geometry: Geometry,
    inks: Inks,
}

#[derive(Default)]
struct State {
    done: HashMap<Key, Arc<Engraved>>,
    order: VecDeque<Key>,
    asked: Vec<(Key, Job)>,
    queued: HashSet<Key>,
    threads: usize,
}

/// The engravings made, and the threads that make them.
struct Engravings {
    state: Mutex<State>,
    work: Condvar,
    /// Counted up as each is made: what's drawn from them is drawn again.
    made: AtomicU64,
}

fn engravings() -> &'static Arc<Engravings> {
    // layout:allow(static) one cache and two engraver threads for every window of the process: an engraving is the same whichever window asks, and windows (and the builds of their lanes) come and go
    static ENGRAVINGS: OnceLock<Arc<Engravings>> = OnceLock::new();
    ENGRAVINGS.get_or_init(|| {
        Arc::new(Engravings {
            state: Mutex::new(State::default()),
            work: Condvar::new(),
            made: AtomicU64::new(0),
        })
    })
}

impl Engravings {
    fn get(&self, key: Key) -> Option<Arc<Engraved>> {
        self.state.lock().ok()?.done.get(&key).cloned()
    }

    /// The engraving of piece `piece` of `content` at height `height`
    /// nearest zoom `bucket`.
    fn nearest(&self, (content, bucket, height, piece): Key) -> Option<(i32, Arc<Engraved>)> {
        let state = self.state.lock().ok()?;
        state
            .done
            .iter()
            .filter(|((c, _, h, p), _)| *c == content && *h == height && *p == piece)
            .min_by_key(|((_, b, _, _), _)| (b - bucket).abs())
            .map(|((_, b, _, _), e)| (*b, e.clone()))
    }

    /// How piece `piece` of `music` is laid out about this zoom and height,
    /// in whatever inks: the engraving drawn there.
    fn laid_out(&self, (content, bucket, height, piece): Key) -> Option<Arc<Engraved>> {
        let state = self.state.lock().ok()?;
        state
            .done
            .iter()
            .filter(|((c, b, h, p), _)| c.music == content.music && *p == piece && (h - height).abs() <= 1 && (b - bucket).abs() <= 1)
            .min_by_key(|((_, b, h, _), _)| ((b - bucket).abs(), (h - height).abs()))
            .map(|(_, engraved)| engraved.clone())
    }

    /// `key` made by `job` on a thread, newest asked first.
    fn ask(self: &Arc<Self>, key: Key, job: Job) {
        let Ok(mut state) = self.state.lock() else { return };
        if state.done.contains_key(&key) || !state.queued.insert(key) {
            return;
        }
        state.asked.push((key, job));
        if state.threads < 2 {
            state.threads += 1;
            let engravings = self.clone();
            let _ = std::thread::Builder::new()
                .name("score-engraver".into())
                .spawn(move || engravings.serve());
        }
        drop(state);
        self.work.notify_one();
    }

    fn serve(&self) {
        loop {
            let (key, job) = {
                let Ok(mut state) = self.state.lock() else { return };
                loop {
                    if let Some(next) = state.asked.pop() {
                        break next;
                    }
                    let Ok(waited) = self.work.wait(state) else { return };
                    state = waited;
                }
            };
            let _span = tracing::info_span!(
                "score.engrave",
                bars = job.geometry.widths.len(),
                width = job.geometry.width() as u64
            )
            .entered();
            let mut staff = if job.bars == (0, job.staff.bars.len()) {
                (*job.staff).clone()
            } else {
                job.staff.window(job.bars.0, job.bars.1)
            };
            if job.concert {
                staff.instrument = staff.instrument.at_concert();
            }
            let made = match staff.chart_text.clone() {
                // A chord chart: the chart engraver's own bars.
                Some(text) if job.form => score_items::engrave_chart_form(&text, &staff.chart, &job.geometry, Some(job.inks)),
                Some(text) => score_items::engrave_chart(&text, &staff.chart, &job.geometry, Some(job.inks)),
                None => score_items::engrave_staff(&staff, &job.geometry, Some(job.inks)),
            };
            if let Err(why) = &made {
                tracing::error!(error = %why, "a score item didn't engrave");
            }
            let Ok(mut state) = self.state.lock() else { return };
            state.queued.remove(&key);
            if let Ok(made) = made {
                state.done.insert(key, Arc::new(made));
                state.order.push_back(key);
                while state.order.len() > KEPT {
                    if let Some(old) = state.order.pop_front() {
                        state.done.remove(&old);
                    }
                }
            }
            // Asked for long ago and not drawn since: the newest win.
            let len = state.asked.len();
            if len > 64 {
                let gone: Vec<Key> = state.asked.drain(..len - 64).map(|(key, _)| key).collect();
                for key in gone {
                    state.queued.remove(&key);
                }
            }
            drop(state);
            self.made.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// 0 below `from`, 1 above `to`, smooth between.
fn ramp(x: f64, from: f64, to: f64) -> f64 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A MIDI item's staff in its slot ([`arrangement_canvas::Detail`]).
pub(crate) struct ScoreDetail {
    preview: Arc<ScorePreview>,
    inks: Inks,
    /// What a staff's start is drawn on when it stays at the left.
    paper: peniko::Color,
    /// Transposing parts at concert pitch (the window's view).
    concert: bool,
    /// What it holds and how it's inked.
    content: Content,
    length: f64,
}

/// A part of a staff as it's drawn, in pixels from its item's top left:
/// what's published for tools ([`crate::geometry`]).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Part {
    /// `staff`, `bar` or `note`.
    pub kind: &'static str,
    /// Its name inside the item: `staff`, `bar:12`, `note:7`.
    pub id: String,
    /// The part it's in; none: the item.
    pub inside: Option<String>,
    pub rect: Rect,
    pub fields: Vec<(&'static str, f64)>,
}

/// How many times the score items were engraved: another number once more
/// of their notes can be told.
pub(crate) fn made() -> u64 {
    engravings().made.load(Ordering::Relaxed)
}

impl ScoreDetail {
    pub(crate) fn new(preview: Arc<ScorePreview>, (inks, paper): (Inks, peniko::Color), (length, concert): (f64, bool)) -> ScoreDetail {
        let number = |of: &dyn Fn(&mut std::collections::hash_map::DefaultHasher)| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            of(&mut hasher);
            hasher.finish()
        };
        ScoreDetail {
            content: Content {
                music: number(&|hasher| (preview.key, concert).hash(hasher)),
                inks: number(&|hasher| format!("{inks:?}").hash(hasher)),
            },
            preview,
            inks,
            paper,
            concert,
            length,
        }
    }

    /// What its staff is made of drawn at `pixels_per_second` in a slot
    /// `height` tall, between `within` across (pixels from the item's start):
    /// the staff, its bars, and the notes as they were engraved. False while
    /// a piece there isn't engraved yet, its notes left out. Nothing while
    /// it's drawn as bars, too far out to read.
    pub(crate) fn parts(&self, pixels_per_second: f64, height: f64, within: (f64, f64)) -> (Vec<Part>, bool) {
        if self.engraved(pixels_per_second, height) < 0.5 {
            return (Vec::new(), true);
        }
        let whole = Rect::new(0.0, 0.0, self.length * pixels_per_second, height);
        let staff = self.staff();
        let mut parts = vec![Part {
            kind: "staff",
            id: "staff".to_owned(),
            inside: None,
            rect: whole,
            fields: vec![("staves", staff.instrument.staves() as f64), ("bars", staff.bars.len() as f64)],
        }];
        let mut ready = true;
        for (n, piece) in self.pieces_within(within, whole, pixels_per_second) {
            for bar in &staff.bars[piece.drawn.0..piece.drawn.1] {
                let (x0, x1) = (bar.seconds.0.max(0.0) * pixels_per_second, bar.seconds.1 * pixels_per_second);
                if x1 <= within.0 || x0 >= within.1 {
                    continue;
                }
                parts.push(Part {
                    kind: "bar",
                    id: format!("bar:{}", bar.number),
                    inside: Some("staff".to_owned()),
                    rect: Rect::new(x0, 0.0, x1.min(whole.x1), height),
                    fields: vec![
                        ("bar", f64::from(bar.number)),
                        ("start", bar.seconds.0),
                        ("length", bar.seconds.1 - bar.seconds.0),
                    ],
                });
            }
            let key = self.key(pixels_per_second, height, n);
            let Some(engraving) = engravings().laid_out(key) else {
                ready = false;
                continue;
            };
            let span = self.span_of(piece.engraved, whole, pixels_per_second);
            let across = |px: f64| span.x0 + px / engraving.width.max(1e-9) * span.width();
            let down = |px: f64| (px / engraving.height.max(1e-9) * height).clamp(0.0, height);
            for head in &engraving.heads {
                let at = piece.engraved.0 + head.bar;
                // (The bar before its own is the piece before's.)
                let Some(bar) = staff.bars.get(at).filter(|_| at >= piece.drawn.0) else {
                    continue;
                };
                let seconds = |ticks: u32| f64::from(ticks) / bar.length.max(1) as f64 * (bar.seconds.1 - bar.seconds.0);
                let start = bar.seconds.0 + seconds(head.tick);
                for (note, area) in head.notes.iter().zip(&head.boxes) {
                    let rect = Rect::new(across(area.x0), down(area.y0), across(area.x1), down(area.y1));
                    if rect.x1 <= within.0 || rect.x0 >= within.1 || rect.height() <= 0.0 {
                        continue;
                    }
                    parts.push(Part {
                        kind: "note",
                        // One note tied over a barline is a head in each bar.
                        id: format!("bar:{}/note:{}@{}", bar.number, note.0, head.tick),
                        inside: Some(format!("bar:{}", bar.number)),
                        rect,
                        fields: vec![
                            ("note", note.0 as f64),
                            ("bar", f64::from(bar.number)),
                            ("staff", f64::from(head.staff)),
                            ("start", start),
                            ("length", seconds(head.duration)),
                        ],
                    });
                }
            }
        }
        (parts, ready)
    }

    fn staff(&self) -> &Staff {
        &self.preview.staff
    }

    fn spaces(&self) -> f64 {
        if self.staff().is_chart() {
            CHART_SPACES
        } else if self.staff().instrument.staves() > 1 {
            GRAND_SPACES
        } else {
            ROW_SPACES
        }
    }

    /// How engraved it's drawn at `pixels_per_second` in a slot `height`
    /// tall: 0 (its bars) to 1 (its staff).
    fn engraved(&self, pixels_per_second: f64, height: f64) -> f64 {
        let spatium = height / self.spaces();
        let quarter = self
            .staff()
            .bars
            .iter()
            // (A sliver of a bar says nothing of how wide a quarter is.)
            .filter(|bar| bar.length >= score_items::staff::SLIVER)
            .map(|bar| (bar.seconds.1 - bar.seconds.0) * pixels_per_second * midi_item::TICKS_PER_QUARTER as f64 / bar.length.max(1) as f64)
            .fold(f64::INFINITY, f64::min);
        ramp(spatium, 3.0, 4.0).min(ramp(quarter / spatium.max(1e-9), 2.0, 3.0))
    }

    fn key(&self, pixels_per_second: f64, height: f64, piece: usize) -> Key {
        (
            self.content,
            (pixels_per_second.max(1e-6).log2() * BUCKETS).round() as i32,
            (height / 2.0).round() as i32,
            piece,
        )
    }

    fn pieces(&self) -> Vec<Piece> {
        pieces(self.staff().bars.len())
    }

    /// Where bars `from` to `to` are in a whole drawn `whole`.
    fn span_of(&self, (from, to): (usize, usize), whole: Rect, pixels_per_second: f64) -> Rect {
        let bars = &self.staff().bars;
        let start = bars.get(from).map_or(0.0, |bar| bar.seconds.0);
        let end = to
            .checked_sub(1)
            .and_then(|last| bars.get(last))
            .map_or(self.length, |bar| bar.seconds.1);
        Rect::new(
            whole.x0 + start * pixels_per_second,
            whole.y0,
            whole.x0 + end * pixels_per_second,
            whole.y1,
        )
    }

    /// The pieces drawn within `x0` to `x1` of a whole drawn `whole`.
    fn pieces_within(&self, (x0, x1): (f64, f64), whole: Rect, pixels_per_second: f64) -> Vec<(usize, Piece)> {
        self.pieces()
            .into_iter()
            .enumerate()
            .filter(|(_, piece)| {
                let span = self.span_of(piece.drawn, whole, pixels_per_second);
                span.x1 > x0 && span.x0 < x1
            })
            .collect()
    }

    /// The span its bars take in a whole drawn `whole`: from the first
    /// bar's start to the last's end.
    fn bars_span(&self, whole: Rect, pixels_per_second: f64) -> Rect {
        let bars = &self.staff().bars;
        let (first, last) = (
            bars.first().map_or(0.0, |bar| bar.seconds.0),
            bars.last().map_or(self.length, |bar| bar.seconds.1),
        );
        Rect::new(
            whole.x0 + first * pixels_per_second,
            whole.y0,
            whole.x0 + last * pixels_per_second,
            whole.y1,
        )
    }

    /// Piece `n` engraved for this zoom and height: made (or made a
    /// bucket away), else asked for and none (false).
    fn engraving(&self, (n, piece): (usize, Piece), pixels_per_second: f64, height: f64) -> (Option<Arc<Engraved>>, bool) {
        self.engraved_as((n, piece), pixels_per_second, height, false)
    }

    /// A chord chart's piece `n` as its form, for this zoom and height.
    fn form(&self, (n, piece): (usize, Piece), pixels_per_second: f64, height: f64) -> (Option<Arc<Engraved>>, bool) {
        self.engraved_as((n, piece), pixels_per_second, height, true)
    }

    fn engraved_as(&self, (n, piece): (usize, Piece), pixels_per_second: f64, height: f64, form: bool) -> (Option<Arc<Engraved>>, bool) {
        let key = self.key(pixels_per_second, height, if form { n | FORM } else { n });
        let engravings = engravings();
        if let Some(made) = engravings.get(key) {
            return (Some(made), true);
        }
        // One bucket away (about 9 %) is near enough to draw stretched: a
        // zoom sweeping past asks for every other bucket, not each.
        if let Some((bucket, made)) = engravings.nearest(key)
            && (bucket - key.1).abs() <= 1
        {
            return (Some(made), true);
        }
        let bucket = 2f64.powf(f64::from(key.1) / BUCKETS);
        let tall = f64::from(key.2) * 2.0;
        let bars = &self.staff().bars[piece.engraved.0..piece.engraved.1];
        let geometry = Geometry {
            widths: bars.iter().map(|bar| (bar.seconds.1 - bar.seconds.0) * bucket).collect(),
            height: tall,
            spatium: tall / self.spaces(),
            staves: self.staff().instrument.staves(),
            chart: self.staff().is_chart(),
        };
        engravings.ask(
            key,
            Job {
                staff: self.preview.staff.clone(),
                form,
                bars: piece.engraved,
                concert: self.concert,
                geometry,
                inks: self.inks,
            },
        );
        (None, false)
    }
}

impl arrangement_canvas::Detail for ScoreDetail {
    fn slot(&self) -> &str {
        "staff"
    }

    fn key(&self) -> u64 {
        self.content.music ^ self.content.inks.rotate_left(13) ^ made().rotate_left(7)
    }

    fn paint(&self, canvas: &mut dyn Canvas, slot: &SlotAt<'_>, whole: Rect, pixels_per_second: f64) -> bool {
        let height = slot.rect.height();
        if height < 4.0 || slot.rect.width() < 1.0 {
            return true;
        }
        let t = self.engraved(pixels_per_second, height);
        // Ledger lines, slurs and words belong to this item. The adjacent
        // rows can be another instrument or a lane with its own controls.
        let past = slot.rect;
        // Each piece in view: its engraving, or none yet.
        let shown: Vec<(Piece, Option<Arc<Engraved>>)> = if t > 0.0 {
            self.pieces_within((slot.rect.x0, slot.rect.x1), whole, pixels_per_second)
                .into_iter()
                .map(|(n, piece)| (piece, self.engraving((n, piece), pixels_per_second, height).0))
                .collect()
        } else {
            Vec::new()
        };
        let mut ready = shown.iter().all(|(_, made)| made.is_some());
        let engraved = !shown.is_empty() && ready;
        // Its bars, fading out as the staff fades in (whole while a piece in
        // view has no staff yet).
        let bars = if engraved { 1.0 - t } else { 1.0 };
        // A chord chart has no notes to stand in: its form does, too far out
        // to read its bars (a whole song across the window), so its row is
        // never empty: its sections, its barlines, its chords where they fit.
        if self.staff().is_chart() && bars > 0.01 {
            let form: Vec<(Piece, Option<Arc<Engraved>>)> = self
                .pieces_within((slot.rect.x0, slot.rect.x1), whole, pixels_per_second)
                .into_iter()
                .map(|(n, piece)| (piece, self.form((n, piece), pixels_per_second, height).0))
                .collect();
            ready &= form.iter().all(|(_, made)| made.is_some());
            canvas.push_opacity(slot.at, bars as f32, &past.to_path(0.1));
            for (piece, made) in &form {
                let Some(engraving) = made else { continue };
                let own = self.span_of(piece.drawn, whole, pixels_per_second);
                let clip = Rect::new(own.x0.max(past.x0), past.y0, own.x1.min(past.x1), past.y1);
                if clip.width() > 0.0 {
                    engraving.paint(canvas, self.span_of(piece.engraved, whole, pixels_per_second), clip, slot.at);
                }
            }
            canvas.pop();
        } else if bars > 0.01 {
            let clip = slot.rect.to_path(0.1);
            canvas.push_opacity(slot.at, bars as f32, &clip);
            let at = SlotAt { rect: whole, ..*slot };
            canvas.push_clip(slot.at, &clip);
            crate::slots::notes(canvas, &at, &self.preview.notes, self.length as f32);
            canvas.pop();
            canvas.pop();
        }
        if engraved && t > 0.01 {
            canvas.push_opacity(slot.at, t as f32, &past.to_path(0.1));
            for (piece, made) in &shown {
                let Some(engraving) = made else { continue };
                // Its own bars only: the bar before it (and the clef, key
                // and time there) cut off.
                let own = self.span_of(piece.drawn, whole, pixels_per_second);
                let clip = Rect::new(own.x0.max(past.x0), past.y0, own.x1.min(past.x1), past.y1);
                if clip.width() > 0.0 {
                    engraving.paint(canvas, self.span_of(piece.engraved, whole, pixels_per_second), clip, slot.at);
                }
            }
            canvas.pop();
        }
        ready
    }

    fn start(&self, canvas: &mut dyn Canvas, (at, left): (Affine, f64), whole: Rect, pixels_per_second: f64) {
        let t = self.engraved(pixels_per_second, whole.height());
        if t <= 0.01 || self.bars_span(whole, pixels_per_second).x0 >= left {
            return;
        }
        // The piece at the left edge: its clef, key and time are the ones in
        // force there.
        let Some((n, piece)) = self.pieces_within((left, left + 1.0), whole, pixels_per_second).into_iter().next() else {
            return;
        };
        let Some(engraving) = self.engraving((n, piece), pixels_per_second, whole.height()).0 else {
            return;
        };
        let span = self.span_of(piece.engraved, whole, pixels_per_second);
        let shown = Rect::new(left, whole.y0, whole.x1, whole.y1);
        canvas.push_opacity(at, t as f32, &shown.to_path(0.1));
        engraving.paint_start(canvas, (span, shown), at, self.paper);
        canvas.pop();
    }

    fn playing(&self, at: f64, pixels_per_second: f64, height: f64, out: &mut Vec<Rect>) {
        if self.engraved(pixels_per_second, height) < 0.5 {
            return;
        }
        let bars = &self.staff().bars;
        let length = self.length.max(1e-9);
        for (n, piece) in self.pieces().into_iter().enumerate() {
            let (Some(first), Some(last)) = (bars.get(piece.engraved.0), bars.get(piece.engraved.1.saturating_sub(1))) else {
                continue;
            };
            let (own_from, own_to) = (bars.get(piece.drawn.0).map_or(0.0, |bar| bar.seconds.0), last.seconds.1);
            if at < own_from || at >= own_to {
                continue;
            }
            let Some(engraving) = self.engraving((n, piece), pixels_per_second, height).0 else {
                return;
            };
            let (start, span) = (first.seconds.0, last.seconds.1 - first.seconds.0);
            for head in &engraving.heads {
                let Some(bar) = bars.get(piece.engraved.0 + head.bar) else {
                    continue;
                };
                let seconds = |tick: f64| bar.seconds.0 + tick / bar.length.max(1) as f64 * (bar.seconds.1 - bar.seconds.0);
                let (from, to) = (seconds(f64::from(head.tick)), seconds(f64::from(head.tick + head.duration)));
                if at < from || at >= to {
                    continue;
                }
                for b in &head.boxes {
                    // Engraved pixels to fractions of the item's whole span.
                    let x = |px: f64| (start + px / engraving.width.max(1e-9) * span) / length;
                    let y = |px: f64| (px / engraving.height.max(1e-9)).clamp(0., 1.);
                    if y(b.y1) > y(b.y0) {
                        out.push(Rect::new(x(b.x0), y(b.y0), x(b.x1), y(b.y1)));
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
    fn the_staff_fades_in_as_it_grows_readable() {
        assert_eq!(ramp(2.0, 3.0, 4.0), 0.0);
        assert_eq!(ramp(5.0, 3.0, 4.0), 1.0);
        let half = ramp(3.5, 3.0, 4.0);
        assert!((half - 0.5).abs() < 1e-9);
        let _ = Affine::IDENTITY;
    }

    /// Two bars of quarters at 120, then one twice as slow: C4 up to G4.
    fn slowing() -> ScoreDetail {
        use midi_item::{MidiItem, Note, NoteId};
        use tempo_map::{TempoMap, TempoPoint, TimeSignature};
        let mut midi = MidiItem::new();
        for n in 0..12_i64 {
            let pitch = [60, 62, 64, 65][n as usize % 4];
            midi.notes.insert(NoteId(n as u64 + 1), Note::new(n * 960, 960, pitch, 90));
        }
        let tempo = TempoMap::from_points(120.0, TimeSignature::new(4, 4), vec![TempoPoint::new(4.0, 60.0)]);
        let preview = ScorePreview::of(&midi, (0.0, 8.0), &tempo, "Flute", Vec::new());
        let ink = peniko::Color::WHITE;
        ScoreDetail::new(Arc::new(preview), (Inks { notes: ink, staff: ink }, ink), (8.0, false))
    }

    /// The bars and the notes are where the song's own bars are, through a
    /// change of tempo, at any zoom; every note is told, inside its bar.
    #[test]
    fn a_staffs_bars_and_notes_are_published_on_the_songs_bars_through_a_tempo_change() {
        let detail = slowing();
        for zoom in [160.0, 320.0] {
            let (within, height) = ((0.0, 8.0 * zoom), 84.0);
            assert!(!detail.parts(zoom, height, within).1, "not engraved yet: it's said");
            let (n, piece) = (0, detail.pieces()[0]);
            let asked = std::time::Instant::now();
            while detail.engraving((n, piece), zoom, height).0.is_none() {
                assert!(asked.elapsed().as_secs() < 60, "engraved");
                std::thread::yield_now();
            }
            let (parts, ready) = detail.parts(zoom, height, within);
            assert!(ready);
            let of = |kind: &str| parts.iter().filter(|part| part.kind == kind).cloned().collect::<Vec<_>>();
            let bars: Vec<_> = of("bar").iter().map(|bar| (bar.rect.x0 / zoom, bar.rect.x1 / zoom)).collect();
            assert_eq!(bars, [(0.0, 2.0), (2.0, 4.0), (4.0, 8.0)], "the slow bar is twice as wide");
            let notes = of("note");
            assert_eq!(notes.len(), 12, "every note");
            for note in &notes {
                let bar = parts.iter().find(|part| Some(&part.id) == note.inside.as_ref()).expect("its bar");
                assert!(
                    note.rect.x0 >= bar.rect.x0 - 1.0 && note.rect.x1 <= bar.rect.x1 + 1.0,
                    "{note:?} in {bar:?}"
                );
                assert_eq!(bar.inside.as_deref(), Some("staff"));
            }
            let starts: Vec<f64> = notes
                .iter()
                .map(|note| note.fields.iter().find(|(name, _)| *name == "start").expect("when").1)
                .collect();
            assert_eq!(starts[..4], [0.0, 0.5, 1.0, 1.5]);
            assert_eq!(starts[8..], [4.0, 5.0, 6.0, 7.0], "a second apart once it's slow");
            assert!(notes[1].rect.y0 < notes[0].rect.y0, "D over C");
        }
    }

    /// Too far out to read it's bars, and nothing of a staff is there to
    /// take hold of.
    #[test]
    fn far_out_nothing_of_the_staff_is_published() {
        assert_eq!(slowing().parts(4.0, 84.0, (0.0, 32.0)), (Vec::new(), true));
    }

    #[test]
    fn a_long_item_is_engraved_in_pieces_each_from_the_bar_before() {
        assert_eq!(
            pieces(12),
            vec![Piece {
                engraved: (0, 12),
                drawn: (0, 12)
            }],
            "a dozen bars whole"
        );
        let long = pieces(20);
        assert_eq!(long.len(), 3);
        assert_eq!(
            long[0],
            Piece {
                engraved: (0, 8),
                drawn: (0, 8)
            }
        );
        assert_eq!(
            long[1],
            Piece {
                engraved: (7, 16),
                drawn: (8, 16)
            }
        );
        assert_eq!(
            long[2],
            Piece {
                engraved: (15, 20),
                drawn: (16, 20)
            }
        );
    }
}
