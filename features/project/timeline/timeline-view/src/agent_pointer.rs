//! An agent's pointer in the arrangement: a press, a move, a release and
//! the wheel, handed to the same functions the mouse's events are, so what
//! an agent does there is what a person's mouse does — drawn as it goes (a
//! marquee, a razor area, an item's ghost, the ruler's loop) on the owner's
//! screen, and committed as the mouse would commit it.
//!
//! Pointer input is the window's own view input, not a document's action:
//! a press means something only against what one window draws, where it's
//! scrolled and zoomed, and lands as whatever action the tool under it
//! makes. So it's not in the action catalog; a host reaches it through the
//! window (Studio's control socket, `session point`) and the view answers
//! with the actions it committed.

use std::{cell::RefCell, rc::Rc};

use timeline_view_model::pointing::{Target, Unplaced};

/// One input to an agent's pointer, its place in timeline terms or window
/// pixels (`pointing::Target`).
#[derive(Debug, Clone, PartialEq)]
pub enum PointerInput {
    /// Pressed at `at`: `clicks` 2 is a double-click (pressed and let go).
    Press {
        at: Target,
        held: tool::Held,
        button: tool::Button,
        clicks: u8,
    },
    /// Moved to `to`, the button held if it was pressed.
    Move { to: Target, held: tool::Held },
    /// Let go, where it is unless `at` says.
    Release { at: Option<Target>, held: tool::Held },
    /// The wheel turned `lines` down (and `across` right), where it is
    /// unless `at` says.
    Wheel {
        at: Option<Target>,
        lines: f64,
        across: f64,
        held: tool::Held,
    },
    /// Only where `at` is in the window now: nothing done.
    Place { at: Target },
}

/// What an input did.
#[derive(Debug, Clone, PartialEq)]
pub struct Pointed {
    /// Where the pointer was before, in the window (none before its first input).
    pub from: Option<(f64, f64)>,
    /// Where it is now, in the window.
    pub at: (f64, f64),
    /// What the tools committed: the edits the mouse would have made here.
    pub committed: Vec<timeline_view_model::tools::Act>,
    /// The tool held after it (none: the button is up).
    pub holding: Option<timeline::Tool>,
    /// What this person is in the middle of after it (a marquee, a razor
    /// area, an item on its way), as it's drawn.
    pub gesture: Option<timeline::Gesture>,
}

/// What the view answers an input with.
pub(crate) type Feed = Rc<dyn Fn(PointerInput) -> Result<Pointed, Unplaced>>;

/// What arms one of the view's tools by id (whether it has one), and
/// says which is armed.
#[derive(Clone)]
pub(crate) struct Arm {
    pub arm: Rc<dyn Fn(&str) -> bool>,
    pub armed: Rc<dyn Fn() -> Option<String>>,
}

/// The arrangement drawn: its pointer, and its tools to arm.
#[derive(Default)]
struct Served {
    feed: Option<Feed>,
    arm: Option<Arm>,
}

/// A host's hold on the arrangement's pointer ([`ArrangementView`]'s
/// `pointer`): set each time the view renders, empty before.
///
/// [`ArrangementView`]: crate::ArrangementView
#[derive(Clone, Default)]
pub struct AgentPointer(Rc<RefCell<Served>>);

impl PartialEq for AgentPointer {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl AgentPointer {
    #[must_use]
    pub fn new() -> AgentPointer {
        AgentPointer::default()
    }

    /// `input` given to the arrangement, as the mouse's would be. Inside
    /// the window's runtime (its frame loop, or a test's `in_runtime`).
    ///
    /// # Errors
    /// When no arrangement has drawn, or the target isn't drawn.
    pub fn feed(&self, input: PointerInput) -> Result<Pointed, Unplaced> {
        // Out of the cell first: what the input does may render the view,
        // which sets the cell again.
        let feed = self
            .0
            .borrow()
            .feed
            .clone()
            .ok_or_else(|| Unplaced("no arrangement is drawn in this window".into()))?;
        feed(input)
    }

    /// The arrangement's pointer made tool `tool` (by id, `fts.zoom`):
    /// `arrangement.arm_tool`, what a held key arms.
    ///
    /// # Errors
    /// When no arrangement has drawn, or it has no such tool.
    pub fn arm(&self, tool: &str) -> Result<(), String> {
        let arm = self
            .0
            .borrow()
            .arm
            .clone()
            .ok_or_else(|| "no arrangement is drawn in this window".to_owned())?;
        if (arm.arm)(tool) {
            Ok(())
        } else {
            Err(format!("the arrangement has no tool {tool}"))
        }
    }

    /// Whether an arrangement is on screen to point at.
    #[must_use]
    pub fn is_drawn(&self) -> bool {
        self.0.borrow().feed.is_some()
    }

    /// The arrangement's armed tool, by id (none: nothing drawn, or none armed).
    #[must_use]
    pub fn armed(&self) -> Option<String> {
        let arm = self.0.borrow().arm.clone()?;
        (arm.armed)()
    }

    pub(crate) fn serve(&self, feed: Feed, arm: Arm) {
        *self.0.borrow_mut() = Served {
            feed: Some(feed),
            arm: Some(arm),
        };
    }

    /// The arrangement that served `feed` gone: nothing to point at (unless
    /// another has served since). Its own signals went with it.
    pub(crate) fn leave(&self, feed: &Feed) {
        let mut served = self.0.borrow_mut();
        if served.feed.as_ref().is_some_and(|serving| Rc::ptr_eq(serving, feed)) {
            *served = Served::default();
        }
    }
}
