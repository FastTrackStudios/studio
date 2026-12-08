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

use action_call::Call;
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
    /// A button runs an action.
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
}

impl Target {
    /// Whether a control of `kind` can do this.
    pub fn fits(&self, kind: ControlKind) -> bool {
        use ControlKind as K;
        match self {
            Target::Run { .. } | Target::Toggle { .. } | Target::Bank { .. } | Target::GoToZone { .. } => kind == K::Button,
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
            Target::Run { .. } | Target::Bank { .. } | Target::GoToZone { .. } => None,
        }
    }

    /// The action it names, if any.
    pub fn call(&self) -> Option<&Call> {
        match self {
            Target::Run { call } | Target::Move { call, .. } | Target::Toggle { call, .. } => Some(call),
            Target::Show { .. } | Target::Bank { .. } | Target::GoToZone { .. } => None,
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
        let probe = Mapping {
            control: control.to_string(),
            zone: self.zone.clone(),
            modifiers: modifiers.to_vec(),
            target: Target::Bank { by: 0 },
        };
        self.mappings
            .iter()
            .find(|mapping| mapping.same_place(&probe))
            .map(|mapping| &mapping.target)
    }

    /// The call a strip control's target makes for `track`: its `id` the track.
    pub fn call_for(target: &Target, track: Option<TrackId>) -> Option<Call> {
        let call = target.call()?.clone();
        Some(match track {
            Some(track) => call.with("id", action_call::Value::Uint(track.0)),
            None => call,
        })
    }
}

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

/// What `shows` shows for `track` in `project`.
pub fn shown(shows: &Shows, track: Option<TrackId>, project: &ProjectState) -> Shown {
    if let Shows::Text { text } = shows {
        return Shown::Text(text.clone());
    }
    if matches!(shows, Shows::Level | Shows::Position) {
        return Shown::Live;
    }
    let Some(track) = track.and_then(|track| project.tracks.get(track)) else {
        return Shown::Nothing;
    };
    let strip = project.mixer.strip(track.id);
    match shows {
        Shows::TrackName => Shown::Text(track.name.clone()),
        Shows::Volume => Shown::Number(strip.gain),
        Shows::Pan => Shown::Text(pan_text(strip.pan)),
        Shows::Muted => Shown::On(strip.muted),
        Shows::Soloed => Shown::On(strip.soloed),
        Shows::Armed => Shown::On(strip.armed),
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
}

impl Surfaces {
    pub fn all(&self) -> &[Surface] {
        &self.surfaces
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
                    target: Target::Bank { by: 0 },
                };
                let mappings = &mut next.surfaces[at].mappings;
                let before = mappings.len();
                mappings.retain(|mapping| !mapping.same_place(&probe));
                if mappings.len() == before {
                    return Err(SurfaceError::NotMapped { control: control.clone() });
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
        }
        Ok(next)
    }
}

/// A mapping is of a control the surface has, to a target that control can
/// do, naming an action that exists, in a place no other mapping holds.
fn check_mapping(surface: &Surface, mapping: &Mapping, is_action: &dyn Fn(&str) -> bool) -> Result<(), SurfaceError> {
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
    AddSurface {
        surface: Surface,
    },
    RemoveSurface {
        id: String,
    },
    /// Map a control.
    MapControl {
        surface: String,
        mapping: Mapping,
    },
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
    BankSurface {
        surface: String,
        by: i32,
    },
    /// Show another zone's mappings.
    GoToZone {
        surface: String,
        zone: String,
    },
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
}

/// The JSON Schema of [`SurfaceAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(SurfaceAction)
}

#[cfg(test)]
mod tests;
