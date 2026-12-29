//! Eclipse in a strip of the mixer: a small picture of what the effect does,
//! the EQ's curve over what comes out of it, the compressor's gain over the
//! levels. The strip's own row says its name and turns it on and off.

use frame::document::proto::{NodeId, Scene, Size, TextAlign};

use frame::surface::kit::draw;
use frame::surface::proto::{
    Axis, Binding, Condition, Control, ControlKind, CurveInput, CurveRef, EntryId, InputSource, PlotRange, PlotStyle, SlotRole,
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

/// The compressor's: 16 dB of reduction.
pub fn comp() -> Drawn {
    holds("Compressor in a strip", "fts.comp.pro strip", "comp", (-16.0, 0.0))
}

/// The gate's: 60 dB.
pub fn gate() -> Drawn {
    holds("Gate in a strip", "fts.gate.pro strip", "gate", (-60.0, 0.0))
}

/// A limiter's, its addresses under `ns`.
pub fn limiter(id: &str, ns: &str) -> Drawn {
    holds("Limiter in a strip", id, ns, (-16.0, 0.0))
}

pub fn deesser() -> Drawn {
    holds("De-esser in a strip", "fts.de-esser.pro strip", "deesser", (-16.0, 0.0))
}

/// The transient designer's: 24 dB either way.
pub fn transient() -> Drawn {
    holds("Transient in a strip", "fts.transient.pro strip", "transient", (-24.0, 24.0))
}

/// An effect that holds a level, its addresses under `ns`: 44 dB of level,
/// what it takes away in a line of light on a scale of `gain` dB, and how
/// much that is.
fn holds(name: &str, id: &str, ns: &str, gain: (f64, f64)) -> Drawn {
    small(
        name,
        id,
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
                                id: EntryId::new(format!("{ns}/{id}")),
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
            b.controls.insert(holder, of("reduction", gain, 1000.0, &slots));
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
                .bound(Binding::stream(format!("{ns}/gr")))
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

/// The delay's: a bar of its repeats, left up and right down, and its time.
pub fn delay() -> Drawn {
    use crate::eclipse_delay as own;
    small(
        "Delay in a strip",
        "fts.delay.pro strip",
        70.0,
        |b, window, size| {
            let (w, h) = (size.0 - 6.0, size.1 / 2.0 - 4.0);
            let middle = size.1 / 2.0;
            b.add(
                window,
                draw::rect("ground", 0.0, middle - 0.3, size.0, 0.6, draw::solid(&at(eclipse::WHITE, 0.14))),
            );
            b.add(
                window,
                draw::rect("sound", 5.0, 6.0, 1.6, size.1 - 12.0, draw::solid(&at(eclipse::BRIGHT, 0.7))),
            );
            for (name, turned) in [("left", false), ("right", true)] {
                let mut half = draw::frame(name, 5.0, middle - if turned { 0.0 } else { h }, w, h);
                if turned {
                    (half.transform.d, half.transform.ty) = (-1.0, middle + h);
                }
                let half = b.add(window, half);
                let mut curve = |series: &str, pens: &[(f64, &str, f64)]| {
                    let holder = b.add(half, draw::frame(series, 0.0, 0.0, w, h));
                    let bar = CurveInput::constant("show", 2.0);
                    let mut control = own::repeats_line(own::repeats_inputs(w, bar), format!("{name}_{series}"));
                    for (pen, colour, alpha) in pens {
                        let paint = draw::solid(&at(colour, *alpha));
                        let slot = if *pen > 0.0 {
                            (SlotRole::Trace, eclipse::trace(b, holder, (w, h), None, Some((paint, *pen))))
                        } else {
                            (SlotRole::Area, eclipse::trace(b, holder, (w, h), Some(paint), None))
                        };
                        control = control.slot(slot.0, slot.1.0);
                    }
                    b.controls.insert(holder, control);
                };
                let look = own::LOOK;
                curve("lit", &[(0.0, look.light, 0.45)]);
                curve("stems", &[(4.0, look.light, 0.16), (1.7, look.pale, 0.95)]);
            }
        },
        |b, root| {
            for (address, note) in [("delay/time_l", false), ("delay/div_l", true)] {
                let holder = b.add(root, draw::frame("time", 6.0, 78.0, W - 15.0, 16.0));
                let light = set(10.0, 450.0, own::LOOK.pale, TextAlign::Right);
                let value = eclipse::text(b, holder, "value", "", (W - 15.0, 8.0), 60.0, light);
                let mut control = Control::new(ControlKind::Readout)
                    .bound(Binding::param(address))
                    .slot(SlotRole::Value, value.0);
                let synced = Condition::on("delay/time_sync");
                control.show_if = Some(if note { synced } else { synced.negated() });
                b.controls.insert(holder, control);
            }
        },
    )
}

/// The reverb's: how long each frequency rings, the sound running off under
/// it, and how long that is altogether.
pub fn reverb() -> Drawn {
    use crate::eclipse_reverb as own;
    small(
        "Reverb in a strip",
        "fts.reverb.pro strip",
        70.0,
        |b, window, (w, h)| {
            // Down to 8 s, and a little under the top.
            let size = (w, h - 8.0);
            let rings = || own::ringing(CurveInput::constant("show", reverb::live::FIRST_SHOWN as f64));
            let layer = |b: &mut Builder<'_>, name: &str| b.add(window, draw::frame(name, 0.0, 6.0, size.0, size.1));
            let look = own::LOOK;
            let ringing = layer(b, "ringing");
            let area = eclipse::trace(b, ringing, size, Some(draw::solid(&at(look.light, 0.18))), None);
            b.controls.insert(ringing, rings().slot(SlotRole::Area, area.0));
            // Every third of the ridges: as many as this is tall enough for.
            for k in [9, 6, 3, 0] {
                let near = 1.0 - k as f64 / reverb::live::RIDGES as f64;
                let drawn = own::Ridge {
                    hides: draw::solid(&at("#15101c", 0.5)),
                    line: (draw::solid(&at(look.pale, 0.2 + 0.6 * near)), 1.0),
                    glow: None,
                };
                own::ridge(b, window, (6.0, size.0, size.1), k, drawn);
            }
            let ring = layer(b, "how long it rings");
            let light = eclipse::lit_traces(b, ring, size, (3.5, 1.5, 1.0), 0.8, |alpha| draw::solid(&at(look.light, alpha)));
            let core = eclipse::trace(b, ring, size, None, Some((draw::solid(eclipse::BRIGHT), 1.5)));
            let control = light.into_iter().chain([core]).fold(rings(), |c, id| c.slot(SlotRole::Trace, id.0));
            b.controls.insert(ring, control);
        },
        |b, root| {
            let holder = b.add(root, draw::frame("seconds", 6.0, 78.0, W - 15.0, 16.0));
            let light = eclipse::Type {
                track: eclipse::FIGURES,
                ..set(10.0, 450.0, own::LOOK.pale, TextAlign::Right)
            };
            let value = eclipse::text(b, holder, "value", "", (W - 15.0, 8.0), 60.0, light);
            let control = Control::new(ControlKind::Readout)
                .bound(own::overall())
                .formatted(own::seconds())
                .slot(SlotRole::Value, value.0);
            b.controls.insert(holder, control);
        },
    )
}

/// A sound's: what goes in in grey, up to `high` Hz, and what comes out of
/// it over it in `look`.
pub fn sound(id: &str, ns: &str, look: eclipse::Theme, high: f64) -> Drawn {
    small(
        "The sound in a strip",
        id,
        84.0,
        |b, window, size| {
            // A px a dB. A little taller than the window: what fits in it is
            // not cut to its round corners, and a spectrum goes on past them.
            let size = (size.0, size.1 + 4.0);
            for (name, body, line) in [
                ("before", at("#9c9c9c", 0.3), None),
                ("after", at(look.light, 0.4), Some(look.pale)),
            ] {
                let heard = b.add(window, draw::frame(name, 0.0, -2.0, size.0, size.1));
                let area = eclipse::trace(b, heard, size, Some(draw::solid(&body)), None);
                let mut control = Control::new(ControlKind::Plot {
                    style: PlotStyle::Line,
                    x: Axis::Log { f_min: LOW, f_max: high },
                    y: PlotRange::linear(-86.0, 2.0),
                })
                .bound(Binding::stream(format!("{ns}/{name}")))
                .slot(SlotRole::Area, area.0);
                if let Some(line) = line {
                    let line = eclipse::trace(b, heard, size, None, Some((draw::solid(line), 1.4)));
                    control = control.slot(SlotRole::Trace, line.0);
                }
                control.to_edges = true;
                b.controls.insert(heard, control);
            }
        },
        |_, _| {},
    )
}

/// A cabinet's: what it does to every frequency, in `look`.
pub fn response(look: eclipse::Theme) -> Drawn {
    small(
        "A response in a strip",
        "fts.cab.pro strip",
        84.0,
        |b, window, size| {
            // 24 dB over 0 to 48 under it.
            let size = (size.0, size.1 * 96.0 / 72.0);
            let plot = b.add(window, draw::frame("response", 0.0, -size.1 / 4.0, size.0, size.1));
            let drawing = crate::eclipse_cab::drawing(size);
            drawing.body(b, plot, "response", -1000.0, draw::solid(&at(look.light, 0.4)));
            drawing.line(b, plot, "response", (draw::solid(look.pale), 1.4), None);
        },
        |_, _| {},
    )
}

/// Pitch correction's: the pitch sung in grey, and the pitch played in
/// `look`, round the note.
pub fn tuning([sung, played]: [&str; 2], look: eclipse::Theme) -> Drawn {
    small(
        "Tuning in a strip",
        "fts.pitch-correction.pro strip",
        84.0,
        |b, window, size| {
            let line = draw::rect("note", 0.0, size.1 / 2.0 - 0.3, size.0, 0.6, draw::solid(&at(eclipse::RIM, 0.2)));
            b.add(window, line);
            // The last of the history, a third of it.
            let wide = (size.0 * 3.0, size.1);
            for (stream, paint, pen) in [(sung, at("#c8c8c8", 0.6), 1.0), (played, look.light.to_string(), 1.6)] {
                let holder = b.add(window, draw::frame(stream, size.0 - wide.0, 0.0, wide.0, wide.1));
                let line = eclipse::trace(b, holder, wide, None, Some((draw::solid(&paint), pen)));
                b.controls
                    .insert(holder, crate::eclipse_tuning::pitch_plot(stream).slot(SlotRole::Trace, line.0));
            }
        },
        |_, _| {},
    )
}
