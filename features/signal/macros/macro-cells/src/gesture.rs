//! What a pointer on the cells does, as plain values: it knows no window and
//! no clock.

/// Less than this across is a tap, px.
const MEANT: f64 = 4.0;
/// Over a page that scrolls, it goes along the cell when it goes this many
/// times further across than up or down.
const ALONG: f64 = 1.7;
/// A finger that went this far and not along the cell scrolls the page,
/// however it goes on, px.
const SLOP: f64 = 10.0;

/// What turning a knob comes to. `Took` and `Let` are either end of one drag,
/// one step to undo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Turn {
    Took,
    /// To here, 0 to 1.
    To(f64),
    /// Back to rest: two taps, outside any drag.
    Rest,
    Let,
}

/// What a pointer that went `x` and `y` px from where it came down does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Goes {
    /// Nothing yet: it may be a tap.
    Nowhere,
    Along,
    /// It scrolls: it turns nothing any more.
    Elsewhere,
}

/// `scrolls`: the page under it does, up and down.
pub(crate) fn goes(x: f64, y: f64, scrolls: bool) -> Goes {
    let (x, y) = (x.abs(), y.abs());
    if x >= MEANT && (!scrolls || x > ALONG * y) {
        Goes::Along
    } else if scrolls && x.hypot(y) >= SLOP {
        Goes::Elsewhere
    } else {
        Goes::Nowhere
    }
}

/// A pointer come down on a cell.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Press {
    pub pointer: i32,
    /// The knob's.
    pub id: String,
    /// Where the knob was, 0 to 1.
    pub from: f64,
    /// Where it came down in the window, px.
    pub at: (f64, f64),
    /// How far it goes for the whole way, px.
    pub way: f64,
    /// The page under it scrolls, up and down.
    pub scrolls: bool,
    /// Tapped twice, the value is typed.
    pub types: bool,
}

/// What came of something a pointer did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Did {
    Turn(Turn),
    Tap,
    /// Asked to type the value, at a place in the window.
    Type(f64, f64),
}

/// The pointer on the cells, and the press before it. What it does comes with
/// the id of the knob it does it to.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Hand {
    press: Option<Press>,
    /// Where the press has its knob, once it turns it.
    turning: Option<f64>,
    /// The knob last pressed, while a second press on it is in time
    /// ([`Hand::late`]).
    once: Option<String>,
    /// That press was a tap, not told yet: a second may come.
    waits: bool,
    /// Which press this is, or the last one was.
    number: u32,
}

impl Hand {
    /// A pointer comes down. The second time on a knob is two taps, and holds
    /// nothing.
    pub fn down(&mut self, press: Press) -> Option<(String, Did)> {
        self.number = self.number.wrapping_add(1);
        self.turning = None;
        self.press = None;
        let waits = std::mem::take(&mut self.waits);
        let before = self.once.take();
        if before.as_ref() == Some(&press.id) {
            let did = if press.types {
                Did::Type(press.at.0, press.at.1)
            } else {
                Did::Turn(Turn::Rest)
            };
            return Some((press.id, did));
        }
        self.once = Some(press.id.clone());
        self.press = Some(press);
        // A tap on another knob gets no second.
        before.filter(|_| waits).map(|id| (id, Did::Tap))
    }

    /// The pointer is at `at` in the window now.
    pub fn moved(&mut self, at: (f64, f64)) -> Option<(String, Did)> {
        let press = self.press.as_mut()?;
        let (x, y) = (at.0 - press.at.0, at.1 - press.at.1);
        if self.turning.is_some() {
            let to = (press.from + x / press.way.max(1.0)).clamp(0.0, 1.0);
            self.turning = Some(to);
            return Some((press.id.clone(), Did::Turn(Turn::To(to))));
        }
        match goes(x, y, press.scrolls) {
            Goes::Nowhere => None,
            Goes::Along => {
                // From here, so it doesn't jump by the slop.
                press.at = at;
                self.turning = Some(press.from);
                self.once = None;
                Some((press.id.clone(), Did::Turn(Turn::Took)))
            }
            Goes::Elsewhere => {
                self.press = None;
                self.once = None;
                None
            }
        }
    }

    /// The pointer lets go: the end of a drag, or a tap, told at once only
    /// where a second press would be too late.
    pub fn up(&mut self) -> Option<(String, Did)> {
        let press = self.press.take()?;
        if self.turning.take().is_some() {
            return Some((press.id, Did::Turn(Turn::Let)));
        }
        self.waits = self.once.is_some();
        (!self.waits).then_some((press.id, Did::Tap))
    }

    /// The pointer is taken away, or its cell is: a drag ends there, and a
    /// tap wasn't one.
    pub fn gone(&mut self) -> Option<(String, Did)> {
        let press = self.press.take()?;
        self.once = None;
        self.turning.take().map(|_| (press.id, Did::Turn(Turn::Let)))
    }

    /// From now on a second press is too late to go with press `number`: a
    /// tap that waited for one is told.
    pub fn late(&mut self, number: u32) -> Option<(String, Did)> {
        if self.number != number {
            return None;
        }
        let id = self.once.take()?;
        std::mem::take(&mut self.waits).then_some((id, Did::Tap))
    }

    /// Where a pointer has the knob `id`, while it turns it.
    pub fn turning(&self, id: &str) -> Option<f64> {
        self.turning.filter(|_| self.is_on(id))
    }

    /// Whether a pointer is down on the knob `id`.
    pub fn is_on(&self, id: &str) -> bool {
        self.press.as_ref().is_some_and(|press| press.id == id)
    }

    pub fn is_turning(&self) -> bool {
        self.turning.is_some()
    }

    /// The pointer that is down.
    pub fn pointer(&self) -> Option<i32> {
        self.press.as_ref().map(|press| press.pointer)
    }

    pub fn number(&self) -> u32 {
        self.number
    }

    /// Whether press `number` is still down.
    pub fn holds(&self, number: u32) -> bool {
        self.press.is_some() && self.number == number
    }
}
