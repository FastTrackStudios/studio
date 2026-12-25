//! Control surfaces hosted: the [`control_surface::Surfaces`] the
//! `control_surface.*` actions change, and for each surface on Mackie
//! Control (MCU, X-Touch) its wire both ways. Only an assembly depends on
//! it; the MIDI ports are the assembly's.
//!
//! - **In** ([`SurfaceHost::input`]): a message from the surface is a
//!   gesture ([`wire::gesture`]) on one of its controls; the control's
//!   mapping in the zone shown, with the modifier buttons held, says what
//!   it does: a call to run through the same dispatch every front end uses
//!   (`mixer.set_volume` with the banked strip's track as `id`, a toggle
//!   flipped from what it shows now, `control_surface.bank_surface` for a
//!   bank button). The host runs nothing itself.
//! - **Out** ([`SurfaceHost::feedback`]): what each control that shows
//!   something shows in the project now, as MCU messages, only those that
//!   changed since they were last sent (mackie-control's shadow): motor
//!   faders, button lights, scribble strips, pan rings.
//!   [`SurfaceHost::meters`] sends levels at most every
//!   [`METER_EVERY_US`].
//! - **Touch**: while a motor fader is touched it isn't moved (the hand
//!   has it); let go, it's sent where its value is, once.
//!
//! [`mackie_control_profile`]: the Mackie Control surface as data.

pub mod wire;

use std::collections::{BTreeMap, BTreeSet};

use action_call::{Call, Value};
use control_surface::{ControlKind, Shown, Shows, Surface, SurfaceAction, SurfaceError, Surfaces, Target, shown};
use mackie_control::mcu::{self, RingMode};
use mackie_control::shadow::Shadow;
use mackie_control::taper;
use project::ProjectState;
use track::TrackId;

use wire::Gesture;

/// Meters go out at most this often, per surface (10 a second).
pub const METER_EVERY_US: u64 = 100_000;
/// A pan ring's step per encoder detent.
const PAN_STEP: f64 = 0.02;
/// A volume's step per encoder detent, dB.
const VOLUME_STEP_DB: f64 = 0.5;

/// The Mackie Control surface (8 strips and the master, the transport
/// and bank buttons), as data, called `id`, heard on `input` and sent to
/// `output`.
pub fn mackie_control_profile(id: &str, input: Option<String>, output: Option<String>) -> Surface {
    let surface: Surface = serde_json::from_str(include_str!("../profiles/mackie-control.json")).expect("the profile reads");
    Surface {
        id: id.to_string(),
        input,
        output,
        ..surface
    }
}

/// What the host keeps for one surface between messages.
#[derive(Default)]
struct Live {
    shadow: Shadow,
    /// Motor faders sent, by strip (8 the master); `None` sends again.
    faders: [Option<u16>; 9],
    touched: [bool; 9],
    /// Modifier buttons held.
    held: BTreeSet<String>,
    /// What lets go of a flash each button holds, by control.
    flashing: BTreeMap<String, Call>,
    meters_at: Option<u64>,
}

/// Every surface, and what each has been sent.
pub struct SurfaceHost {
    surfaces: Surfaces,
    live: BTreeMap<String, Live>,
    is_action: fn(&str) -> bool,
}

/// Modifier buttons: Mackie's four, and any button a mapping holds.
fn is_modifier(surface: &Surface, control: &str) -> bool {
    matches!(control, "shift" | "option" | "control" | "alt")
        || surface
            .mappings
            .iter()
            .any(|mapping| mapping.modifiers.iter().any(|held| held == control))
}

/// A gain as a scribble strip shows it: `-6.0dB`, `-inf`.
fn decibels(gain: f64) -> String {
    if gain <= 0.0 {
        "-inf".to_string()
    } else {
        format!("{:.1}dB", 20.0 * gain.log10())
    }
}

impl SurfaceHost {
    /// No surfaces. A mapping must name an action `is_action` knows.
    pub fn new(is_action: fn(&str) -> bool) -> SurfaceHost {
        SurfaceHost {
            surfaces: Surfaces::default(),
            live: BTreeMap::new(),
            is_action,
        }
    }

    pub fn surfaces(&self) -> &Surfaces {
        &self.surfaces
    }

    /// Change the surfaces by the contract's rule. A surface added (or
    /// banked, or shown another zone) is sent everything again.
    pub fn apply(&mut self, action: &SurfaceAction) -> Result<(), SurfaceError> {
        self.surfaces = self.surfaces.apply(action, &self.is_action)?;
        match action {
            SurfaceAction::AddSurface { surface } => {
                self.live.insert(surface.id.clone(), Live::default());
            }
            SurfaceAction::RemoveSurface { id } => {
                self.live.remove(id);
            }
            SurfaceAction::MapControl { .. }
            | SurfaceAction::UnmapControl { .. }
            | SurfaceAction::BankSurface { .. }
            | SurfaceAction::GoToZone { .. } => {}
        }
        Ok(())
    }

    /// Surface `id` is gone (its cable pulled): what lets go of what its
    /// buttons hold. Back, it's sent everything again.
    pub fn gone(&mut self, id: &str) -> Vec<Call> {
        let was = self.live.get_mut(id).map(std::mem::take);
        was.into_iter().flat_map(|was| was.flashing.into_values()).collect()
    }

    /// The calls a message from surface `id` makes, against `project` as it
    /// is now. Run each through the dispatch.
    pub fn input(&mut self, id: &str, bytes: &[u8], project: &ProjectState) -> Vec<Call> {
        let (Some(surface), Some(live)) = (self.surfaces.surface(id), self.live.get_mut(id)) else {
            return Vec::new();
        };
        let Some(gesture) = wire::gesture(bytes) else { return Vec::new() };
        let control = match &gesture {
            Gesture::Touched { strip, touched } => {
                if let Some(cell) = live.touched.get_mut(usize::from(*strip)) {
                    *cell = *touched;
                }
                if !*touched && let Some(sent) = live.faders.get_mut(usize::from(*strip)) {
                    // Let go: sent where its value is, once.
                    *sent = None;
                }
                return Vec::new();
            }
            Gesture::Pressed { control, pressed } if is_modifier(surface, control) => {
                if *pressed {
                    live.held.insert(control.clone());
                } else {
                    live.held.remove(control);
                }
                return Vec::new();
            }
            Gesture::Pressed { control, pressed: false } => return live.flashing.remove(control).into_iter().collect(),
            Gesture::Moved { control, .. } | Gesture::Turned { control, .. } | Gesture::Pressed { control, .. } => control.clone(),
        };
        let held: Vec<String> = live.held.iter().cloned().collect();
        let Some(target) = surface.target(&control, &held) else {
            return Vec::new();
        };
        let strip = surface.control(&control).and_then(|control| control.strip);
        let track = strip.and_then(|strip| surface.track_of(strip, project));
        if strip.is_some() && track.is_none() {
            return Vec::new(); // a strip past the last track
        }
        // A flash lasts as long as its button is held, whatever is shown by
        // the time it's let go.
        if let (Target::Run { call }, Gesture::Pressed { .. }) = (target, &gesture)
            && call.name == "playback.flash_entry"
            && call.args.get("down") == Some(&Value::Bool(true))
        {
            live.flashing.insert(control.clone(), call.clone().with("down", Value::Bool(false)));
        }
        let call = match (target, &gesture) {
            (Target::Run { .. }, _) => Surface::call_for(target, track),
            (Target::Toggle { argument, shows, .. }, _) => {
                let now = matches!(shown(shows, track, project), Shown::On(true));
                Surface::call_for(target, track).map(|call| call.with(argument, Value::Bool(!now)))
            }
            (Target::Move { argument, shows, .. }, Gesture::Moved { pos, .. }) => {
                let value = match shows {
                    Some(Shows::Pan) => f64::from(*pos) / 16383.0 * 2.0 - 1.0,
                    Some(Shows::Volume) | None if argument == "gain" => taper::fader_to_volume(*pos),
                    _ => f64::from(*pos) / 16383.0,
                };
                Surface::call_for(target, track).map(|call| call.with(argument, Value::Float(value)))
            }
            (Target::Move { argument, shows, .. }, Gesture::Turned { detents, .. }) => {
                let Some(track) = track else { return Vec::new() };
                let strip = project.mixer.strip(track);
                let value = match shows {
                    Some(Shows::Pan) => (strip.pan + f64::from(*detents) * PAN_STEP).clamp(-1.0, 1.0),
                    Some(Shows::Volume) => (strip.gain * 10f64.powf(f64::from(*detents) * VOLUME_STEP_DB / 20.0)).clamp(0.0, 4.0),
                    _ => return Vec::new(),
                };
                Surface::call_for(target, Some(track)).map(|call| call.with(argument, Value::Float(value)))
            }
            (Target::Bank { by }, _) => Some(
                Call::new("control_surface.bank_surface")
                    .with("surface", Value::Text(id.to_string()))
                    .with(
                        "by",
                        if *by < 0 {
                            Value::Int(i64::from(*by))
                        } else {
                            Value::Uint(*by as u64)
                        },
                    ),
            ),
            (Target::GoToZone { zone }, _) => Some(
                Call::new("control_surface.go_to_zone")
                    .with("surface", Value::Text(id.to_string()))
                    .with("zone", Value::Text(zone.clone())),
            ),
            (Target::Move { .. } | Target::Show { .. }, _) => None,
        };
        call.into_iter().collect()
    }

    /// What surface `id` must be sent to show `project` now: only what
    /// changed since it was last sent. A touched fader isn't moved.
    pub fn feedback(&mut self, id: &str, project: &ProjectState) -> Vec<Vec<u8>> {
        let (Some(surface), Some(live)) = (self.surfaces.surface(id), self.live.get_mut(id)) else {
            return Vec::new();
        };
        let held: Vec<String> = live.held.iter().cloned().collect();
        let mut out = Vec::new();
        for control in &surface.controls {
            let Some(shows) = surface.target(&control.id, &held).and_then(Target::shows) else {
                continue;
            };
            let track = control.strip.and_then(|strip| surface.track_of(strip, project));
            let what = shown(shows, track, project);
            let strip_of = wire::on_strip(&control.id);
            match (control.kind, strip_of) {
                (ControlKind::Fader, _) => {
                    let index = control.strip.map_or(mcu::MASTER, |strip| strip as u8);
                    let pos = match what {
                        Shown::Number(gain) => taper::volume_to_fader(gain),
                        _ => 0,
                    };
                    let i = usize::from(index);
                    if !live.touched[i] && live.faders[i] != Some(pos) {
                        live.faders[i] = Some(pos);
                        out.push(mcu::encode_fader(index, pos).to_vec());
                    }
                }
                (ControlKind::Encoder, Some((_, strip))) => {
                    let value = match (shows, track) {
                        (Shows::Pan, Some(track)) => mcu::pan_to_ring(project.mixer.strip(track).pan),
                        _ => 0,
                    };
                    live.shadow.ring(&mut out, strip, RingMode::BoostCut, value, false);
                }
                (ControlKind::Button | ControlKind::Led, _) => {
                    if let Some(button) = wire::light(&control.id) {
                        live.shadow.led(&mut out, button, matches!(what, Shown::On(true)));
                    }
                }
                (ControlKind::Display, Some((kind, strip))) => {
                    let row = u8::from(kind != "name");
                    let text = match what {
                        Shown::Text(text) => text,
                        Shown::Number(gain) => decibels(gain),
                        Shown::On(on) => if on { "on" } else { "off" }.to_string(),
                        Shown::Live | Shown::Nothing => String::new(),
                    };
                    live.shadow.lcd(&mut out, strip, row, &text);
                }
                _ => {}
            }
        }
        out
    }

    /// Each strip's meter (`level`: a track's peak now, 1 is full scale),
    /// sent at most every [`METER_EVERY_US`] and only as it rises (the
    /// surface lets a bar fall by itself).
    pub fn meters(&mut self, id: &str, project: &ProjectState, now_us: u64, level: impl Fn(TrackId) -> Option<f64>) -> Vec<Vec<u8>> {
        let (Some(surface), Some(live)) = (self.surfaces.surface(id), self.live.get_mut(id)) else {
            return Vec::new();
        };
        if live.meters_at.is_some_and(|at| now_us < at + METER_EVERY_US) {
            return Vec::new();
        }
        live.meters_at = Some(now_us);
        let held: Vec<String> = live.held.iter().cloned().collect();
        let mut out = Vec::new();
        for control in surface.controls.iter().filter(|control| control.kind == ControlKind::Meter) {
            if !matches!(surface.target(&control.id, &held).and_then(Target::shows), Some(Shows::Level)) {
                continue;
            }
            let (Some(strip), Some(track)) = (control.strip, control.strip.and_then(|strip| surface.track_of(strip, project))) else {
                continue;
            };
            let peak = level(track).unwrap_or(0.0);
            // 12 bars over 60 dB, the top one at full scale.
            let db = if peak > 0.0 { 20.0 * peak.log10() } else { -120.0 };
            let bars = ((db + 60.0) / 5.0).clamp(0.0, 12.0) as u8;
            live.shadow.meter(&mut out, strip as u8, bars);
        }
        out
    }

    /// Send surface `id` everything again (after it's plugged in again).
    pub fn refresh(&mut self, id: &str) {
        if let Some(live) = self.live.get_mut(id) {
            live.shadow.invalidate();
            live.faders = [None; 9];
        }
    }
}

#[cfg(test)]
mod tests;
