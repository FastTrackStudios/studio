//! A hand on a panel: what a window's presses, moves, wheel and keys do to
//! it. The standard controls first (a double-click on a parameter resets
//! it, Alt+double-click types its value; on a band's point in the EQ that is
//! its gain), everything else to the face.

use crate::surface::{KeyPress, PanelSurface};
use crate::view::Change;
use frame::embed::{Button, Modifiers, Pointer};

/// Two presses this close in time and place are a double-click.
const DOUBLE_MS: f64 = 320.0;
const DOUBLE_PX: f64 = 5.0;
/// A finger comes down less exactly.
const DOUBLE_FINGER_PX: f64 = 26.0;

/// What a hand did, for the panel around the face to hand on.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Heard {
    /// The block's changes, in order.
    pub changes: Vec<Change>,
    /// A control asked to be typed into (Alt+double-click).
    pub entry: Option<String>,
    /// The control last touched, for the readout.
    pub touched: Option<String>,
    /// The button went down on the face, or came up: what's held between
    /// is one gesture, however still the hand is.
    pub held: Option<bool>,
}

impl Heard {
    /// Whether there is anything to hand on.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.entry.is_none() && self.touched.is_none() && self.held.is_none()
    }

    /// What `more` heard, after this.
    pub fn and(&mut self, more: Heard) {
        self.changes.extend(more.changes);
        self.entry = more.entry.or(self.entry.take());
        self.touched = more.touched.or(self.touched.take());
        self.held = more.held.or(self.held);
    }
}

fn changed(changes: Vec<Change>) -> Heard {
    Heard {
        changes,
        ..Heard::default()
    }
}

/// The mouse button, and what's held with it, of a press.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Press {
    pub at: (f64, f64),
    pub button: Button,
    pub mods: Modifiers,
}

/// A modifier key by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modifier {
    Shift,
    /// Alt, or Option.
    Alt,
    /// Ctrl, or Cmd.
    Command,
}

/// The hand on one panel. Points are in the panel's designed coordinates,
/// times in ms.
#[derive(Debug, Default)]
pub struct Hand {
    /// The last press, unless it was a double-click's second.
    last: Option<(f64, (f64, f64))>,
    /// The left button is down on the face.
    holds: bool,
    /// It is a finger.
    finger: bool,
    /// The control whose value is typed once the button comes up. Not
    /// before: the click gives the panel the keyboard as it ends, and would
    /// take it from a field already open.
    types: Option<String>,
    /// The file the pressed button chooses, its list opened once the button
    /// comes up on it: it is typed into as well.
    picks: Option<String>,
    /// Where the pointer last was.
    at: (f64, f64),
    mods: Modifiers,
}

impl Hand {
    /// It is a finger from now on.
    pub fn by_finger(&mut self) {
        self.finger = true;
    }

    /// A press owned by the surrounding page cannot also reset a knob.
    pub(crate) fn forget_press(&mut self) {
        self.last = None;
    }

    /// A button went down.
    pub fn press(&mut self, panel: &mut PanelSurface, press: Press, t: f64) -> Heard {
        let (x, y) = press.at;
        self.at = press.at;
        self.hold(panel, press.mods);
        match press.button {
            Button::Left => {}
            Button::Right => return changed(panel.context_click(x, y, t)),
            Button::Middle => return Heard::default(),
        }
        self.types = None;
        self.picks = None;
        let near = if self.finger { DOUBLE_FINGER_PX } else { DOUBLE_PX };
        let double = self
            .last
            .is_some_and(|(at, (lx, ly))| t - at <= DOUBLE_MS && (x - lx).hypot(y - ly) <= near);
        self.last = (!double).then_some((t, press.at));
        let parameter = panel.parameter_at(x, y);
        let mut heard = Heard {
            touched: parameter.clone(),
            ..Heard::default()
        };
        // A point that stands at a level keeps its place: only the level goes
        // back, or is typed.
        if double && let Some(address) = parameter.or_else(|| panel.level_at(x, y)) {
            if press.mods.option {
                self.types = Some(panel.said(&address));
            } else {
                // One with nothing to write has nothing to reset.
                heard.changes = panel.reset(&address).unwrap_or_default();
            }
            return heard;
        }
        self.holds = true;
        heard.held = Some(true);
        let button = Button::Left;
        heard.changes = if double && panel.takes_double_click(x, y) {
            panel.pointer(Pointer::DoubleClick { x, y, button }, t)
        } else {
            panel.pointer(
                Pointer::Down {
                    x,
                    y,
                    button,
                    mods: press.mods,
                },
                t,
            )
        };
        heard.changes.retain(|change| {
            let Change::Pick(key) = change else { return true };
            self.picks = Some(key.clone());
            false
        });
        heard
    }

    /// The pointer moved, with `mods` held.
    pub fn moved(&mut self, panel: &mut PanelSurface, (x, y): (f64, f64), mods: Modifiers, t: f64) -> Heard {
        self.at = (x, y);
        self.hold(panel, mods);
        changed(panel.pointer(Pointer::Move { x, y }, t))
    }

    /// `button` came up.
    pub fn release(&mut self, panel: &mut PanelSurface, (x, y): (f64, f64), button: Button, t: f64) -> Heard {
        match button {
            Button::Right => changed(panel.context_release(x, y, t)),
            Button::Middle => Heard::default(),
            Button::Left if !self.holds => Heard {
                entry: self.types.take(),
                ..Heard::default()
            },
            Button::Left => {
                self.holds = false;
                let mut changes = panel.pointer(Pointer::Up { x, y, button }, t);
                changes.extend(panel.poll(t));
                let picks = self.picks.take().filter(|key| panel.action_at(x, y).as_ref() == Some(key));
                changes.extend(picks.map(Change::Pick));
                Heard {
                    changes,
                    held: Some(false),
                    ..Heard::default()
                }
            }
        }
    }

    /// The pointer left the panel: nothing is under it any more. A drag
    /// goes on until its button comes up.
    pub fn leave(&mut self, panel: &mut PanelSurface, t: f64) -> Heard {
        if self.holds {
            Heard::default()
        } else {
            changed(panel.pointer(Pointer::Leave, t))
        }
    }

    /// The gesture was taken away (a touch the system claimed): a drag puts
    /// back what it moved.
    pub fn cancel(&mut self, panel: &mut PanelSurface, t: f64) -> Heard {
        self.types = None;
        self.picks = None;
        let held = std::mem::take(&mut self.holds).then_some(false);
        Heard {
            changes: panel.pointer(Pointer::Leave, t),
            held,
            ..Heard::default()
        }
    }

    /// The window lost the keyboard: the keys held on the face, the
    /// modifiers too, are let go. A drag goes on.
    pub fn unfocus(&mut self, panel: &mut PanelSurface, t: f64) -> Heard {
        self.hold(panel, Modifiers::default());
        changed(panel.unfocus(t))
    }

    /// The panel goes away under the hand, for another view or for good:
    /// what is pressed on it is let go where it is, and its last changes are
    /// these.
    pub fn close(&mut self, panel: &mut PanelSurface, t: f64) -> Heard {
        self.types = None;
        self.picks = None;
        let mut heard = self.release(panel, self.at, Button::Left, t);
        heard.and(changed(panel.close(t)));
        heard
    }

    /// The wheel turned `notches` up at a point.
    pub fn wheel(&mut self, panel: &mut PanelSurface, (x, y): (f64, f64), notches: f64, mods: Modifiers, t: f64) -> Heard {
        self.hold(panel, mods);
        changed(panel.pointer(Pointer::Wheel { x, y, notches, mods }, t))
    }

    /// A modifier went down or came up, by itself: a drag under way feels it.
    pub fn modifier(&mut self, panel: &mut PanelSurface, key: Modifier, down: bool) {
        let mut mods = self.mods;
        match key {
            Modifier::Shift => mods.fine = down,
            Modifier::Alt => mods.option = down,
            Modifier::Command => mods.alt = down,
        }
        self.hold(panel, mods);
    }

    /// A key went down on the face: what it did, or `None` when the face
    /// has no use for it.
    pub fn key(&mut self, panel: &mut PanelSurface, press: KeyPress, t: f64) -> Option<Heard> {
        self.hold(panel, press.mods);
        panel.key(press, t).map(changed)
    }

    fn hold(&mut self, panel: &mut PanelSurface, mods: Modifiers) {
        if mods != self.mods {
            self.mods = mods;
            panel.modifiers(mods);
        }
    }
}
