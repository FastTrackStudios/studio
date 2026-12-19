//! The value controls every plug-in editor shares (knobs, sliders, the XY
//! pad), as data: their places in the mouse map (`control.knob`,
//! `control.slider.wheel`…), the behaviours each offers (`drag.adjust`,
//! `drag.adjust_fine`, `click.reset`, `double_click.reset`, `wheel.step`…),
//! and the keys a focused control answers (`control.step_up`,
//! `control.reset`, `control.type_value`…) in the `control` context.
//!
//! The factory's bindings are what the controls did before they were data:
//! a press with Alt resets, any other press grabs; Ctrl (Cmd) or Shift
//! drags and scrolls [`FINE`] times finer, both together [`ULTRA_FINE`]
//! times; a double click resets; arrows step, Page Up and Down move a
//! tenth, Home and End go to the ends, Delete and Backspace reset, Enter
//! types a value; Alt changes none of these.

use action_call::Call;
use key_bindings::{Binding, Chord, Context, Keys};

use crate::Described;
use crate::mouse::{Held, MouseMap, Named, Place};

/// How much finer a fine drag or wheel step is.
pub const FINE: f64 = 8.0;
/// How much finer an ultra-fine one is.
pub const ULTRA_FINE: f64 = 32.0;

/// The context a focused control's keys are bound in.
pub const CONTEXT: &str = "control";

/// The context a focused control's keys are bound in, as the contract
/// holds it.
#[must_use]
pub fn context() -> Context {
    Context::Custom(CONTEXT.into())
}

/// Which kind of value control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Control {
    /// A knob (any rotary: the kit's, a hardware face's).
    #[default]
    Knob,
    /// A slider or a fader (horizontal or vertical, a lever, a range).
    Slider,
    /// The XY pad.
    Pad,
}

/// The gesture a place answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Trigger {
    /// The button going down on it.
    Click,
    /// Dragged after the press grabbed it.
    Drag,
    DoubleClick,
    Wheel,
}

/// A value control's place in the mouse map: the control and the gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ControlPlace {
    pub control: Control,
    pub trigger: Trigger,
}

impl ControlPlace {
    #[must_use]
    pub const fn new(control: Control, trigger: Trigger) -> ControlPlace {
        ControlPlace { control, trigger }
    }
}

const fn places() -> [ControlPlace; 12] {
    use Control::*;
    use Trigger::*;
    let p = ControlPlace::new;
    [
        p(Knob, Click),
        p(Knob, Drag),
        p(Knob, DoubleClick),
        p(Knob, Wheel),
        p(Slider, Click),
        p(Slider, Drag),
        p(Slider, DoubleClick),
        p(Slider, Wheel),
        p(Pad, Click),
        p(Pad, Drag),
        p(Pad, DoubleClick),
        p(Pad, Wheel),
    ]
}

const PLACES: [ControlPlace; 12] = places();

impl Named for ControlPlace {
    fn all() -> &'static [ControlPlace] {
        &PLACES
    }

    fn name(self) -> &'static str {
        use Control::*;
        use Trigger::*;
        match (self.control, self.trigger) {
            (Knob, Click) => "control.knob.click",
            (Knob, Drag) => "control.knob",
            (Knob, DoubleClick) => "control.knob.double_click",
            (Knob, Wheel) => "control.knob.wheel",
            (Slider, Click) => "control.slider.click",
            (Slider, Drag) => "control.slider",
            (Slider, DoubleClick) => "control.slider.double_click",
            (Slider, Wheel) => "control.slider.wheel",
            (Pad, Click) => "control.pad.click",
            (Pad, Drag) => "control.pad",
            (Pad, DoubleClick) => "control.pad.double_click",
            (Pad, Wheel) => "control.pad.wheel",
        }
    }
}

impl Place for ControlPlace {
    type Does = ControlDoes;

    fn offers(self) -> &'static [ControlDoes] {
        use ControlDoes::*;
        match self.trigger {
            Trigger::Click => &[Grab, ClickReset],
            Trigger::Drag => &[Adjust, AdjustFine, AdjustFinest],
            Trigger::DoubleClick => &[DoubleClickReset, DoubleClickType],
            Trigger::Wheel => &[Step, StepFine, StepFinest],
        }
    }
}

/// What a gesture on a value control does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControlDoes {
    /// Pressed: it's grabbed, and the drag that follows adjusts it.
    Grab,
    /// Pressed: back to its default.
    ClickReset,
    /// Dragged at its own pace.
    Adjust,
    /// Dragged [`FINE`] times finer.
    AdjustFine,
    /// Dragged [`ULTRA_FINE`] times finer.
    AdjustFinest,
    /// Double-clicked: back to its default.
    DoubleClickReset,
    /// Double-clicked: its value typed (the readout opens as a field).
    DoubleClickType,
    /// A wheel notch, one coarse step.
    Step,
    /// A wheel notch, [`FINE`] times finer.
    StepFine,
    /// A wheel notch, [`ULTRA_FINE`] times finer.
    StepFinest,
}

const DOES: [ControlDoes; 10] = {
    use ControlDoes::*;
    [
        Grab,
        ClickReset,
        Adjust,
        AdjustFine,
        AdjustFinest,
        DoubleClickReset,
        DoubleClickType,
        Step,
        StepFine,
        StepFinest,
    ]
};

impl Named for ControlDoes {
    fn all() -> &'static [ControlDoes] {
        &DOES
    }

    fn name(self) -> &'static str {
        use ControlDoes::*;
        match self {
            Grab => "click.grab",
            ClickReset => "click.reset",
            Adjust => "drag.adjust",
            AdjustFine => "drag.adjust_fine",
            AdjustFinest => "drag.adjust_finest",
            DoubleClickReset => "double_click.reset",
            DoubleClickType => "double_click.type_value",
            Step => "wheel.step",
            StepFine => "wheel.step_fine",
            StepFinest => "wheel.step_finest",
        }
    }
}

impl ControlDoes {
    /// How many times finer than plain it moves the value: 1, [`FINE`] or
    /// [`ULTRA_FINE`] (1 for what moves nothing).
    #[must_use]
    pub fn fineness(self) -> f64 {
        use ControlDoes::*;
        match self {
            AdjustFine | StepFine => FINE,
            AdjustFinest | StepFinest => ULTRA_FINE,
            Grab | ClickReset | Adjust | DoubleClickReset | DoubleClickType | Step => 1.0,
        }
    }
}

/// Every value control's mouse map.
pub type ControlMap = MouseMap<ControlPlace>;

/// How fine `held` makes a drag or a wheel notch, as the controls always
/// did: Ctrl or Shift fine, both ultra-fine, Alt nothing.
fn fineness(held: Held) -> u8 {
    match (held.ctrl, held.shift) {
        (true, true) => 2,
        (true, false) | (false, true) => 1,
        (false, false) => 0,
    }
}

/// What the factory binds a gesture on `place` with `held` to.
#[must_use]
pub fn factory_does(place: ControlPlace, held: Held) -> Option<ControlDoes> {
    use ControlDoes::*;
    let by_fineness = |plain, fine, finest| [plain, fine, finest][usize::from(fineness(held))];
    Some(match place.trigger {
        Trigger::Click if held.alt => ClickReset,
        Trigger::Click => Grab,
        Trigger::Drag => by_fineness(Adjust, AdjustFine, AdjustFinest),
        // Alt-double-click types a value, as on the mixer's strips.
        Trigger::DoubleClick if held.alt => DoubleClickType,
        Trigger::DoubleClick => DoubleClickReset,
        Trigger::Wheel => by_fineness(Step, StepFine, StepFinest),
    })
}

/// The factory's value-control mouse map.
#[must_use]
pub fn factory_map() -> ControlMap {
    MouseMap::factory(factory_does)
}

/// What a key on a focused control asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControlKey {
    /// Up a wheel step, this many times finer (1, [`FINE`], [`ULTRA_FINE`]).
    StepUp(Fineness),
    StepDown(Fineness),
    /// A tenth of the range up.
    PageUp,
    PageDown,
    /// To the bottom of the range.
    ToMin,
    /// To the top of the range.
    ToMax,
    /// Back to its default.
    Reset,
    /// Open a field to type the value.
    TypeValue,
}

/// How fine a step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fineness {
    Plain,
    Fine,
    Finest,
}

impl Fineness {
    /// How many times finer than plain.
    #[must_use]
    pub fn ratio(self) -> f64 {
        match self {
            Fineness::Plain => 1.0,
            Fineness::Fine => FINE,
            Fineness::Finest => ULTRA_FINE,
        }
    }
}

const KEY_ACTIONS: [(ControlKey, &str, &str); 12] = {
    use ControlKey::*;
    use Fineness::*;
    [
        (StepUp(Plain), "control.step_up", "Up a step"),
        (StepUp(Fine), "control.step_up_fine", "Up a fine step"),
        (StepUp(Finest), "control.step_up_finest", "Up an ultra-fine step"),
        (StepDown(Plain), "control.step_down", "Down a step"),
        (StepDown(Fine), "control.step_down_fine", "Down a fine step"),
        (StepDown(Finest), "control.step_down_finest", "Down an ultra-fine step"),
        (PageUp, "control.page_up", "Up a tenth of the range"),
        (PageDown, "control.page_down", "Down a tenth of the range"),
        (ToMin, "control.to_min", "To the bottom of the range"),
        (ToMax, "control.to_max", "To the top of the range"),
        (Reset, "control.reset", "Back to its default"),
        (TypeValue, "control.type_value", "Type a value"),
    ]
};

impl ControlKey {
    /// Its action's name.
    #[must_use]
    pub fn name(self) -> &'static str {
        KEY_ACTIONS
            .iter()
            .find(|(key, _, _)| *key == self)
            .map(|(_, name, _)| *name)
            .expect("every key has a row")
    }

    /// The key an action's name names.
    #[must_use]
    pub fn named(name: &str) -> Option<ControlKey> {
        KEY_ACTIONS.iter().find(|(_, named, _)| *named == name).map(|(key, _, _)| *key)
    }
}

/// The focused controls' actions, described.
#[must_use]
pub fn actions() -> Vec<Described> {
    KEY_ACTIONS
        .iter()
        .map(|(_, name, description)| Described { name, description })
        .collect()
}

/// What the factory binds `key` (as the keymap writes it) with `held` to
/// on a focused control, if anything.
#[must_use]
pub fn factory_key(key: &str, held: Held) -> Option<ControlKey> {
    use ControlKey::*;
    let fine = [Fineness::Plain, Fineness::Fine, Fineness::Finest][usize::from(fineness(held))];
    Some(match key {
        "up" | "right" => StepUp(fine),
        "down" | "left" => StepDown(fine),
        "pageup" => PageUp,
        "pagedown" => PageDown,
        "home" => ToMin,
        "end" => ToMax,
        "delete" | "backspace" => Reset,
        "enter" => TypeValue,
        _ => return None,
    })
}

/// The keys a focused control answers, every combination of keys held.
const KEYS: [&str; 11] = [
    "up",
    "right",
    "down",
    "left",
    "pageup",
    "pagedown",
    "home",
    "end",
    "delete",
    "backspace",
    "enter",
];

/// The factory's key bindings for a focused control, in the `control`
/// context.
#[must_use]
pub fn factory_keys() -> Vec<Binding> {
    KEYS.iter()
        .flat_map(|key| Held::ALL.iter().map(move |held| (*key, *held)))
        .filter_map(|(key, held)| {
            let does = factory_key(key, held)?;
            Some(Binding {
                keys: Keys(vec![Chord {
                    key: key.into(),
                    modifiers: held.modifiers(),
                }]),
                context: context(),
                run: Call::new(does.name()),
                description: None,
                release: None,
            })
        })
        .collect()
}
