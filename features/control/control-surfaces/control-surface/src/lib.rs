//! Control surfaces: a desk of faders, knobs, buttons and displays, each
//! control mapped to an action it runs or moves, or to a value it shows.
//!
//! - [`Surface`]: one device: its [`Control`]s (old architect-input's
//!   `ControlDesc`: a kind, the strip it's on, how an absolute control
//!   takes over), how many strips a bank is, which bank and which zone it
//!   shows now, and its [`Mapping`]s.
//! - [`Target`]: what a control does: a button runs an action
//!   (`action_call::Call`, by name: `transport.play`); a fader, knob or
//!   encoder moves one argument of an action (`mixer.set_volume`'s
//!   `gain`); a display, LED or meter shows a value ([`Shows`]); a button
//!   banks or goes to another zone (mackie-control's `@Bank`, `@GoZone`).
//!   A control on a strip acts on the strip's track: the bank's first
//!   track plus its strip ([`Surface::track_of`]), passed as the action's
//!   `id`.
//! - [`Surfaces`]: every surface, with its actions ([`SurfaceAction`]) and
//!   rule ([`Surfaces::apply`]).
//! - [`shown`]: what a control showing something shows, from the project.
//!
//! Shaped by `mackie-control` beside it (the MCU codec, the fader taper,
//! the zone files whose widgets map to its action registry), and by
//! architect-input's surface description. The wire (MIDI, sysex, OSC) is
//! the implementation's; nothing here knows it.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use action_call::{Call, Value};
use mixer::StripId;
use project::ProjectState;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

/// What a control is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ControlKind {
    /// Absolute, maybe motorised (what it shows moves it).
    Fader,
    /// Absolute, not motorised: its [`Takeover`] says how it catches up.
    Knob,
    /// Relative: each turn a number of detents up or down (a V-pot).
    Encoder,
    /// A press.
    Button,
    /// Text: a scribble strip.
    Display,
    /// On or off.
    Led,
    /// A level.
    Meter,
}

/// How an absolute control that isn't where its target is takes over.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Takeover {
    /// The target jumps to the control.
    #[default]
    Jump,
    /// Nothing moves until the control reaches the target's value.
    Pickup,
}

/// How a surface talks: which messages its controls are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Wire {
    /// Mackie Control (MCU, X-Touch).
    #[default]
    Mackie,
    /// Mackie HUI.
    Hui,
    /// Open Sound Control, over the network: the ports are addresses.
    Osc,
    /// Any other MIDI controller: each control is the message it sends,
    /// known once it's learned.
    Midi,
}

/// How a button is pressed to do what it does: a stop isn't hit by accident.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "press", rename_all = "snake_case")]
pub enum Guard {
    /// Once.
    #[default]
    Once,
    /// Held this long. Only for a button that says when it's let go.
    Hold { ms: u32 },
    /// Twice, the second this soon after the first.
    Twice { within_ms: u32 },
}

impl Guard {
    /// The times a guard has unless it's given another.
    pub const HOLD: Guard = Guard::Hold { ms: 600 };
    pub const TWICE: Guard = Guard::Twice { within_ms: 500 };
    /// The longest a guard waits.
    pub const MOST_MS: u32 = 5_000;

    fn is_once(&self) -> bool {
        *self == Guard::Once
    }

    fn check(self) -> Result<(), SurfaceError> {
        match self {
            Guard::Once => Ok(()),
            Guard::Hold { ms } | Guard::Twice { within_ms: ms } if (1..=Guard::MOST_MS).contains(&ms) => Ok(()),
            Guard::Hold { ms } | Guard::Twice { within_ms: ms } => Err(SurfaceError::NotAGuard { ms }),
        }
    }
}

/// One control of a surface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Control {
    /// Its name on the surface: `fader`, `mute`, `play`, `lcd_top`.
    pub id: String,
    pub kind: ControlKind,
    /// The strip it's on, from 0; none for the surface's own (transport
    /// buttons, the jog wheel).
    #[serde(default)]
    pub strip: Option<u32>,
    #[serde(default)]
    pub takeover: Takeover,
}

/// A value a display, LED or meter shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "shows", rename_all = "snake_case")]
pub enum Shows {
    TrackName,
    /// The strip's gain (a display shows it in dB).
    Volume,
    /// The strip's pan, as `C`, `12L`, `40R`.
    Pan,
    Muted,
    Soloed,
    Armed,
    /// The strip's polarity turned over.
    Inverted,
    /// The track's meter: a Measurement, read where it's drawn.
    Level,
    /// Where the transport is, as timecode or bars: read from the transport.
    Position,
    /// Fixed text.
    Text {
        text: String,
    },
}

/// What a control does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "does", rename_all = "snake_case")]
pub enum Target {
    /// A button runs an action. A `transport.seek` with a `nudge` (seconds)
    /// goes that far from where the song is.
    Run { call: Call },
    /// A fader, knob or encoder moves `argument` of an action: the call's
    /// other arguments as they are, `argument` the control's value. A
    /// motorised fader or a ring shows `shows` (what it moves), if given.
    Move {
        call: Call,
        argument: String,
        #[serde(default)]
        shows: Option<Shows>,
    },
    /// A button sets `argument` of an action (a bool) to the opposite of
    /// what `shows` shows now (mute, solo, arm), and its light shows it.
    Toggle { call: Call, argument: String, shows: Shows },
    /// A display, LED or meter shows a value.
    Show { shows: Shows },
    /// A button moves the bank by this many strips.
    Bank { by: i32 },
    /// A button goes to another zone (a page of mappings).
    GoToZone { zone: String },
    /// A button swaps what the faders and the knobs do ([`Surface::flipped`]).
    Flip,
}

impl Target {
    /// Whether a control of `kind` can do this.
    pub fn fits(&self, kind: ControlKind) -> bool {
        use ControlKind as K;
        match self {
            Target::Run { .. } | Target::Toggle { .. } | Target::Bank { .. } | Target::GoToZone { .. } | Target::Flip => kind == K::Button,
            Target::Move { .. } => matches!(kind, K::Fader | K::Knob | K::Encoder),
            Target::Show { .. } => matches!(kind, K::Display | K::Led | K::Meter | K::Fader | K::Knob | K::Encoder | K::Button),
        }
    }

    /// What the control shows, if anything: a display's, LED's or meter's
    /// value, what a fader moves, what a toggle sets.
    pub fn shows(&self) -> Option<&Shows> {
        match self {
            Target::Show { shows } | Target::Toggle { shows, .. } => Some(shows),
            Target::Move { shows, .. } => shows.as_ref(),
            Target::Run { .. } | Target::Bank { .. } | Target::GoToZone { .. } | Target::Flip => None,
        }
    }

    /// The action it names, if any.
    pub fn call(&self) -> Option<&Call> {
        match self {
            Target::Run { call } | Target::Move { call, .. } | Target::Toggle { call, .. } => Some(call),
            Target::Show { .. } | Target::Bank { .. } | Target::GoToZone { .. } | Target::Flip => None,
        }
    }

    fn word(&self) -> &'static str {
        match self {
            Target::Run { .. } => "run",
            Target::Move { .. } => "move",
            Target::Toggle { .. } => "toggle",
            Target::Show { .. } => "show",
            Target::Bank { .. } => "bank",
            Target::GoToZone { .. } => "go_to_zone",
            Target::Flip => "flip",
        }
    }
}

/// The zone every surface starts in.
pub const HOME: &str = "home";

/// One control mapped to a target, in a zone, with surface modifier
/// buttons held (mackie's Shift, Option, Control, Alt).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Mapping {
    pub control: String,
    #[serde(default = "home")]
    pub zone: String,
    /// The surface's modifier buttons held, by control id, in any order.
    #[serde(default)]
    pub modifiers: Vec<String>,
    pub target: Target,
    /// It acts on what its call names, whatever strip its control is on
    /// and wherever the bank is: a control learned for one track.
    #[serde(default)]
    pub fixed: bool,
    /// How a button is pressed for it.
    #[serde(default, skip_serializing_if = "Guard::is_once")]
    pub guard: Guard,
}

fn home() -> String {
    HOME.to_string()
}

impl Mapping {
    /// Whether two mappings take the same control in the same zone with
    /// the same modifiers held.
    fn same_place(&self, other: &Mapping) -> bool {
        let sorted = |mods: &[String]| {
            let mut mods = mods.to_vec();
            mods.sort();
            mods
        };
        self.control == other.control && self.zone == other.zone && sorted(&self.modifiers) == sorted(&other.modifiers)
    }
}

/// One control surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Surface {
    pub id: String,
    pub name: String,
    pub controls: Vec<Control>,
    /// Strips in a bank (8 on a Mackie).
    pub bank_size: u32,
    /// The track shown on strip 0, counted in the project's track order.
    #[serde(default)]
    pub bank: u32,
    /// The zone shown now.
    #[serde(default = "home")]
    pub zone: String,
    #[serde(default)]
    pub mappings: Vec<Mapping>,
    /// The MIDI port it's heard on and the one it's sent to, by the MIDI
    /// device's port ids (`midi_device::PortId`), if it's on MIDI.
    #[serde(default)]
    pub input: Option<String>,
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default)]
    pub wire: Wire,
    /// Each strip's fader does what its knob does, and the knob what the
    /// fader does.
    #[serde(default)]
    pub flipped: bool,
}

impl Surface {
    pub fn control(&self, id: &str) -> Option<&Control> {
        self.controls.iter().find(|control| control.id == id)
    }

    /// The track `strip` shows, in `project`'s track order.
    pub fn track_of(&self, strip: u32, project: &ProjectState) -> Option<TrackId> {
        let at = usize::try_from(self.bank + strip).ok()?;
        project.tracks.all().get(at).map(|track| track.id)
    }

    /// What `control` does now (in this zone, with these modifiers held):
    /// the mapping with exactly those modifiers.
    pub fn target(&self, control: &str, modifiers: &[String]) -> Option<&Target> {
        self.mapping(control, modifiers).map(|mapping| &mapping.target)
    }

    /// [`target`](Self::target)'s mapping: while flipped, a strip's fader
    /// has its knob's and the knob the fader's.
    pub fn mapping(&self, control: &str, modifiers: &[String]) -> Option<&Mapping> {
        let does = self.flipped.then(|| self.across(control)).flatten().unwrap_or(control);
        let probe = Mapping {
            control: does.to_string(),
            zone: self.zone.clone(),
            modifiers: modifiers.to_vec(),
            target: Target::Flip,
            fixed: false,
            guard: Guard::Once,
        };
        self.mappings.iter().find(|mapping| mapping.same_place(&probe))
    }

    /// The knob on `control`'s strip when it's a fader, the fader when it's
    /// a knob.
    fn across(&self, control: &str) -> Option<&str> {
        let knob = |kind| matches!(kind, ControlKind::Knob | ControlKind::Encoder);
        let from = self.control(control)?;
        let strip = from.strip?;
        let other = |kind| {
            if from.kind == ControlKind::Fader {
                knob(kind)
            } else {
                kind == ControlKind::Fader
            }
        };
        if from.kind != ControlKind::Fader && !knob(from.kind) {
            return None;
        }
        let other = self
            .controls
            .iter()
            .find(|control| control.strip == Some(strip) && other(control.kind));
        other.map(|control| control.id.as_str())
    }

    /// The strip `mapping` acts on: the track `control`'s strip shows, or
    /// for a fixed one, and for a control on no strip, the one its call
    /// names. `Err` for a strip past the last track.
    pub fn acts_on(&self, mapping: &Mapping, control: &str, project: &ProjectState) -> Result<Option<StripId>, NoTrack> {
        let strip = self.control(control).and_then(|control| control.strip).filter(|_| !mapping.fixed);
        let Some(strip) = strip else {
            let named = mapping.target.call().and_then(|call| call.args.get("id"));
            return Ok(match named {
                Some(Value::Uint(track)) => Some(TrackId(*track).into()),
                Some(Value::Text(word)) if word == "master" => Some(StripId::MASTER),
                _ => None,
            });
        };
        self.track_of(strip, project).map(|track| Some(track.into())).ok_or(NoTrack)
    }

    /// The call a strip control's target makes for `track`: its `id` the track.
    pub fn call_for(target: &Target, track: Option<TrackId>) -> Option<Call> {
        let call = target.call()?.clone();
        Some(match track {
            // The one that takes several.
            Some(track) if call.name == "timeline.select_tracks" => call.with("tracks", Value::List(alloc::vec![Value::Uint(track.0)])),
            Some(track) => call.with("id", Value::Uint(track.0)),
            None => call,
        })
    }
}

/// A strip of the surface that shows no track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoTrack;

/// What a control showing something shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Shown {
    Text(String),
    On(bool),
    /// A gain or a pan, for a motor or a ring.
    Number(f64),
    /// Read where it's drawn: a meter, the transport's position.
    Live,
    /// Its strip shows no track.
    Nothing,
}

/// Strip `id` as the mixer has it.
#[must_use]
pub fn strip_of(project: &ProjectState, id: StripId) -> mixer::Strip {
    match id {
        StripId::Track(track) => project.mixer.strip(track),
        StripId::Master(_) => project.mixer.master,
    }
}

/// What `shows` shows for strip `id` in `project`.
pub fn shown(shows: &Shows, id: Option<StripId>, project: &ProjectState) -> Shown {
    if let Shows::Text { text } = shows {
        return Shown::Text(text.clone());
    }
    if matches!(shows, Shows::Level | Shows::Position) {
        return Shown::Live;
    }
    let Some(id) = id else { return Shown::Nothing };
    let name = match id {
        StripId::Track(track) => match project.tracks.get(track) {
            Some(track) => track.name.as_str(),
            None => return Shown::Nothing,
        },
        StripId::Master(_) => "Master",
    };
    let strip = strip_of(project, id);
    match shows {
        Shows::TrackName => Shown::Text(name.to_string()),
        Shows::Volume => Shown::Number(strip.gain),
        Shows::Pan => Shown::Text(pan_text(strip.pan)),
        Shows::Muted => Shown::On(strip.muted),
        Shows::Soloed => Shown::On(strip.soloed),
        Shows::Armed => Shown::On(strip.armed),
        Shows::Inverted => Shown::On(strip.inverted),
        Shows::Level | Shows::Position | Shows::Text { .. } => unreachable!("answered above"),
    }
}

/// A pan as a scribble strip shows it: `C`, `12L`, `40R` (mackie-control's
/// `PanDisplay`).
pub fn pan_text(pan: f64) -> String {
    let percent = (pan.clamp(-1.0, 1.0) * 100.0 + if pan < 0.0 { -0.5 } else { 0.5 }) as i32;
    match percent {
        0 => "C".to_string(),
        left if left < 0 => format!("{}L", -left),
        right => format!("{right}R"),
    }
}

/// Every surface.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Surfaces {
    surfaces: Vec<Surface>,
    /// What the next control moved is to do, while one is waited for.
    #[serde(default)]
    learning: Option<Learning>,
}

/// Something of the mixer waiting for a control ([`SurfaceAction::LearnControl`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Learning {
    /// The surface it must be on; none, any.
    #[serde(default)]
    pub surface: Option<String>,
    /// What the control will do: its call names what it acts on.
    pub target: Target,
    #[serde(default, skip_serializing_if = "Guard::is_once")]
    pub guard: Guard,
}

impl Surfaces {
    pub fn all(&self) -> &[Surface] {
        &self.surfaces
    }

    /// What's waiting for a control.
    pub fn learning(&self) -> Option<&Learning> {
        self.learning.as_ref()
    }

    /// Every learned control doing what `call` does: its surface and
    /// mapping. `call`'s arguments are the ones that say what it acts on.
    pub fn learned<'a>(&'a self, call: &'a Call) -> impl Iterator<Item = (&'a Surface, &'a Mapping)> {
        let all = self.surfaces.iter();
        all.flat_map(|surface| surface.mappings.iter().map(move |mapping| (surface, mapping)))
            .filter(move |(_, mapping)| mapping.fixed && mapping.target.call() == Some(call))
    }

    pub fn surface(&self, id: &str) -> Option<&Surface> {
        self.surfaces.iter().find(|surface| surface.id == id)
    }

    /// The surfaces after `action`, or why it's refused. `is_action` says
    /// whether a name is an action (`actions::is_action`).
    pub fn apply(&self, action: &SurfaceAction, is_action: &dyn Fn(&str) -> bool) -> Result<Surfaces, SurfaceError> {
        let mut next = self.clone();
        let index = |id: &str| {
            self.surfaces
                .iter()
                .position(|surface| surface.id == id)
                .ok_or(SurfaceError::NoSuchSurface { id: id.to_string() })
        };
        match action {
            SurfaceAction::AddSurface { surface } => {
                if self.surface(&surface.id).is_some() {
                    return Err(SurfaceError::SurfaceExists { id: surface.id.clone() });
                }
                if surface.bank_size == 0 {
                    return Err(SurfaceError::NoStrips);
                }
                for (n, control) in surface.controls.iter().enumerate() {
                    if surface.controls[..n].iter().any(|other| other.id == control.id) {
                        return Err(SurfaceError::ControlTwice {
                            control: control.id.clone(),
                        });
                    }
                }
                let mut checked = Surface {
                    mappings: Vec::new(),
                    ..surface.clone()
                };
                for mapping in &surface.mappings {
                    check_mapping(&checked, mapping, is_action)?;
                    checked.mappings.push(mapping.clone());
                }
                next.surfaces.push(checked);
            }
            SurfaceAction::RemoveSurface { id } => {
                next.surfaces.remove(index(id)?);
            }
            SurfaceAction::MapControl { surface, mapping } => {
                let at = index(surface)?;
                check_mapping(&self.surfaces[at], mapping, is_action)?;
                next.surfaces[at].mappings.push(mapping.clone());
            }
            SurfaceAction::UnmapControl {
                surface,
                control,
                zone,
                modifiers,
            } => {
                let at = index(surface)?;
                let probe = Mapping {
                    control: control.clone(),
                    zone: zone.clone(),
                    modifiers: modifiers.clone(),
                    target: Target::Flip,
                    fixed: false,
                    guard: Guard::Once,
                };
                let mappings = &mut next.surfaces[at].mappings;
                let before = mappings.len();
                mappings.retain(|mapping| !mapping.same_place(&probe));
                if mappings.len() == before {
                    return Err(SurfaceError::NotMapped { control: control.clone() });
                }
            }
            SurfaceAction::SetGuard { call, guard } => {
                guard.check()?;
                let mappings = next.surfaces.iter_mut().flat_map(|surface| surface.mappings.iter_mut());
                let mut found = false;
                for mapping in mappings.filter(|mapping| mapping.target.call() == Some(call)) {
                    mapping.guard = *guard;
                    found = true;
                }
                if !found {
                    return Err(SurfaceError::NotMapped {
                        control: call.name.clone(),
                    });
                }
            }
            SurfaceAction::BankSurface { surface, by } => {
                let at = index(surface)?;
                let bank = &mut next.surfaces[at].bank;
                // Banking past the first track stops at it (the navigator's clamp).
                *bank = bank.saturating_add_signed(*by);
            }
            SurfaceAction::GoToZone { surface, zone } => {
                let at = index(surface)?;
                let known = *zone == HOME || self.surfaces[at].mappings.iter().any(|mapping| mapping.zone == *zone);
                if !known {
                    return Err(SurfaceError::NoSuchZone { zone: zone.clone() });
                }
                next.surfaces[at].zone = zone.clone();
            }
            SurfaceAction::SetFlip { surface, on } => {
                let at = index(surface)?;
                next.surfaces[at].flipped = *on;
            }
            SurfaceAction::LearnControl { surface, target, guard } => {
                guard.check()?;
                if let Some(surface) = surface {
                    index(surface)?;
                }
                let Some(call) = target.call() else {
                    return Err(SurfaceError::NothingToLearn);
                };
                if !is_action(&call.name) {
                    return Err(SurfaceError::UnknownAction { name: call.name.clone() });
                }
                next.learning = Some(Learning {
                    surface: surface.clone(),
                    target: target.clone(),
                    guard: *guard,
                });
            }
            SurfaceAction::CancelLearn {} => next.learning = None,
            SurfaceAction::HearControl { surface, control } => {
                let at = index(surface)?;
                let waiting = self
                    .learning
                    .as_ref()
                    .filter(|learning| learning.surface.as_ref().is_none_or(|of| of == surface));
                let Some(learning) = waiting else {
                    return Err(SurfaceError::NotLearning);
                };
                let on = &mut next.surfaces[at];
                match on.controls.iter_mut().find(|known| known.id == control.id) {
                    None => on.controls.push(control.clone()),
                    // What it's like is only known by what it's given to do.
                    Some(known) if on.wire == Wire::Midi => known.kind = control.kind,
                    Some(_) => {}
                }
                let mapping = Mapping {
                    control: control.id.clone(),
                    zone: on.zone.clone(),
                    modifiers: Vec::new(),
                    target: learning.target.clone(),
                    fixed: true,
                    guard: learning.guard,
                };
                check_mapping(on, &mapping, is_action)?;
                on.mappings.push(mapping);
                next.learning = None;
            }
        }
        Ok(next)
    }
}

/// A mapping is of a control the surface has, to a target that control can
/// do, naming an action that exists, in a place no other mapping holds.
fn check_mapping(surface: &Surface, mapping: &Mapping, is_action: &dyn Fn(&str) -> bool) -> Result<(), SurfaceError> {
    mapping.guard.check()?;
    let control = surface.control(&mapping.control).ok_or(SurfaceError::NoSuchControl {
        control: mapping.control.clone(),
    })?;
    if !mapping.target.fits(control.kind) {
        return Err(SurfaceError::WrongKind {
            control: control.id.clone(),
            kind: control.kind,
            target: mapping.target.word().to_string(),
        });
    }
    if let Some(call) = mapping.target.call()
        && !is_action(&call.name)
    {
        return Err(SurfaceError::UnknownAction { name: call.name.clone() });
    }
    for held in &mapping.modifiers {
        if surface.control(held).is_none_or(|control| control.kind != ControlKind::Button) {
            return Err(SurfaceError::NoSuchControl { control: held.clone() });
        }
    }
    if surface.mappings.iter().any(|other| other.same_place(mapping)) {
        return Err(SurfaceError::ControlTaken {
            control: mapping.control.clone(),
            zone: mapping.zone.clone(),
        });
    }
    Ok(())
}

/// Everything anyone can do to control surfaces. As JSON
/// `{"action": "bank_surface", "surface": "x-touch", "by": 8}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SurfaceAction {
    /// A surface, with its controls and any mappings.
    AddSurface { surface: Surface },
    /// Take a surface away, with its mappings.
    RemoveSurface { id: String },
    /// Map a control.
    MapControl { surface: String, mapping: Mapping },
    /// How each button that runs exactly `call` is pressed for it.
    SetGuard { call: Call, guard: Guard },
    /// Take a control's mapping out of a zone.
    UnmapControl {
        surface: String,
        control: String,
        #[serde(default = "home")]
        zone: String,
        #[serde(default)]
        modifiers: Vec<String>,
    },
    /// Move the bank by this many strips (mackie's bank and channel buttons).
    BankSurface { surface: String, by: i32 },
    /// Show another zone's mappings.
    GoToZone { surface: String, zone: String },
    /// Swap what each strip's fader and knob do, or put them back.
    SetFlip { surface: String, on: bool },
    /// Map `target` to the next control moved: on `surface`, or on any.
    LearnControl {
        #[serde(default)]
        surface: Option<String>,
        target: Target,
        #[serde(default)]
        guard: Guard,
    },
    /// Wait for no control any more.
    CancelLearn {},
    /// The control waited for was moved: it does what was being learned.
    HearControl { surface: String, control: Control },
}

/// Why a surface action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SurfaceError {
    #[error("there's no surface {id}")]
    NoSuchSurface { id: String },
    #[error("there's already a surface {id}")]
    SurfaceExists { id: String },
    #[error("a surface needs at least one strip in a bank")]
    NoStrips,
    #[error("the surface has two controls called {control}")]
    ControlTwice { control: String },
    #[error("the surface has no button or control called {control}")]
    NoSuchControl { control: String },
    #[error("a {kind:?} can't {target}")]
    WrongKind {
        control: String,
        kind: ControlKind,
        target: String,
    },
    #[error("there's no action called {name}")]
    UnknownAction { name: String },
    #[error("{control} is already mapped in {zone} with those buttons held")]
    ControlTaken { control: String, zone: String },
    #[error("{control} isn't mapped there")]
    NotMapped { control: String },
    #[error("the surface has no zone {zone}")]
    NoSuchZone { zone: String },
    #[error("only something with an action can be learned")]
    NothingToLearn,
    #[error("no control is being waited for")]
    NotLearning,
    #[error("a guard waits from 1 to 5000 ms, not {ms}")]
    NotAGuard { ms: u32 },
    #[error("{address} isn't an address that can be used here")]
    NoAddress { address: String },
}

/// The JSON Schema of [`SurfaceAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(SurfaceAction)
}

#[cfg(test)]
mod tests;
