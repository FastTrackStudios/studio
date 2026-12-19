//! The shell's slots: the toolbar row, the left panel, the right panel and
//! the status line. An app registers its parts ([`Registry`]); each of its
//! spaces declares what fills each slot ([`Layout`]); a person swaps, shows
//! and hides them ([`SlotAction`], one pure [`Layout::apply`]).
//!
//! A part is a component of no props: it reads what it draws from the
//! app's context, so the shell never knows an app's state.

use dioxus::prelude::*;

/// A toolbar or a panel an app offers.
#[derive(Clone, Copy)]
pub struct Part {
    /// Its name in a layout and an action (`"palette"`, `"text"`).
    pub id: &'static str,
    /// What a person calls it (a menu's, a toggle's title).
    pub name: &'static str,
    /// Whether it fills the toolbar row or a sidebar.
    pub kind: PartKind,
    /// The component that draws it.
    pub draw: fn() -> Element,
}

impl PartialEq for Part {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.name == other.name && self.kind == other.kind
    }
}

impl std::fmt::Debug for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Part")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// What a part fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    /// A row across the window under the control bar.
    Toolbar,
    /// A sidebar's content, left or right.
    Panel,
    /// The status line at the window's foot.
    Status,
}

/// Every part an app offers, by id.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Registry {
    parts: Vec<Part>,
}

impl Registry {
    /// `parts`, the first of each id kept.
    #[must_use]
    pub fn of(parts: impl IntoIterator<Item = Part>) -> Registry {
        let mut kept: Vec<Part> = Vec::new();
        for part in parts {
            if !kept.iter().any(|had| had.id == part.id) {
                kept.push(part);
            }
        }
        Registry { parts: kept }
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Part> {
        self.parts.iter().find(|part| part.id == id)
    }

    /// The parts of `kind`, in the order registered (a switcher's).
    pub fn of_kind(&self, kind: PartKind) -> impl Iterator<Item = &Part> {
        self.parts.iter().filter(move |part| part.kind == kind)
    }
}

/// A slot of the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    Toolbar,
    Left,
    Right,
    Status,
}

impl Slot {
    pub const ALL: [Slot; 4] = [Slot::Toolbar, Slot::Left, Slot::Right, Slot::Status];

    /// The kind of part it takes.
    #[must_use]
    pub fn takes(self) -> PartKind {
        match self {
            Slot::Toolbar => PartKind::Toolbar,
            Slot::Left | Slot::Right => PartKind::Panel,
            Slot::Status => PartKind::Status,
        }
    }
}

/// What fills a slot, and whether it shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Filled {
    /// The part's id; none: the slot is empty, and never shows.
    pub part: Option<&'static str>,
    pub shown: bool,
    /// A sidebar's width, points (the toolbar and status ignore it).
    pub width: f64,
}

impl Filled {
    /// Nothing in the slot.
    pub const EMPTY: Filled = Filled {
        part: None,
        shown: false,
        width: SIDEBAR_W,
    };

    /// `part`, shown.
    #[must_use]
    pub const fn with(part: &'static str) -> Filled {
        Filled {
            part: Some(part),
            shown: true,
            width: SIDEBAR_W,
        }
    }

    /// `part`, there but hidden until toggled.
    #[must_use]
    pub const fn hidden(part: &'static str) -> Filled {
        Filled {
            part: Some(part),
            shown: false,
            width: SIDEBAR_W,
        }
    }

    /// The part on show, if one is.
    #[must_use]
    pub fn showing(self) -> Option<&'static str> {
        self.part.filter(|_| self.shown)
    }
}

/// A sidebar's width to start with, points.
pub const SIDEBAR_W: f64 = 260.0;
/// The narrowest and widest a sidebar is dragged to, points.
pub const SIDEBAR_RANGE: (f64, f64) = (160.0, 640.0);

/// The narrowest the centre is let be, points, before a sidebar gives way.
pub const CENTRE_LEAST: f64 = 480.0;

/// What a space (or an app with one space) shows in each slot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub toolbar: Filled,
    pub left: Filled,
    pub right: Filled,
    pub status: Filled,
}

impl Layout {
    /// Every slot empty: the centre alone (Session's, its panels in its dock).
    pub const CENTRE_ONLY: Layout = Layout {
        toolbar: Filled::EMPTY,
        left: Filled::EMPTY,
        right: Filled::EMPTY,
        status: Filled::EMPTY,
    };

    #[must_use]
    pub fn slot(&self, slot: Slot) -> Filled {
        match slot {
            Slot::Toolbar => self.toolbar,
            Slot::Left => self.left,
            Slot::Right => self.right,
            Slot::Status => self.status,
        }
    }

    fn slot_mut(&mut self, slot: Slot) -> &mut Filled {
        match slot {
            Slot::Toolbar => &mut self.toolbar,
            Slot::Left => &mut self.left,
            Slot::Right => &mut self.right,
            Slot::Status => &mut self.status,
        }
    }

    /// As shown in a window `width` points wide: the centre keeps at least
    /// [`CENTRE_LEAST`], so the right panel goes first, then the left. What
    /// the person chose isn't changed: a wider window shows them again.
    #[must_use]
    pub fn fitted(self, width: f64) -> Layout {
        let mut shown = self;
        let room = |layout: &Layout| {
            width
                - [layout.left, layout.right]
                    .iter()
                    .filter(|side| side.showing().is_some())
                    .map(|side| side.width)
                    .sum::<f64>()
        };
        for side in [Slot::Right, Slot::Left] {
            if room(&shown) < CENTRE_LEAST {
                shown.slot_mut(side).shown = false;
            }
        }
        shown
    }

    /// The layout after `action`, or why it can't be done: the rule for
    /// every swap, show and hide.
    pub fn apply(&mut self, action: SlotAction, registry: &Registry) -> Result<(), SlotRefusal> {
        match action {
            SlotAction::Show { slot, shown } => {
                let filled = self.slot_mut(slot);
                if filled.part.is_none() && shown {
                    return Err(SlotRefusal::Empty { slot });
                }
                filled.shown = shown;
            }
            SlotAction::Toggle { slot } => {
                let shown = !self.slot(slot).shown;
                return self.apply(SlotAction::Show { slot, shown }, registry);
            }
            SlotAction::Put { slot, part } => {
                let Some(found) = registry.get(part) else {
                    return Err(SlotRefusal::Unknown { part: part.to_owned() });
                };
                if found.kind != slot.takes() {
                    return Err(SlotRefusal::WrongKind {
                        slot,
                        part: part.to_owned(),
                    });
                }
                let filled = self.slot_mut(slot);
                filled.part = Some(found.id);
                filled.shown = true;
            }
            SlotAction::ShowPart { slot, part } => {
                // The part on show: hidden. Another (or none showing): put there.
                if self.slot(slot).showing() == Some(part) {
                    self.slot_mut(slot).shown = false;
                } else {
                    return self.apply(SlotAction::Put { slot, part }, registry);
                }
            }
            SlotAction::Empty { slot } => {
                let filled = self.slot_mut(slot);
                filled.part = None;
                filled.shown = false;
            }
            SlotAction::Resize { slot, width } => {
                if !matches!(slot, Slot::Left | Slot::Right) {
                    return Err(SlotRefusal::NotASidebar { slot });
                }
                self.slot_mut(slot).width = width.clamp(SIDEBAR_RANGE.0, SIDEBAR_RANGE.1);
            }
        }
        Ok(())
    }
}

/// A change to the slots: a toolbar's or a palette's button, a key, an agent's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SlotAction {
    /// Show or hide what's in `slot`.
    Show { slot: Slot, shown: bool },
    /// Show it if hidden, hide it if shown.
    Toggle { slot: Slot },
    /// Put `part` in `slot`, shown (a swap: the right panel's Text for its Inspector).
    Put { slot: Slot, part: &'static str },
    /// A panel's own toggle: `part` on show in `slot` hides it; otherwise
    /// it is put there and shown.
    ShowPart { slot: Slot, part: &'static str },
    /// Nothing in `slot`.
    Empty { slot: Slot },
    /// A sidebar dragged to `width` points (kept in its range).
    Resize { slot: Slot, width: f64 },
}

/// Why a [`SlotAction`] was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotRefusal {
    /// No part of that id is registered.
    Unknown { part: String },
    /// The part doesn't go there (a toolbar in a sidebar).
    WrongKind { slot: Slot, part: String },
    /// Nothing is in the slot to show.
    Empty { slot: Slot },
    /// Only a sidebar has a width.
    NotASidebar { slot: Slot },
}

impl std::fmt::Display for SlotRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SlotRefusal::Unknown { part } => write!(f, "no part called {part}"),
            SlotRefusal::WrongKind { slot, part } => write!(f, "{part} doesn't go in the {slot:?} slot"),
            SlotRefusal::Empty { slot } => write!(f, "nothing in the {slot:?} slot to show"),
            SlotRefusal::NotASidebar { slot } => write!(f, "the {slot:?} slot has no width"),
        }
    }
}

impl std::error::Error for SlotRefusal {}

/// A top-level space of an app (Keyflow's Home and Chart): its tab's
/// title and the slots it starts with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Space {
    pub id: &'static str,
    pub title: &'static str,
    pub layout: Layout,
}

/// An app's spaces, the one on show, and each one's slots as the person
/// left them (a space's panels kept when they go to another and back).
#[derive(Debug, Clone, PartialEq)]
pub struct Spaces {
    spaces: Vec<Space>,
    current: usize,
}

impl Spaces {
    /// `spaces`, on the first.
    ///
    /// # Panics
    /// With no space: an app has at least one.
    #[must_use]
    pub fn of(spaces: Vec<Space>) -> Spaces {
        assert!(!spaces.is_empty(), "an app has at least one space");
        Spaces { spaces, current: 0 }
    }

    #[must_use]
    pub fn all(&self) -> &[Space] {
        &self.spaces
    }

    #[must_use]
    pub fn current(&self) -> &Space {
        &self.spaces[self.current]
    }

    /// Go to the space `id`; false when there's none of that id.
    pub fn go(&mut self, id: &str) -> bool {
        match self.spaces.iter().position(|space| space.id == id) {
            Some(n) => {
                self.current = n;
                true
            }
            None => false,
        }
    }

    /// `action` on the current space's slots.
    pub fn apply(&mut self, action: SlotAction, registry: &Registry) -> Result<(), SlotRefusal> {
        self.spaces[self.current].layout.apply(action, registry)
    }
}
