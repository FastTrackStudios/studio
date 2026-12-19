//! The EQ's own keymap and mouse map (the plug-in's, not Session's:
//! `plugin_input`).
//!
//! - Its actions ([`EqKey`]: `eq.remove_bands`, `eq.place_mid`, held
//!   `eq.focus` and `eq.sweep`…) and the factory's keys for them
//!   ([`factory_keys`]).
//! - Its graph's places ([`EqPlace`]: `eq.band.click`, `eq.band`,
//!   `eq.band.double_click`, `eq.band.wheel`, `eq.graph`,
//!   `eq.graph.double_click`) with the behaviours each offers ([`EqDoes`]),
//!   and what a gesture there with which keys held does ([`EqMouse`]).
//!
//! The factory's bindings are what the EQ did before they were data: its
//! pure resolvers ([`dot_action`], [`drag_mode`], [`wheel_target`],
//! [`create_mode`], [`fine_scale`], and [`key_action`] for the keys) decide
//! every row, so the two can't drift (the tests hold them together).

use action_call::Call;
use key_bindings::{Binding, Chord, Context, Keys, Modifiers};
use plugin_input::{Described, Held, MouseMap, Named, Offered, Place, PluginInput};

use super::eq_graph_interaction::{
    CreateMode, DotAction, DragMode, KeyAction, Mods, WheelTarget, create_mode, dot_action, drag_mode, fine_scale, key_action, wheel_target,
};
use super::eq_graph_model::StereoMode;

/// The plug-in's name: its settings folder's, its spans'.
pub const PLUGIN: &str = "FTS EQ";

/// What a key asks of the EQ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EqKey {
    /// Turn off the bands in hand, selected, under the pointer or focused.
    RemoveBands,
    /// Route those bands to one side of the stereo field.
    Place(StereoMode),
    /// Hear the band's region (held: let go, [`EqKey::Unfocus`]).
    Focus,
    Unfocus,
    /// Hear what the EQ is doing (its input minus its output), on or off.
    Delta,
    /// Take the band in hand to a narrow, loud bell (a cut with `cut`) to
    /// hunt with (held: let go, [`EqKey::SweepEnd`]).
    Sweep {
        cut: bool,
    },
    /// Its shape back, the frequency found kept.
    SweepEnd,
}

const KEYS: [(EqKey, &str, &str); 11] = [
    (EqKey::RemoveBands, "eq.remove_bands", "Turn off the selected bands"),
    (EqKey::Place(StereoMode::Mid), "eq.place_mid", "Bands on the mid"),
    (EqKey::Place(StereoMode::Side), "eq.place_side", "Bands on the sides"),
    (EqKey::Place(StereoMode::Left), "eq.place_left", "Bands on the left"),
    (EqKey::Place(StereoMode::Right), "eq.place_right", "Bands on the right"),
    (EqKey::Place(StereoMode::Stereo), "eq.place_stereo", "Bands on both channels"),
    (EqKey::Focus, "eq.focus", "Hear the band's region, held"),
    (EqKey::Unfocus, "eq.unfocus", "Stop hearing the band's region"),
    (EqKey::Delta, "eq.delta", "Hear what the EQ is doing, on or off"),
    (EqKey::Sweep { cut: false }, "eq.sweep", "Sweep with a narrow boost, held"),
    (EqKey::Sweep { cut: true }, "eq.sweep_cut", "Sweep with a narrow cut, held"),
];

const SWEEP_END: (&str, &str) = ("eq.sweep_end", "The swept band's shape back");

impl EqKey {
    /// Its action's name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            EqKey::SweepEnd => SWEEP_END.0,
            other => KEYS
                .iter()
                .find(|(key, _, _)| *key == other)
                .map(|(_, name, _)| *name)
                .expect("every key has a row"),
        }
    }

    /// The action a name names.
    #[must_use]
    pub fn named(name: &str) -> Option<EqKey> {
        if name == SWEEP_END.0 {
            return Some(EqKey::SweepEnd);
        }
        KEYS.iter().find(|(_, named, _)| *named == name).map(|(key, _, _)| *key)
    }

    /// What letting a held one's key go runs.
    #[must_use]
    fn release(self) -> Option<EqKey> {
        match self {
            EqKey::Focus => Some(EqKey::Unfocus),
            EqKey::Sweep { .. } => Some(EqKey::SweepEnd),
            EqKey::RemoveBands | EqKey::Place(_) | EqKey::Unfocus | EqKey::Delta | EqKey::SweepEnd => None,
        }
    }
}

/// The EQ's actions, described.
#[must_use]
pub fn actions() -> Vec<Described> {
    KEYS.iter()
        .map(|(_, name, description)| Described { name, description })
        .chain([Described {
            name: SWEEP_END.0,
            description: SWEEP_END.1,
        }])
        .collect()
}

/// What the old key table ([`key_action`]) did with a key as the window
/// reports it and keys held.
fn decided(key: &str, held: Held) -> Option<EqKey> {
    Some(match key_action(key, Mods::new(held.alt, held.shift, held.ctrl)) {
        KeyAction::DeleteSelected => EqKey::RemoveBands,
        KeyAction::Place(mode) => EqKey::Place(mode),
        KeyAction::Focus => EqKey::Focus,
        KeyAction::Delta => EqKey::Delta,
        KeyAction::Sweep { cut } => EqKey::Sweep { cut },
        KeyAction::Pass => return None,
    })
}

/// The keys the EQ answers, as the window reports them: every letter in
/// either case (Shift held types the capital), Delete and Backspace.
const WINDOW_KEYS: [&str; 18] = [
    "Delete",
    "Backspace",
    "m",
    "M",
    "s",
    "S",
    "l",
    "L",
    "r",
    "R",
    "n",
    "N",
    "f",
    "F",
    "d",
    "D",
    "b",
    "B",
];

/// The factory's keys: for every key the EQ answers and every combination
/// of keys held, what the old table did, written as the keymap writes it;
/// `eq.focus` and the sweeps held, their release letting go.
#[must_use]
pub fn factory_keys() -> Vec<Binding> {
    let mut bindings: Vec<Binding> = Vec::new();
    for key in WINDOW_KEYS {
        for held in Held::ALL {
            // A capital is typed with Shift; a lower-case letter without.
            if key.len() == 1 && key.chars().all(char::is_alphabetic) && key.chars().all(char::is_uppercase) != held.shift {
                continue;
            }
            let Some(asked) = decided(key, held) else { continue };
            let Some(chord) = Chord::from_key(key, held.modifiers()) else {
                continue;
            };
            let keys = Keys(vec![chord]);
            if bindings.iter().any(|binding| binding.keys == keys) {
                continue;
            }
            bindings.push(Binding {
                keys,
                context: Context::Global,
                run: Call::new(asked.name()),
                description: None,
                release: asked.release().map(|release| Call::new(release.name())),
            });
        }
    }
    bindings
}

/// Where a gesture on the EQ graph starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EqPlace {
    /// A band's dot, pressed.
    BandClick,
    /// A band's dot, dragged.
    BandDrag,
    BandDoubleClick,
    /// The wheel over a band.
    BandWheel,
    /// The empty graph, dragged (a marquee).
    GraphDrag,
    /// The empty graph, double-clicked (a new band).
    GraphDoubleClick,
}

const PLACES: [EqPlace; 6] = [
    EqPlace::BandClick,
    EqPlace::BandDrag,
    EqPlace::BandDoubleClick,
    EqPlace::BandWheel,
    EqPlace::GraphDrag,
    EqPlace::GraphDoubleClick,
];

impl Named for EqPlace {
    fn all() -> &'static [EqPlace] {
        &PLACES
    }

    fn name(self) -> &'static str {
        match self {
            EqPlace::BandClick => "eq.band.click",
            EqPlace::BandDrag => "eq.band",
            EqPlace::BandDoubleClick => "eq.band.double_click",
            EqPlace::BandWheel => "eq.band.wheel",
            EqPlace::GraphDrag => "eq.graph",
            EqPlace::GraphDoubleClick => "eq.graph.double_click",
        }
    }
}

impl Place for EqPlace {
    type Does = EqDoes;

    fn offers(self) -> &'static [EqDoes] {
        use EqDoes::*;
        match self {
            EqPlace::BandClick => &[Select, AddToSelection, RangeSelect, ToggleBypass, CycleShape, CycleSlope],
            EqPlace::BandDrag => &[Move, Frequency, Resonance, ResonanceFine],
            EqPlace::BandDoubleClick => &[ResetGain, Name],
            EqPlace::BandWheel => &[Width, WidthFine, Gain, GainFine, Range, RangeFine, GainAndRange, GainAndRangeFine],
            EqPlace::GraphDrag => &[Marquee, MarqueeAdd],
            EqPlace::GraphDoubleClick => &[AddBand, AddDynamicBand, AddSpectralBand],
        }
    }
}

/// What a gesture on the EQ graph does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EqDoes {
    /// The band alone selected, and grabbed.
    Select,
    /// The band into or out of the selection.
    AddToSelection,
    /// Every band from the focused one to this.
    RangeSelect,
    /// Bypassed or back (on release, unmoved).
    ToggleBypass,
    /// The next shape (on release, unmoved).
    CycleShape,
    /// The next slope (on release, unmoved).
    CycleSlope,
    /// Frequency and gain follow the pointer.
    Move,
    /// Only the frequency: the gain stays where it was.
    Frequency,
    /// Up and down is resonance.
    Resonance,
    /// Resonance, a quarter as fast.
    ResonanceFine,
    /// The band's gain back to 0 dB (where it was made), its frequency
    /// kept: as every value control's double-click.
    ResetGain,
    /// Name the band.
    Name,
    /// Its width: slope for a cut, Q for the rest.
    Width,
    WidthFine,
    Gain,
    GainFine,
    /// The dynamic range it may travel.
    Range,
    RangeFine,
    /// Gain and range together.
    GainAndRange,
    GainAndRangeFine,
    /// A marquee, the selection cleared first.
    Marquee,
    /// A marquee, the selection kept.
    MarqueeAdd,
    AddBand,
    AddDynamicBand,
    AddSpectralBand,
}

const DOES: [EqDoes; 25] = {
    use EqDoes::*;
    [
        Select,
        AddToSelection,
        RangeSelect,
        ToggleBypass,
        CycleShape,
        CycleSlope,
        Move,
        Frequency,
        Resonance,
        ResonanceFine,
        ResetGain,
        Name,
        Width,
        WidthFine,
        Gain,
        GainFine,
        Range,
        RangeFine,
        GainAndRange,
        GainAndRangeFine,
        Marquee,
        MarqueeAdd,
        AddBand,
        AddDynamicBand,
        AddSpectralBand,
    ]
};

impl Named for EqDoes {
    fn all() -> &'static [EqDoes] {
        &DOES
    }

    fn name(self) -> &'static str {
        use EqDoes::*;
        match self {
            Select => "band.select",
            AddToSelection => "band.add_to_selection",
            RangeSelect => "band.range_select",
            ToggleBypass => "band.toggle_bypass",
            CycleShape => "band.cycle_shape",
            CycleSlope => "band.cycle_slope",
            Move => "drag.move",
            Frequency => "drag.frequency",
            Resonance => "drag.resonance",
            ResonanceFine => "drag.resonance_fine",
            ResetGain => "double_click.reset_gain",
            Name => "double_click.name",
            Width => "wheel.width",
            WidthFine => "wheel.width_fine",
            Gain => "wheel.gain",
            GainFine => "wheel.gain_fine",
            Range => "wheel.range",
            RangeFine => "wheel.range_fine",
            GainAndRange => "wheel.gain_and_range",
            GainAndRangeFine => "wheel.gain_and_range_fine",
            Marquee => "drag.marquee",
            MarqueeAdd => "drag.marquee_add",
            AddBand => "double_click.add_band",
            AddDynamicBand => "double_click.add_dynamic_band",
            AddSpectralBand => "double_click.add_spectral_band",
        }
    }
}

fn mods(held: Held) -> Mods {
    Mods::new(held.alt, held.shift, held.ctrl)
}

/// What the EQ's resolvers decided for a gesture on `place` with `held`:
/// the factory's row.
#[must_use]
pub fn factory_does(place: EqPlace, held: Held) -> Option<EqDoes> {
    use EqDoes::*;
    let m = mods(held);
    let fine = fine_scale(m) < 1.0;
    Some(match place {
        EqPlace::BandClick => match dot_action(m) {
            DotAction::Select => Select,
            DotAction::AddToSelection => AddToSelection,
            DotAction::RangeSelect => RangeSelect,
            DotAction::ToggleBypass => ToggleBypass,
            DotAction::CycleShape => CycleShape,
            DotAction::CycleSlope => CycleSlope,
        },
        EqPlace::BandDrag => match drag_mode(m, 0.0, 0.0) {
            DragMode::Free | DragMode::GainOnly => Move,
            DragMode::FreqOnly => Frequency,
            DragMode::Resonance if fine => ResonanceFine,
            DragMode::Resonance => Resonance,
        },
        EqPlace::BandDoubleClick if m.alt => Name,
        EqPlace::BandDoubleClick => ResetGain,
        EqPlace::BandWheel => match (wheel_target(m, false), fine) {
            (WheelTarget::Q | WheelTarget::Slope, false) => Width,
            (WheelTarget::Q | WheelTarget::Slope, true) => WidthFine,
            (WheelTarget::Gain, false) => Gain,
            (WheelTarget::Gain, true) => GainFine,
            (WheelTarget::DynRange, false) => Range,
            (WheelTarget::DynRange, true) => RangeFine,
            (WheelTarget::GainAndRange, false) => GainAndRange,
            (WheelTarget::GainAndRange, true) => GainAndRangeFine,
        },
        EqPlace::GraphDrag if held.shift => MarqueeAdd,
        EqPlace::GraphDrag => Marquee,
        EqPlace::GraphDoubleClick => match create_mode(m) {
            CreateMode::Static => AddBand,
            CreateMode::Dynamic => AddDynamicBand,
            CreateMode::Spectral => AddSpectralBand,
        },
    })
}

/// The fine scale the resolvers give a fine behaviour (Shift's).
const FINE: f64 = 0.25;

/// The EQ graph's mouse map, read as the graph asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EqMouse(MouseMap<EqPlace>);

impl Default for EqMouse {
    /// The factory's.
    fn default() -> EqMouse {
        EqMouse(MouseMap::factory(factory_does))
    }
}

impl EqMouse {
    /// The EQ's rows of a plug-in's mouse map as it stands; the factory's
    /// where the plug-in doesn't ship the EQ's places (an editor embedding
    /// the graph without them).
    #[must_use]
    pub fn of(input: &PluginInput) -> EqMouse {
        let ships = input.offered().places.iter().any(|(place, _)| EqPlace::named(place).is_some());
        if ships {
            EqMouse(MouseMap::from_rows(input.mouse()))
        } else {
            EqMouse::default()
        }
    }

    fn does(&self, place: EqPlace, held: Modifiers) -> Option<EqDoes> {
        self.0.does(place, Held::of(held))
    }

    /// What pressing a band's dot does.
    #[must_use]
    pub fn dot(&self, held: Modifiers) -> Option<(EqDoes, DotAction)> {
        let does = self.does(EqPlace::BandClick, held)?;
        DOTS.iter().find(|(one, _)| *one == does).map(|(_, action)| (does, *action))
    }

    /// How a band's drag moves it, and how fine (1, or a quarter).
    #[must_use]
    pub fn drag(&self, held: Modifiers) -> Option<(DragMode, f64)> {
        let does = self.does(EqPlace::BandDrag, held)?;
        DRAGS.iter().find(|(one, _, _)| *one == does).map(|(_, mode, fine)| (*mode, *fine))
    }

    /// Whether double-clicking a band names it.
    #[must_use]
    pub fn names(&self, held: Modifiers) -> bool {
        self.does(EqPlace::BandDoubleClick, held) == Some(EqDoes::Name)
    }

    /// Whether a double-click with `held` resets the band's gain.
    #[must_use]
    pub fn resets(&self, held: Modifiers) -> bool {
        self.does(EqPlace::BandDoubleClick, held) == Some(EqDoes::ResetGain)
    }

    /// What the wheel over a band drives (`uses_slope`: its width is its
    /// slope), and how fine; with the behaviour, for its span.
    #[must_use]
    pub fn wheel(&self, held: Modifiers, uses_slope: bool) -> Option<(EqDoes, WheelTarget, f64)> {
        let does = self.does(EqPlace::BandWheel, held)?;
        let (_, target, fine) = WHEELS.iter().find(|(one, _, _)| *one == does)?;
        let target = match target {
            WheelTarget::Q if uses_slope => WheelTarget::Slope,
            other => *other,
        };
        Some((does, target, *fine))
    }

    /// What a drag on the empty graph does: a marquee that keeps the
    /// selection (`true`) or clears it first.
    #[must_use]
    pub fn marquee(&self, held: Modifiers) -> Option<bool> {
        let does = self.does(EqPlace::GraphDrag, held)?;
        [(EqDoes::Marquee, false), (EqDoes::MarqueeAdd, true)]
            .into_iter()
            .find(|(one, _)| *one == does)
            .map(|(_, keeps)| keeps)
    }

    /// What double-clicking the empty graph adds.
    #[must_use]
    pub fn create(&self, held: Modifiers) -> Option<(EqDoes, CreateMode)> {
        let does = self.does(EqPlace::GraphDoubleClick, held)?;
        CREATES.iter().find(|(one, _)| *one == does).map(|(_, mode)| (does, *mode))
    }
}

/// A band dot's behaviours, as the graph acts on them.
const DOTS: [(EqDoes, DotAction); 6] = [
    (EqDoes::Select, DotAction::Select),
    (EqDoes::AddToSelection, DotAction::AddToSelection),
    (EqDoes::RangeSelect, DotAction::RangeSelect),
    (EqDoes::ToggleBypass, DotAction::ToggleBypass),
    (EqDoes::CycleShape, DotAction::CycleShape),
    (EqDoes::CycleSlope, DotAction::CycleSlope),
];

/// A band drag's behaviours: how it moves, how fine.
const DRAGS: [(EqDoes, DragMode, f64); 4] = [
    (EqDoes::Move, DragMode::Free, 1.0),
    (EqDoes::Frequency, DragMode::FreqOnly, 1.0),
    (EqDoes::Resonance, DragMode::Resonance, 1.0),
    (EqDoes::ResonanceFine, DragMode::Resonance, FINE),
];

/// The wheel's behaviours: what it drives (Q standing for the width),
/// how fine.
const WHEELS: [(EqDoes, WheelTarget, f64); 8] = [
    (EqDoes::Width, WheelTarget::Q, 1.0),
    (EqDoes::WidthFine, WheelTarget::Q, FINE),
    (EqDoes::Gain, WheelTarget::Gain, 1.0),
    (EqDoes::GainFine, WheelTarget::Gain, FINE),
    (EqDoes::Range, WheelTarget::DynRange, 1.0),
    (EqDoes::RangeFine, WheelTarget::DynRange, FINE),
    (EqDoes::GainAndRange, WheelTarget::GainAndRange, 1.0),
    (EqDoes::GainAndRangeFine, WheelTarget::GainAndRange, FINE),
];

/// The empty graph's double clicks: what kind of band.
const CREATES: [(EqDoes, CreateMode); 3] = [
    (EqDoes::AddBand, CreateMode::Static),
    (EqDoes::AddDynamicBand, CreateMode::Dynamic),
    (EqDoes::AddSpectralBand, CreateMode::Spectral),
];

/// What the EQ ships: the value controls' and its own actions, keys,
/// places and mouse rows.
#[must_use]
pub fn offered() -> Offered {
    Offered::new(PLUGIN).with(
        actions(),
        factory_keys(),
        MouseMap::<EqPlace>::places(),
        EqMouse::default().0.rows(),
    )
}
