//! What a drag in the lanes does, by where it starts and which modifier
//! keys are held: data, not code, so a profile can change it. The defaults
//! are the owner's (2026-12-01): a plain drag on empty space marquee-selects
//! items (shift adds), Ctrl+drag makes a razor area (Shift+Ctrl adds one),
//! dragging a razor area moves what's in it, Alt pressed while already
//! dragging makes that a copy; Alt+drag on empty space selects time.
//!
//! The FastTrackStudio mouse map (`key-profiles`, `mouse-profile.styx`)
//! agrees on the marquee (`MM_CTX_TRACK` none / `<S->`) and on Alt copying
//! an item (`MM_CTX_ITEM <A->`); it binds Ctrl+drag on empty space to
//! drawing an empty MIDI item, which the owner's razor binding replaces
//! here. Ctrl is Cmd on macOS; Alt is Option.

/// The modifier keys held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Held {
    pub const NONE: Held = Held {
        ctrl: false,
        shift: false,
        alt: false,
    };
    pub const CTRL: Held = Held {
        ctrl: true,
        shift: false,
        alt: false,
    };
    pub const SHIFT: Held = Held {
        ctrl: false,
        shift: true,
        alt: false,
    };
    pub const ALT: Held = Held {
        ctrl: false,
        shift: false,
        alt: true,
    };
    pub const CTRL_SHIFT: Held = Held {
        ctrl: true,
        shift: true,
        alt: false,
    };
    pub const CTRL_ALT: Held = Held {
        ctrl: true,
        shift: false,
        alt: true,
    };
}

/// Where a drag starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Lane space with no item under it.
    EmptyLane,
    /// An item's body.
    Item,
    /// Within a few pixels of an item's edge.
    ItemEdge,
    /// Inside one of this person's razor areas.
    RazorArea,
    /// A take lane of a track whose lanes are shown.
    TakeLane,
    /// An item's fade handle: its top corner, where the fade ends.
    FadeHandle,
}

/// What a drag does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Does {
    /// Select the items inside the rectangle, and nothing else.
    Marquee,
    /// Add the items inside the rectangle to the selection.
    MarqueeAdd,
    /// Select the time dragged across.
    SelectTime,
    /// A razor area over the tracks and time dragged across, replacing the others.
    Razor,
    /// A razor area added to the others.
    RazorAdd,
    /// Move what's in the razor areas (items split at their edges).
    MoveRazor,
    /// Move the item.
    MoveItem,
    /// Copy the item to where it's let go.
    CopyItem,
    /// Trim the item's edge.
    Trim,
    /// Swipe a comp area on the lane.
    Swipe,
    /// Drag the fade's length.
    Fade,
    /// Slip the item's content under it (the item stays).
    Slip,
}

/// One binding: a drag from `place` with exactly `held` does `does`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub place: Place,
    pub held: Held,
    pub does: Does,
}

/// Every drag binding, and the keys that change a drag under way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bindings {
    pub drags: Vec<Binding>,
    /// Held when a move is let go: it copies instead (pressed while dragging).
    pub copy_while_dragging: Held,
    /// Held on a click on an item: it's added to the selection.
    pub add_to_selection: Held,
}

impl Default for Bindings {
    fn default() -> Bindings {
        use Does::*;
        use Place::*;
        let bind = |place, held, does| Binding { place, held, does };
        Bindings {
            drags: vec![
                bind(EmptyLane, Held::NONE, Marquee),
                bind(EmptyLane, Held::SHIFT, MarqueeAdd),
                bind(EmptyLane, Held::ALT, SelectTime),
                bind(EmptyLane, Held::CTRL, Razor),
                bind(EmptyLane, Held::CTRL_SHIFT, RazorAdd),
                bind(Item, Held::NONE, MoveItem),
                bind(Item, Held::ALT, CopyItem),
                bind(Item, Held::CTRL_ALT, Slip),
                bind(Item, Held::CTRL, Razor),
                bind(Item, Held::CTRL_SHIFT, RazorAdd),
                bind(ItemEdge, Held::NONE, Trim),
                bind(ItemEdge, Held::CTRL, Razor),
                bind(ItemEdge, Held::CTRL_SHIFT, RazorAdd),
                bind(RazorArea, Held::NONE, MoveRazor),
                bind(RazorArea, Held::CTRL, Razor),
                bind(RazorArea, Held::CTRL_SHIFT, RazorAdd),
                bind(TakeLane, Held::NONE, Swipe),
                bind(FadeHandle, Held::NONE, Fade),
                bind(TakeLane, Held::ALT, SelectTime),
                bind(TakeLane, Held::CTRL, Razor),
                bind(TakeLane, Held::CTRL_SHIFT, RazorAdd),
            ],
            copy_while_dragging: Held::ALT,
            add_to_selection: Held::CTRL,
        }
    }
}

impl Bindings {
    /// What a drag from `place` with `held` does, if anything.
    pub fn does(&self, place: Place, held: Held) -> Option<Does> {
        self.drags
            .iter()
            .find(|binding| binding.place == place && binding.held == held)
            .map(|binding| binding.does)
    }

    /// Whether `held` includes the copy keys (Alt pressed while dragging).
    pub fn copies(&self, held: Held) -> bool {
        let want = self.copy_while_dragging;
        (!want.ctrl || held.ctrl) && (!want.shift || held.shift) && (!want.alt || held.alt) && want != Held::NONE
    }

    /// Every binding in words, for the interactions page: (where, keys, what).
    pub fn described(&self) -> Vec<(String, String, String)> {
        let keys = |held: Held| {
            let words: Vec<&str> = [(held.ctrl, "Ctrl"), (held.shift, "Shift"), (held.alt, "Alt")]
                .into_iter()
                .filter(|(on, _)| *on)
                .map(|(_, word)| word)
                .collect();
            if words.is_empty() { "none".to_owned() } else { words.join("+") }
        };
        self.drags
            .iter()
            .map(|b| (format!("{:?}", b.place), keys(b.held), format!("{:?}", b.does)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_owners_defaults() {
        let bindings = Bindings::default();
        assert_eq!(bindings.does(Place::EmptyLane, Held::NONE), Some(Does::Marquee));
        assert_eq!(bindings.does(Place::EmptyLane, Held::CTRL), Some(Does::Razor));
        assert_eq!(bindings.does(Place::EmptyLane, Held::CTRL_SHIFT), Some(Does::RazorAdd));
        assert_eq!(bindings.does(Place::RazorArea, Held::NONE), Some(Does::MoveRazor));
        assert_eq!(bindings.does(Place::Item, Held::ALT), Some(Does::CopyItem));
        assert_eq!(bindings.does(Place::ItemEdge, Held::ALT), None, "nothing bound");
        assert_eq!(bindings.does(Place::FadeHandle, Held::NONE), Some(Does::Fade));
        assert_eq!(bindings.does(Place::Item, Held::CTRL_ALT), Some(Does::Slip));
        for place in [Place::EmptyLane, Place::Item, Place::ItemEdge, Place::RazorArea, Place::TakeLane] {
            assert_eq!(
                bindings.does(place, Held::CTRL),
                Some(Does::Razor),
                "a razor starts anywhere: {place:?}"
            );
        }
        assert!(
            bindings.copies(Held::ALT)
                && bindings.copies(Held {
                    ctrl: true,
                    shift: false,
                    alt: true
                })
        );
        assert!(!bindings.copies(Held::NONE));
    }

    #[test]
    fn a_binding_changed_as_data_changes_what_a_drag_does() {
        let mut bindings = Bindings::default();
        bindings.drags.retain(|b| b.does != Does::Razor);
        bindings.drags.push(Binding {
            place: Place::EmptyLane,
            held: Held::ALT,
            does: Does::Razor,
        });
        assert_eq!(
            bindings.does(Place::EmptyLane, Held::ALT),
            Some(Does::SelectTime),
            "the first binding found wins"
        );
        bindings
            .drags
            .retain(|b| !(b.place == Place::EmptyLane && b.held == Held::ALT && b.does == Does::SelectTime));
        assert_eq!(bindings.does(Place::EmptyLane, Held::ALT), Some(Does::Razor));
    }
}
