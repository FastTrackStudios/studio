//! Eclipse in a strip of the mixer: a small picture of what the effect does,
//! the EQ's curve over what comes out of it, the compressor's gain over the
//! levels. The strip's own row says its name and turns it on and off.

use frame::document::proto::{NodeId, Scene, Size, TextAlign};

use frame::surface::kit::draw;
use frame::surface::proto::{
    Axis, Binding, Control, ControlKind, CurveInput, CurveRef, EntryId, InputSource, PlotRange, PlotStyle, SlotRole,
};
use frame::surface::widgets::Builder;

use crate::Drawn;
use crate::eclipse::{self, Ground, at, number, set};
use crate::eclipse_comp::LOOK;

pub(crate) const W: f64 = 94.0;
const H: f64 = 96.0;
/// What the picture shows of the music, Hz.
const LOW: f64 = 20.0;
const HIGH: f64 = 20_000.0;
/// How much the compressor's history holds and how much of it fits here,
/// seconds.
const HISTORY: f64 = 7.2;
const SHOWN: f64 = 1.8;

/// A picture for a strip, drawn by `inside` in a rounded window `tall` high.
pub(crate) fn small(
    name: &str,
    id: &str,
    tall: f64,
    inside: impl FnOnce(&mut Builder<'_>, NodeId, (f64, f64)),
    under: impl FnOnce(&mut Builder<'_>, NodeId),
) -> Drawn {
    let mut scene: Scene = plugin_faces::face::canvas(name, |b, root| {
        if let Some(n) = b.scene.node_mut(root) {
            n.size = Size { width: W, height: H };
            n.fills = Vec::new();
        }
        let size = (W - 13.0, tall);
        let mut window = eclipse::round(draw::frame("picture", 6.0, 4.0, size.0, size.1), 9.0);
        window.fills = vec![draw::solid(Ground::GREY.strip)];
        window.clips_content = true;
        let window = b.add(root, window);
        inside(b, window, size);
        under(b, root);
    });
    eclipse::carry_font(&mut scene);
    Drawn {
        place: "strip",
        scene: plugin_faces::face::stable_ids(scene, id),
        size: (W, H),
    }
}

/// The EQ's: 22 dB from top to bottom, 0 dB a little over the middle.
pub fn eq(curve: Vec<CurveInput>) -> Drawn {
    small(
        "EQ in a strip",
        "fts.eq.pro strip",
        84.0,
        |b, window, size| {
            let across = || Axis::Log { f_min: LOW, f_max: HIGH };
            let heard = b.add(window, draw::frame("spectrum", 0.0, 0.0, size.0, size.1));
            let body = eclipse::trace(b, heard, size, Some(draw::solid(&at("#9c9c9c", 0.24))), None);
            let mut control = Control::new(ControlKind::Plot {
                style: PlotStyle::Line,
                x: across(),
                y: PlotRange::linear(-90.0, 0.0),
            })
            .bound(Binding::stream("eq/spectrum"))
            .slot(SlotRole::Area, body.0);
            control.to_edges = true;
            b.controls.insert(heard, control);

            let zero = size.1 * 0.46;
            b.add(
                window,
                draw::rect("zero", 0.0, zero - 0.3, size.0, 0.6, draw::solid(&at(eclipse::RIM, 0.2))),
            );
            // Past the window above and below: a cut runs off the bottom.
            let (past, per) = (12.0, 22.0 / size.1);
            let (holder, size) = (
                b.add(window, draw::frame("response", 0.0, -past, size.0, size.1 + 2.0 * past)),
                (size.0, size.1 + 2.0 * past),
            );
            let light = eclipse::lit_traces(b, holder, size, (3.5, 1.5, 1.0), 0.8, |alpha| {
                let stops = [0.0, 0.25, 0.5, 0.75, 1.0].map(|u| (u, at(&eclipse::hue(across().from_unit(u)), alpha)));
                draw::linear(90.0, &stops.each_ref().map(|(u, c)| (*u, c.as_str())))
            });
            let core = eclipse::trace(b, holder, size, None, Some((draw::solid(eclipse::BRIGHT), 1.5)));
            let control = Control::new(ControlKind::Curve {
                provider: "eq.response".into(),
                inputs: curve,
                series: Some("sum".into()),
                style: PlotStyle::Line,
                x: across(),
                y: PlotRange::linear(-22.0 * 0.54 - past * per, 22.0 * 0.46 + past * per),
            });
            b.controls.insert(
                holder,
                light.into_iter().chain([core]).fold(control, |c, id| c.slot(SlotRole::Trace, id.0)),
            );
        },
        |_, _| {},
    )
}

/// The compressor's: 44 dB of level, 16 dB of reduction, and how much it is.
pub fn comp() -> Drawn {
    small(
        "Compressor in a strip",
        "fts.comp.pro strip",
        70.0,
        |b, window, size| {
            let of = |series: &str, (low, high): (f64, f64), baseline: f64, slots: &[(SlotRole, NodeId)]| {
                let feeds = [("input", "in_trace"), ("output", "out_trace"), ("reduction", "gr_trace")];
                let control = Control::new(ControlKind::Curve {
                    provider: "dynamics.history".into(),
                    inputs: feeds
                        .map(|(name, id)| CurveInput {
                            name: name.into(),
                            source: InputSource::Feed {
                                id: EntryId::new(format!("comp/{id}")),
                            },
                        })
                        .into(),
                    series: Some(series.into()),
                    style: PlotStyle::Area { baseline },
                    x: Axis::Linear { min: 0.0, max: 1.0 },
                    y: PlotRange::linear(low, high),
                });
                slots.iter().fold(control, |c, (role, id)| c.slot(*role, id.0))
            };
            let levels = (-44.0, 2.0);
            // The last of it, as wide as the window: the rest is past its left
            // edge.
            let whole = size.0 * HISTORY / SHOWN;
            let lane = |name: &str| draw::frame(name, size.0 - whole, 0.0, whole, size.1);
            let size = (whole, size.1);
            let holder = b.add(window, lane("going in"));
            let taken = eclipse::trace(b, holder, size, Some(draw::solid(&at(LOOK.light, 0.5))), None);
            let mut control = of("input", levels, -1000.0, &[(SlotRole::Area, taken)]);
            control.between = Some(CurveRef::series("output"));
            b.controls.insert(holder, control);
            let holder = b.add(window, lane("coming out"));
            let body = eclipse::trace(b, holder, size, Some(draw::solid("#3a3a3a")), None);
            b.controls.insert(holder, of("output", levels, -1000.0, &[(SlotRole::Area, body)]));

            let holder = b.add(window, lane("reduction"));
            let light = eclipse::lit_traces(b, holder, size, (3.0, 1.5, 1.0), 0.8, |alpha| draw::solid(&at(LOOK.light, alpha)));
            let core = eclipse::trace(b, holder, size, None, Some((draw::solid(LOOK.pale), 1.2)));
            let slots: Vec<_> = light.into_iter().chain([core]).map(|id| (SlotRole::Trace, id)).collect();
            b.controls.insert(holder, of("reduction", (-16.0, 0.0), 1000.0, &slots));
        },
        |b, root| {
            let holder = b.add(root, draw::frame("reduction", 6.0, 78.0, W - 15.0, 16.0));
            let value = eclipse::text(
                b,
                holder,
                "value",
                "",
                (W - 15.0, 8.0),
                60.0,
                eclipse::Type {
                    track: eclipse::FIGURES,
                    ..set(10.0, 450.0, LOOK.light, TextAlign::Right)
                },
            );
            let mut control = Control::new(ControlKind::Readout)
                .bound(Binding::stream("comp/gr"))
                .formatted(number(1, false))
                .slot(SlotRole::Value, value.0);
            control.hold = Some(frame::surface::proto::Hold {
                hold_ms: 1000.0,
                fall: 24.0,
                lowest: true,
            });
            b.controls.insert(holder, control);
        },
    )
}
