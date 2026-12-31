//! Control surfaces hosted: the [`control_surface::Surfaces`] the
//! `control_surface.*` actions change, and for each surface its wire both
//! ways: Mackie Control (MCU, X-Touch), HUI, OSC over the network, or any
//! MIDI controller's own messages. Only an assembly depends on it; the
//! ports are the assembly's.
//!
//! - **In** ([`SurfaceHost::input`]): a message from the surface is a
//!   gesture ([`wire::Gesture`]) on one of its controls; the control's
//!   mapping in the zone shown, with the modifier buttons held, says what
//!   it does: a call to run through the same dispatch every front end uses
//!   (`mixer.set_volume` with the banked strip's track as `id`, a toggle
//!   flipped from what it shows now, `control_surface.bank_surface` for a
//!   bank button). The host runs nothing itself.
//! - **Learn**: while something waits for a control, the next one moved is
//!   told to `control_surface.hear_control` and does nothing else.
//! - **Out** ([`SurfaceHost::feedback`]): what each control that shows
//!   something shows in the project now, only what changed since it was
//!   last sent: motor faders, button lights, scribble strips, pan rings.
//!   [`SurfaceHost::meters`] sends levels at most every
//!   [`METER_EVERY_US`].
//! - **Touch**: while a motor fader is touched it isn't moved (the hand
//!   has it); let go, it's sent where its value is, once.
//! - **Guards** (`Guard`): a button held long enough, or pressed twice,
//!   does what it does; let go too soon, nothing. [`SurfaceHost::held_long`]
//!   says which have been.
//! - **Lights** ([`lights`]): a button that runs a show's action is lit by
//!   what the show does, and flashes till a queued move lands.
//! - **Pickup** (`Takeover::Pickup`): a control with no motor does nothing
//!   until it comes to where its value is, or passes it.
//!
//! [`profile`]: each kind of surface as data, `FTS_CSI_ZONES`'s own buttons
//! on it. A surface added with no controls is given its wire's.

pub mod lights;
pub mod osc;
pub mod wire;
pub mod zones;

use std::collections::{BTreeMap, BTreeSet};

use action_call::{Call, Value};
use control_surface::{
    Control, ControlKind, Guard, Shown, Shows, Surface, SurfaceAction, SurfaceError, Surfaces, Takeover, Target, Wire, shown, strip_of,
};
use lights::{Asked, Show};
use mackie_control::hui;
use mackie_control::mcu::{self, RingMode};
use mackie_control::shadow::Shadow;
use mackie_control::taper;
use mackie_control::zones::ZoneSet;
use mixer::{Monitoring, StripId};
use project::ProjectState;
use track::TrackId;

use wire::{Gesture, TOP};

/// What a touched fader rides: a strip's volume or its pan.
#[derive(Debug, Clone, PartialEq)]
pub struct Ride {
    pub strip: StripId,
    pub what: Shows,
}

/// Meters go out at most this often, per surface (10 a second).
pub const METER_EVERY_US: u64 = 100_000;
/// How often HUI is told the host is there.
const PING_EVERY_US: u64 = 1_000_000;
/// A pan ring's step per encoder detent.
const PAN_STEP: f64 = 0.02;
/// A volume's step per encoder detent, dB.
const VOLUME_STEP_DB: f64 = 0.5;
/// How near a control with no motor comes to its value to have it, of its
/// whole travel.
const NEAR: f64 = 0.02;
/// A light's half turn while its button's guard waits.
const WAITS_US: u64 = 80_000;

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

/// [`mackie_control_profile`]'s controls as a surface on `wire` has them.
/// Another MIDI controller's aren't known until each is moved.
#[must_use]
pub fn profile(wire: Wire, id: &str, input: Option<String>, output: Option<String>) -> Surface {
    let mut surface = mackie_control_profile(id, input, output);
    surface.wire = wire;
    match wire {
        Wire::Mackie => {}
        // Eight faders and no master, one line on each display.
        Wire::Hui => {
            surface.name = "HUI".into();
            let has = |control: &Control| !matches!(wire::on_strip(&control.id), Some(("value" | "press", _))) && control.id != "master";
            surface
                .controls
                .retain(|control| has(control) && (control.strip.is_some() || hui::switch(&control.id).is_some()));
        }
        // Its knobs say where they are, not how far they were turned.
        Wire::Osc => {
            surface.name = "OSC".into();
            for control in surface.controls.iter_mut().filter(|control| control.kind == ControlKind::Encoder) {
                control.kind = ControlKind::Knob;
            }
            // A wheel says how far, never where.
            surface.controls.retain(|control| control.id != "jog");
        }
        Wire::Midi => {
            surface.name = "MIDI controller".into();
            surface.controls.clear();
        }
    }
    let Surface { controls, mappings, .. } = &mut surface;
    mappings.retain(|mapping| controls.iter().any(|control| control.id == mapping.control));
    surface
}

/// What the host keeps for one surface between messages.
#[derive(Default)]
struct Live {
    shadow: Shadow,
    /// What each control was last told, on a wire with no shadow of its own.
    said: BTreeMap<String, Vec<Vec<u8>>>,
    /// What HUI's last message says of its next.
    hui: hui::Decoder,
    /// Motor faders sent, by strip (8 the master); `None` sends again.
    faders: [Option<u16>; 9],
    /// The faders held.
    touched: BTreeSet<String>,
    /// Modifier buttons held.
    held: BTreeSet<String>,
    /// Where each control with no motor is, of its whole travel.
    at: BTreeMap<String, f64>,
    meters_at: Option<u64>,
    pinged_at: Option<u64>,
    /// Guarded buttons pressed, by control, until they do what they do.
    waiting: BTreeMap<String, Waiting>,
}

/// A guarded button pressed once.
#[derive(Debug, Clone, PartialEq)]
enum Waiting {
    /// Held: `call` made at `due_us` if it's held till then.
    Held { call: Call, due_us: u64 },
    /// Does it if it's pressed again by then.
    Again { until_us: u64 },
}

/// Whether a control with no motor, moved from `at` (none: not seen yet) to
/// `to`, has its value, which is at `now`: it was there, it's there now, or
/// it passed it. All of the control's whole travel.
fn picks_up(at: Option<f64>, to: f64, now: f64) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() <= NEAR;
    near(to, now) || at.is_some_and(|at| near(at, now) || (at - now) * (to - now) <= 0.0)
}

/// Every surface, and what each has been sent.
pub struct SurfaceHost {
    surfaces: Surfaces,
    live: BTreeMap<String, Live>,
    is_action: fn(&str) -> bool,
    now_us: u64,
    /// The show as it is, once it's told.
    show: Option<Show>,
    asked: Asked,
}

/// Whether `gesture` lets go of the button `control`.
fn lets_go(control: Option<&Control>, gesture: &Gesture) -> bool {
    match gesture {
        Gesture::Pressed { pressed, .. } | Gesture::Switched { on: pressed, .. } => !pressed,
        Gesture::Moved { pos, .. } => *pos <= TOP / 2 && control.is_some_and(|control| control.kind == ControlKind::Button),
        Gesture::Turned { .. } | Gesture::Touched { .. } => false,
    }
}

/// The monitoring after `now`, in the order its button goes round.
fn next_monitoring(now: Monitoring) -> &'static str {
    match now {
        Monitoring::Off => "on",
        Monitoring::On => "auto",
        Monitoring::Auto => "off",
    }
}

/// Modifier buttons: Mackie's four, and any button a mapping holds.
fn is_modifier(surface: &Surface, control: &str) -> bool {
    matches!(control, "shift" | "option" | "control" | "alt")
        || surface
            .mappings
            .iter()
            .any(|mapping| mapping.modifiers.iter().any(|held| held == control))
}

/// A gain in dB; silence far under anything a meter shows.
pub(crate) fn decibels_of(gain: f64) -> f64 {
    if gain > 0.0 { 20.0 * gain.log10() } else { -150.0 }
}

/// A gain as a scribble strip shows it: `-6.0dB`, `-inf`.
pub(crate) fn decibels(gain: f64) -> String {
    if gain <= 0.0 {
        "-inf".to_string()
    } else {
        format!("{:.1}dB", decibels_of(gain))
    }
}

/// Where a fader or knob showing `shows` of strip `id` is, of its travel.
fn place(shows: &Shows, id: Option<StripId>, project: &ProjectState) -> Option<f64> {
    let strip = strip_of(project, id?);
    match shows {
        Shows::Volume => Some(f64::from(taper::volume_to_fader(strip.gain)) / f64::from(TOP)),
        Shows::Pan => Some((strip.pan + 1.0) / 2.0),
        _ => None,
    }
}

/// The value a control at `pos` gives what it moves.
#[must_use]
pub fn value_at(what: Option<&Shows>, pos: u16) -> f64 {
    let place = f64::from(pos) / f64::from(TOP);
    match what {
        Some(Shows::Pan) => place * 2.0 - 1.0,
        Some(Shows::Volume) => taper::fader_to_volume(pos),
        _ => place,
    }
}

/// A seek by a `nudge`, `times` over, from where `show` is; any other call
/// as it is. None where nobody has said where that is.
fn nudged(mut call: Call, times: i8, show: Option<&Show>) -> Option<Call> {
    let by = match call.args.remove("nudge") {
        None => return Some(call),
        Some(Value::Float(by)) => by,
        Some(Value::Int(by)) => by as f64,
        Some(Value::Uint(by)) => by as f64,
        Some(_) => return None,
    };
    let to = (show?.seconds + by * f64::from(times)).max(0.0);
    Some(call.with("seconds", Value::Float(to)))
}

/// What a move of `argument` moves: what it shows, else a gain's volume.
fn moved<'a>(argument: &str, shows: Option<&'a Shows>) -> Option<&'a Shows> {
    shows.or((argument == "gain").then_some(&Shows::Volume))
}

impl SurfaceHost {
    /// No surfaces. A mapping must name an action `is_action` knows.
    pub fn new(is_action: fn(&str) -> bool) -> SurfaceHost {
        SurfaceHost {
            surfaces: Surfaces::default(),
            live: BTreeMap::new(),
            is_action,
            now_us: 0,
            show: None,
            asked: Asked::default(),
        }
    }

    pub fn surfaces(&self) -> &Surfaces {
        &self.surfaces
    }

    /// Change the surfaces by the contract's rule. A surface added (or
    /// banked, or shown another zone) is sent everything again. One added
    /// with no controls has its wire's own ([`profile`]).
    pub fn apply(&mut self, action: &SurfaceAction) -> Result<(), SurfaceError> {
        let whole = match action {
            SurfaceAction::AddSurface { surface } if surface.controls.is_empty() && surface.mappings.is_empty() => {
                Some(SurfaceAction::AddSurface { surface: whole(surface) })
            }
            _ => None,
        };
        let action = whole.as_ref().unwrap_or(action);
        self.surfaces = self.surfaces.apply(action, &self.is_action)?;
        match action {
            SurfaceAction::AddSurface { surface } => {
                self.live.insert(surface.id.clone(), Live::default());
            }
            SurfaceAction::RemoveSurface { id } => {
                self.live.remove(id);
            }
            // Each control is on something else now: caught again.
            SurfaceAction::BankSurface { surface, .. }
            | SurfaceAction::GoToZone { surface, .. }
            | SurfaceAction::SetFlip { surface, .. }
            | SurfaceAction::MapControl { surface, .. }
            | SurfaceAction::UnmapControl { surface, .. }
            | SurfaceAction::HearControl { surface, .. } => {
                if let Some(live) = self.live.get_mut(surface) {
                    live.at.clear();
                    live.waiting.clear();
                }
            }
            SurfaceAction::SetGuard { .. } => self.live.values_mut().for_each(|live| live.waiting.clear()),
            SurfaceAction::LearnControl { .. } | SurfaceAction::CancelLearn {} => {}
        }
        Ok(())
    }

    /// What the fader `control` is on now, by the bank and the modifiers
    /// held: resolved once, at finger down.
    pub fn ride(&self, id: &str, control: &str, project: &ProjectState) -> Option<Ride> {
        let surface = self.surfaces.surface(id)?;
        let held: Vec<_> = self.live.get(id)?.held.iter().cloned().collect();
        let mapping = surface.mapping(control, &held)?;
        let Target::Move { call, argument, .. } = &mapping.target else {
            return None;
        };
        let what = match (call.name.as_str(), argument.as_str()) {
            ("mixer.set_volume", "gain") => Shows::Volume,
            ("mixer.set_pan", "pan") => Shows::Pan,
            _ => return None,
        };
        let strip = surface.acts_on(mapping, control, project).ok()??;
        Some(Ride { strip, what })
    }

    /// What `bytes` from surface `id` are, in order.
    pub fn hear(&mut self, id: &str, bytes: &[u8]) -> Vec<Gesture> {
        let (Some(surface), Some(live)) = (self.surfaces.surface(id), self.live.get_mut(id)) else {
            return Vec::new();
        };
        wire::gestures(surface.wire, &mut live.hui, bytes)
    }

    /// The calls a message from surface `id` makes, against `project` as it
    /// is now. Run each through the dispatch.
    pub fn input(&mut self, id: &str, bytes: &[u8], project: &ProjectState) -> Vec<Call> {
        let gestures = self.hear(id, bytes);
        gestures.iter().filter_map(|gesture| self.call(id, gesture, project)).collect()
    }

    /// It's `now_us` now, by whatever clock the guards are timed.
    pub fn clock(&mut self, now_us: u64) {
        self.now_us = now_us;
    }

    /// The show is `show` now.
    pub fn sees(&mut self, show: Show) {
        self.asked.sees(show.queued.as_ref());
        self.show = Some(show);
    }

    /// The calls of the buttons held as long as their guard asks, each with
    /// its surface: once.
    pub fn held_long(&mut self) -> Vec<(String, Call)> {
        let now = self.now_us;
        let mut out = Vec::new();
        for (id, live) in &mut self.live {
            live.waiting.retain(|_, waiting| match waiting {
                Waiting::Held { call, due_us } if *due_us <= now => {
                    self.asked.note(call);
                    out.push((id.clone(), call.clone()));
                    false
                }
                Waiting::Held { .. } => true,
                Waiting::Again { until_us } => now <= *until_us,
            });
        }
        out
    }

    /// The call `gesture` on surface `id` makes now, if any: a guarded
    /// button's only as its guard lets it.
    pub fn call(&mut self, id: &str, gesture: &Gesture, project: &ProjectState) -> Option<Call> {
        let control = gesture.control();
        let learning = self.surfaces.learning();
        let learning = learning.is_some_and(|learning| learning.surface.as_ref().is_none_or(|of| of == id));
        let guard = {
            let (surface, live) = (self.surfaces.surface(id)?, self.live.get_mut(id)?);
            let released = lets_go(surface.control(control), gesture);
            if released && matches!(live.waiting.get(control), Some(Waiting::Held { .. })) {
                live.waiting.remove(control);
            }
            let held: Vec<String> = live.held.iter().cloned().collect();
            let mapping = surface
                .mapping(control, &held)
                .filter(|mapping| mapping.target.fits(ControlKind::Button));
            let guard = mapping.map_or(Guard::Once, |mapping| mapping.guard);
            // A button that never says it's let go can't be held.
            let guard = match (guard, surface.wire, gesture) {
                (Guard::Hold { .. }, Wire::Osc, Gesture::Pressed { .. }) => None,
                (Guard::Hold { .. } | Guard::Twice { .. }, ..) if released => None,
                (guard, ..) => Some(guard),
            };
            if learning { Some(Guard::Once) } else { guard }
        };
        let call = self.made(id, gesture, project)?;
        let (now, live) = (self.now_us, self.live.get_mut(id)?);
        let after = |ms: u32| now.saturating_add(u64::from(ms) * 1_000);
        let done = match guard? {
            Guard::Once => true,
            Guard::Hold { ms } => {
                let waiting = Waiting::Held {
                    call: call.clone(),
                    due_us: after(ms),
                };
                live.waiting.insert(control.to_owned(), waiting);
                false
            }
            Guard::Twice { within_ms } => match live.waiting.remove(control) {
                Some(Waiting::Again { until_us }) if now <= until_us => true,
                _ => {
                    live.waiting.insert(
                        control.to_owned(),
                        Waiting::Again {
                            until_us: after(within_ms),
                        },
                    );
                    false
                }
            },
        };
        if done {
            self.asked.note(&call);
        }
        done.then_some(call)
    }

    /// The call `gesture` on surface `id` is for, whatever its guard says.
    fn made(&mut self, id: &str, gesture: &Gesture, project: &ProjectState) -> Option<Call> {
        let (surface, live) = (self.surfaces.surface(id)?, self.live.get_mut(id)?);
        let control = gesture.control();
        // A button that says where it is, as many a controller's do: pressed
        // as it passes the middle.
        let button = match gesture {
            Gesture::Moved { pos, .. } if surface.control(control).is_some_and(|control| control.kind == ControlKind::Button) => {
                let to = f64::from(*pos) / f64::from(TOP);
                let was = live.at.insert(control.to_owned(), to);
                Some(Gesture::Pressed {
                    control: control.to_owned(),
                    pressed: to > 0.5 && was.is_none_or(|was| was <= 0.5),
                })
            }
            _ => None,
        };
        let gesture = button.as_ref().filter(|_| self.surfaces.learning().is_none()).unwrap_or(gesture);
        match gesture {
            Gesture::Touched { touched, .. } => {
                if *touched {
                    live.touched.insert(control.to_owned());
                } else {
                    live.touched.remove(control);
                    // Let go: sent where its value is, once.
                    live.said.remove(control);
                    let strip = wire::on_strip(control).map_or(mcu::MASTER, |(_, strip)| strip);
                    if let Some(sent) = live.faders.get_mut(usize::from(strip)) {
                        *sent = None;
                    }
                }
                return None;
            }
            Gesture::Pressed { pressed, .. } | Gesture::Switched { on: pressed, .. } if is_modifier(surface, control) => {
                if *pressed {
                    live.held.insert(control.to_owned());
                } else {
                    live.held.remove(control);
                }
                return None;
            }
            Gesture::Pressed { pressed: false, .. } => return None,
            Gesture::Moved { .. } | Gesture::Turned { .. } | Gesture::Pressed { .. } | Gesture::Switched { .. } => {}
        }
        if let Some(learning) = self.surfaces.learning()
            && learning.surface.as_ref().is_none_or(|of| of == id)
        {
            return heard(surface, gesture, &learning.target);
        }
        let held: Vec<String> = live.held.iter().cloned().collect();
        let mapping = surface.mapping(control, &held)?;
        // A strip past the last track does nothing.
        let on = surface.acts_on(mapping, control, project).ok()?;
        let track = match on {
            Some(StripId::Track(track)) => Some(track),
            Some(StripId::Master(_)) | None => None,
        };
        let target = &mapping.target;
        let call = Surface::call_for(target, track);
        let pressed = !matches!(gesture, Gesture::Switched { on: false, .. });
        match (target, gesture) {
            (Target::Toggle { argument, .. }, Gesture::Switched { on, .. }) => call.map(|call| call.with(argument, Value::Bool(*on))),
            (Target::Toggle { argument, shows, .. }, _) => {
                let now = matches!(shown(shows, on, project), Shown::On(true));
                call.map(|call| call.with(argument, Value::Bool(!now)))
            }
            (Target::Run { .. }, _) => {
                let call = call.filter(|_| pressed)?;
                if call.name == "mixer.set_monitoring" && !call.args.contains_key("monitoring") {
                    let next = next_monitoring(strip_of(project, on?).monitoring);
                    return Some(call.with("monitoring", Value::Text(next.to_owned())));
                }
                nudged(call, 1, self.show.as_ref())
            }
            (Target::Move { argument, shows, .. }, Gesture::Turned { detents, .. })
                if argument == "seconds" && *shows == Some(Shows::Position) =>
            {
                nudged(call?, *detents, self.show.as_ref())
            }
            (Target::Move { argument, shows, .. }, Gesture::Moved { pos, .. }) => {
                let what = moved(argument, shows.as_ref());
                let waits = surface.control(control).is_some_and(|control| control.takeover == Takeover::Pickup);
                if waits && let Some(now) = what.and_then(|what| place(what, on, project)) {
                    let to = f64::from(*pos) / f64::from(TOP);
                    if !picks_up(live.at.insert(control.to_owned(), to), to, now) {
                        return None;
                    }
                }
                call.map(|call| call.with(argument, Value::Float(value_at(what, *pos))))
            }
            (Target::Move { argument, shows, .. }, Gesture::Turned { detents, .. }) => {
                let strip = strip_of(project, on?);
                let value = match moved(argument, shows.as_ref()) {
                    Some(Shows::Pan) => (strip.pan + f64::from(*detents) * PAN_STEP).clamp(-1.0, 1.0),
                    Some(Shows::Volume) => (strip.gain * 10f64.powf(f64::from(*detents) * VOLUME_STEP_DB / 20.0)).clamp(0.0, 4.0),
                    _ => return None,
                };
                call.map(|call| call.with(argument, Value::Float(value)))
            }
            (Target::Bank { by }, _) if pressed => {
                // At least the last track stays on the surface.
                let last = u32::try_from(project.tracks.all().len()).unwrap_or(u32::MAX).saturating_sub(1);
                let by = (*by).min(i32::try_from(last.saturating_sub(surface.bank)).unwrap_or(i32::MAX));
                let by = match u64::try_from(by) {
                    Ok(0) => return None,
                    Ok(by) => Value::Uint(by),
                    Err(_) => Value::Int(i64::from(by)),
                };
                Some(on_surface("control_surface.bank_surface", id).with("by", by))
            }
            (Target::GoToZone { zone }, _) if pressed => {
                Some(on_surface("control_surface.go_to_zone", id).with("zone", Value::Text(zone.clone())))
            }
            (Target::Flip, _) if pressed => Some(on_surface("control_surface.set_flip", id).with("on", Value::Bool(!surface.flipped))),
            (Target::Bank { .. } | Target::GoToZone { .. } | Target::Flip | Target::Move { .. } | Target::Show { .. }, _) => None,
        }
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
            if control.kind == ControlKind::Fader && live.touched.contains(&control.id) {
                continue;
            }
            if control.id == "flip" {
                live.show(&mut out, surface.wire, control, &Shows::Muted, &Shown::On(surface.flipped), None);
                continue;
            }
            let Some(mapping) = surface.mapping(&control.id, &held) else {
                continue;
            };
            let Some(shows) = mapping.target.shows() else {
                let Some(show) = &self.show else { continue };
                let waits = live.waiting.contains_key(&control.id);
                let lit = mapping.target.call().and_then(|call| show.lights(call, &self.asked));
                // Quick while it waits for the rest of its press.
                let lit = if waits { Some(self.now_us / WAITS_US % 2 == 0) } else { lit };
                if let Some(lit) = lit.or_else(|| (mapping.guard != Guard::Once).then_some(false)) {
                    live.show(&mut out, surface.wire, control, &Shows::Muted, &Shown::On(lit), None);
                }
                continue;
            };
            let on = surface.acts_on(mapping, &control.id, project).ok().flatten();
            let place = matches!(control.kind, ControlKind::Fader | ControlKind::Knob | ControlKind::Encoder)
                .then(|| place(shows, on, project))
                .flatten();
            live.show(&mut out, surface.wire, control, shows, &shown(shows, on, project), place);
        }
        out
    }

    /// Each strip's meter (`level`: a track's peak now, 1 is full scale),
    /// sent at most every [`METER_EVERY_US`] and only as it rises (the
    /// surface lets a bar fall by itself; on another wire, as it changes).
    /// HUI hears once a second that the host is there with them.
    pub fn meters(&mut self, id: &str, project: &ProjectState, now_us: u64, level: impl Fn(TrackId) -> Option<f64>) -> Vec<Vec<u8>> {
        let (Some(surface), Some(live)) = (self.surfaces.surface(id), self.live.get_mut(id)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if surface.wire == Wire::Hui && live.pinged_at.is_none_or(|at| now_us >= at + PING_EVERY_US) {
            live.pinged_at = Some(now_us);
            out.push(hui::PING.to_vec());
        }
        if live.meters_at.is_some_and(|at| now_us < at + METER_EVERY_US) {
            return out;
        }
        live.meters_at = Some(now_us);
        let held: Vec<String> = live.held.iter().cloned().collect();
        for control in surface.controls.iter().filter(|control| control.kind == ControlKind::Meter) {
            if !matches!(surface.target(&control.id, &held).and_then(Target::shows), Some(Shows::Level)) {
                continue;
            }
            let (Some(strip), Some(track)) = (control.strip, control.strip.and_then(|strip| surface.track_of(strip, project))) else {
                continue;
            };
            let peak = level(track).unwrap_or(0.0);
            if surface.wire != Wire::Mackie {
                let says = wire::meter(surface.wire, strip as u8, peak);
                live.say(&mut out, &control.id, says);
                continue;
            }
            // 12 bars over 60 dB, the top one at full scale.
            let db = decibels_of(peak);
            let bars = ((db + 60.0) / 5.0).clamp(0.0, 12.0) as u8;
            live.shadow.meter(&mut out, strip as u8, bars);
        }
        out
    }

    /// Send surface `id` everything again (it's plugged in again, or out:
    /// no hand is on it any more).
    pub fn refresh(&mut self, id: &str) {
        if let Some(live) = self.live.get_mut(id) {
            *live = Live::default();
        }
    }
}

/// `surface` with the controls its wire has, doing what `FTS_CSI_ZONES`
/// says where it names a file.
fn whole(surface: &Surface) -> Surface {
    let own = profile(surface.wire, &surface.id, surface.input.clone(), surface.output.clone());
    let whole = Surface {
        controls: own.controls,
        mappings: own.mappings,
        ..surface.clone()
    };
    match ZoneSet::from_env() {
        Ok(None) => whole,
        Ok(Some(zones)) => {
            let (whole, without) = zones::with_zones(whole, &zones);
            if !without.is_empty() {
                tracing::warn!(surface = %surface.id, lines = ?without, "a zones file asks for what isn't here");
            }
            whole
        }
        Err(why) => {
            tracing::warn!(surface = %surface.id, %why, "the zones file wasn't read: the built-in buttons");
            whole
        }
    }
}

/// An action about surface `id`.
fn on_surface(name: &str, id: &str) -> Call {
    Call::new(name).with("surface", Value::Text(id.to_string()))
}

/// `gesture`'s control told as the one waited for. One not known yet picks
/// its value up: nothing says it has a motor.
/// Another controller's own says where it is whatever it's like: it's a
/// button when it's to switch something.
fn heard(surface: &Surface, gesture: &Gesture, target: &Target) -> Option<Call> {
    let known = surface.control(gesture.control()).filter(|_| surface.wire != Wire::Midi);
    let control = known.cloned().unwrap_or_else(|| Control {
        id: gesture.control().to_owned(),
        kind: match gesture.kind() {
            ControlKind::Knob if !matches!(target, Target::Move { .. }) => ControlKind::Button,
            kind => kind,
        },
        strip: None,
        takeover: Takeover::Pickup,
    });
    let control = serde_json::to_value(control).ok()?;
    let control = serde_json::from_value(control).ok()?;
    Some(on_surface("control_surface.hear_control", &surface.id).with("control", control))
}

impl Live {
    /// `messages` sent to `control`, unless it was last told the same.
    fn say(&mut self, out: &mut Vec<Vec<u8>>, control: &str, messages: Vec<Vec<u8>>) {
        if self.said.get(control) != Some(&messages) {
            out.extend(messages.iter().cloned());
            self.said.insert(control.to_owned(), messages);
        }
    }

    /// `control` told that it shows `what`, a fader or knob at `place`.
    fn show(&mut self, out: &mut Vec<Vec<u8>>, wire: Wire, control: &Control, shows: &Shows, what: &Shown, place: Option<f64>) {
        if wire != Wire::Mackie {
            if control.kind != ControlKind::Meter {
                self.say(out, &control.id, wire::say(wire, &control.id, what, place));
            }
            return;
        }
        match (control.kind, wire::on_strip(&control.id)) {
            (ControlKind::Fader, _) => {
                let index = control.strip.map_or(mcu::MASTER, |strip| strip as u8);
                let pos = (place.unwrap_or(0.0) * f64::from(TOP)).round() as u16;
                let sent = &mut self.faders[usize::from(index)];
                if *sent != Some(pos) {
                    *sent = Some(pos);
                    out.push(mcu::encode_fader(index, pos).to_vec());
                }
            }
            (ControlKind::Encoder, Some((_, strip))) => {
                let ring = place.map_or(0, |place| mcu::pan_to_ring(place * 2.0 - 1.0));
                let shape = if *shows == Shows::Volume {
                    RingMode::Wrap
                } else {
                    RingMode::BoostCut
                };
                self.shadow.ring(out, strip, shape, ring, false);
            }
            (ControlKind::Button | ControlKind::Led, _) => {
                if let Some(button) = wire::light(&control.id) {
                    self.shadow.led(out, button, *what == Shown::On(true));
                }
            }
            (ControlKind::Display, Some((kind, strip))) => {
                let row = u8::from(kind != "name");
                let text = match what {
                    Shown::Text(text) => text.clone(),
                    Shown::Number(gain) => decibels(*gain),
                    Shown::On(on) => if *on { "on" } else { "off" }.to_string(),
                    Shown::Live | Shown::Nothing => String::new(),
                };
                self.shadow.lcd(out, strip, row, &text);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
