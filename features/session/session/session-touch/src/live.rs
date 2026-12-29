//! What an effect shows of itself while it plays: the sound behind an EQ's
//! curve, and how far a compressor (a gate, a limiter) turns it down. The
//! host measures it, and only while the effect's page asks.

use std::fmt::Write as _;

use dioxus::prelude::*;
use effect_chains::BlockId;
use parameters::Unit;

use crate::Touch;
use crate::effect::{INK, Shown};

/// An effect's readings by name (the effects' own names for them), dB.
pub type Feeds = Vec<(String, Vec<f64>)>;
type Fed = [(String, Vec<f64>)];

/// Where the readings are asked for: the host's.
#[derive(Clone, Copy)]
pub struct Live {
    /// What an effect measures now; none where nobody can say. Asking is what
    /// keeps it measuring.
    pub of: Callback<BlockId, Option<Feeds>>,
    /// Another number each time there may be more to say.
    pub beat: ReadSignal<u64>,
}

/// The effects that turn the sound down, and the control each does it from.
const TURN_DOWN: &[(&str, &str)] = &[
    ("fts:comp", "threshold"),
    ("fts:gate", "threshold"),
    ("fts:de-esser", "threshold"),
    ("fts:limiter", "ceiling"),
];
/// The picture's height over the controls, px.
pub(crate) const TALL: f64 = 132.0;
/// The quietest drawn, dB: of an EQ's sound (as in its window), and of a
/// compressor's.
const QUIET: (f64, f64) = (-90.0, -60.0);
/// Turned down this far, dB, the line is at the foot.
const DEEP: f64 = 24.0;
/// The figure is the deepest of this many of the newest points: half a
/// second, or it couldn't be read.
const NEWEST: usize = 33;
/// How much of the ink the sound is drawn with.
const SOUND: &str = "0.18";
/// The most points drawn across.
const MOST: usize = 160;

fn named<'a>(feeds: &'a Fed, name: &str) -> Option<&'a [f64]> {
    let (_, levels) = feeds.iter().find(|(fed, _)| fed == name)?;
    (levels.len() > 1).then_some(levels)
}

/// `levels` in no more than [`MOST`] steps, `pick`ing what stands for each.
fn thinned(levels: &[f64], pick: fn(f64, f64) -> f64) -> Vec<f64> {
    let each = levels.len().div_ceil(MOST).max(1);
    levels.chunks(each).filter_map(|step| step.iter().copied().reduce(pick)).collect()
}

/// The line through `heights`, px from the top, evenly across `width`.
fn line(heights: impl ExactSizeIterator<Item = f64>, width: f64) -> String {
    let step = width / (heights.len().max(2) - 1) as f64;
    let mut path = String::with_capacity(heights.len() * 14);
    for (n, y) in heights.enumerate() {
        let to = if n == 0 { 'M' } else { 'L' };
        write!(path, "{to}{:.1} {y:.1}", n as f64 * step).expect("a string takes it");
    }
    path
}

/// How far down `db` is, px: 0 dB at the top, `quietest` at the foot.
fn down(db: f64, quietest: f64, tall: f64) -> f64 {
    (db / quietest * tall).clamp(0.0, tall)
}

/// A tile follows the newest reduction, without drawing or thinning a trace.
/// Twelve dB fills the light. An effect with no reading stays dark.
pub(crate) fn glow(feeds: &Fed) -> f64 {
    named(feeds, "gain_reduction_trace")
        .and_then(|trace| trace.last())
        .filter(|db| db.is_finite())
        .map_or(0.0, |db| (-db / 12.0).clamp(0.0, 1.0))
}

impl Live {
    pub(crate) fn activity(self, project: &project::ProjectState, id: BlockId) -> f64 {
        let Some((owner, _, block)) = project.effects.block(id.0) else {
            return 0.0;
        };
        if block.bypass || project.effects.chain(owner).is_some_and(|chain| chain.bypass) {
            return 0.0;
        }
        let processor = block.kind.processor().to_string();
        if !TURN_DOWN.iter().any(|(kind, _)| *kind == processor) {
            return 0.0;
        }
        self.beat.read();
        self.of.call(id).as_deref().map_or(0.0, glow)
    }
}

/// What a compressor did of late.
#[derive(Debug, Clone, PartialEq)]
pub struct Turned {
    /// What came in, and how far it was turned down (0 or below), oldest first.
    pub came: Vec<f64>,
    pub by: Vec<f64>,
    /// How far just now.
    pub now: f64,
}

impl Turned {
    pub fn of(feeds: &Fed) -> Option<Turned> {
        let by = named(feeds, "gain_reduction_trace")?;
        let newest = &by[by.len().saturating_sub(NEWEST)..];
        Some(Turned {
            came: thinned(named(feeds, "input_trace").unwrap_or_default(), f64::max),
            by: thinned(by, f64::min),
            now: newest.iter().copied().fold(0.0, f64::min),
        })
    }

    /// How far just now, in words.
    pub fn says(&self) -> String {
        // Less than the figure shows is none: "0.0", never "-0.0".
        format!("{:.1} dB", (self.now * 10.0).round() / 10.0 + 0.0)
    }
}

/// What `read` finds in effect `id`'s readings, as long as this is on the page.
fn use_readings<T: PartialEq + 'static>(id: BlockId, read: fn(&Fed) -> Option<T>) -> Memo<Option<T>> {
    let live = use_context::<Touch>().live;
    use_memo(use_reactive!(|id| {
        let live = live?;
        live.beat.read();
        read(&live.of.call(id)?)
    }))
}

/// The sound that leaves EQ `id`, low to high, under its curve.
#[component]
pub(crate) fn Spectrum(id: BlockId, width: f64, tall: f64) -> Element {
    let heard = use_readings(id, |feeds| Some(thinned(named(feeds, "spectrum")?, f64::max)));
    let Some(heard) = heard() else {
        return rsx! {};
    };
    let line = line(heard.iter().map(|db| down(*db, QUIET.0, tall)), width);
    rsx! {
        svg { "data-touch-heard": "", width: "{width}", height: "{tall}", view_box: "0 0 {width} {tall}",
            path { d: "{line}L{width} {tall}L0 {tall}Z", fill: INK, fill_opacity: SOUND }
        }
    }
}

/// The control of `effect` that says from where it turns the sound down.
pub(crate) fn turns_down(effect: &Shown) -> Option<&'static str> {
    let processor = effect.block.kind.processor().to_string();
    TURN_DOWN.iter().find(|(id, _)| *id == processor).map(|(_, from)| *from)
}

/// How far `effect` turns the sound down, over what comes in and the level
/// it starts from.
#[component]
pub(crate) fn Reduction(effect: Shown, id: BlockId, width: f64, tall: f64) -> Element {
    let turned = use_readings(id, Turned::of);
    let from = turns_down(&effect)
        .and_then(|key| effect.control(key).map(|control| (key, control)))
        .filter(|(_, control)| control.unit == Unit::Decibels)
        .map(|(key, control)| down(effect.value(key, control.default), QUIET.1, tall));
    let turned = turned();
    let colour = effect.colour().unwrap_or(INK);
    let came = turned
        .as_ref()
        .map(|turned| line(turned.came.iter().map(|db| down(*db, QUIET.1, tall)), width));
    let by = turned
        .as_ref()
        .map(|turned| line(turned.by.iter().map(|db| down(*db, -DEEP, tall)), width));
    rsx! {
        div { class: "st-turned", "data-touch-turned": "", style: "height:{tall}px",
            svg { width: "{width}", height: "{tall}", view_box: "0 0 {width} {tall}",
                if let Some(came) = came.filter(|came| !came.is_empty()) {
                    path { d: "{came}L{width} {tall}L0 {tall}Z", fill: INK, fill_opacity: SOUND }
                }
                if let Some(from) = from {
                    line { x1: "0", x2: "{width}", y1: "{from}", y2: "{from}", stroke: INK, stroke_opacity: "0.5", stroke_dasharray: "4 4" }
                }
                if let Some(by) = by {
                    path { d: "{by}L{width} 0L0 0Z", fill: colour, fill_opacity: "0.3" }
                    path { d: "{by}", fill: "none", stroke: colour, stroke_width: "2" }
                }
            }
            if let Some(turned) = turned {
                span { class: "num", "data-touch-turned-by": "", aria_label: "Turned down by", "{turned.says()}" }
            }
        }
    }
}
