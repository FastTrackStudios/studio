//! What a drag in the lanes does, by where it starts and which modifier
//! keys are held: data, not code, so a profile can change it. The defaults
//! are the owner's (2026-12-01): a plain drag on empty space marquee-selects
//! items (shift adds), Ctrl+drag makes a razor area (Shift+Ctrl adds one),
//! dragging a razor area moves what's in it, Alt pressed while already
//! dragging makes that a copy; Alt+drag on empty space selects time.
//!
//! The factory's mouse map (`factory-settings`, `mouse-profile.styx`)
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
    /// Anywhere along an item's fade.
    Fade,
    /// The line across a selected audio item at its own gain.
    GainLine,
    /// Where two items on a track overlap.
    Crossfade,
    /// Where two items on a track just touch.
    Boundary,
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
    /// Pull the note under the pointer into time, the sound beside it stretched to fit.
    Pull,
    /// Stretch the item to its edge: its content faster or slower, at its pitch.
    Stretch,
    /// Drag the item's own gain, up for louder (Shift: finely).
    Gain,
    /// Bend the fade's curve, up for louder.
    FadeCurve,
    /// Click: the fade's next shape.
    NextFadeShape,
    /// The crossfade: its middle moves both items' edges, an edge of it widens it.
    Crossfade,
    /// Move the edit point between two items: both their edges.
    Roll,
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
    pub gestures: Vec<key_bindings::MouseBinding>,
    pub wheel: Vec<key_bindings::WheelBinding>,
    pub drags: Vec<Binding>,
    /// Held when a move is let go: it copies instead (pressed while dragging).
    pub copy_while_dragging: Held,
    /// Held on a click on an item: it's added to the selection.
    pub add_to_selection: Held,
    /// Drags a tool of yours takes (`ext.<name>`, `tool_script`): from a
    /// place with exactly these keys held, in place of a behaviour.
    pub yours: Vec<(Place, Held, String)>,
}

/// The prefix of a tool of yours: `ext.splitter`.
pub const YOUR_TOOL: &str = "ext.";

impl Default for Bindings {
    fn default() -> Bindings {
        use Does::*;
        use Place::*;
        let bind = |place, held, does| Binding { place, held, does };
        Bindings {
            gestures: Vec::new(),
            wheel: Vec::new(),
            drags: vec![
                bind(EmptyLane, Held::NONE, Marquee),
                bind(EmptyLane, Held::SHIFT, MarqueeAdd),
                bind(EmptyLane, Held::ALT, SelectTime),
                bind(EmptyLane, Held::CTRL, Razor),
                bind(EmptyLane, Held::CTRL_SHIFT, RazorAdd),
                bind(Item, Held::NONE, MoveItem),
                bind(Item, Held::ALT, CopyItem),
                bind(Item, Held::CTRL_ALT, Slip),
                bind(Item, Held::SHIFT, Pull),
                bind(Item, Held::CTRL, Razor),
                bind(Item, Held::CTRL_SHIFT, RazorAdd),
                bind(ItemEdge, Held::NONE, Trim),
                bind(ItemEdge, Held::CTRL, Razor),
                bind(ItemEdge, Held::CTRL_SHIFT, RazorAdd),
                bind(RazorArea, Held::NONE, MoveRazor),
                bind(RazorArea, Held::CTRL, Razor),
                bind(RazorArea, Held::CTRL_SHIFT, RazorAdd),
                bind(TakeLane, Held::NONE, Swipe),
                bind(FadeHandle, Held::NONE, Does::Fade),
                bind(FadeHandle, Held::ALT, FadeCurve),
                bind(FadeHandle, Held::SHIFT, NextFadeShape),
                bind(Place::Fade, Held::ALT, FadeCurve),
                bind(Place::Fade, Held::SHIFT, NextFadeShape),
                bind(ItemEdge, Held::ALT, Stretch),
                bind(GainLine, Held::NONE, Gain),
                bind(GainLine, Held::SHIFT, Gain),
                bind(Place::Crossfade, Held::NONE, Does::Crossfade),
                bind(Boundary, Held::CTRL, Roll),
                bind(TakeLane, Held::ALT, SelectTime),
                bind(TakeLane, Held::CTRL, Razor),
                bind(TakeLane, Held::CTRL_SHIFT, RazorAdd),
            ],
            copy_while_dragging: Held::ALT,
            add_to_selection: Held::CTRL,
            yours: Vec::new(),
        }
    }
}

impl Place {
    /// Every place, in the order the Action List shows them.
    pub const ALL: [Place; 10] = [
        Place::EmptyLane,
        Place::Item,
        Place::ItemEdge,
        Place::FadeHandle,
        Place::Fade,
        Place::GainLine,
        Place::Crossfade,
        Place::Boundary,
        Place::RazorArea,
        Place::TakeLane,
    ];

    /// Its name in the mouse map (`item_edge`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Place::EmptyLane => "empty_lane",
            Place::Item => "item",
            Place::ItemEdge => "item_edge",
            Place::RazorArea => "razor_area",
            Place::TakeLane => "take_lane",
            Place::FadeHandle => "fade_handle",
            Place::Fade => "fade",
            Place::GainLine => "gain_line",
            Place::Crossfade => "crossfade",
            Place::Boundary => "boundary",
        }
    }

    /// The place a name names.
    #[must_use]
    pub fn named(name: &str) -> Option<Place> {
        Place::ALL.into_iter().find(|place| place.name() == name)
    }

    /// What a drag from here can do: what [`crate::drag::grab`] takes hold
    /// of from it (a fade only from its handle, a trim only from an edge).
    #[must_use]
    pub fn offers(self) -> Vec<Does> {
        use Does::*;
        let anywhere = [Marquee, MarqueeAdd, SelectTime, Razor, RazorAdd];
        let own: &[Does] = match self {
            Place::EmptyLane => &[],
            Place::Item => &[MoveItem, CopyItem, Slip, Pull],
            Place::ItemEdge => &[Trim, Stretch, MoveItem, CopyItem, Slip],
            Place::FadeHandle => &[Fade, FadeCurve, NextFadeShape, Trim, MoveItem, CopyItem],
            Place::Fade => &[FadeCurve, NextFadeShape, MoveItem, CopyItem, Slip, Pull],
            Place::GainLine => &[Gain, MoveItem, CopyItem, Slip, Pull],
            Place::Crossfade => &[Crossfade, Roll, MoveItem, CopyItem, Slip],
            Place::Boundary => &[Roll, MoveItem, CopyItem, Slip],
            Place::RazorArea => &[MoveRazor],
            Place::TakeLane => &[Swipe],
        };
        anywhere.into_iter().chain(own.iter().copied()).collect()
    }
}

impl Does {
    /// Every behaviour.
    pub const ALL: [Does; 19] = [
        Does::Marquee,
        Does::MarqueeAdd,
        Does::SelectTime,
        Does::Razor,
        Does::RazorAdd,
        Does::MoveRazor,
        Does::MoveItem,
        Does::CopyItem,
        Does::Trim,
        Does::Swipe,
        Does::Fade,
        Does::Slip,
        Does::Pull,
        Does::Stretch,
        Does::Gain,
        Does::FadeCurve,
        Does::NextFadeShape,
        Does::Crossfade,
        Does::Roll,
    ];

    /// Its name in the mouse map (`drag.move_item`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Does::Marquee => "drag.marquee",
            Does::MarqueeAdd => "drag.marquee_add",
            Does::SelectTime => "drag.select_time",
            Does::Razor => "drag.razor",
            Does::RazorAdd => "drag.razor_add",
            Does::MoveRazor => "drag.move_razor",
            Does::MoveItem => "drag.move_item",
            Does::CopyItem => "drag.copy_item",
            Does::Trim => "drag.trim",
            Does::Swipe => "drag.swipe",
            Does::Fade => "drag.fade",
            Does::Slip => "drag.slip",
            Does::Pull => "drag.pull",
            Does::Stretch => "drag.stretch",
            Does::Gain => "drag.gain",
            Does::FadeCurve => "drag.fade_curve",
            Does::NextFadeShape => "drag.next_fade_shape",
            Does::Crossfade => "drag.crossfade",
            Does::Roll => "drag.roll",
        }
    }

    /// The behaviour a name names.
    #[must_use]
    pub fn named(name: &str) -> Option<Does> {
        Does::ALL.into_iter().find(|does| does.name() == name)
    }
}

impl Held {
    /// The keys as the key-bindings contract holds them (Cmd is Ctrl here).
    #[must_use]
    pub fn of(held: key_bindings::Modifiers) -> Held {
        Held {
            ctrl: held.ctrl || held.meta,
            shift: held.shift,
            alt: held.alt,
        }
    }

    /// As the contract holds them.
    #[must_use]
    pub fn modifiers(self) -> key_bindings::Modifiers {
        key_bindings::Modifiers {
            ctrl: self.ctrl,
            alt: self.alt,
            shift: self.shift,
            meta: false,
        }
    }
}

/// The window's mouse map, shared with what changes it (the window, as
/// your changes arrive): read as the arrangement renders, `.0` moving on
/// at each change. A context the app provides; none is the factory's.
#[derive(Debug, Clone, Default)]
pub struct MouseMap(pub std::rc::Rc<std::cell::RefCell<(u64, Bindings)>>);

/// A change of yours that didn't apply: what it names isn't the
/// arrangement's, or a drag from there can't do it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unapplied {
    pub change: key_bindings::MouseBinding,
    pub why: &'static str,
}

impl Bindings {
    /// These with your `changes` over them (`key_bindings.bind_mouse` and
    /// the rest): each in place of the binding on its place and keys, an
    /// unbinding taking it away; and the changes that didn't apply.
    #[must_use]
    pub fn with(mut self, changes: &[key_bindings::MouseBinding]) -> (Bindings, Vec<Unapplied>) {
        let mut unapplied = Vec::new();
        for change in changes {
            let special = matches!(
                change.place.as_str(),
                "ruler" | "envelope_point" | "item.click" | "empty_lane.click" | "item_lower"
            );
            self.gestures.retain(|b| b.place != change.place || b.held != change.held);
            let draw = change.place == "empty_lane" && matches!(change.does.as_str(), "drag.zoom" | "drag.draw_midi");
            if special || draw {
                self.gestures.push(change.clone());
                if draw {
                    let held = Held::of(change.held);
                    self.drags.retain(|b| b.place != Place::EmptyLane || b.held != held);
                    self.drags.push(Binding {
                        place: Place::EmptyLane,
                        held,
                        does: Does::SelectTime,
                    });
                }
                continue;
            }
            let Some(place) = Place::named(&change.place) else {
                unapplied.push(Unapplied {
                    change: change.clone(),
                    why: "no such place in the arrangement",
                });
                continue;
            };
            let held = Held::of(change.held);
            self.drags.retain(|binding| !(binding.place == place && binding.held == held));
            self.yours.retain(|(at, keys, _)| !(*at == place && *keys == held));
            if change.does == key_bindings::UNBOUND {
                continue;
            }
            if change.does.starts_with(YOUR_TOOL) {
                self.yours.push((place, held, change.does.clone()));
                continue;
            }
            match Does::named(&change.does) {
                Some(does) if place.offers().contains(&does) => self.drags.push(Binding { place, held, does }),
                Some(_) => unapplied.push(Unapplied {
                    change: change.clone(),
                    why: "a drag from there can't do that",
                }),
                None => unapplied.push(Unapplied {
                    change: change.clone(),
                    why: "no such behaviour in the arrangement",
                }),
            }
        }
        (self, unapplied)
    }

    /// The mouse map as the contract writes it, one row a binding.
    #[must_use]
    pub fn rows(&self) -> Vec<key_bindings::MouseBinding> {
        let drags = self.drags.iter().map(|binding| key_bindings::MouseBinding {
            place: binding.place.name().into(),
            held: binding.held.modifiers(),
            does: binding.does.name().into(),
        });
        let yours = self.yours.iter().map(|(place, held, tool)| key_bindings::MouseBinding {
            place: place.name().into(),
            held: held.modifiers(),
            does: tool.clone(),
        });
        drags
            .filter(|b| self.gesture(&b.place, Held::of(b.held)).is_none())
            .chain(yours)
            .chain(self.gestures.iter().cloned())
            .collect()
    }

    pub fn gesture(&self, place: &str, held: Held) -> Option<&str> {
        self.gestures
            .iter()
            .find(|b| b.place == place && Held::of(b.held) == held)
            .map(|b| b.does.as_str())
    }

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
        assert_eq!(bindings.does(Place::ItemEdge, Held::ALT), Some(Does::Stretch));
        assert_eq!(bindings.does(Place::ItemEdge, Held::SHIFT), None, "nothing bound");
        assert_eq!(bindings.does(Place::GainLine, Held::SHIFT), Some(Does::Gain));
        assert_eq!(bindings.does(Place::Boundary, Held::CTRL), Some(Does::Roll));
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

    fn change(place: &str, held: Held, does: &str) -> key_bindings::MouseBinding {
        key_bindings::MouseBinding {
            place: place.into(),
            held: held.modifiers(),
            does: does.into(),
        }
    }

    #[test]
    fn your_mouse_changes_go_over_the_factorys_by_name() {
        let changes = [
            change("empty_lane", Held::NONE, "drag.select_time"),
            change("item", Held::ALT, key_bindings::UNBOUND),
            change("item", Held::SHIFT, "drag.copy_item"),
            change("razor_area", Held::NONE, "drag.fade"),
            change("nowhere", Held::NONE, "drag.marquee"),
            change("item", Held::CTRL_SHIFT, "drag.teleport"),
        ];
        let (bindings, unapplied) = Bindings::default().with(&changes);
        assert_eq!(bindings.does(Place::EmptyLane, Held::NONE), Some(Does::SelectTime), "rebound");
        assert_eq!(bindings.does(Place::Item, Held::ALT), None, "taken away");
        assert_eq!(bindings.does(Place::Item, Held::SHIFT), Some(Does::CopyItem), "a new one");
        assert_eq!(
            bindings.does(Place::RazorArea, Held::NONE),
            None,
            "a fade isn't a razor area's: its binding is gone, nothing in its place"
        );
        let why: Vec<&str> = unapplied.iter().map(|unapplied| unapplied.why).collect();
        assert_eq!(
            why,
            [
                "a drag from there can't do that",
                "no such place in the arrangement",
                "no such behaviour in the arrangement"
            ]
        );
        for place in Place::ALL {
            assert_eq!(Place::named(place.name()), Some(place));
        }
        for does in Does::ALL {
            assert_eq!(Does::named(does.name()), Some(does));
        }
        let factory = Bindings::default();
        assert!(
            factory.drags.iter().all(|binding| binding.place.offers().contains(&binding.does)),
            "every factory binding is one its place offers"
        );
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
