//! Fingers on an effect's picture, as a phone has it. The first takes the
//! handle nearest to it and moves it from where it stood: from anywhere on
//! the picture, except where a tap on its empty ground adds something (an
//! EQ's band), which takes only what is within a thumb's reach. A second
//! finger spreads the picked band: wider apart, wider.

use frame::embed::{Button, Modifiers, Pointer};

use crate::Change;
use crate::hand::{Hand, Heard, Press};
use crate::surface::PanelSurface;
use effect_face::Held;

/// How far beside a handle it is still taken, designed px: with the handle's
/// own size, a thumb's width.
const REACH: f64 = 18.0;
/// A finger that went less far than this tapped.
const TAP_PX: f64 = 10.0;
/// One on a handle moves it from here on, so that a press leaves it alone.
const SLOP: f64 = 5.0;
/// The least two fingers are apart, for what they spread not to jump.
const APART: f64 = 24.0;

type Point = (f64, f64);

/// The fingers on one picture. Points are in its designed coordinates,
/// times in ms.
#[derive(Debug, Default)]
pub struct Fingers {
    /// Each finger down, by its own number, the first first.
    down: Vec<(i32, Point)>,
    on: On,
    /// Only parameters actually moved are put back on cancellation.
    before: Held,
    moved: std::collections::BTreeSet<String>,
    /// A tap means something to the page around the picture: it adds nothing.
    presses: bool,
    /// The last touch was one finger that didn't move.
    pressed: bool,
}

/// What they are doing.
#[derive(Debug, Default)]
enum On {
    #[default]
    Nothing,
    /// The first plays the picture, `off` from where it touches; it came
    /// down at `still` and hasn't moved from there.
    Playing { off: Point, still: Option<Point> },
    /// The first came down on ground that adds something.
    Ground { at: Point },
    /// Two spread the control `address`, which was at `from` when they were
    /// `apart`.
    Spreading { address: String, from: f64, apart: f64 },
    /// Nothing more until all are up.
    Over,
}

impl Fingers {
    /// On a picture where a tap is the page's ([`Fingers::was_a_press`]).
    #[must_use]
    pub fn for_presses() -> Fingers {
        Fingers {
            presses: true,
            ..Fingers::default()
        }
    }

    /// Whether the touch that just ended was a press, without a slide.
    #[must_use]
    pub fn was_a_press(&self) -> bool {
        self.pressed && self.down.is_empty()
    }

    /// Finger `id` came down at `at`. Two of them spread `spread`, a control's
    /// address and where it is.
    pub fn down(
        &mut self,
        (hand, panel): (&mut Hand, &mut PanelSurface),
        (id, at): (i32, Point),
        spread: Option<(String, f64)>,
        t: f64,
    ) -> Heard {
        self.down.retain(|(other, _)| *other != id);
        self.down.push((id, at));
        self.pressed = false;
        match (self.down.len(), &self.on) {
            (1, _) => self.first(hand, panel, at, t),
            (2, On::Playing { .. } | On::Ground { .. }) => {
                let was_playing = matches!(self.on, On::Playing { .. });
                let mut heard = if was_playing {
                    hand.release(panel, self.first_at(), Button::Left, t)
                } else {
                    Heard::default()
                };
                self.on = match spread {
                    Some((address, from)) => {
                        // One gesture with what the first finger did.
                        heard.held = (heard.held != Some(false)).then_some(true);
                        On::Spreading {
                            address,
                            from,
                            apart: self.apart(),
                        }
                    }
                    None => On::Over,
                };
                heard
            }
            _ => Heard::default(),
        }
    }

    fn first(&mut self, hand: &mut Hand, panel: &mut PanelSurface, at: Point, t: f64) -> Heard {
        self.before.clone_from(panel.held_values());
        self.moved.clear();
        if self.presses {
            hand.forget_press();
        }
        let near = panel.grip_near(at, REACH);
        let far_from_all = near.is_none() && panel.is_ground(at.0, at.1);
        if far_from_all && panel.takes_double_click(at.0, at.1) {
            self.on = On::Ground { at };
            return Heard::default();
        }
        let anywhere = far_from_all.then(|| panel.grip_near(at, f64::INFINITY)).flatten();
        let grip = near.or(anywhere).unwrap_or(at);
        self.on = On::Playing {
            off: (grip.0 - at.0, grip.1 - at.1),
            still: Some(at),
        };
        hand.by_finger();
        let press = Press {
            at: grip,
            button: Button::Left,
            mods: Modifiers::default(),
        };
        let mut heard = hand.press(panel, press, t);
        if self.presses {
            heard.changes.clear();
        }
        heard
    }

    /// Finger `id` is at `at`.
    pub fn moved(&mut self, (hand, panel): (&mut Hand, &mut PanelSurface), (id, at): (i32, Point), t: f64) -> Heard {
        let Some(finger) = self.down.iter_mut().find(|(finger, _)| *finger == id) else {
            return Heard::default();
        };
        finger.1 = at;
        let first = self.down[0].0 == id;
        let wide = self.apart();
        let heard = match &mut self.on {
            On::Playing { still: Some(from), .. } if first && far(*from, at) <= SLOP => Heard::default(),
            On::Playing { off, still } if first => {
                // From here on, less what it took to be a slide.
                if let Some(from) = still.take() {
                    let part = SLOP / far(from, at);
                    off.0 -= (at.0 - from.0) * part;
                    off.1 -= (at.1 - from.1) * part;
                }
                hand.moved(panel, self.first_at(), Modifiers::default(), t)
            }
            On::Ground { at: from } if first && far(*from, at) > TAP_PX => {
                self.on = On::Over;
                Heard::default()
            }
            // Wider apart is wider, which is a lower Q.
            On::Spreading { address, from, apart } => Heard {
                changes: panel.set(address, *from * *apart / wide),
                ..Heard::default()
            },
            _ => Heard::default(),
        };
        for change in &heard.changes {
            if let Change::Parameter { id, .. } = change {
                self.moved.insert(id.clone());
            }
        }
        heard
    }

    /// Finger `id` came up.
    pub fn up(&mut self, (hand, panel): (&mut Hand, &mut PanelSurface), id: i32, t: f64) -> Heard {
        let first = self.down.first().is_some_and(|(finger, _)| *finger == id);
        let at = self.first_at();
        self.down.retain(|(finger, _)| *finger != id);
        let done = std::mem::replace(&mut self.on, On::Over);
        self.pressed = first && matches!(done, On::Playing { still: Some(_), .. } | On::Ground { .. });
        let mut heard = match done {
            On::Playing { .. } if first => hand.release(panel, at, Button::Left, t),
            On::Ground { at: (x, y) } if first && !self.presses => {
                let button = Button::Left;
                let mut changes = panel.pointer(Pointer::DoubleClick { x, y, button }, t);
                changes.extend(panel.pointer(Pointer::Up { x, y, button }, t));
                changes.extend(panel.poll(t));
                Heard {
                    changes,
                    ..Heard::default()
                }
            }
            On::Spreading { .. } => Heard {
                held: Some(false),
                ..Heard::default()
            },
            other => {
                self.on = other;
                Heard::default()
            }
        };
        if self.pressed && self.presses {
            heard.changes.clear();
        }
        if self.down.is_empty() {
            self.on = On::Nothing;
        }
        heard
    }

    /// The system took the touch away: what a finger moved goes back.
    pub fn cancel(&mut self, (hand, panel): (&mut Hand, &mut PanelSurface), t: f64) -> Heard {
        self.down.clear();
        let mut heard = match std::mem::take(&mut self.on) {
            On::Playing { .. } => hand.cancel(panel, t),
            On::Spreading { .. } => Heard {
                held: Some(false),
                ..Heard::default()
            },
            On::Nothing | On::Ground { .. } | On::Over => return Heard::default(),
        };
        let schema = panel.package().face.schema();
        heard.changes = std::mem::take(&mut self.moved)
            .into_iter()
            .map(|id| {
                let value = schema.value(&self.before, &id);
                Change::Parameter { id, value }
            })
            .collect();
        heard
    }

    /// Whether a finger holds a handle or spreads something.
    #[must_use]
    pub fn hold(&self) -> bool {
        matches!(self.on, On::Playing { .. } | On::Spreading { .. })
    }

    /// What two fingers spread, while they do.
    #[must_use]
    pub fn spreads(&self) -> Option<&str> {
        match &self.on {
            On::Spreading { address, .. } => Some(address),
            _ => None,
        }
    }

    /// Where the first finger holds the picture.
    fn first_at(&self) -> Point {
        let at = self.down.first().map_or((0.0, 0.0), |(_, at)| *at);
        match self.on {
            On::Playing { off, .. } => (at.0 + off.0, at.1 + off.1),
            _ => at,
        }
    }

    fn apart(&self) -> f64 {
        match self.down[..] {
            [(_, a), (_, b), ..] => far(a, b).max(APART),
            _ => APART,
        }
    }
}

fn far(a: Point, b: Point) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}
