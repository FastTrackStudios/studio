//! The pan knob, and the strip's name plate.
//!
//! Pan is the fader's problem again in a smaller box: a drag has to move the
//! knob now, not when the engine gets round to confirming it, and the
//! engine's echo of our own write must not fight the finger. So it uses the
//! same [`Drafts`][crate::controls::Drafts] mechanism, written on release
//! by the same [`commit`][crate::controls::commit].
//!
//! The name plate is here because a strip without a name and a colour is not
//! a strip anybody can use — and because both come from fields that already
//! exist, so it is a read and nothing more.

use crate::art::vector_controls as art;

use crate::controls::{Held, commit, use_execute, use_track, use_track_store};
use crate::core::sensitivity::DragSensitivity;
use mixer_view_model::gesture::{self, Feel};
use crate::prelude::*;

/// A track's pan knob.
///
/// REAPER's `*_pan_knob_*` art has no pointer in it — the bitmaps are a disc
/// and a cap, and REAPER paints the indicator over the top from the
/// parameter. A panel that is not REAPER has to draw it, which is what
/// `indicator` on the art component is for — off, the exported PNGs stay
/// exactly as audited; on, the knob reads as a knob.
#[component]
pub fn PanKnob(
    /// The track's GUID.
    track: String,
    /// Draw the larger of REAPER's two knob sizes.
    #[props(default)]
    large: bool,
    #[props(default = 1.0)] scale: f32,
) -> Element {
    let store = use_track_store();
    let execute = use_execute();
    let mut drafts = store.drafts();

    let mut dragging = use_signal(|| false);
    let mut grab_y = use_signal(|| 0.0f32);
    let mut grab_value = use_signal(|| 0.0f64);
    let feel = DragSensitivity::DEFAULT;

    let guid = track.clone();
    let pan = use_memo(use_reactive!(|guid| store.pan(&guid)));

    let (src_w, src_h) = if large {
        (28.0f32, 29.0f32)
    } else {
        (24.0f32, 25.0f32)
    };
    let (w, h) = (
        (src_w * scale).round() as u32,
        (src_h * scale).round() as u32,
    );

    let guid = track.clone();
    let press = move |e: MouseEvent| {
        dragging.set(true);
        grab_y.set(e.client_coordinates().y as f32);
        grab_value.set(store.pan(&guid));
    };
    let guid = track.clone();
    let drag = move |e: MouseEvent| {
        if !dragging() {
            return;
        }
        // Up turns it right; the drag's arithmetic is the view model's
        // `gesture::drag_pan_value`, tested there.
        let feel = Feel {
            normal_pixels: feel.normal_pixels,
            fine_multiplier: feel.fine_multiplier,
        };
        let y = e.client_coordinates().y as f32;
        drafts.set_pan(&guid, gesture::drag_pan_value(grab_value(), grab_y(), y, e.modifiers().shift(), feel));
    };
    let guid = track.clone();
    let release = move |_| {
        if dragging.replace(false) {
            commit(execute, drafts, &guid, Held::Pan);
        }
    };

    rsx! {
        div {
            style: "display:inline-block; line-height:0; width:{w}px; height:{h}px; \
                    cursor:ns-resize; user-select:none;",
            onmousedown: press,
            onmousemove: drag,
            onmouseup: release.clone(),
            onmouseleave: release,
            art::PanningKnob {
                position: pan() as f32,
                large,
                indicator: true,
                width: Some(w),
                height: Some(h),
            }
        }
    }
}

/// What the track records from.
///
/// A **display**, and deliberately not a selector: no service enumerates
/// the host's audio and MIDI inputs, so an input is an index with nowhere
/// to get a name from. A dropdown here would be a raw number pretending to
/// be a label, so the number is shown as what it is until something can
/// name it.
#[component]
pub fn RecordInputLabel(
    /// The track's GUID.
    track: String,
) -> Element {
    let look = ::theme::current::use_look();
    let info = use_track(track.clone());
    let text = mixer_view_model::input::record_input_label(info.read().as_ref().and_then(|t| t.record_input));

    rsx! {
        div {
            style: "font-family:Fira Sans, DejaVu Sans, sans-serif; font-size:8px; \
                    color:{look.chrome.text_dim.css()}; text-align:center; white-space:nowrap; overflow:hidden;",
            "{text}"
        }
    }
}

/// The strip's name plate: the track's name, in the track's colour.
///
/// Both fields already existed and both already arrive as events, so this is
/// a read — it is here because a strip without them is not demoable, not
/// because anything was missing.
#[component]
pub fn TrackName(
    /// The track's GUID.
    track: String,
    #[props(default = 72)] width: u32,
    /// `mcp.label`'s own height. Left to the text the plate is whatever
    /// one line of 10px type happens to be, which is not the band REAPER
    /// reserves for it.
    #[props(default = 26)]
    height: u32,
) -> Element {
    let info = use_track(track.clone());
    let (name, colour) = info
        .read()
        .as_ref()
        .map(|t| (t.name.clone(), t.color))
        .unwrap_or_default();

    // The name plate is dark, whatever the track's colour. `mcp_namebg` is
    // a plain plate and only `mcp_idxbg` below it carries the tint — the
    // strip shows the colour once, as a band under the name, and painting
    // both doubled the block and made the bottom of every strip read twice
    // as heavy as REAPER's.
    //
    // The colour is still read: it decides the ink, because a themer can
    // point the plate at a light surface.
    // `mcp_namebg` — a shade darker than the raised surface the plate
    // used, which read as a light bar across the bottom of every strip
    // next to REAPER's. The measured value lives in the token.
    let look = ::theme::current::use_look();
    let plate = look.mixer.strip;
    let _ = colour;
    // The look's brightest ink or its deepest surface, whichever reads
    // better on the plate: a pack can point the plate at a light surface.
    let (light, dark) = (look.chrome.text_bright, look.chrome.surface_deep);
    let ink = if light.contrast(plate) >= dark.contrast(plate) { light.css() } else { dark.css() };
    let plate = crate::theme::Color::rgba(plate.r, plate.g, plate.b, plate.a);

    rsx! {
        div {
            style: "width:{width}px; height:{height}px; line-height:{height}px; \
                    background:{plate.css()}; color:{ink}; \
                    font-family:Fira Sans, DejaVu Sans, sans-serif; font-size:10px; \
                    padding:0 3px; text-align:center; white-space:nowrap; \
                    overflow:hidden; text-overflow:ellipsis;",
            title: "{name}",
            "{name}"
        }
    }
}
