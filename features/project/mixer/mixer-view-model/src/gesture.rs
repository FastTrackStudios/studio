//! Every press and drag on a strip, as the action it asks for.
//!
//! Old Studio's controls called the engine (`t.toggle_mute()`,
//! `t.set_volume(v)`); here each is a pure function from what the strip
//! shows to a contract action, which the screen hands to its `execute`.
//! A toggle carries the value it sets, read from the strip the press
//! landed on, so a click can't disagree with the control under it.
//! `None` is a press that asks for nothing (the master has no solo).

use mixer::{MAX_GAIN, MixerAction, Monitoring, PanMode, StripId};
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
    Some(
        MixerAction::SetSoloSafe {
            id,
            safe: !strip.solo_safe,
        }
        .into(),
    )
}

/// Record from `input`, or from nothing. The master doesn't record.
pub fn choose_input(strip: &Strip, input: Option<mixer::Input>) -> Option<Edit> {
    let StripId::Track(id) = strip.id else { return None };
    Some(MixerAction::SetInput { id, input, port: None }.into())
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
    Some(
        RoutingAction::SetParentSend {
            track,
            on: !strip.parent_send,
        }
        .into(),
    )
}

/// The same toggle in the strip and arrangement menus.
pub fn toggle_volume_lock(id: StripId, locked: bool) -> Edit {
    MixerAction::SetVolumeLocked {
        id,
        locked: !locked,
        level: None,
    }
    .into()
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

/// Set the trim to `db`, brought into its range. The master has none.
pub fn set_trim(strip: &Strip, db: f64) -> Option<Edit> {
    trim_of(strip.id, db)
}

/// Set strip `id`'s trim to `db`; the master has none.
pub fn trim_of(id: StripId, db: f64) -> Option<Edit> {
    let StripId::Track(id) = id else { return None };
    let db = if db.is_nan() {
        0.0
    } else {
        db.clamp(mixer::MIN_TRIM, mixer::MAX_TRIM)
    };
    Some(MixerAction::SetTrim { id, db }.into())
}

/// The trim a drag reaches: up raises it, a whole travel is the whole range.
pub fn drag_trim_value(grab_db: f64, grab_y: f32, y: f32, fine: bool, feel: Feel) -> f64 {
    let moved = -((y - grab_y) / feel.span(fine)) as f64 * (mixer::MAX_TRIM - mixer::MIN_TRIM);
    (grab_db + moved).clamp(mixer::MIN_TRIM, mixer::MAX_TRIM)
}

/// Set the width to `width`, brought into −1 to 1.
pub fn set_width(id: StripId, width: f64) -> Edit {
    let width = if width.is_nan() { 1.0 } else { width.clamp(-1.0, 1.0) };
    MixerAction::SetWidth { id, width }.into()
}

/// The width a drag reaches: up widens it, a whole travel is −1 to 1.
pub fn drag_width_value(grab_width: f64, grab_y: f32, y: f32, fine: bool, feel: Feel) -> f64 {
    drag_pan_value(grab_width, grab_y, y, fine, feel)
}

/// Place each side, in dual pan.
pub fn set_dual_pan(id: StripId, left: f64, right: f64) -> Edit {
    let side = |pan: f64| if pan.is_nan() { 0.0 } else { pan.clamp(-1.0, 1.0) };
    MixerAction::SetDualPan {
        id,
        left: side(left),
        right: side(right),
    }
    .into()
}

/// The pan mode a press steps to: the project's, then balance, classic,
/// stereo pan, dual pan, and back (REAPER's menu's order).
pub fn next_pan_mode(mode: Option<PanMode>) -> Option<PanMode> {
    match mode {
        None => Some(PanMode::Balance),
        Some(PanMode::Balance) => Some(PanMode::Classic),
        Some(PanMode::Classic) => Some(PanMode::StereoPan),
        Some(PanMode::StereoPan) => Some(PanMode::DualPan),
        Some(PanMode::DualPan) => None,
    }
}

/// Give the strip `mode`, or (none) the project's.
pub fn set_pan_mode(id: StripId, mode: Option<PanMode>) -> Edit {
    MixerAction::SetPanMode { id, mode }.into()
}

/// A track's colour (`0xRRGGBB`), or none. The master has none.
pub fn set_color(strip: &Strip, color: Option<u32>) -> Option<Edit> {
    let StripId::Track(id) = strip.id else { return None };
    Some(
        MixerAction::SetColor {
            id,
            color: color.map(|c| c & 0x00ff_ffff),
        }
        .into(),
    )
}

/// A track's icon, or none. The master has none.
pub fn set_icon(strip: &Strip, icon: Option<String>) -> Option<Edit> {
    let StripId::Track(id) = strip.id else { return None };
    Some(
        MixerAction::SetIcon {
            id,
            icon: icon.filter(|icon| !icon.trim().is_empty()),
        }
        .into(),
    )
}

/// The value a held control has when it's grabbed on `strip`: its gain,
/// pan, width, trim (dB) or its send's level.
pub fn grabbed(control: crate::hit::Drag, strip: &Strip) -> f64 {
    use crate::hit::Drag;
    match control {
        Drag::Volume => strip.volume,
        Drag::Pan => strip.pan,
        Drag::Width => strip.width,
        Drag::Trim => strip.trim,
        Drag::Send(_) => strip.send.as_ref().map_or(1.0, |send| send.gain),
    }
}

/// The value a held control reaches, grabbed at `grab` with the pointer at
/// `grab_y`, now at `y`.
pub fn dragged(control: crate::hit::Drag, grab: f64, grab_y: f32, y: f32, fine: bool, feel: Feel) -> f64 {
    use crate::hit::Drag;
    match control {
        Drag::Volume | Drag::Send(_) => drag_gain(grab, grab_y, y, fine, feel),
        Drag::Pan => drag_pan_value(grab, grab_y, y, fine, feel),
        Drag::Width => drag_width_value(grab, grab_y, y, fine, feel),
        Drag::Trim => drag_trim_value(grab, grab_y, y, fine, feel),
    }
}

/// The edit that sets strip `id`'s `control` to `value`.
#[must_use]
pub fn set(control: crate::hit::Drag, id: StripId, value: f64) -> Option<Edit> {
    use crate::hit::Drag;
    match control {
        Drag::Volume => Some(set_volume(id, value)),
        Drag::Pan => Some(set_pan(id, value)),
        Drag::Width => Some(set_width(id, value)),
        Drag::Trim => trim_of(id, value),
        Drag::Send(send) => Some(crate::sends::set_level(send, value)),
    }
}

/// What a double-click on a continuous control puts back: the fader to
/// 0 dB, the pan to the centre, the width to as recorded, the trim to 0, a
/// send to 0 dB.
pub fn reset(control: crate::hit::Drag, strip: &Strip) -> Option<Edit> {
    use crate::hit::Drag;
    match control {
        Drag::Volume => Some(set_volume(strip.id, 1.0)),
        Drag::Pan => Some(set_pan(strip.id, 0.0)),
        Drag::Width => Some(set_width(strip.id, 1.0)),
        Drag::Trim => set_trim(strip, 0.0),
        Drag::Send(send) => Some(crate::sends::set_level(send, 1.0)),
    }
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
        if fine {
            self.normal_pixels / self.fine_multiplier
        } else {
            self.normal_pixels
        }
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
