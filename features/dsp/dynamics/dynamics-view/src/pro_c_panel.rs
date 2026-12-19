//! Full FabFilter Pro-C 3–class compressor panel in Dioxus.
//!
//! Draws:
//! - Scrolling Gain Reduction trace with input, output, and GR history
//! - Transfer / soft-knee display across all 4 modes & 12 styles
//! - Stereo Input, bidirectional Gain Reduction, and Stereo Output meters
//! - Full Pro-C 3 control deck: 12 styles, 4 modes, threshold/ratio (incl. ∞:1)/
//!   knee/range, attack/release/hold with musical-note tempo sync & auto-release,
//!   0–20 ms lookahead, oversampling (Off/2x/4x/8x), ducking, auto-gain,
//!   character modes + drive, input/output/dry-wet, peak/RMS blend, stereo link
//!   (0–100%, Stereo / Mid Only / Side Only), Mid/Side processing, external
//!   sidechain & audition, and a sidechain EQ with live frequency response plot.
//!
//! Controls reset on double-click and open inline numeric/note entry on
//! Alt+double-click. Synced timing controls always display musical note values,
//! never milliseconds.

use std::fmt::Write as _;

use comp::{
    CHARACTER_LABELS, CompressionStyle, LINK_MODE_LABELS, MODE_LABELS, OVERSAMPLING_LABELS, SC_DEFAULT_FREQS, SC_SOURCE_LABELS,
    STYLE_LABELS, band_id, format_ratio, id, is_infinite_ratio,
};
use dioxus::prelude::*;
use dynamics_dsp::comp::{
    CharacterMode, CompressorConfig, DynamicsCurve, DynamicsMode, Model, OversampleFactor, ProCControls, ProcessSpec, SidechainBand,
    SidechainSource, StereoLinkMode,
};
use face::FaceProps;
use face::hardware::{parse_input, plain_of, turned, value_of};
use parameters::{Normalized, Parameter, ParameterId};

/// Panel canvas dimensions (px).
pub const PANEL_WIDTH: f64 = 980.0;
pub const PANEL_HEIGHT: f64 = 640.0;

/// Display floor for dB graphs and meters.
const FLOOR_DB: f64 = -60.0;

/// Palette tuned for high-contrast studio legibility.
const BG_SHELL: &str = "#14161b";
const BG_CARD: &str = "#1b1e25";
const BG_SCOPE: &str = "#0c0e13";
const BORDER: &str = "#2a2e38";
const BORDER_SUBTLE: &str = "#232630";
const INK: &str = "#ece9e2";
const INK_MUTED: &str = "#949aa8";
const INK_DIM: &str = "#646b7a";
const ACCENT: &str = "#f7b955";
const CYAN: &str = "#38d9c0";
const INPUT_BLUE: &str = "#5c92d6";
const GR_RED: &str = "#ff6845";
const GR_UP_GREEN: &str = "#42e096";
const TRACK: &str = "#2e3340";

use comp::MeterReadings;
#[cfg(test)]
use comp::TracePoint;

/// The selected slot's measurements, supplied by the chain editor.
#[derive(Clone, Copy)]
pub struct LiveMeters(pub ReadSignal<Option<MeterReadings>>);

/// Active vertical drag gesture on a rotary knob.
#[derive(Debug, Clone, PartialEq)]
struct DragGrab {
    id: ParameterId,
    y: f64,
    from: Normalized,
}

/// Build [`ProCControls`] from the plain parameter values on `face`.
#[must_use]
pub fn controls_from_face(face: &FaceProps) -> ProCControls {
    let style_idx = plain_of(face, id::STYLE, 0.0).round().max(0.0) as usize;
    let mode_idx = plain_of(face, id::MODE, 0.0).round().max(0.0) as usize;
    let char_idx = plain_of(face, id::CHARACTER, 0.0).round().max(0.0) as usize;
    let link_mode_idx = plain_of(face, id::LINK_MODE, 0.0).round().max(0.0) as usize;
    let sc_src_idx = plain_of(face, id::SC_SOURCE, 0.0).round().max(0.0) as usize;
    let os_idx = plain_of(face, id::OVERSAMPLING, 0.0).round().max(0.0) as usize;
    let ratio_plain = plain_of(face, id::RATIO, 4.0);
    let ratio = if is_infinite_ratio(ratio_plain) {
        f64::INFINITY
    } else {
        ratio_plain
    };

    let sc_eq = core::array::from_fn(|band| {
        let shape = plain_of(face, &band_id(id::SC_SHAPE, band), 0.0).round().max(0.0) as u32;
        let freq_hz = plain_of(face, &band_id(id::SC_FREQ, band), SC_DEFAULT_FREQS[band]);
        let gain_db = plain_of(face, &band_id(id::SC_GAIN, band), 0.0);
        let q = plain_of(face, &band_id(id::SC_Q, band), 0.707);
        SidechainBand {
            shape,
            freq_hz,
            gain_db,
            q,
        }
    });

    ProCControls {
        style: CompressionStyle::from_id(style_idx as i32),
        mode: DynamicsMode::from_id(mode_idx as i32),
        threshold_db: plain_of(face, id::THRESHOLD, -20.0),
        ratio,
        knee_db: plain_of(face, id::KNEE, 6.0),
        range_db: plain_of(face, id::RANGE, 60.0),
        attack_ms: plain_of(face, id::ATTACK, 3.0),
        release_ms: plain_of(face, id::RELEASE, 100.0),
        hold_ms: plain_of(face, id::HOLD, 0.0),
        auto_release: plain_of(face, id::AUTO_RELEASE, 0.0) >= 0.5,
        inertia: plain_of(face, id::INERTIA, 0.0),
        inertia_decay: plain_of(face, id::INERTIA_DECAY, 0.0),
        input_gain_db: plain_of(face, id::INPUT, 0.0),
        output_gain_db: plain_of(face, id::MAKEUP, 0.0),
        auto_makeup: plain_of(face, id::AUTO_MAKEUP, 0.0) >= 0.5,
        rms_mix: plain_of(face, id::RMS_MIX, 0.0),
        feedback: plain_of(face, id::FEEDBACK, 0.0),
        drive: plain_of(face, id::DRIVE, 0.0),
        character_mode: CharacterMode::from_id(char_idx as i32),
        ceiling: plain_of(face, id::CEILING, 0.0),
        lookahead_ms: plain_of(face, id::LOOKAHEAD, 0.0),
        stereo_link_mode: StereoLinkMode::from_id(link_mode_idx as i32),
        ms_mode: plain_of(face, id::MS_MODE, 0.0) >= 0.5,
        sc_source: SidechainSource::from_id(sc_src_idx as i32),
        sc_audition: plain_of(face, id::SC_AUDITION, 0.0) >= 0.5,
        sidechain_hp_hz: plain_of(face, id::SIDECHAIN_HIGH_PASS, 20.0),
        sidechain_lp_hz: plain_of(face, id::SIDECHAIN_LOW_PASS, 20.0),
        sc_eq,
        oversampling: OversampleFactor::from_id(os_idx as i32),
        ducking: plain_of(face, id::DUCKING, 0.0) >= 0.5,
        aux_expander_threshold_db: plain_of(face, id::EXPANDER_THRESHOLD, -80.0),
        aux_expander_ratio: plain_of(face, id::EXPANDER_RATIO, 1.0),
        aux_upward_threshold_db: plain_of(face, id::UPWARD_THRESHOLD, -60.0),
        aux_upward_ratio: plain_of(face, id::UPWARD_RATIO, 1.0),
    }
}

/// Total output gain offset (manual makeup + auto-gain if enabled), in dB.
#[must_use]
pub fn effective_makeup_db(controls: &ProCControls, curve: &DynamicsCurve) -> f64 {
    controls.output_gain_db
        + if controls.auto_makeup && !controls.ducking {
            curve.auto_gain_db()
        } else {
            0.0
        }
}

/// Format a parameter's value specifically for the Pro-C panel.
///
/// Handles `∞:1` for ratio at the top detent and `"Off"` for bypassed HP/LP
/// sidechain filters. Synced timing parameters use `Unit::Choice(NOTE_LABELS)`
/// and therefore format directly as musical note values (never ms).
#[must_use]
pub fn format_param_value(parameter: &Parameter, plain: f64) -> String {
    match &parameter.id {
        ParameterId::Name(name) if name == id::RATIO => format_ratio(plain),
        ParameterId::Name(name) if name == id::SIDECHAIN_HIGH_PASS && plain <= 20.0 => String::from("Off"),
        ParameterId::Name(name) if name == id::SIDECHAIN_LOW_PASS && (plain <= 20.0 || plain >= 19_950.0) => String::from("Off"),
        _ => parameter.text(plain),
    }
}

#[cfg(test)]
mod screenshots;

/// Render the `FormFactor::Panel` registered face for `fts:comp`.
pub fn draw_panel(face: FaceProps) -> Element {
    rsx! { ProCPanel { face } }
}

/// Full Pro-C 3–parity compressor panel component.
///
/// Accepts optional live [`MeterReadings`] (from an active engine or test
/// harness); shows silence when disconnected.
#[component]
pub fn ProCPanel(face: FaceProps, #[props(default)] meters: Option<MeterReadings>) -> Element {
    let mut grab = use_signal(|| None::<DragGrab>);
    let controls = controls_from_face(&face);
    let curve = controls.effective_curve();
    let makeup_total = effective_makeup_db(&controls, &curve);
    let readings = meters
        .or_else(|| try_consume_context::<LiveMeters>().and_then(|live| live.0.read().clone()))
        .unwrap_or_else(|| MeterReadings {
            input_peak_db: [-120.; 2],
            output_peak_db: [-120.; 2],
            gr_db: 0.,
            history: Vec::new(),
        });

    let on_change = face.on_change;
    let on_bypass = face.on_bypass;
    let bypassed = face.bypassed;
    let parameters_drag = face.parameters.clone();

    let atk_synced = plain_of(&face, id::ATTACK_SYNC, 0.0) >= 0.5;
    let rel_synced = plain_of(&face, id::RELEASE_SYNC, 0.0) >= 0.5;
    let hold_synced = plain_of(&face, id::HOLD_SYNC, 0.0) >= 0.5;

    let style_idx = plain_of(&face, id::STYLE, 0.0).round().max(0.0) as usize;
    let mode_idx = curve.mode as usize;
    let os_idx = plain_of(&face, id::OVERSAMPLING, 0.0).round().max(0.0) as usize;
    let char_idx = plain_of(&face, id::CHARACTER, 0.0).round().max(0.0) as usize;
    let link_mode_idx = plain_of(&face, id::LINK_MODE, 0.0).round().max(0.0) as usize;
    let sc_src_idx = if controls.ducking { 1 } else { controls.sc_source as usize };

    let status_badge = format!(
        "{} · {} · LA {:.1} ms",
        OVERSAMPLING_LABELS.get(os_idx).copied().unwrap_or("Off"),
        if controls.ms_mode { "M/S" } else { "L/R" },
        controls.lookahead_ms
    );

    let release_drag = move |_| grab.set(None);
    let move_drag = move |event: MouseEvent| {
        let Some(held) = grab.peek().clone() else { return };
        let Some(param) = parameters_drag.iter().find(|p| p.id == held.id) else {
            return;
        };
        let up = held.y - event.client_coordinates().y;
        on_change.call((held.id.clone(), turned(param, held.from, up)));
    };

    let lamp_bg = if bypassed { "#2c2f38" } else { ACCENT };
    let lamp_glow = if bypassed { "none" } else { "0 0 8px #f7b955" };

    // Resolve parameters for knobs (each pair = Option<(Parameter, f64)>).
    let knob_thr = value_of(&face, id::THRESHOLD);
    let knob_ratio = value_of(&face, id::RATIO);
    let knob_knee = value_of(&face, id::KNEE);
    let knob_range = value_of(&face, id::RANGE);

    // Synced timing controls ALWAYS bind to the musical note choice parameter
    // (never ms)!
    let knob_atk = if atk_synced {
        value_of(&face, id::ATTACK_NOTE)
    } else {
        value_of(&face, id::ATTACK)
    };
    let knob_rel = if rel_synced {
        value_of(&face, id::RELEASE_NOTE)
    } else {
        value_of(&face, id::RELEASE)
    };
    let knob_hold = if hold_synced {
        value_of(&face, id::HOLD_NOTE)
    } else {
        value_of(&face, id::HOLD)
    };
    let knob_lookahead = value_of(&face, id::LOOKAHEAD);

    let knob_rms = value_of(&face, id::RMS_MIX);
    let knob_link = value_of(&face, id::LINK);
    let knob_schp = value_of(&face, id::SIDECHAIN_HIGH_PASS);
    let knob_sclp = value_of(&face, id::SIDECHAIN_LOW_PASS);
    let knob_sc_freq = value_of(&face, &band_id(id::SC_FREQ, 0));
    let knob_sc_gain = value_of(&face, &band_id(id::SC_GAIN, 0));
    let knob_sc_q = value_of(&face, &band_id(id::SC_Q, 0));

    let knob_drive = value_of(&face, id::DRIVE);
    let knob_input = value_of(&face, id::INPUT);
    let knob_makeup = value_of(&face, id::MAKEUP);
    let knob_mix = value_of(&face, id::MIX);

    let last_in_db = readings.history.last().map_or(-120.0, |p| f64::from(p.input_db));

    rsx! {
        div {
            class: "face face-pro-c",
            "data-form": face.form.id(),
            "data-design": "Pro-C",
            style: "display:flex; flex-direction:column; gap:8px; width:{PANEL_WIDTH}px; height:{PANEL_HEIGHT}px; max-width:100%; box-sizing:border-box; padding:10px 12px; background:{BG_SHELL}; color:{INK}; border:1px solid {BORDER}; border-radius:8px; font-family:Fira Sans, DejaVu Sans, sans-serif; user-select:none; overflow:auto;",
            onmousemove: move_drag,
            onmouseup: release_drag,
            onmouseleave: release_drag,

            // ── 1. Header Strip ─────────────────────────────────────────
            div {
                style: "display:flex; align-items:center; justify-content:space-between; gap:10px; padding:4px 8px; background:{BG_CARD}; border:1px solid {BORDER}; border-radius:6px; flex:0 0 auto;",
                // Left: bypass lamp + title
                div { style: "display:flex; align-items:center; gap:8px;",
                    div {
                        "data-face-bypass": if bypassed { "off" } else { "on" },
                        title: if bypassed { "Bypassed (click to enable)" } else { "Active (click to bypass)" },
                        style: "width:12px; height:12px; border-radius:50%; background:{lamp_bg}; box-shadow:{lamp_glow}; border:1px solid #000; cursor:pointer;",
                        onclick: move |_| if let Some(h) = on_bypass { h.call(!bypassed); },
                    }
                    span { style: "font-size:13px; font-weight:700; letter-spacing:1.8px; color:{INK};", "FTS COMP" }
                    span { style: "font-size:10px; font-weight:600; letter-spacing:1px; color:{ACCENT}; background:#2a2315; border:1px solid #4d3b18; padding:1px 6px; border-radius:3px;", "DYNAMICS" }
                    span { style: "font-size:10px; color:{INK_MUTED}; font-family:DejaVu Sans Mono, monospace;", "{status_badge}" }
                }

                // Center: 4 Dynamics Modes
                div { "data-mode-selector": "", style: "display:flex; align-items:center; gap:3px;",
                    for (idx, label) in MODE_LABELS.iter().enumerate() {
                        PillButton {
                            key: "{label}",
                            data_id: format!("mode-{idx}"),
                            label: (*label).to_string(),
                            active: idx == mode_idx,
                            accent: CYAN,
                            on_click: move |_| on_change.call((ParameterId::name(id::MODE), idx as f64)),
                            on_reset: move |_| on_change.call((ParameterId::name(id::MODE), 0.0)),
                        }
                    }
                }

                // Right: Oversampling + Ducking + Auto Gain
                div { style: "display:flex; align-items:center; gap:6px;",
                    div { "data-oversampling-selector": "", style: "display:flex; align-items:center; gap:2px;",
                        for (idx, label) in OVERSAMPLING_LABELS.iter().enumerate() {
                            PillButton {
                                key: "os-{label}",
                                data_id: format!("os-{label}"),
                                label: (*label).to_string(),
                                active: idx == os_idx,
                                accent: ACCENT,
                                on_click: move |_| on_change.call((ParameterId::name(id::OVERSAMPLING), idx as f64)),
                                on_reset: move |_| on_change.call((ParameterId::name(id::OVERSAMPLING), 0.0)),
                            }
                        }
                    }
                    PillButton {
                        data_id: "ducking".to_string(),
                        label: "Duck".to_string(),
                        active: controls.ducking,
                        accent: GR_RED,
                        on_click: move |_| on_change.call((ParameterId::name(id::DUCKING), if controls.ducking { 0.0 } else { 1.0 })),
                        on_reset: move |_| on_change.call((ParameterId::name(id::DUCKING), 0.0)),
                    }
                    PillButton {
                        data_id: "automake".to_string(),
                        label: "Auto Gain".to_string(),
                        active: controls.auto_makeup && !controls.ducking,
                        accent: GR_UP_GREEN,
                        on_click: move |_| on_change.call((ParameterId::name(id::AUTO_MAKEUP), if controls.auto_makeup { 0.0 } else { 1.0 })),
                        on_reset: move |_| on_change.call((ParameterId::name(id::AUTO_MAKEUP), 0.0)),
                    }
                }
            }

            // ── 2. Style Bar (All 12 Pro-C 3 Styles) ────────────────────
            div {
                "data-style-bar": "",
                style: "display:flex; align-items:center; justify-content:space-between; gap:4px; padding:4px 8px; background:{BG_CARD}; border:1px solid {BORDER}; border-radius:6px; flex:0 0 auto;",
                span { style: "font-size:9px; font-weight:700; letter-spacing:1.2px; color:{INK_DIM}; text-transform:uppercase; margin-right:4px;", "Style" }
                for (idx, label) in STYLE_LABELS.iter().enumerate() {
                    PillButton {
                        key: "style-{label}",
                        data_id: format!("style-{label}"),
                        label: (*label).to_string(),
                        active: idx == style_idx,
                        accent: ACCENT,
                        on_click: move |_| on_change.call((ParameterId::name(id::STYLE), idx as f64)),
                        on_reset: move |_| on_change.call((ParameterId::name(id::STYLE), 0.0)),
                    }
                }
            }

            // ── 3. Main Visual Stage: GR Trace + Knee Display + Meters ──
            div {
                style: "display:flex; align-items:stretch; gap:8px; height:216px; flex:0 0 auto;",

                // 3a. Scrolling GR Trace (Input + Output + GR history)
                div {
                    "data-gr-trace": "",
                    style: "flex:1 1 auto; min-width:0; display:flex; flex-direction:column; background:{BG_SCOPE}; border:1px solid {BORDER}; border-radius:6px; overflow:hidden;",
                    {render_gr_trace(&readings, controls.threshold_db, 510.0, 214.0)}
                }

                // 3b. Transfer / Soft-Knee Display
                div {
                    "data-knee-display": "",
                    style: "width:214px; flex:0 0 auto; background:{BG_SCOPE}; border:1px solid {BORDER}; border-radius:6px; overflow:hidden;",
                    {render_knee_display(&controls, &curve, makeup_total, last_in_db, 214.0, 214.0)}
                }

                // 3c. Stereo Input / GR / Output Meters
                div {
                    "data-meters": "",
                    style: "width:206px; flex:0 0 auto; background:{BG_CARD}; border:1px solid {BORDER}; border-radius:6px; padding:6px 8px; box-sizing:border-box; display:flex; flex-direction:column;",
                    {render_meters(&readings, 188.0, 198.0)}
                }
            }

            // ── 4. Primary Dynamics & Timing Controls ───────────────────
            div {
                "data-dynamics-controls": "",
                style: "display:flex; align-items:center; justify-content:space-between; gap:8px; padding:8px 12px; background:{BG_CARD}; border:1px solid {BORDER}; border-radius:6px; flex:0 0 auto;",

                // Curve knobs: Threshold, Ratio, Knee, Range
                div { style: "display:flex; flex:1; align-items:flex-start; justify-content:space-around; gap:14px;",
                    if let Some((param, val)) = knob_thr {
                        ProCKnob { parameter: param, plain: val, label_override: None, size: 46.0, accent: ACCENT, grab, on_change }
                    }
                    if let Some((param, val)) = knob_ratio {
                        ProCKnob { parameter: param, plain: val, label_override: None, size: 46.0, accent: ACCENT, grab, on_change }
                    }
                    if let Some((param, val)) = knob_knee {
                        ProCKnob { parameter: param, plain: val, label_override: None, size: 46.0, accent: ACCENT, grab, on_change }
                    }
                    if let Some((param, val)) = knob_range {
                        ProCKnob { parameter: param, plain: val, label_override: None, size: 46.0, accent: ACCENT, grab, on_change }
                    }
                }

                div { style: "width:1px; height:72px; background:{BORDER}; flex:0 0 auto;" }

                // Timing knobs: Attack (+Sync), Release (+Sync +Auto), Hold (+Sync), Lookahead
                div { style: "display:flex; flex:1; align-items:flex-start; justify-content:space-around; gap:14px;",
                    // Attack + Sync
                    div { style: "display:flex; flex-direction:column; align-items:center; gap:3px;",
                        if let Some((param, val)) = knob_atk {
                            ProCKnob {
                                parameter: param,
                                plain: val,
                                label_override: Some("Attack".to_string()),
                                size: 44.0,
                                accent: CYAN,
                                grab,
                                on_change,
                            }
                        }
                        PillButton {
                            data_id: "atk_sync".to_string(),
                            label: "Sync".to_string(),
                            active: atk_synced,
                            accent: CYAN,
                            on_click: move |_| on_change.call((ParameterId::name(id::ATTACK_SYNC), if atk_synced { 0.0 } else { 1.0 })),
                            on_reset: move |_| on_change.call((ParameterId::name(id::ATTACK_SYNC), 0.0)),
                        }
                    }

                    // Release + Sync + Auto
                    div { style: "display:flex; flex-direction:column; align-items:center; gap:3px;",
                        if let Some((param, val)) = knob_rel {
                            ProCKnob {
                                parameter: param,
                                plain: val,
                                label_override: Some("Release".to_string()),
                                size: 44.0,
                                accent: CYAN,
                                grab,
                                on_change,
                            }
                        }
                        div { style: "display:flex; gap:3px;",
                            PillButton {
                                data_id: "rel_sync".to_string(),
                                label: "Sync".to_string(),
                                active: rel_synced,
                                accent: CYAN,
                                on_click: move |_| on_change.call((ParameterId::name(id::RELEASE_SYNC), if rel_synced { 0.0 } else { 1.0 })),
                                on_reset: move |_| on_change.call((ParameterId::name(id::RELEASE_SYNC), 0.0)),
                            }
                            PillButton {
                                data_id: "autorel".to_string(),
                                label: "Auto".to_string(),
                                active: controls.auto_release,
                                accent: ACCENT,
                                on_click: move |_| on_change.call((ParameterId::name(id::AUTO_RELEASE), if controls.auto_release { 0.0 } else { 1.0 })),
                                on_reset: move |_| on_change.call((ParameterId::name(id::AUTO_RELEASE), 0.0)),
                            }
                        }
                    }

                    // Hold + Sync
                    div { style: "display:flex; flex-direction:column; align-items:center; gap:3px;",
                        if let Some((param, val)) = knob_hold {
                            ProCKnob {
                                parameter: param,
                                plain: val,
                                label_override: Some("Hold".to_string()),
                                size: 44.0,
                                accent: CYAN,
                                grab,
                                on_change,
                            }
                        }
                        PillButton {
                            data_id: "hold_sync".to_string(),
                            label: "Sync".to_string(),
                            active: hold_synced,
                            accent: CYAN,
                            on_click: move |_| on_change.call((ParameterId::name(id::HOLD_SYNC), if hold_synced { 0.0 } else { 1.0 })),
                            on_reset: move |_| on_change.call((ParameterId::name(id::HOLD_SYNC), 0.0)),
                        }
                    }

                    // Lookahead (0–20 ms)
                    if let Some((param, val)) = knob_lookahead {
                        ProCKnob { parameter: param, plain: val, label_override: None, size: 44.0, accent: CYAN, grab, on_change }
                    }
                }
            }

            // ── 5. Bottom Deck: Detection & Sidechain | Colour & Output ─
            div {
                style: "display:flex; align-items:stretch; gap:8px; flex:1 1 auto; min-height:0;",

                // 5a. Detection & Sidechain EQ Card
                div {
                    "data-sidechain-section": "",
                    style: "flex:1.45 1 0; display:flex; flex-direction:column; gap:6px; padding:8px 10px; background:{BG_CARD}; border:1px solid {BORDER}; border-radius:6px; min-width:0;",

                    // Section header + routing pills
                    div { style: "display:flex; align-items:center; justify-content:space-between; gap:6px;",
                        span { style: "font-size:9px; font-weight:700; letter-spacing:1.2px; color:{INK_DIM}; text-transform:uppercase;", "Detection & Sidechain EQ" }
                        div { style: "display:flex; align-items:center; gap:3px;",
                            for (idx, label) in LINK_MODE_LABELS.iter().enumerate() {
                                PillButton {
                                    key: "linkm-{label}",
                                    data_id: format!("linkmode-{idx}"),
                                    label: (*label).to_string(),
                                    active: idx == link_mode_idx,
                                    accent: INPUT_BLUE,
                                    on_click: move |_| on_change.call((ParameterId::name(id::LINK_MODE), idx as f64)),
                                    on_reset: move |_| on_change.call((ParameterId::name(id::LINK_MODE), 0.0)),
                                }
                            }
                            PillButton {
                                data_id: "msmode".to_string(),
                                label: "M/S".to_string(),
                                active: controls.ms_mode,
                                accent: CYAN,
                                on_click: move |_| on_change.call((ParameterId::name(id::MS_MODE), if controls.ms_mode { 0.0 } else { 1.0 })),
                                on_reset: move |_| on_change.call((ParameterId::name(id::MS_MODE), 0.0)),
                            }
                            for (idx, label) in SC_SOURCE_LABELS.iter().enumerate() {
                                PillButton {
                                    key: "scsrc-{label}",
                                    data_id: format!("scsrc-{idx}"),
                                    label: if idx == 0 { "Int".to_string() } else { "Ext".to_string() },
                                    active: idx == sc_src_idx,
                                    accent: ACCENT,
                                    on_click: move |_| on_change.call((ParameterId::name(id::SC_SOURCE), idx as f64)),
                                    on_reset: move |_| on_change.call((ParameterId::name(id::SC_SOURCE), 0.0)),
                                }
                            }
                            PillButton {
                                data_id: "scaudit".to_string(),
                                label: "Audition".to_string(),
                                active: controls.sc_audition,
                                accent: GR_RED,
                                on_click: move |_| on_change.call((ParameterId::name(id::SC_AUDITION), if controls.sc_audition { 0.0 } else { 1.0 })),
                                on_reset: move |_| on_change.call((ParameterId::name(id::SC_AUDITION), 0.0)),
                            }
                        }
                    }

                    // Detection + Sidechain EQ knobs + live EQ response graph
                    div { style: "display:flex; align-items:center; gap:8px; flex:1 1 auto;",
                        if let Some((param, val)) = knob_rms {
                            ProCKnob { parameter: param, plain: val, label_override: Some("RMS".to_string()), size: 34.0, accent: INPUT_BLUE, grab, on_change }
                        }
                        if let Some((param, val)) = knob_link {
                            ProCKnob { parameter: param, plain: val, label_override: Some("Link".to_string()), size: 34.0, accent: INPUT_BLUE, grab, on_change }
                        }
                        div { style: "width:1px; height:52px; background:{BORDER_SUBTLE}; flex:0 0 auto;" }
                        if let Some((param, val)) = knob_schp {
                            ProCKnob { parameter: param, plain: val, label_override: Some("SC HP".to_string()), size: 34.0, accent: GR_UP_GREEN, grab, on_change }
                        }
                        if let Some((param, val)) = knob_sclp {
                            ProCKnob { parameter: param, plain: val, label_override: Some("SC LP".to_string()), size: 34.0, accent: GR_UP_GREEN, grab, on_change }
                        }
                        if let Some((param, val)) = knob_sc_freq {
                            ProCKnob { parameter: param, plain: val, label_override: Some("Bell Hz".to_string()), size: 34.0, accent: GR_UP_GREEN, grab, on_change }
                        }
                        if let Some((param, val)) = knob_sc_gain {
                            ProCKnob { parameter: param, plain: val, label_override: Some("Bell dB".to_string()), size: 34.0, accent: GR_UP_GREEN, grab, on_change }
                        }
                        if let Some((param, val)) = knob_sc_q {
                            ProCKnob { parameter: param, plain: val, label_override: Some("Bell Q".to_string()), size: 34.0, accent: GR_UP_GREEN, grab, on_change }
                        }
                        div {
                            "data-sc-eq-graph": "",
                            style: "flex:1 1 auto; height:74px; background:{BG_SCOPE}; border:1px solid {BORDER_SUBTLE}; border-radius:4px; overflow:hidden;",
                            {render_sc_eq_graph(&controls, 136.0, 74.0)}
                        }
                    }
                }

                // 5b. Character & Output Card
                div {
                    "data-output-section": "",
                    style: "flex:1.0 1 0; display:flex; flex-direction:column; gap:6px; padding:8px 10px; background:{BG_CARD}; border:1px solid {BORDER}; border-radius:6px; min-width:0;",

                    div { style: "display:flex; align-items:center; justify-content:space-between; gap:4px;",
                        span { style: "font-size:9px; font-weight:700; letter-spacing:1.2px; color:{INK_DIM}; text-transform:uppercase;", "Character" }
                        div { "data-character-selector": "", style: "display:flex; align-items:center; gap:2px;",
                            for (idx, label) in CHARACTER_LABELS.iter().enumerate() {
                                PillButton {
                                    key: "char-{label}",
                                    data_id: format!("char-{label}"),
                                    label: (*label).to_string(),
                                    active: idx == char_idx,
                                    accent: GR_RED,
                                    on_click: move |_| on_change.call((ParameterId::name(id::CHARACTER), idx as f64)),
                                    on_reset: move |_| on_change.call((ParameterId::name(id::CHARACTER), 0.0)),
                                }
                            }
                        }
                    }

                    div { style: "display:flex; align-items:center; justify-content:space-around; flex:1 1 auto;",
                        if let Some((param, val)) = knob_drive {
                            ProCKnob { parameter: param, plain: val, label_override: None, size: 38.0, accent: GR_RED, grab, on_change }
                        }
                        if let Some((param, val)) = knob_input {
                            ProCKnob { parameter: param, plain: val, label_override: Some("In Gain".to_string()), size: 38.0, accent: INPUT_BLUE, grab, on_change }
                        }
                        if let Some((param, val)) = knob_makeup {
                            ProCKnob { parameter: param, plain: val, label_override: Some("Out Gain".to_string()), size: 38.0, accent: CYAN, grab, on_change }
                        }
                        if let Some((param, val)) = knob_mix {
                            ProCKnob { parameter: param, plain: val, label_override: Some("Dry/Wet".to_string()), size: 38.0, accent: ACCENT, grab, on_change }
                        }
                    }
                }
            }
        }
    }
}

// ── Visualizers ─────────────────────────────────────────────────────────────

fn render_gr_trace(readings: &MeterReadings, threshold_db: f64, width: f64, height: f64) -> Element {
    let pad_top = 18.0;
    let pad_bottom = 14.0;
    let pad_left = 34.0;
    let pad_right = 8.0;
    let plot_w = (width - pad_left - pad_right).max(10.0);
    let plot_h = (height - pad_top - pad_bottom).max(10.0);

    let db_to_y = |db: f64| -> f64 {
        let norm = ((-db) / (-FLOOR_DB)).clamp(0.0, 1.0);
        pad_top + norm * plot_h
    };
    let gr_to_y = |gr_db: f64| -> f64 {
        // Gain change hangs from the top. The legend and colour show its sign.
        let frac = gr_db.abs() / 36.0;
        (pad_top + frac * plot_h).clamp(pad_top, pad_top + plot_h)
    };

    let n = readings.history.len();
    let mut in_line = String::new();
    let mut in_fill = String::new();
    let mut out_line = String::new();
    let mut gr_line = String::new();
    let mut gr_fill = String::new();

    if n >= 2 {
        let bottom_y = pad_top + plot_h;
        let _ = write!(in_fill, "M {pad_left:.1} {bottom_y:.1} ");
        let _ = write!(gr_fill, "M {pad_left:.1} {pad_top:.1} ");
        for (i, pt) in readings.history.iter().enumerate() {
            let x = pad_left + (i as f64 / (n - 1) as f64) * plot_w;
            let yi = db_to_y(f64::from(pt.input_db));
            let yo = db_to_y(f64::from(pt.output_db));
            let yg = gr_to_y(f64::from(pt.gr_db));
            let cmd = if i == 0 { "M" } else { "L" };
            let _ = write!(in_line, "{cmd} {x:.1} {yi:.1} ");
            let _ = write!(in_fill, "L {x:.1} {yi:.1} ");
            let _ = write!(out_line, "{cmd} {x:.1} {yo:.1} ");
            let _ = write!(gr_line, "{cmd} {x:.1} {yg:.1} ");
            let _ = write!(gr_fill, "L {x:.1} {yg:.1} ");
        }
        let right_x = pad_left + plot_w;
        let _ = write!(in_fill, "L {right_x:.1} {bottom_y:.1} Z");
        let _ = write!(gr_fill, "L {right_x:.1} {pad_top:.1} Z");
    }

    let thr_y = db_to_y(threshold_db);
    let gr_is_boost = readings.gr_db < -0.05;
    let gr_stroke = if gr_is_boost { GR_UP_GREEN } else { GR_RED };
    let gr_fill_color = if gr_is_boost { "#42e0962b" } else { "#ff68452e" };
    let gr_readout = if gr_is_boost {
        format!("GR +{:.1} dB", -readings.gr_db)
    } else {
        format!("GR -{:.1} dB", readings.gr_db.max(0.0))
    };

    let grid_dbs = [0.0, -12.0, -24.0, -36.0, -48.0];

    rsx! {
        svg {
            width: "{width}",
            height: "{height}",
            view_box: "0 0 {width} {height}",
            // Horizontal dB grid + labels
            for db in grid_dbs {
                line {
                    x1: "{pad_left:.1}",
                    y1: "{db_to_y(db):.1}",
                    x2: "{width - pad_right:.1}",
                    y2: "{db_to_y(db):.1}",
                    stroke: "#1d212b",
                    stroke_width: "1",
                }
                text {
                    x: "{pad_left - 4.0:.1}",
                    y: "{db_to_y(db) + 3.0:.1}",
                    fill: "{INK_DIM}",
                    font_size: "9",
                    text_anchor: "end",
                    "{db:.0}"
                }
            }

            // Input waveform fill + line
            if !in_fill.is_empty() {
                path { d: "{in_fill}", fill: "#5c92d624", stroke: "none" }
                path { d: "{in_line}", fill: "none", stroke: "{INPUT_BLUE}", stroke_width: "1.3", opacity: "0.85" }
            }

            // Output waveform line
            if !out_line.is_empty() {
                path { d: "{out_line}", fill: "none", stroke: "{CYAN}", stroke_width: "1.6" }
            }

            // GR history fill + line
            if !gr_fill.is_empty() {
                path { d: "{gr_fill}", fill: "{gr_fill_color}", stroke: "none" }
                path { d: "{gr_line}", fill: "none", stroke: "{gr_stroke}", stroke_width: "2.0" }
            }

            // Threshold reference line
            line {
                x1: "{pad_left:.1}",
                y1: "{thr_y:.1}",
                x2: "{width - pad_right:.1}",
                y2: "{thr_y:.1}",
                stroke: "{ACCENT}",
                stroke_width: "1.1",
                stroke_dasharray: "4 3",
                opacity: "0.85",
            }

            // Header legend strip inside scope
            text { x: "{pad_left + 2.0:.1}", y: "12", fill: "{INPUT_BLUE}", font_size: "9", font_weight: "700", "IN" }
            text { x: "{pad_left + 22.0:.1}", y: "12", fill: "{CYAN}", font_size: "9", font_weight: "700", "OUT" }
            text { x: "{pad_left + 50.0:.1}", y: "12", fill: "{gr_stroke}", font_size: "9", font_weight: "700", "{gr_readout}" }
            text {
                x: "{width - pad_right:.1}",
                y: "12",
                fill: "{ACCENT}",
                font_size: "9",
                text_anchor: "end",
                "THR {threshold_db:.1} dB"
            }
        }
    }
}

fn render_knee_display(
    controls: &ProCControls,
    curve: &DynamicsCurve,
    makeup_total: f64,
    live_in_db: f64,
    width: f64,
    height: f64,
) -> Element {
    let pad = 16.0;
    let plot = (width.min(height) - 2.0 * pad).max(10.0);
    let to_x = |db: f64| pad + ((db - FLOOR_DB) / (-FLOOR_DB)).clamp(0.0, 1.0) * plot;
    let to_y = |db: f64| pad + (1.0 - ((db - FLOOR_DB) / (-FLOOR_DB)).clamp(0.0, 1.0)) * plot;

    let mut path_d = String::new();
    for step in 0..=64 {
        let input_db = FLOOR_DB + (step as f64 / 64.0) * (-FLOOR_DB);
        let output_db = (curve.static_output_db(input_db) + makeup_total).clamp(FLOOR_DB, 0.0);
        let cmd = if step == 0 { "M" } else { "L" };
        let _ = write!(path_d, "{cmd} {:.1} {:.1} ", to_x(input_db), to_y(output_db));
    }

    let thr = controls.threshold_db.clamp(FLOOR_DB, 0.0);
    let half_knee = (curve.knee_db * 0.5).max(0.0);
    let knee_x0 = to_x((thr - half_knee).clamp(FLOOR_DB, 0.0));
    let knee_x1 = to_x((thr + half_knee).clamp(FLOOR_DB, 0.0));
    let knee_w = (knee_x1 - knee_x0).max(0.0);

    let live_in = live_in_db.clamp(FLOOR_DB, 0.0);
    let live_out = (curve.static_output_db(live_in) + makeup_total).clamp(FLOOR_DB, 0.0);
    let dot_x = to_x(live_in);
    let dot_y = to_y(live_out);

    let grid = [-48.0, -36.0, -24.0, -12.0];

    rsx! {
        svg {
            width: "{width}",
            height: "{height}",
            view_box: "0 0 {width} {height}",
            // Subtle grid
            for db in grid {
                line { x1: "{pad:.1}", y1: "{to_y(db):.1}", x2: "{pad + plot:.1}", y2: "{to_y(db):.1}", stroke: "#1b1f29", stroke_width: "1" }
                line { x1: "{to_x(db):.1}", y1: "{pad:.1}", x2: "{to_x(db):.1}", y2: "{pad + plot:.1}", stroke: "#1b1f29", stroke_width: "1" }
            }

            // Soft-knee shaded band
            if knee_w > 0.5 {
                rect {
                    x: "{knee_x0:.1}",
                    y: "{pad:.1}",
                    width: "{knee_w:.1}",
                    height: "{plot:.1}",
                    fill: "#f7b95516",
                }
            }

            // 1:1 unity diagonal
            line {
                x1: "{to_x(FLOOR_DB):.1}",
                y1: "{to_y(FLOOR_DB):.1}",
                x2: "{to_x(0.0):.1}",
                y2: "{to_y(0.0):.1}",
                stroke: "#363c4b",
                stroke_width: "1",
                stroke_dasharray: "3 3",
            }

            // Threshold crosshair
            line { x1: "{to_x(thr):.1}", y1: "{pad:.1}", x2: "{to_x(thr):.1}", y2: "{pad + plot:.1}", stroke: "#f7b95555", stroke_width: "1" }
            line { x1: "{pad:.1}", y1: "{to_y(thr):.1}", x2: "{pad + plot:.1}", y2: "{to_y(thr):.1}", stroke: "#f7b95533", stroke_width: "1" }

            // Transfer curve
            path { d: "{path_d}", fill: "none", stroke: "{ACCENT}", stroke_width: "2.2" }

            // Live operating point dot
            if live_in_db > FLOOR_DB {
                circle { cx: "{dot_x:.1}", cy: "{dot_y:.1}", r: "6.0", fill: "#f7b95533" }
            circle { cx: "{dot_x:.1}", cy: "{dot_y:.1}", r: "3.2", fill: "{CYAN}", stroke: "#0c0e13", stroke_width: "1.2" }

            }

            // Corner labels
            text { x: "{pad:.1}", y: "11", fill: "{INK_MUTED}", font_size: "9", font_weight: "700", "KNEE / CURVE" }
            text {
                x: "{width - pad:.1}",
                y: "11",
                fill: "{ACCENT}",
                font_size: "9",
                text_anchor: "end",
                "{format_ratio(controls.ratio)}"
            }
        }
    }
}

fn render_meters(readings: &MeterReadings, width: f64, height: f64) -> Element {
    let top = 16.0;
    let bar_h = (height - 38.0).max(40.0);
    let db_frac = |db: f32| -> f64 { ((f64::from(db) - FLOOR_DB) / (-FLOOR_DB)).clamp(0.0, 1.0) };
    let gr_frac = (f64::from(readings.gr_db.abs()) / 36.0).clamp(0.0, 1.0);
    let gr_boost = readings.gr_db < -0.05;

    let in_l = db_frac(readings.input_peak_db[0]);
    let in_r = db_frac(readings.input_peak_db[1]);
    let out_l = db_frac(readings.output_peak_db[0]);
    let out_r = db_frac(readings.output_peak_db[1]);

    let in_max = readings.input_peak_db[0].max(readings.input_peak_db[1]);
    let out_max = readings.output_peak_db[0].max(readings.output_peak_db[1]);

    let level_color = |db: f32, base: &'static str| -> &'static str {
        if db > -1.0 {
            "#ef4444"
        } else if db > -6.0 {
            "#facc15"
        } else {
            base
        }
    };

    let gr_color = if gr_boost { GR_UP_GREEN } else { GR_RED };
    let gr_bar_h = gr_frac * bar_h;
    let gr_bar_y = if gr_boost { top + bar_h - gr_bar_h } else { top };

    let ticks = [0.0, -12.0, -24.0, -36.0, -48.0];
    let tick_y = |db: f64| top + (1.0 - (db - FLOOR_DB) / (-FLOOR_DB)) * bar_h;

    let in_text = if in_max <= -59.5 {
        "-∞".to_string()
    } else {
        format!("{in_max:.1}")
    };
    let out_text = if out_max <= -59.5 {
        "-∞".to_string()
    } else {
        format!("{out_max:.1}")
    };
    let gr_text = if gr_boost {
        format!("+{:.1}", -readings.gr_db)
    } else {
        format!("-{:.1}", readings.gr_db.max(0.0))
    };

    rsx! {
        svg {
            width: "{width}",
            height: "{height}",
            view_box: "0 0 {width} {height}",

            // Titles
            text { x: "30", y: "10", fill: "{INPUT_BLUE}", font_size: "9", font_weight: "700", text_anchor: "middle", "IN" }
            text { x: "94", y: "10", fill: "{gr_color}", font_size: "9", font_weight: "700", text_anchor: "middle", "GR" }
            text { x: "158", y: "10", fill: "{CYAN}", font_size: "9", font_weight: "700", text_anchor: "middle", "OUT" }

            // Scale labels in gutters
            for db in ticks {
                text { x: "63", y: "{tick_y(db) + 3.0:.1}", fill: "{INK_DIM}", font_size: "8", text_anchor: "middle", "{db:.0}" }
                text { x: "126", y: "{tick_y(db) + 3.0:.1}", fill: "{INK_DIM}", font_size: "8", text_anchor: "middle", "{db:.0}" }
            }

            // IN L/R tracks & bars
            rect { x: "16", y: "{top:.1}", width: "12", height: "{bar_h:.1}", rx: "2", fill: "{BG_SCOPE}", stroke: "{BORDER_SUBTLE}" }
            rect { x: "31", y: "{top:.1}", width: "12", height: "{bar_h:.1}", rx: "2", fill: "{BG_SCOPE}", stroke: "{BORDER_SUBTLE}" }
            rect {
                x: "17",
                y: "{top + bar_h * (1.0 - in_l):.1}",
                width: "10",
                height: "{(bar_h * in_l).max(0.0):.1}",
                rx: "1",
                fill: "{level_color(readings.input_peak_db[0], INPUT_BLUE)}",
            }
            rect {
                x: "32",
                y: "{top + bar_h * (1.0 - in_r):.1}",
                width: "10",
                height: "{(bar_h * in_r).max(0.0):.1}",
                rx: "1",
                fill: "{level_color(readings.input_peak_db[1], INPUT_BLUE)}",
            }

            // GR track & bidirectional bar
            rect { x: "83", y: "{top:.1}", width: "22", height: "{bar_h:.1}", rx: "2", fill: "{BG_SCOPE}", stroke: "{BORDER_SUBTLE}" }
            rect {
                x: "84",
                y: "{gr_bar_y:.1}",
                width: "20",
                height: "{gr_bar_h:.1}",
                rx: "1",
                fill: "{gr_color}",
            }

            // OUT L/R tracks & bars
            rect { x: "144", y: "{top:.1}", width: "12", height: "{bar_h:.1}", rx: "2", fill: "{BG_SCOPE}", stroke: "{BORDER_SUBTLE}" }
            rect { x: "159", y: "{top:.1}", width: "12", height: "{bar_h:.1}", rx: "2", fill: "{BG_SCOPE}", stroke: "{BORDER_SUBTLE}" }
            rect {
                x: "145",
                y: "{top + bar_h * (1.0 - out_l):.1}",
                width: "10",
                height: "{(bar_h * out_l).max(0.0):.1}",
                rx: "1",
                fill: "{level_color(readings.output_peak_db[0], CYAN)}",
            }
            rect {
                x: "160",
                y: "{top + bar_h * (1.0 - out_r):.1}",
                width: "10",
                height: "{(bar_h * out_r).max(0.0):.1}",
                rx: "1",
                fill: "{level_color(readings.output_peak_db[1], CYAN)}",
            }

            // Numeric readouts
            text { x: "30", y: "{height - 4.0:.1}", fill: "{INK}", font_size: "9", font_family: "DejaVu Sans Mono, monospace", text_anchor: "middle", "{in_text}" }
            text { x: "94", y: "{height - 4.0:.1}", fill: "{gr_color}", font_size: "9", font_family: "DejaVu Sans Mono, monospace", text_anchor: "middle", "{gr_text}" }
            text { x: "158", y: "{height - 4.0:.1}", fill: "{INK}", font_size: "9", font_family: "DejaVu Sans Mono, monospace", text_anchor: "middle", "{out_text}" }
        }
    }
}

fn render_sc_eq_graph(controls: &ProCControls, width: f64, height: f64) -> Element {
    let prepared = ProcessSpec::new(48_000.0, 64)
        .ok()
        .and_then(|spec| CompressorConfig::new(Model::ProC(*controls)).prepare(spec).ok());

    let pad_x = 6.0;
    let pad_y = 6.0;
    let plot_w = (width - 2.0 * pad_x).max(10.0);
    let plot_h = (height - 2.0 * pad_y).max(10.0);
    let mid_y = pad_y + plot_h * 0.5;
    let min_log = 20.0_f64.ln();
    let max_log = 20_000.0_f64.ln();

    let mut path_d = String::new();
    for i in 0..=48 {
        let frac = i as f64 / 48.0;
        let freq = (min_log + frac * (max_log - min_log)).exp();
        let db = prepared.as_ref().map_or(0.0, |p| p.sidechain_magnitude_db(freq)).clamp(-18.0, 18.0);
        let x = pad_x + frac * plot_w;
        let y = mid_y - (db / 18.0) * (plot_h * 0.48);
        let cmd = if i == 0 { "M" } else { "L" };
        let _ = write!(path_d, "{cmd} {x:.1} {y:.1} ");
    }

    let active_bands = controls.sidechain_hp_hz > 20.5
        || (controls.sidechain_lp_hz > 20.5 && controls.sidechain_lp_hz < 19_950.0)
        || controls.sc_eq.iter().any(SidechainBand::is_active);
    let stroke = if active_bands { GR_UP_GREEN } else { INK_DIM };

    rsx! {
        svg {
            width: "{width}",
            height: "{height}",
            view_box: "0 0 {width} {height}",
            line { x1: "{pad_x:.1}", y1: "{mid_y:.1}", x2: "{width - pad_x:.1}", y2: "{mid_y:.1}", stroke: "#232836", stroke_width: "1" }
            for hz in [100.0_f64, 1000.0, 10_000.0] {
                line {
                    x1: "{pad_x + (hz.ln() - min_log) / (max_log - min_log) * plot_w:.1}",
                    y1: "{pad_y:.1}",
                    x2: "{pad_x + (hz.ln() - min_log) / (max_log - min_log) * plot_w:.1}",
                    y2: "{height - pad_y:.1}",
                    stroke: "#1c202c",
                    stroke_width: "1",
                }
            }
            path { d: "{path_d}", fill: "none", stroke: "{stroke}", stroke_width: "1.8" }
            text { x: "{pad_x + 2.0:.1}", y: "13", fill: "{INK_DIM}", font_size: "8", "SC EQ" }
        }
    }
}

// ── Interactive Controls ────────────────────────────────────────────────────

const SWEEP_START: f64 = -135.0;
const SWEEP_END: f64 = 135.0;

fn arc_point(degrees: f64, radius: f64) -> (f64, f64) {
    let rad = degrees.to_radians();
    (50.0 + radius * rad.sin(), 50.0 - radius * rad.cos())
}

fn arc_path(from: f64, to: f64, radius: f64) -> String {
    let (x0, y0) = arc_point(from, radius);
    let (x1, y1) = arc_point(to.max(from + 0.01), radius);
    let large = u8::from(to - from > 180.0);
    format!("M {x0:.2} {y0:.2} A {radius} {radius} 0 {large} 1 {x1:.2} {y1:.2}")
}

fn param_key(id: &ParameterId) -> String {
    match id {
        ParameterId::Name(name) => name.clone(),
        ParameterId::Number(num) => num.to_string(),
    }
}

/// Rotary knob with drag, double-click reset, and Alt+double-click inline typing.
#[component]
fn ProCKnob(
    parameter: Parameter,
    plain: f64,
    label_override: Option<String>,
    size: f64,
    accent: &'static str,
    grab: Signal<Option<DragGrab>>,
    on_change: EventHandler<(ParameterId, f64)>,
) -> Element {
    let mut editing = use_signal(|| false);
    let mut draft = use_signal(String::new);

    let position = parameter.normalize(plain);
    let angle = SWEEP_START + position.get() * (SWEEP_END - SWEEP_START);
    let (px, py) = arc_point(angle, 29.0);
    let track = arc_path(SWEEP_START, SWEEP_END, 41.0);
    let value_arc = arc_path(SWEEP_START, angle, 41.0);

    let value_text = format_param_value(&parameter, plain);
    let title_label = label_override.unwrap_or_else(|| parameter.name.clone());
    let key = param_key(&parameter.id);

    let id_down = parameter.id.clone();
    let id_dbl = parameter.id.clone();
    let id_enter = parameter.id.clone();
    let id_blur = parameter.id.clone();
    let param_enter = parameter.clone();
    let param_blur = parameter.clone();
    let default_val = parameter.default;
    let draft_seed = value_text.clone();
    let is_editing = *editing.read();

    rsx! {
        div {
            "data-knob": "{key}",
            "data-value": "{value_text}",
            title: "{title_label}: {value_text} (double-click to reset, Alt+double-click to type)",
            style: "display:flex; flex-direction:column; align-items:center; gap:2px; width:{size + 22.0}px; cursor:ns-resize;",
            onmousedown: move |event: MouseEvent| {
                if !*editing.read() {
                    grab.set(Some(DragGrab {
                        id: id_down.clone(),
                        y: event.client_coordinates().y,
                        from: position,
                    }));
                }
            },
            ondoubleclick: move |event: MouseEvent| {
                grab.set(None);
                if event.modifiers().alt() {
                    draft.set(draft_seed.clone());
                    editing.set(true);
                } else {
                    editing.set(false);
                    on_change.call((id_dbl.clone(), default_val));
                }
            },
            span {
                style: "font-size:9px; font-weight:600; color:{INK_MUTED}; white-space:nowrap; overflow:hidden; max-width:{size + 22.0}px;",
                "{title_label}"
            }
            svg { width: "{size}", height: "{size}", view_box: "0 0 100 100",
                path { d: "{track}", stroke: "{TRACK}", stroke_width: "8", fill: "none", stroke_linecap: "round" }
                path { d: "{value_arc}", stroke: "{accent}", stroke_width: "8", fill: "none", stroke_linecap: "round" }
                circle { cx: "50", cy: "50", r: "33", fill: "#1f232c", stroke: "#0b0d12", stroke_width: "2.2" }
                line { x1: "50", y1: "50", x2: "{px:.2}", y2: "{py:.2}", stroke: "{INK}", stroke_width: "6.5", stroke_linecap: "round" }
            }
            if is_editing {
                input {
                    r#type: "text",
                    "data-knob-input": "{key}",
                    autofocus: true,
                    value: "{draft}",
                    style: "width:{size + 18.0}px; font-size:9px; font-family:DejaVu Sans Mono, monospace; padding:1px 2px; text-align:center; background:{BG_SCOPE}; color:{INK}; border:1px solid {accent}; border-radius:2px; outline:none;",
                    oninput: move |event| draft.set(event.value()),
                    onkeydown: move |event: KeyboardEvent| match event.key() {
                        Key::Named(NamedKey::Enter) => {
                            if let Some(parsed) = parse_input(&param_enter, &draft.read()) {
                                on_change.call((id_enter.clone(), parsed));
                            }
                            editing.set(false);
                        }
                        Key::Named(NamedKey::Escape) => {
                            editing.set(false);
                        }
                        _ => {}
                    },
                    onblur: move |_| {
                        if *editing.read() {
                            if let Some(parsed) = parse_input(&param_blur, &draft.read()) {
                                on_change.call((id_blur.clone(), parsed));
                            }
                            editing.set(false);
                        }
                    },
                }
            } else {
                span {
                    style: "font-size:9px; font-family:DejaVu Sans Mono, monospace; color:{INK}; opacity:0.88; white-space:nowrap;",
                    "{value_text}"
                }
            }
        }
    }
}

/// Compact pill toggle / choice button with click action and double-click reset.
#[component]
fn PillButton(
    data_id: String,
    label: String,
    active: bool,
    accent: &'static str,
    on_click: EventHandler<MouseEvent>,
    on_reset: EventHandler<MouseEvent>,
) -> Element {
    let (bg, border, text_color) = if active {
        (accent, accent, "#111318")
    } else {
        ("#14171e", BORDER, INK_MUTED)
    };
    rsx! {
        div {
            "data-pill": "{data_id}",
            "data-active": if active { "true" } else { "false" },
            title: "{label} (double-click to reset)",
            style: "padding:2px 6px; font-size:9px; font-weight:600; border-radius:3px; border:1px solid {border}; background:{bg}; color:{text_color}; cursor:pointer; white-space:nowrap;",
            onclick: move |evt| on_click.call(evt),
            ondoubleclick: move |evt| on_reset.call(evt),
            "{label}"
        }
    }
}

/// Helper for tests and screenshot harnesses: construct [`FaceProps`] for
/// `fts:comp` with default parameter values and optional `(id, plain)` overrides.
#[must_use]
#[cfg(test)]
fn make_face_props(overrides: &[(&str, f64)]) -> FaceProps {
    let params = comp::parameters();
    let mut values: Vec<f64> = params.iter().map(|p| p.default).collect();
    for &(param_id, val) in overrides {
        if let Some(pos) = params.iter().position(|p| p.id == ParameterId::name(param_id)) {
            values[pos] = params[pos].clamp(val);
        }
    }
    FaceProps {
        processor: crate::registered::PROCESSOR.to_string(),
        parameters: params,
        values,
        form: face_form::FormFactor::Panel,
        name: "Pro-C".to_string(),
        bypassed: false,
        on_change: EventHandler::new(|_: (ParameterId, f64)| {}),
        on_bypass: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render_panel(overrides: &'static [(&'static str, f64)]) -> String {
        let mut dom = VirtualDom::new_with_props(
            |props: &'static [(&'static str, f64)]| {
                let face = make_face_props(props);
                rsx! { ProCPanel { face, meters: None } }
            },
            overrides,
        );
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    }

    #[test]
    fn panel_renders_all_styles_modes_trace_knee_meters_and_sidechain_eq() {
        let html = render_panel(&[
            (id::STYLE, 3.0), // Vocal
            (id::THRESHOLD, -18.0),
            (id::RATIO, 4.0),
            (id::KNEE, 12.0),
            (id::LOOKAHEAD, 5.0),
            (id::OVERSAMPLING, 2.0), // 4x
            (id::SIDECHAIN_HIGH_PASS, 120.0),
            (id::SC_GAIN, 0.0),
        ]);

        assert!(html.contains("data-gr-trace"), "GR trace SVG present");
        assert!(html.contains("data-knee-display"), "Knee display SVG present");
        assert!(html.contains("data-meters"), "Meters panel present");
        assert!(html.contains("data-sc-eq-graph"), "Sidechain EQ graph present");

        for style in STYLE_LABELS {
            assert!(html.contains(style), "missing style {style}");
        }
        for mode in MODE_LABELS {
            assert!(html.contains(mode), "missing mode {mode}");
        }
        for os in OVERSAMPLING_LABELS {
            assert!(html.contains(os), "missing oversampling {os}");
        }
        for ch in CHARACTER_LABELS {
            assert!(html.contains(ch), "missing character {ch}");
        }
        assert!(html.contains("5.0 ms"), "lookahead value shown");
    }

    #[test]
    fn synced_timing_controls_display_musical_notes_and_never_ms() {
        let html = render_panel(&[
            (id::ATTACK_SYNC, 1.0),
            (id::ATTACK_NOTE, 12.0), // 1/16
            (id::RELEASE_SYNC, 1.0),
            (id::RELEASE_NOTE, 9.0), // 1/8
            (id::HOLD_SYNC, 1.0),
            (id::HOLD_NOTE, 6.0), // 1/4
        ]);

        assert!(
            html.contains("data-knob=\"atk_div\"") && html.contains("data-value=\"1/16\""),
            "synced attack must bind to atk_div with musical note value: {html}"
        );
        assert!(
            html.contains("data-knob=\"rel_div\"") && html.contains("data-value=\"1/8\""),
            "synced release must bind to rel_div with musical note value: {html}"
        );
        assert!(
            html.contains("data-knob=\"hold_div\"") && html.contains("data-value=\"1/4\""),
            "synced hold must bind to hold_div with musical note value: {html}"
        );
        assert!(
            !html.contains("data-knob=\"attack\"") && !html.contains("data-knob=\"release\"") && !html.contains("data-knob=\"hold\""),
            "synced timing controls must never render the ms parameter knobs"
        );
    }

    #[test]
    fn ratio_infinity_displays_infinity_symbol_and_parses_back() {
        let html = render_panel(&[(id::RATIO, comp::RATIO_INFINITY_SENTINEL)]);
        assert!(html.contains("∞:1"), "ratio at max sentinel should display ∞:1");
        let ratio_param = comp::parameters()
            .into_iter()
            .find(|p| p.id == ParameterId::name(id::RATIO))
            .expect("ratio parameter");
        assert_eq!(parse_input(&ratio_param, "inf"), Some(comp::RATIO_INFINITY_SENTINEL));
        assert_eq!(parse_input(&ratio_param, "∞:1"), Some(comp::RATIO_INFINITY_SENTINEL));
    }

    #[test]
    fn note_value_typing_parses_musical_note_names() {
        let rel_note = comp::parameters()
            .into_iter()
            .find(|p| p.id == ParameterId::name(id::RELEASE_NOTE))
            .expect("rel_div parameter");
        assert_eq!(parse_input(&rel_note, "1/8"), Some(9.0));
        assert_eq!(parse_input(&rel_note, "1/16D"), Some(13.0));
        assert_eq!(parse_input(&rel_note, "1/4T"), Some(8.0));
    }

    #[test]
    fn double_click_resets_and_alt_double_click_opens_typed_input_in_headless_window() {
        use std::sync::{Arc, Mutex};

        let events: Arc<Mutex<Vec<(ParameterId, f64)>>> = Arc::new(Mutex::new(Vec::new()));
        let events_for_app = Arc::clone(&events);

        #[derive(Clone)]
        struct Props {
            events: Arc<Mutex<Vec<(ParameterId, f64)>>>,
        }
        impl PartialEq for Props {
            fn eq(&self, other: &Self) -> bool {
                Arc::ptr_eq(&self.events, &other.events)
            }
        }

        fn app(props: Props) -> Element {
            let mut face = make_face_props(&[(id::THRESHOLD, -6.0)]);
            let log = Arc::clone(&props.events);
            face.on_change = EventHandler::new(move |ev: (ParameterId, f64)| {
                log.lock().unwrap().push(ev);
            });
            rsx! { ProCPanel { face, meters: None } }
        }

        let mut window = headless_window::Headless::new(
            VirtualDom::new_with_props(app, Props { events: events_for_app }),
            (PANEL_WIDTH as u32, PANEL_HEIGHT as u32),
            0.0,
        );
        let double_click = |window: &mut headless_window::Headless, key, now| {
            let at = window.middle(key).expect("knob rendered");
            for _ in 0..2 {
                window.down(at, now);
                window.up(at, now);
            }
        };
        double_click(&mut window, "[data-knob=threshold]", 10.0);
        assert_eq!(*events.lock().unwrap(), [(ParameterId::name(id::THRESHOLD), -20.0)]);
        window.hold(blitz_traits::events::Modifiers::ALT);
        double_click(&mut window, "[data-knob=ratio]", 1000.0);
        assert!(window.find("[data-knob-input=ratio]").is_some());
        assert_eq!(events.lock().unwrap().len(), 1);
    }
}
