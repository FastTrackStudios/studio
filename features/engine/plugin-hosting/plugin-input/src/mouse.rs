//! A mouse map as typed data: places ([`Place`]) where a gesture starts,
//! the behaviours each offers ([`Place::Does`]), and which behaviour a
//! gesture there with which keys held does ([`MouseMap`]). The rows are the
//! key-bindings contract's ([`MouseBinding`]), so the Action List lists them
//! and a person's changes are the same `bind_mouse` changes Session takes.

use key_bindings::{Modifiers, MouseBinding};

/// Something with a name in the mouse map: a place or a behaviour.
pub trait Named: Copy + Eq + core::fmt::Debug + 'static {
    /// Every one, in the order the Action List shows them.
    fn all() -> &'static [Self];

    /// Its name in the mouse map.
    fn name(self) -> &'static str;

    /// The one a name names.
    #[must_use]
    fn named(name: &str) -> Option<Self> {
        Self::all().iter().copied().find(|one| one.name() == name)
    }
}

/// Where a gesture starts, and the trigger it answers: a place's click,
/// drag, double click and wheel are each a place of their own
/// (`control.knob`, `control.knob.double_click`), as REAPER keeps a
/// context's double click apart.
pub trait Place: Named {
    /// What a gesture here can do.
    type Does: Named;

    /// The behaviours this place offers.
    fn offers(self) -> &'static [Self::Does];
}

/// The modifier keys held with a gesture. Cmd on a Mac is Ctrl: a plug-in
/// runs in every host, and they all read them as one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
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

    /// Every combination, none first: the Action List's order.
    pub const ALL: [Held; 8] = [
        Held {
            ctrl: false,
            shift: false,
            alt: false,
        },
        Held {
            ctrl: false,
            shift: true,
            alt: false,
        },
        Held {
            ctrl: true,
            shift: false,
            alt: false,
        },
        Held {
            ctrl: false,
            shift: false,
            alt: true,
        },
        Held {
            ctrl: true,
            shift: true,
            alt: false,
        },
        Held {
            ctrl: true,
            shift: false,
            alt: true,
        },
        Held {
            ctrl: false,
            shift: true,
            alt: true,
        },
        Held {
            ctrl: true,
            shift: true,
            alt: true,
        },
    ];

    /// The keys as the key-bindings contract holds them (meta is Ctrl).
    #[must_use]
    pub fn of(held: Modifiers) -> Held {
        Held {
            ctrl: held.ctrl || held.meta,
            shift: held.shift,
            alt: held.alt,
        }
    }

    /// As the contract holds them.
    #[must_use]
    pub fn modifiers(self) -> Modifiers {
        Modifiers {
            ctrl: self.ctrl,
            alt: self.alt,
            shift: self.shift,
            meta: false,
        }
    }
}

/// One row: a gesture on `place` with exactly `held` does `does`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row<P: Place> {
    pub place: P,
    pub held: Held,
    pub does: P::Does,
}

/// Every row of one owner's places (a value control's, the EQ graph's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MouseMap<P: Place> {
    rows: Vec<Row<P>>,
}

impl<P: Place> MouseMap<P> {
    /// The factory's map: for every place and keys held, what `decide`
    /// says (none: nothing). A behaviour a place doesn't offer is a bug in
    /// `decide`, and is left out.
    #[must_use]
    pub fn factory(decide: impl Fn(P, Held) -> Option<P::Does>) -> MouseMap<P> {
        let rows = P::all()
            .iter()
            .flat_map(|place| Held::ALL.iter().map(move |held| (*place, *held)))
            .filter_map(|(place, held)| {
                decide(place, held)
                    .filter(|does| place.offers().contains(does))
                    .map(|does| Row { place, held, does })
            })
            .collect();
        MouseMap { rows }
    }

    /// The rows of `bound` (a plug-in's mouse map as it stands, every
    /// owner's) that name one of these places and a behaviour it offers.
    #[must_use]
    pub fn from_rows(bound: &[MouseBinding]) -> MouseMap<P> {
        let rows = bound
            .iter()
            .filter_map(|binding| {
                let place = P::named(&binding.place)?;
                let does = P::Does::named(&binding.does).filter(|does| place.offers().contains(does))?;
                Some(Row {
                    place,
                    held: Held::of(binding.held),
                    does,
                })
            })
            .collect();
        MouseMap { rows }
    }

    /// What a gesture on `place` with `held` does, if anything.
    #[must_use]
    pub fn does(&self, place: P, held: Held) -> Option<P::Does> {
        self.rows
            .iter()
            .find(|row| row.place == place && row.held == held)
            .map(|row| row.does)
    }

    /// The rows as the contract writes them.
    #[must_use]
    pub fn rows(&self) -> Vec<MouseBinding> {
        self.rows
            .iter()
            .map(|row| MouseBinding {
                place: row.place.name().into(),
                held: row.held.modifiers(),
                does: row.does.name().into(),
            })
            .collect()
    }

    /// Every place with what it offers, by name: what the Action List lists.
    #[must_use]
    pub fn places() -> Vec<(String, Vec<String>)> {
        P::all()
            .iter()
            .map(|place| {
                (
                    place.name().to_owned(),
                    place.offers().iter().map(|does| does.name().to_owned()).collect(),
                )
            })
            .collect()
    }
}
