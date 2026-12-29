//! How the sound is bent, at the left: the whole curve grey, the part the
//! sound reaches lit, the more the hotter it runs, and under it the
//! harmonics that makes.

use frame::surface::proto::{Axis, InputSource};

use super::*;

/// A little more than the furthest on every side.
const EDGE: f64 = 1.05;
/// The harmonics there are: the 2nd to the 8th.
const HARMONICS: usize = 7;

fn space() -> (Axis, PlotRange) {
    (Axis::Linear { min: -1.0, max: 1.0 }, PlotRange::linear(-EDGE, EDGE))
}

/// The same from right to left: where the sound's lower end is.
fn mirrored() -> (Axis, PlotRange) {
    (Axis::Linear { min: 1.0, max: -1.0 }, PlotRange::linear(-EDGE, EDGE))
}

/// The pane; `of` says whose feeds it reads.
pub(super) fn pane(b: &mut Builder<'_>, g: Room, parent: NodeId, of: &str, heat: &Heat) {
    let (w, foot) = (g.pane, g.on.pick(74.0, 85.0));
    let mut window = draw::frame("pane", 0.0, g.head, w, g.bottom - g.head);
    window.clips_content = true;
    let window = b.add(parent, window);
    let (clear, end) = (g.clear() - g.head, g.disc.1 + 10.0 - g.head);
    let night = |alpha: f64| at("#090909", alpha);
    let ground = draw::linear(180.0, &[(0.0, &night(0.7)), (0.72, &night(0.66)), (1.0, &night(0.0))]);
    b.add(window, draw::rect("ground", 0.0, 0.0, w, end, ground));

    let (top, bottom) = (g.on.pick(46.0, 54.0), clear - foot - 4.0);
    let size = (w - 44.0, bottom - top);
    let plot = b.add(window, draw::frame("plot", 22.0, top, size.0, size.1));
    b.add(plot, draw::rect("line", 0.0, size.1 / 2.0 - 0.5, size.0, 1.0, hair(0.09)));
    b.add(plot, draw::rect("line", size.0 / 2.0 - 0.5, 0.0, 1.0, size.1, hair(0.09)));
    let (up, down) = (size.1 * (0.5 - 0.5 / EDGE), size.1 * (0.5 + 0.5 / EDGE));
    let straight = format!("M 0 {down:.2} L {:.2} {up:.2}", size.0);
    let mut line = eclipse::outline(
        draw::path("straight", 0.0, 0.0, size.0, size.1, straight, hair(0.2)),
        hair(0.2),
        1.0,
    );
    line.stroke.dash_pattern = vec![2.0, 5.0];
    b.add(plot, line);

    // What is bent away from straight, as far as the sound reaches.
    let holder = b.add(plot, draw::frame("bent away", 0.0, 0.0, size.0, size.1));
    let area = eclipse::trace(b, holder, size, Some(draw::solid(&at(HOT, 0.46))), None);
    heat.lights(b, area, 0.75, 0.25);
    let control = pictured("sat.bend", bent(of), "lit", PlotStyle::Line, space());
    b.controls
        .insert(holder, between(slotted(control, SlotRole::Area, [area]), "straight"));

    let holder = b.add(plot, draw::frame("curve", 0.0, 0.0, size.0, size.1));
    let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at("#eaeaea", 0.42)), 2.0)));
    let control = pictured("sat.bend", bent(of), "curve", PlotStyle::Line, space());
    b.controls.insert(holder, slotted(control, SlotRole::Trace, [line]));

    let holder = b.add(plot, draw::frame("lit", 0.0, 0.0, size.0, size.1));
    let mut lit = glowing(b, holder, size, heat, [(5.0, 3.0), (9.0, 5.0)]);
    let line = eclipse::trace(b, holder, size, None, Some((draw::solid(GLOWING), 2.4)));
    heat.colours(b, line, &[GLOWING, PALEST], 1.1);
    lit.push(line);
    let control = pictured("sat.bend", bent(of), "lit", PlotStyle::Line, space());
    b.controls.insert(holder, slotted(control, SlotRole::Trace, lit));

    // Its two ends.
    let reach = format!("{NS}/reach{of}");
    for (series, space) in [("curve", space()), ("turned", mirrored())] {
        let holder = b.add(plot, draw::frame("end", 0.0, 0.0, size.0, size.1));
        let dot = b.add(holder, draw::frame("dot", size.0 / 2.0 - 20.0, size.1 / 2.0 - 20.0, 40.0, 40.0));
        b.add(dot, eclipse::soft_dot("light", (20.0, 20.0), 7.0, 3.0, HOT, 1.0));
        b.add(dot, draw::circle("bead", 20.0, 20.0, 3.4, draw::solid(eclipse::WHITE)));
        let there = format!("step(0.004,or(feed({reach},0),0))");
        push(b, dot, Motion::new(Target::Opacity).input(there));
        let mut inputs = bent(of);
        inputs.push(CurveInput {
            name: "marker".into(),
            source: InputSource::Stream {
                id: frame::surface::proto::EntryId::new(reach.clone()),
                channel: Some(0),
            },
        });
        let control = pictured("sat.bend", inputs, series, PlotStyle::Line, space);
        b.controls.insert(holder, slotted(control, SlotRole::Marker, [dot]));
    }

    harmonics(b, window, (w, clear - 22.0, foot - 30.0), of, heat);
    let edge = [
        (0.0, &*at(eclipse::HAIR, 0.16)),
        (0.7, &*at(eclipse::HAIR, 0.12)),
        (1.0, &*at(eclipse::HAIR, 0.0)),
    ];
    b.add(window, draw::rect("edge", w - 1.0, 0.0, 1.0, clear, draw::linear(180.0, &edge)));
}

/// The light of a line: faint while it is cold, wider and stronger as it
/// gets hot (`width` and `blur` of each).
fn glowing(b: &mut Builder<'_>, holder: NodeId, size: (f64, f64), heat: &Heat, [cold, hot]: [(f64, f64); 2]) -> Vec<NodeId> {
    let mut traces = eclipse::lit_traces(b, holder, size, (cold.0, cold.1, 0.6), 2.2, |alpha| draw::solid(&at(WARM, alpha)));
    let wide = eclipse::lit_traces(b, holder, size, (hot.0, hot.1, 0.95), 2.8, |alpha| draw::solid(&at(HOT, alpha)));
    for trace in &wide {
        heat.lights(b, *trace, 1.0, 0.0);
    }
    traces.extend(wide);
    traces
}

/// The 2nd harmonic to the 8th, the even ones pale: bars as high as each is
/// loud, that rise behind the lower edge of their windows.
fn harmonics(b: &mut Builder<'_>, window: NodeId, (w, foot, tall): (f64, f64, f64), of: &str, heat: &Heat) {
    let apart = (w - 64.0) / HARMONICS as f64;
    const WIDE: f64 = 22.0;
    for i in 0..HARMONICS {
        let (x, even) = (32.0 + apart * (i as f64 + 0.5), i % 2 == 0);
        b.add(
            window,
            eclipse::round(draw::rect("track", x - 2.5, foot - tall, 5.0, tall, hair(0.1)), 2.5),
        );
        let mut lane = draw::frame("harmonic", x - WIDE / 2.0, foot - tall - 8.0, WIDE, tall + 8.0);
        lane.clips_content = true;
        let lane = b.add(window, lane);
        let bar = b.add(lane, draw::frame("bar", 0.0, 0.0, WIDE, tall + 8.0));
        let glow = b.add(bar, draw::frame("glow", 0.0, 0.0, WIDE, tall + 8.0));
        for (far, alpha) in eclipse::falloff(7.0, 3.0, 0.9, 2.6) {
            let light = draw::rect(
                "light",
                WIDE / 2.0 - far,
                11.0 - far,
                2.0 * far,
                tall + far,
                draw::solid(&at(HOT, alpha)),
            );
            b.add(glow, eclipse::round(light, far));
        }
        heat.lights(b, glow, 0.8, 0.2);
        let colour = draw::solid(if even { WHITE_HOT } else { HOTTEST });
        b.add(
            bar,
            eclipse::round(draw::rect("body", WIDE / 2.0 - 2.5, 8.0, 5.0, tall + 6.0, colour), 2.5),
        );
        let loud = format!("clamp(or(feed({NS}/harmonics{of},{i}),0),0,1)");
        push(b, bar, Motion::new(Target::Y).input(loud).range(tall + 10.0, 0.0));
        let name = set(11.0, 450.0, if even { eclipse::NAME } else { eclipse::DIM }, TextAlign::Center);
        eclipse::text(b, window, "harmonic", &(i + 2).to_string(), (x, foot + 14.0), 20.0, name);
    }
}

/// The curve in a strip of the mixer.
pub(super) fn small(b: &mut Builder<'_>, parent: NodeId, size: (f64, f64), of: &str, heat: &Heat) {
    let inner = (size.0 - 12.0, size.1 - 10.0);
    let holder = b.add(parent, draw::frame("curve", 6.0, 5.0, inner.0, inner.1));
    let mut lit = glowing(b, holder, inner, heat, [(2.5, 1.5), (4.5, 2.5)]);
    let line = eclipse::trace(b, holder, inner, None, Some((draw::solid(GLOWING), 1.6)));
    heat.colours(b, line, &[GLOWING, PALEST], 1.1);
    lit.push(line);
    let control = pictured("sat.bend", bent(of), "curve", PlotStyle::Line, space());
    b.controls.insert(holder, slotted(control, SlotRole::Trace, lit));
}
