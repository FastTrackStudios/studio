//! A tool profile: which tool a press takes up, by what it lands on and the
//! keys held. Data: the default bindings, and what a theme may ship on top
//! (a Pro Tools-like smart tool picks by the zone within a clip).

use alloc::string::String;
use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::geometry::{Geometry, Point};
use crate::tool::{Button, Held};

/// What sets a pick off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// A press of `button`: `clicks` in a row (2 a double-click), any when
    /// none is given. A drag is a press held and moved.
    Press {
        #[serde(default)]
        button: Button,
        #[serde(default)]
        clicks: Option<u8>,
    },
    /// The wheel turned.
    Wheel,
}

impl Default for Trigger {
    /// A left press, however many.
    fn default() -> Trigger {
        Trigger::Press {
            button: Button::Left,
            clicks: None,
        }
    }
}

impl Trigger {
    /// A press of `button`, `clicks` in a row.
    #[must_use]
    pub fn press(button: Button, clicks: u8) -> Trigger {
        Trigger::Press {
            button,
            clicks: Some(clicks),
        }
    }

    /// Whether what happened (`what`, a press with its count, or the wheel)
    /// sets this off.
    #[must_use]
    pub fn fits(&self, what: &Trigger) -> bool {
        match (self, what) {
            (
                Trigger::Press { button, clicks },
                Trigger::Press {
                    button: pressed,
                    clicks: count,
                },
            ) => button == pressed && clicks.is_none_or(|n| Some(n) == *count),
            (Trigger::Wheel, Trigger::Wheel) => true,
            (Trigger::Press { .. }, Trigger::Wheel) | (Trigger::Wheel, Trigger::Press { .. }) => false,
        }
    }
}

/// One rule: over an anchor of kind `over`, with `held` (any keys when
/// none is given), on `on` (a left press when none is given), take up
/// `tool`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pick {
    /// An anchor's kind: `item`, `item@top`, `item@trim-start`, `lane`.
    pub over: String,
    #[serde(default)]
    pub held: Option<Held>,
    #[serde(default)]
    pub on: Trigger,
    pub tool: String,
}

/// A named list of picks, the first that matches winning.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Profile {
    pub name: String,
    pub picks: Vec<Pick>,
}

impl Profile {
    /// The tool a press at `at` with `held` takes up: the first pick, in
    /// the profile's order, whose anchor kind is anywhere under the point
    /// with those keys held. The order is the priority (a fade handle
    /// before the item's edge before the item), so a theme's picks, put
    /// first, win where they apply.
    #[must_use]
    pub fn pick(&self, geometry: &Geometry, at: Point, held: Held) -> Option<&str> {
        self.pick_on(geometry, at, held, &Trigger::press(Button::Left, 1))
    }

    /// [`Profile::pick`], for what happened: a press of a button and its
    /// count, or the wheel.
    #[must_use]
    pub fn pick_on(&self, geometry: &Geometry, at: Point, held: Held, what: &Trigger) -> Option<&str> {
        let under = geometry.at(at);
        self.picks
            .iter()
            .find(|pick| {
                pick.on.fits(what) && pick.held.is_none_or(|keys| keys == held) && under.iter().any(|anchor| anchor.kind == pick.over)
            })
            .map(|pick| pick.tool.as_str())
    }

    /// `self`, with `over`'s picks first: a theme's profile on top of the
    /// default one (a pick of the theme's wins where both match).
    #[must_use]
    pub fn over(&self, base: &Profile) -> Profile {
        let mut picks = self.picks.clone();
        picks.extend(base.picks.iter().cloned());
        Profile {
            name: self.name.clone(),
            picks,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Anchor, Rect};
    use alloc::vec;

    fn pick(over: &str, held: Held, tool: &str) -> Pick {
        Pick {
            over: over.into(),
            held: Some(held),
            on: Trigger::default(),
            tool: tool.into(),
        }
    }

    /// An item split into the zones a theme's item page declares.
    fn clip() -> Geometry {
        let r = |x, y, w, h| Rect { x, y, w, h };
        Geometry {
            anchors: vec![
                Anchor::new("lane:1", "lane", r(0.0, 0.0, 500.0, 60.0)),
                Anchor::new("item:1", "item", r(100.0, 0.0, 200.0, 60.0)).inside("lane:1"),
                Anchor::new("item:1@top", "item@top", r(100.0, 0.0, 200.0, 30.0)).inside("item:1"),
                Anchor::new("item:1@bottom", "item@bottom", r(100.0, 30.0, 200.0, 30.0)).inside("item:1"),
            ],
            ..Geometry::default()
        }
    }

    fn default_profile() -> Profile {
        Profile {
            name: "default".into(),
            picks: vec![pick("item", Held::NONE, "fts.move"), pick("lane", Held::NONE, "fts.marquee")],
        }
    }

    #[test]
    fn the_first_pick_that_applies_here_chooses_the_tool() {
        let at = |x, y| Point { x, y };
        let profile = default_profile();
        assert_eq!(
            profile.pick(&clip(), at(150.0, 10.0), Held::NONE),
            Some("fts.move"),
            "the item's pick, first in order, though the lane is under it too"
        );
        assert_eq!(profile.pick(&clip(), at(400.0, 10.0), Held::NONE), Some("fts.marquee"));
        assert_eq!(
            profile.pick(&clip(), at(150.0, 10.0), Held { alt: true, ..Held::NONE }),
            None,
            "nothing bound with alt"
        );
    }

    #[test]
    fn a_themes_smart_tool_picks_by_the_zone_within_the_clip_over_the_defaults() {
        let at = |x, y| Point { x, y };
        let smart = Profile {
            name: "pro-tools-smart".into(),
            picks: vec![
                pick("item@top", Held::NONE, "fts.time"),
                pick("item@bottom", Held::NONE, "fts.move"),
            ],
        }
        .over(&default_profile());
        assert_eq!(
            smart.pick(&clip(), at(150.0, 10.0), Held::NONE),
            Some("fts.time"),
            "the top half selects time"
        );
        assert_eq!(
            smart.pick(&clip(), at(150.0, 50.0), Held::NONE),
            Some("fts.move"),
            "the bottom half grabs"
        );
        assert_eq!(
            smart.pick(&clip(), at(400.0, 10.0), Held::NONE),
            Some("fts.marquee"),
            "the defaults still under it"
        );
    }
}

#[cfg(test)]
mod triggers {
    use super::*;
    use crate::geometry::{Anchor, Rect};
    use alloc::vec;

    #[test]
    fn a_pick_is_set_off_by_its_button_its_click_count_or_the_wheel() {
        let geometry = Geometry {
            anchors: vec![Anchor::new(
                "lane:1",
                "lane",
                Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 100.0,
                    h: 50.0,
                },
            )],
            ..Geometry::default()
        };
        let pick = |on: Trigger, tool: &str| Pick {
            over: "lane".into(),
            held: None,
            on,
            tool: tool.into(),
        };
        let profile = Profile {
            name: "test".into(),
            picks: vec![
                pick(Trigger::press(Button::Left, 2), "double"),
                pick(
                    Trigger::Press {
                        button: Button::Middle,
                        clicks: None,
                    },
                    "pan",
                ),
                pick(Trigger::press(Button::Right, 1), "menu"),
                pick(Trigger::Wheel, "wheel"),
                pick(Trigger::default(), "left"),
            ],
        };
        let at = Point { x: 10.0, y: 10.0 };
        let on = |what: Trigger| profile.pick_on(&geometry, at, Held::NONE, &what);
        assert_eq!(on(Trigger::press(Button::Left, 1)), Some("left"));
        assert_eq!(on(Trigger::press(Button::Left, 2)), Some("double"));
        assert_eq!(
            on(Trigger::press(Button::Middle, 1)),
            Some("pan"),
            "a middle drag starts with a middle press"
        );
        assert_eq!(on(Trigger::press(Button::Right, 1)), Some("menu"));
        assert_eq!(on(Trigger::Wheel), Some("wheel"));
        assert_eq!(on(Trigger::press(Button::Back, 1)), None);
    }
}
