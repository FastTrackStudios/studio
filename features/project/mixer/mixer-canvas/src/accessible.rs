//! What the mixer draws, as an accessibility client sees it: each strip on
//! screen, and each control its page places on it (its fader, pan, mute,
//! solo…), where it is drawn and what it reads, so a screen reader or an
//! automation tool can read the mixer and press a strip's mute by name.

use std::hash::{Hash, Hasher};

use blitz_dom::{AccessibleBounds, AccessibleChild, AccessibleRange};
use theme::pages::Values;

use crate::{Camera, STRIP, Strip, Strips};

/// The strips `camera` shows of `strips`, and their controls, in the
/// widget's own CSS pixels. Each is cut to the widget's box, so its middle
/// is where a click reaches it.
#[must_use]
pub fn accessible(strips: &Strips, camera: &Camera) -> Vec<AccessibleChild> {
    let view = Box2 {
        left: 0.0,
        top: 0.0,
        right: camera.width,
        bottom: camera.height,
    };
    let mut shown = Vec::new();
    for index in strips.between(camera.scroll, camera.scroll + camera.width) {
        let strip = &strips.strips[index];
        let left = index as f64 * strips.width - camera.scroll;
        let top = if strip.step.is_some() { strips.step_h } else { 0.0 };
        let whole = Box2 {
            left,
            top: 0.0,
            right: left + strips.width,
            bottom: camera.height,
        };
        let Some(bounds) = whole.within(view) else { continue };
        let track = track_name(strip, index);
        let key = strip_key(&strip.guid);
        shown.push(AccessibleChild {
            key,
            role: "group",
            label: format!("{track} strip"),
            selected: Some(strip.values.flag_of("track.selected")),
            name: Some(format!("strip:{}", strip.guid)),
            bounds,
            ..AccessibleChild::default()
        });
        let size = (strips.width, (camera.height - top).max(1.0));
        let placed = strips.pages.places(STRIP, size, &strip.values).targets;
        shown.extend(placed.into_iter().filter_map(|(area, at)| {
            let drawn = Box2 {
                left: left + at.x0,
                top: top + at.y0,
                right: left + at.x1,
                bottom: top + at.y1,
            };
            let bounds = drawn.within(view)?;
            Some(AccessibleChild {
                key: control_key(&strip.guid, &area),
                parent: Some(key),
                name: Some(format!("strip:{}@{area}", strip.guid)),
                bounds,
                ..control(&area, &track, &strip.values)
            })
        }));
    }
    shown
}

/// The control a strip's hit area `area` is: a slider with its reading, a
/// switch that is on or off, or a button; labelled "Bass mute".
fn control(area: &str, track: &str, values: &Values) -> AccessibleChild {
    let label = format!("{track} {}", area.replace('-', " "));
    let switch = |field: &str| AccessibleChild {
        role: "switch",
        label: label.clone(),
        selected: Some(values.flag_of(field)),
        ..AccessibleChild::default()
    };
    let slider = |value: String, range: AccessibleRange| AccessibleChild {
        role: "slider",
        label: label.clone(),
        value: Some(value),
        range: Some(range),
        ..AccessibleChild::default()
    };
    let num = |field: &str| values.num_of(field).unwrap_or_default();
    match area {
        "fader" => slider(
            format!("{} dB", values.text_of("track.volume_label").unwrap_or("-inf")),
            AccessibleRange {
                now: num("track.fader"),
                min: 0.0,
                max: 1.0,
            },
        ),
        "pan" => slider(
            pan_words(num("track.pan")),
            AccessibleRange {
                now: num("track.pan"),
                min: -1.0,
                max: 1.0,
            },
        ),
        "width" => slider(
            format!("{:.0}%", num("track.width") * 100.0),
            AccessibleRange {
                now: num("track.width"),
                min: -1.0,
                max: 1.0,
            },
        ),
        "trim" => slider(
            format!("{} dB", values.text_of("track.trim_label").unwrap_or("+0.0")),
            AccessibleRange {
                now: num("track.trim"),
                min: -24.0,
                max: 24.0,
            },
        ),
        "send-level" => {
            let level = values.text_of("track.send_level").unwrap_or("-inf");
            slider(
                format!("{level} dB to {}", values.text_of("track.send_name").unwrap_or_default()),
                AccessibleRange {
                    now: level.parse().unwrap_or(-60.0),
                    min: -60.0,
                    max: 12.0,
                },
            )
        }
        "mute" => switch("track.mute"),
        "solo" => switch("track.solo"),
        "solo-safe" => switch("track.solo_safe"),
        "arm" => switch("track.armed"),
        "phase" => switch("track.phase"),
        _ => AccessibleChild {
            role: "button",
            label,
            ..AccessibleChild::default()
        },
    }
}

/// A pan as a mixer says it: `C`, `L 50`, `R 100`.
fn pan_words(pan: f64) -> String {
    let percent = (pan.clamp(-1.0, 1.0) * 100.0).round();
    if percent == 0.0 {
        "C".to_owned()
    } else if percent < 0.0 {
        format!("L {}", -percent)
    } else {
        format!("R {percent}")
    }
}

/// Its track's name; a strip with none by its number.
fn track_name(strip: &Strip, index: usize) -> String {
    strip
        .values
        .text_of("track.name")
        .filter(|name| !name.is_empty())
        .map_or_else(|| format!("Strip {}", index + 1), str::to_owned)
}

/// A strip's key: its id, the same while it scrolls or changes.
fn strip_key(guid: &str) -> u64 {
    hash_of(&(guid, ""))
}

/// A control's key: its strip's id and its area.
fn control_key(guid: &str, area: &str) -> u64 {
    hash_of(&(guid, area))
}

fn hash_of(value: &impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// A box by its edges, CSS pixels.
#[derive(Clone, Copy)]
struct Box2 {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Box2 {
    /// What of it is inside `view`, when any is.
    fn within(self, view: Box2) -> Option<AccessibleBounds> {
        let (left, top) = (self.left.max(view.left), self.top.max(view.top));
        let (right, bottom) = (self.right.min(view.right), self.bottom.min(view.bottom));
        (right > left && bottom > top).then_some(AccessibleBounds {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    }
}
