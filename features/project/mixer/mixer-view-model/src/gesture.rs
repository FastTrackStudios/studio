//! Every press and drag on a strip, as the action it asks for.
//!
//! Old Studio's controls called the engine (`t.toggle_mute()`,
//! `t.set_volume(v)`); here each is a pure function from what the strip
//! shows to a contract action, which the screen hands to its `execute`.
//! A toggle carries the value it sets, read from the strip the press
//! landed on, so a click can't disagree with the control under it.
//! `None` is a press that asks for nothing (the master has no solo).

use mixer::{MAX_GAIN, MixerAction, Monitoring, StripId};
use routing::RoutingAction;

use crate::{Edit, Strip, fader};

/// Mute or unmute.
pub fn toggle_mute(strip: &Strip) -> Edit {
    MixerAction::SetMute {
        id: strip.id,
        muted: !strip.muted,
    }
    .into()
}

/// Solo or unsolo. The master has none.
pub fn toggle_solo(strip: &Strip) -> Option<Edit> {
    let StripId::Track(id) = strip.id else { return None };
    Some(MixerAction::SetSolo { id, soloed: !strip.soloed }.into())
}

/// Keep it sounding through another's solo, or not. The master has none.
pub fn toggle_solo_safe(strip: &Strip) -> Option<Edit> {
    let StripId::Track(id) = strip.id else { return None };
    Some(MixerAction::SetSoloSafe { id, safe: !strip.solo_safe }.into())
}

/// Arm to record, or disarm. The master doesn't record.
pub fn toggle_arm(strip: &Strip) -> Option<Edit> {
    let StripId::Track(id) = strip.id else { return None };
    Some(MixerAction::SetRecordArm { id, armed: !strip.armed }.into())
}

/// Invert the polarity, or put it back.
pub fn toggle_phase(strip: &Strip) -> Edit {
    MixerAction::SetPolarity {
        id: strip.id,
        inverted: !strip.phase_inverted,
    }
    .into()
}

/// The monitoring a press steps to: off, on, auto, off (REAPER's three, in
/// its order; old `toggles.rs` `cycle`).
pub fn next_monitoring(mode: Monitoring) -> Monitoring {
    match mode {
        Monitoring::Off => Monitoring::On,
        Monitoring::On => Monitoring::Auto,
        Monitoring::Auto => Monitoring::Off,
    }
}

/// Step the monitoring on. The master has none.
pub fn step_monitoring(strip: &Strip) -> Option<Edit> {
    let StripId::Track(id) = strip.id else { return None };
    Some(
        MixerAction::SetMonitoring {
            id,
            monitoring: next_monitoring(strip.input_monitor),
        }
        .into(),
    )
}

/// Turn the send to the folder (or the master) off, or on: the IO button.
pub fn toggle_parent_send(strip: &Strip) -> Option<Edit> {
    let StripId::Track(track) = strip.id else { return None };
    Some(RoutingAction::SetParentSend { track, on: !strip.parent_send }.into())
}

/// Set the volume to `gain`, brought into the fader's range.
pub fn set_volume(id: StripId, gain: f64) -> Edit {
    let gain = if gain.is_nan() { 1.0 } else { gain.clamp(0.0, MAX_GAIN) };
    MixerAction::SetVolume { id, gain }.into()
}

/// Set the pan to `pan`, brought into −1 to 1.
pub fn set_pan(id: StripId, pan: f64) -> Edit {
    let pan = if pan.is_nan() { 0.0 } else { pan.clamp(-1.0, 1.0) };
    MixerAction::SetPan { id, pan }.into()
}

/// How far a drag must go for the whole of a control's travel: the
/// pixels, and how much farther with the fine modifier held (old
/// `audio_controls::core::sensitivity::DragSensitivity::DEFAULT`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Feel {
    pub normal_pixels: f32,
    pub fine_multiplier: f32,
}

impl Feel {
    /// 150 pixels for the whole travel; ten times that held fine.
    pub const DEFAULT: Feel = Feel {
        normal_pixels: 150.0,
        fine_multiplier: 0.1,
    };

    /// The pixels a whole travel takes.
    fn span(self, fine: bool) -> f32 {
        if fine { self.normal_pixels / self.fine_multiplier } else { self.normal_pixels }
    }
}

/// The gain a fader drag reaches: grabbed at `grab_gain` with the pointer
/// at `grab_y`, now at `y` (down is positive). Up raises it. Old
/// `fader.rs`'s drag, unchanged: the position moves by the distance over
/// the span, and the taper turns it back into a gain.
pub fn drag_gain(grab_gain: f64, grab_y: f32, y: f32, fine: bool, feel: Feel) -> f64 {
    let moved = -((y - grab_y) / feel.span(fine)) as f64;
    fader::gain((fader::position(grab_gain) + moved).clamp(0.0, 1.0))
}

/// What dragging a strip's fader from `grab_y` to `y` asks for.
pub fn drag_volume(strip: StripId, grab_gain: f64, grab_y: f32, y: f32, fine: bool, feel: Feel) -> Edit {
    set_volume(strip, drag_gain(grab_gain, grab_y, y, fine, feel))
}

/// The pan a pan-knob drag reaches: up turns it right, the span is half
/// the travel (the knob runs −1 to 1). Old `pan.rs`'s drag, unchanged.
pub fn drag_pan_value(grab_pan: f64, grab_y: f32, y: f32, fine: bool, feel: Feel) -> f64 {
    let moved = -((y - grab_y) / feel.span(fine)) as f64 * 2.0;
    (grab_pan + moved).clamp(-1.0, 1.0)
}

/// What dragging a strip's pan knob from `grab_y` to `y` asks for.
pub fn drag_pan(strip: StripId, grab_pan: f64, grab_y: f32, y: f32, fine: bool, feel: Feel) -> Edit {
    set_pan(strip, drag_pan_value(grab_pan, grab_y, y, fine, feel))
}
