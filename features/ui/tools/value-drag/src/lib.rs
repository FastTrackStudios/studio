//! A value dragged with the mouse (a number in the title bar, a zoom
//! slider, the progress bar, a fader, a pan, a knob), as data: where it is
//! ([`Place`]: `title.tempo`, `mixer.fader`…), what a drag or a double
//! click with which keys held does there ([`Does`]: `drag.adjust`,
//! `drag.adjust_fine`, `double_click.reset`, `double_click.type_value`),
//! and the few honest functions every such control shares: how many steps
//! a drag has moved ([`steps`]), a continuous value's change ([`moved`]).
//!
//! The factory's bindings are [`ValueBindings::default`]; a person's
//! changes (`key_bindings.bind_mouse` on one of these places) go over them
//! ([`ValueBindings::with`]), so fine adjust and reset are rebindable, and
//! the Action List lists them with the arrangement's.
//!
//! What a value control commits is a named action, the control's own
//! (`transport.set_tempo`, `mixer.set_volume`…): this says only which
//! behaviour a gesture is. Pure code: no I/O, no process-wide state.

use key_bindings::{Modifiers, MouseBinding, UNBOUND};

/// How much finer a fine drag is than a plain one: this many times the
/// pointer's travel for the same change.
pub const FINE: f64 = 10.0;

/// Where a value control is: its name in the mouse map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    /// The title bar's tempo.
    TitleTempo,
    /// The title bar's position (bar, beat, hundredths).
    TitlePosition,
    /// The title bar's play rate dial.
    TitleRate,
    /// The toolbar's horizontal zoom slider.
    ZoomTime,
    /// The toolbar's vertical zoom slider.
    ZoomRows,
    /// The song's progress bar, scrubbed.
    ProgressScrub,
    /// A mixer strip's fader.
    MixerFader,
    /// A mixer strip's pan.
    MixerPan,
    /// A knob on a mixer strip (a send's level, an input's trim).
    MixerKnob,
    /// A number in the audio editor (a drum's sensitivity, a quantise's
    /// strength).
    AudioNumber,
}

/// What a gesture on a value control does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Does {
    /// Dragged, the value follows at its own pace.
    Adjust,
    /// Dragged, the value follows [`FINE`] times slower.
    AdjustFine,
    /// Dragged, the value follows as [`Does::Adjust`], and what's grouped
    /// with it stays: one fader of a group moved alone.
    AdjustAlone,
    /// Double-clicked, the value goes back to its own (0 dB, centre, 1×).
    Reset,
    /// Double-clicked, a field opens to type the value.
    TypeValue,
}

/// The gesture a behaviour answers. A place's double click is a place of
/// its own in the mouse map (`mixer.fader.double_click`, as REAPER keeps a
/// context's double click apart), so your change to one never replaces
/// your change to the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Trigger {
    Drag,
    DoubleClick,
}

impl Trigger {
    /// What its place's name ends with in the mouse map.
    #[must_use]
    pub fn suffix(self) -> &'static str {
        match self {
            Trigger::Drag => "",
            Trigger::DoubleClick => ".double_click",
        }
    }
}

/// The modifier keys held (Cmd is Ctrl).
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
    pub const SHIFT: Held = Held {
        ctrl: false,
        shift: true,
        alt: false,
    };
    pub const CTRL: Held = Held {
        ctrl: true,
        shift: false,
        alt: false,
    };

    /// The keys as the key-bindings contract holds them.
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

impl Place {
    /// Every place, in the order the Action List shows them.
    pub const ALL: [Place; 10] = [
        Place::TitleTempo,
        Place::TitlePosition,
        Place::TitleRate,
        Place::ZoomTime,
        Place::ZoomRows,
        Place::ProgressScrub,
        Place::MixerFader,
        Place::MixerPan,
        Place::MixerKnob,
        Place::AudioNumber,
    ];

    /// Its name in the mouse map.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Place::TitleTempo => "title.tempo",
            Place::TitlePosition => "title.position",
            Place::TitleRate => "title.rate",
            Place::ZoomTime => "zoom.time",
            Place::ZoomRows => "zoom.rows",
            Place::ProgressScrub => "progress.scrub",
            Place::MixerFader => "mixer.fader",
            Place::MixerPan => "mixer.pan",
            Place::MixerKnob => "mixer.knob",
            Place::AudioNumber => "audio.number",
        }
    }

    /// The place a name names.
    #[must_use]
    pub fn named(name: &str) -> Option<Place> {
        Place::ALL.into_iter().find(|place| place.name() == name)
    }

    /// Its name in the mouse map for a gesture (`mixer.fader`,
    /// `mixer.fader.double_click`).
    #[must_use]
    pub fn name_for(self, trigger: Trigger) -> String {
        format!("{}{}", self.name(), trigger.suffix())
    }

    /// The place and gesture a mouse map name names.
    #[must_use]
    pub fn with_trigger(name: &str) -> Option<(Place, Trigger)> {
        match name.strip_suffix(Trigger::DoubleClick.suffix()) {
            Some(place) => Place::named(place).map(|place| (place, Trigger::DoubleClick)),
            None => Place::named(name).map(|place| (place, Trigger::Drag)),
        }
    }

    /// What a gesture here can do: a scrub has no own value to go back
    /// to and nothing to type; the position has no reset.
    #[must_use]
    pub fn offers(self) -> &'static [Does] {
        use Does::*;
        match self {
            Place::ProgressScrub => &[Adjust],
            Place::TitlePosition => &[Adjust, AdjustFine],
            Place::TitleTempo => &[Adjust, AdjustFine, Reset, TypeValue],
            Place::TitleRate | Place::ZoomTime | Place::ZoomRows => &[Adjust, AdjustFine, Reset],
            Place::MixerFader | Place::MixerPan => &[Adjust, AdjustFine, AdjustAlone, Reset, TypeValue],
            Place::MixerKnob | Place::AudioNumber => &[Adjust, AdjustFine, Reset, TypeValue],
        }
    }
}

impl Does {
    /// Every behaviour.
    pub const ALL: [Does; 5] = [Does::Adjust, Does::AdjustFine, Does::AdjustAlone, Does::Reset, Does::TypeValue];

    /// Its name in the mouse map.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Does::Adjust => "drag.adjust",
            Does::AdjustFine => "drag.adjust_fine",
            Does::AdjustAlone => "drag.adjust_alone",
            Does::Reset => "double_click.reset",
            Does::TypeValue => "double_click.type_value",
        }
    }

    /// The behaviour a name names.
    #[must_use]
    pub fn named(name: &str) -> Option<Does> {
        Does::ALL.into_iter().find(|does| does.name() == name)
    }

    /// The gesture it answers.
    #[must_use]
    pub fn trigger(self) -> Trigger {
        match self {
            Does::Adjust | Does::AdjustFine | Does::AdjustAlone => Trigger::Drag,
            Does::Reset | Does::TypeValue => Trigger::DoubleClick,
        }
    }
}

/// One binding: a gesture on `place` with exactly `held` does `does` (its
/// trigger is the behaviour's).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub place: Place,
    pub held: Held,
    pub does: Does,
}

/// A change of yours that didn't apply to a value control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unapplied {
    pub change: MouseBinding,
    pub why: &'static str,
}

/// Every value control's bindings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueBindings {
    pub bindings: Vec<Binding>,
}

impl Default for ValueBindings {
    /// The factory's: a plain drag adjusts, Shift fine-adjusts, Alt moves a
    /// fader or a pan without its group; a double
    /// click resets where there's a value of its own (the tempo to the
    /// song's), else types one; Alt-double-click types.
    fn default() -> ValueBindings {
        let mut bindings = Vec::new();
        for place in Place::ALL {
            for (held, does) in [
                (Held::NONE, Does::Adjust),
                (Held::SHIFT, Does::AdjustFine),
                (Held { alt: true, ..Held::NONE }, Does::AdjustAlone),
                (Held::NONE, Does::Reset),
                (Held::NONE, Does::TypeValue),
                (Held { alt: true, ..Held::NONE }, Does::TypeValue),
            ] {
                let taken = bindings
                    .iter()
                    .any(|b: &Binding| b.place == place && b.held == held && b.does.trigger() == does.trigger());
                if place.offers().contains(&does) && !taken {
                    bindings.push(Binding { place, held, does });
                }
            }
        }
        ValueBindings { bindings }
    }
}

impl ValueBindings {
    /// Whether a mouse map name is a value control's (and its gesture's).
    #[must_use]
    pub fn owns(place: &str) -> bool {
        Place::with_trigger(place).is_some()
    }

    /// These with your `changes` over them, those naming one of these
    /// places (the others are the arrangement's or another surface's):
    /// each in place of the binding on its place, gesture and keys, an
    /// unbinding taking it away; and the changes that didn't apply.
    #[must_use]
    pub fn with(mut self, changes: &[MouseBinding]) -> (ValueBindings, Vec<Unapplied>) {
        let mut unapplied = Vec::new();
        for change in changes {
            let Some((place, trigger)) = Place::with_trigger(&change.place) else {
                continue;
            };
            let held = Held::of(change.held);
            self.bindings
                .retain(|binding| !(binding.place == place && binding.held == held && binding.does.trigger() == trigger));
            if change.does == UNBOUND {
                continue;
            }
            match Does::named(&change.does) {
                Some(does) if does.trigger() == trigger && place.offers().contains(&does) => {
                    self.bindings.push(Binding { place, held, does })
                }
                Some(_) => unapplied.push(Unapplied {
                    change: change.clone(),
                    why: "that control can't do that",
                }),
                None => unapplied.push(Unapplied {
                    change: change.clone(),
                    why: "no such behaviour for a value control",
                }),
            }
        }
        (self, unapplied)
    }

    /// What a drag on `place` with `held` does, if anything.
    #[must_use]
    pub fn drag(&self, place: Place, held: Held) -> Option<Does> {
        self.find(place, held, Trigger::Drag)
    }

    /// What a double click on `place` with `held` does, if anything.
    #[must_use]
    pub fn double_click(&self, place: Place, held: Held) -> Option<Does> {
        self.find(place, held, Trigger::DoubleClick)
    }

    fn find(&self, place: Place, held: Held, trigger: Trigger) -> Option<Does> {
        self.bindings
            .iter()
            .find(|b| b.place == place && b.held == held && b.does.trigger() == trigger)
            .map(|b| b.does)
    }

    /// The bindings as the contract writes them, one row each.
    #[must_use]
    pub fn rows(&self) -> Vec<MouseBinding> {
        self.bindings
            .iter()
            .map(|b| MouseBinding {
                place: b.place.name_for(b.does.trigger()),
                held: b.held.modifiers(),
                does: b.does.name().into(),
            })
            .collect()
    }

    /// Every place and gesture with what it offers, by name: what the
    /// Action List lists (a place whose double click offers nothing has
    /// no double-click row).
    #[must_use]
    pub fn places() -> Vec<(String, Vec<String>)> {
        let offered = |place: Place, trigger: Trigger| -> Vec<String> {
            place
                .offers()
                .iter()
                .filter(|does| does.trigger() == trigger)
                .map(|does| does.name().to_owned())
                .collect()
        };
        Place::ALL
            .iter()
            .flat_map(|place| [Trigger::Drag, Trigger::DoubleClick].map(|trigger| (place.name_for(trigger), offered(*place, trigger))))
            .filter(|(_, offers)| !offers.is_empty())
            .collect()
    }
}

/// The window's value-control map, shared with what changes it: `.0`
/// moves on at each change. A context the app provides; none is the
/// factory's.
#[derive(Debug, Clone, Default)]
pub struct ValueMap(pub std::rc::Rc<std::cell::RefCell<(u64, ValueBindings)>>);

impl ValueMap {
    /// What a drag on `place` with `held` does now.
    #[must_use]
    pub fn drag(&self, place: Place, held: Held) -> Option<Does> {
        self.0.borrow().1.drag(place, held)
    }

    /// What a double click on `place` with `held` does now.
    #[must_use]
    pub fn double_click(&self, place: Place, held: Held) -> Option<Does> {
        self.0.borrow().1.double_click(place, held)
    }
}

/// The whole steps a drag has moved, `travel` px from where it was
/// pressed (up or right is on), each step `px` of travel, [`FINE`] times
/// that for a fine drag.
#[must_use]
pub fn steps(travel: f64, px: f64, does: Does) -> i32 {
    let per = px.max(1.0) * if does == Does::AdjustFine { FINE } else { 1.0 };
    (travel / per).round() as i32
}

/// A continuous value moved by `travel` px of drag from `from`: `per_px`
/// a pixel, [`FINE`] times less for a fine drag, kept in `range`.
#[must_use]
pub fn moved(from: f64, travel: f64, per_px: f64, does: Does, range: (f64, f64)) -> f64 {
    let scale = if does == Does::AdjustFine { per_px / FINE } else { per_px };
    (from + travel * scale).clamp(range.0, range.1)
}

/// A tempo as it's written: two decimals at most, no zeros after them
/// (`160`, `127.5`, `97.25`).
#[must_use]
pub fn tempo_text(bpm: f64) -> String {
    format!("{bpm:.2}").trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests;
