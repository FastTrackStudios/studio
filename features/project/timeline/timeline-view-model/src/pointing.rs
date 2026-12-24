//! Where an agent's pointer goes, said as a person would say it: at 8.5 s
//! on the third track, on item 110, on bar 5 of the ruler, or at a pixel of
//! the window. Resolved through the arrangement's published geometry (the
//! same anchors and time axis the mouse's press is judged by) to a point
//! in the lanes' coordinates, then placed in the window as the mouse would
//! be: so an agent's press goes down exactly where a person's would.
//!
//! The words ([`Target::parse`]):
//! - `x,y`: window pixels, as a mouse event carries them.
//! - `t=8.5,track=3`: 8.5 s on the third lane drawn (top first, from 1);
//!   `track=Bass` by its name; `down=0.9` how far down the lane (0 its top,
//!   1 its foot; 0.5 when not said); `bar=5` the start of bar 5 instead of
//!   a time; `ruler` instead of a track, on the ruler.
//! - `item:110`, `lane:3`, `ruler`, `item:110@end`: an anchor by its id,
//!   at its middle.
//! - `item[name=Kick Intro]`: the first anchor of that kind whose field is
//!   that, at its middle.

use tool::{Along, Anchor, Geometry, Point};

/// Where a pointer goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// Window pixels, as a mouse event's client coordinates.
    Window { x: f64, y: f64 },
    /// An anchor by its id, at its middle.
    Anchor(String),
    /// The first anchor of `kind` whose `field` reads `value`, at its middle.
    Find { kind: String, field: String, value: String },
    /// A time on a track's lane, or on the ruler.
    Timeline { when: When, on: On, down: f64 },
}

/// Along the timeline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum When {
    Seconds(f64),
    /// The start of bar `n`, counted from 1.
    Bar(u32),
}

/// Which lane, down the view.
#[derive(Debug, Clone, PartialEq)]
pub enum On {
    /// The `n`th lane drawn, top first, from 1.
    Track(usize),
    /// The lane of the track called this.
    Named(String),
    Ruler,
}

/// Why a target can't be placed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unplaced(pub String);

impl std::fmt::Display for Unplaced {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Target {
    /// A target from its words (the module's list).
    ///
    /// # Errors
    /// When the words are none of those.
    pub fn parse(words: &str) -> Result<Target, Unplaced> {
        let words = words.trim();
        if words.is_empty() {
            return Err(Unplaced(
                "a pointer target is `x,y`, `t=…,track=…`, an anchor id (`item:110`) or `kind[field=value]`".into(),
            ));
        }
        if let Some((x, y)) = words.split_once(',')
            && let (Ok(x), Ok(y)) = (x.trim().parse::<f64>(), y.trim().parse::<f64>())
        {
            return Ok(Target::Window { x, y });
        }
        if let Some((kind, rest)) = words.split_once('[')
            && let Some(inside) = rest.strip_suffix(']')
        {
            let (field, value) = inside
                .split_once('=')
                .ok_or_else(|| Unplaced(format!("{words}: `kind[field=value]`")))?;
            return Ok(Target::Find {
                kind: kind.trim().into(),
                field: field.trim().into(),
                value: value.trim().into(),
            });
        }
        if words.contains('=') {
            return timeline(words);
        }
        Ok(Target::Anchor(words.to_owned()))
    }
}

/// `t=…`/`bar=…` with `track=…`/`ruler` and `down=…`.
fn timeline(words: &str) -> Result<Target, Unplaced> {
    let (mut when, mut on, mut down) = (None, None, 0.5);
    for part in words.split(',').map(str::trim) {
        let bad = || {
            Unplaced(format!(
                "{words}: `{part}` isn't `t=<seconds>`, `bar=<n>`, `track=<n|name>`, `ruler` or `down=<0..1>`"
            ))
        };
        match part.split_once('=').map(|(name, value)| (name.trim(), value.trim())) {
            Some(("t" | "time" | "seconds", value)) => when = Some(When::Seconds(value.trim_end_matches('s').parse().map_err(|_| bad())?)),
            Some(("bar", value)) => when = Some(When::Bar(value.parse().map_err(|_| bad())?)),
            Some(("track", value)) => on = Some(value.parse::<usize>().map_or_else(|_| On::Named(value.to_owned()), On::Track)),
            Some(("down", value)) => down = value.parse::<f64>().map_err(|_| bad())?.clamp(0.0, 1.0),
            None if part == "ruler" => on = Some(On::Ruler),
            _ => return Err(bad()),
        }
    }
    let when = when.ok_or_else(|| Unplaced(format!("{words}: say when, `t=<seconds>` or `bar=<n>`")))?;
    let on = on.ok_or_else(|| Unplaced(format!("{words}: say where, `track=<n|name>` or `ruler`")))?;
    Ok(Target::Timeline { when, on, down })
}

/// Where `target` is in the lanes' coordinates (time 0 at x 0, the first
/// lane's top at y 0; the track panel left of 0, the ruler above it), by
/// what `geometry` publishes. `None` for a window pixel: it's placed
/// already ([`in_window`]'s other way, `lanes_at`, the view's).
///
/// # Errors
/// When the view draws nothing the target names (no such anchor, track or
/// bar).
pub fn in_lanes(geometry: &Geometry, target: &Target) -> Result<Option<Point>, Unplaced> {
    let middle = |anchor: &Anchor| Point {
        x: anchor.rect.x + anchor.rect.w / 2.0,
        y: anchor.rect.y + anchor.rect.h / 2.0,
    };
    match target {
        Target::Window { .. } => Ok(None),
        Target::Anchor(id) => geometry
            .get(id)
            .map(|anchor| Some(middle(anchor)))
            .ok_or_else(|| Unplaced(format!("the arrangement draws nothing called {id}"))),
        Target::Find { kind, field, value } => geometry
            .of_kind(kind)
            .find(|anchor| reads(anchor, field, value))
            .map(|anchor| Some(middle(anchor)))
            .ok_or_else(|| Unplaced(format!("the arrangement draws no {kind} whose {field} is {value}"))),
        Target::Timeline { when, on, down } => {
            let x = match when {
                When::Seconds(seconds) => geometry
                    .to_px(Along::X, "seconds", *seconds)
                    .ok_or_else(|| Unplaced("the arrangement maps no time across".into()))?,
                When::Bar(n) => geometry
                    .get(&format!("bar:{n}"))
                    .map(|bar| bar.rect.x)
                    .ok_or_else(|| Unplaced(format!("the ruler draws no bar {n}")))?,
            };
            let row = match on {
                On::Ruler => geometry.get("ruler"),
                On::Track(n) => lanes_top_first(geometry).into_iter().nth(n.saturating_sub(1)).filter(|_| *n > 0),
                On::Named(name) => geometry.of_kind("lane").find(|lane| lane.text("name").eq_ignore_ascii_case(name)),
            };
            let row = row.ok_or_else(|| match on {
                On::Ruler => Unplaced("the arrangement draws no ruler".into()),
                On::Track(n) => Unplaced(format!(
                    "there's no track {n}: {} lanes are drawn",
                    geometry.of_kind("lane").count()
                )),
                On::Named(name) => Unplaced(format!("no track called {name} has a lane drawn")),
            })?;
            Ok(Some(Point {
                x,
                y: row.rect.y + row.rect.h * down,
            }))
        }
    }
}

/// The lanes drawn, top first.
fn lanes_top_first(geometry: &Geometry) -> Vec<&Anchor> {
    let mut lanes: Vec<&Anchor> = geometry.of_kind("lane").collect();
    lanes.sort_by(|a, b| a.rect.y.total_cmp(&b.rect.y));
    lanes
}

/// Whether `anchor`'s `field` reads `value` (a number or a text, as text).
fn reads(anchor: &Anchor, field: &str, value: &str) -> bool {
    match anchor
        .fields
        .iter()
        .find(|(name, _)| name.as_str() == field)
        .map(|(_, value)| value)
    {
        Some(tool::Value::Text(text)) => text.as_str() == value,
        Some(tool::Value::Num(n)) => n.to_string() == value,
        Some(tool::Value::Flag(flag)) => flag.to_string() == value,
        _ => false,
    }
}

/// Where a point in the lanes' coordinates is in the window: the lanes'
/// top-left corner there (`lanes`), less the scroll (`scrolled`, across and
/// down) right of and below it; the track panel and the ruler don't scroll.
/// The view's `lanes_at` is this the other way.
#[must_use]
pub fn in_window(at: Point, lanes: (f64, f64), scrolled: (f64, f64)) -> (f64, f64) {
    let x = if at.x < 0.0 { at.x } else { at.x - scrolled.0 };
    let y = if at.y < 0.0 { at.y } else { at.y - scrolled.1 };
    (lanes.0 + x, lanes.1 + y)
}

/// The points a move from `from` to `to` passes in `steps` (at least one),
/// evenly, `to` last: what a pointer animated over a time is moved through.
#[must_use]
pub fn path(from: (f64, f64), to: (f64, f64), steps: u32) -> Vec<(f64, f64)> {
    let steps = steps.max(1);
    (1..=steps)
        .map(|step| {
            let part = f64::from(step) / f64::from(steps);
            (from.0 + (to.0 - from.0) * part, from.1 + (to.1 - from.1) * part)
        })
        .collect()
}

#[cfg(test)]
mod tests;
