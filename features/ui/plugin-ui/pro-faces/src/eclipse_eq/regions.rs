//! What the frequencies are called: the regions of the instrument on the
//! track, quiet behind the curves, each with its name over it, and the menu
//! that picks the instrument. A name is held and moved up or down: that
//! turns the region's band, or makes it one.

use effect_face::named::{self, Of};
use frame::document::proto::{NodeId, TextAlign};
use frame::surface::kit::draw;
use frame::surface::proto::{
    Axis, Binding, Command, Condition, Control, ControlKind, CurveInput, HandleAxis, Interact, ParamAddr, PlotRange, PlotStyle, SlotRole,
};
use frame::surface::widgets::Builder;

use super::{Graph, HIGH, LOOK, LOW, across};
use crate::eclipse::{self, at, number, set};
use crate::eclipse_menu::{Above, Family, Row};

/// How far under the header the names stand, what is said of each under it,
/// and where the regions begin.
const NAME: f64 = 27.0;
const SAID: f64 = 41.0;
const TOP: f64 = 53.0;

fn repeated() -> Control {
    Control::new(ControlKind::Repeat {
        first: 1,
        count: named::REGIONS as u32,
        used: Some(ParamAddr::new(named::region("{n}", Of::There))),
    })
}

/// The regions themselves, from edge to edge in the colour of their
/// frequencies: a line over each, and a light under it that is soon gone.
pub(super) fn ranges(b: &mut Builder<'_>, g: Graph, root: NodeId) {
    let top = g.head + TOP * g.on.pick(1.0, 1.15);
    let size = (g.right, g.bottom - top);
    let each = b.add(root, draw::frame("region {n}", 0.0, top, size.0, size.1));
    b.controls.insert(each, repeated());
    let light = draw::linear(180.0, &[(0.0, "#ffffff17"), (0.35, "#ffffff09"), (0.8, "#ffffff00")]);
    let line = (draw::solid("#ffffff6b"), 1.2);
    let input = |name: &str, of| CurveInput::param(name, named::region("{n}", of));
    for (role, fill, stroke, series) in [
        (SlotRole::Area, Some(light), None, "range"),
        (SlotRole::Trace, None, Some(line), "edge"),
    ] {
        let holder = b.add(each, draw::frame(series, 0.0, 0.0, size.0, size.1));
        let drawn = eclipse::trace(b, holder, size, fill, stroke);
        let mut control = Control::new(ControlKind::Curve {
            provider: "eq.region".into(),
            inputs: vec![input("low", Of::Low), input("high", Of::High), input("tint", Of::Middle)],
            series: Some(series.into()),
            style: PlotStyle::Area { baseline: 0.0 },
            x: across(),
            y: PlotRange::linear(0.0, 1.0),
        })
        .slot(role, drawn.0)
        .slot(SlotRole::Tint, drawn.0);
        control.tint = eclipse::hues(LOW, HIGH);
        control.tint_shades = true;
        b.controls.insert(holder, control);
    }
}

/// `node` only while `when` holds.
fn only(b: &mut Builder<'_>, node: NodeId, when: Condition) {
    let mut shown = Control::new(ControlKind::Readout);
    shown.show_if = Some(when);
    b.controls.insert(node, shown);
}

/// Each region's name over it: brighter with what its band does under it once
/// there is one, before that a small sign of what is usually done there.
pub(super) fn names(b: &mut Builder<'_>, g: Graph, root: NodeId) {
    let k = g.on.pick(1.0, 1.15);
    let (w, h) = (72.0 * k, 38.0 * k);
    let each = b.add(root, draw::frame("region {n} name", 0.0, g.head, g.right, TOP * k));
    b.controls.insert(each, repeated());
    // Nothing itself: it carries the name to the middle of its region.
    let middle = b.add(each, draw::frame("middle", 0.0, 0.0, 0.0, TOP * k));
    let carries = Control::new(ControlKind::Handle {
        x: Some(Binding::param(named::region("{n}", Of::Middle))),
        y: None,
        wheel: None,
        x_map: HandleAxis::new(across()),
        y_map: HandleAxis::new(Axis::Linear { min: 0.0, max: 1.0 }),
    });
    b.controls.insert(middle, carries);
    let amount = named::region("{n}", Of::Amount);
    let grip = b.add(middle, draw::frame("Region", -w / 2.0, 14.0 * k, w, h));
    let over = eclipse::round(draw::rect("hover", 0.0, 0.0, w, h, draw::solid(&at(eclipse::HAIR, 0.1))), 10.0 * k);
    let over = b.add(grip, over);
    for used in [false, true] {
        let here = b.add(grip, draw::frame(if used { "with a band" } else { "alone" }, 0.0, 0.0, w, h));
        let when = Condition::any_of(named::region("{n}", Of::Used), &[1.0]);
        only(b, here, if used { when } else { when.negated() });
        let holder = b.add(here, draw::frame("name", 0.0, 0.0, w, h));
        let line = |y: f64| (w / 2.0, (y - 14.0) * k);
        let of = |size: f64, weight, colour| set(size * k, weight, colour, TextAlign::Center);
        let name = of(
            12.0,
            if used { 550.0 } else { 450.0 },
            if used { eclipse::TEXT } else { eclipse::DIM },
        );
        let value = eclipse::text(b, holder, "value", "", line(NAME), w, name);
        let says = Control::new(ControlKind::Readout).bound(Binding::param(named::region("{n}", Of::Name)));
        b.controls.insert(holder, says.slot(SlotRole::Value, value.0));
        if used {
            let holder = b.add(here, draw::frame("amount", 0.0, 0.0, w, h));
            let value = eclipse::text(b, holder, "value", "", line(SAID), w, of(11.5, 500.0, eclipse::NAME));
            let says = Control::new(ControlKind::Readout)
                .bound(Binding::param(&*amount))
                .formatted(number(1, true));
            b.controls.insert(holder, says.slot(SlotRole::Value, value.0));
            continue;
        }
        for (usual, sign) in [
            (named::USUAL_BOOST, "M 0.4 5.2 L 3.5 0.8 L 6.6 5.2 Z"),
            (named::USUAL_CUT, "M 0.4 0.8 L 6.6 0.8 L 3.5 5.2 Z"),
        ] {
            let holder = b.add(here, draw::frame("usually", 0.0, 0.0, w, h));
            only(b, holder, Condition::any_of(named::region("{n}", Of::Usual), &[usual]));
            let (x, y) = line(SAID);
            b.add(
                holder,
                draw::path("sign", x - 3.5, y - 3.0, 7.0, 6.0, sign.into(), draw::solid(eclipse::FAINT)),
            );
        }
    }
    let turns = Control::new(ControlKind::Knob { sweep_degrees: 270.0 })
        .bound(Binding::param(&*amount))
        .interacting(Interact {
            double_click: vec![Command::Set {
                addr: ParamAddr::new(&*amount),
                value: 0.0,
            }],
            ..Interact::default()
        })
        .slot(SlotRole::Hovered, over.0);
    b.controls.insert(grip, turns);
}

/// The instruments as their menu has them: families of files' names.
const DRUMS: [&str; 7] = ["kick", "kick-808", "kick-edm", "snare", "toms", "cymbals", "rooms"];
const INSTRUMENTS: [&str; 8] = [
    "bass",
    "acoustic-guitar",
    "electric-guitar",
    "piano",
    "strings",
    "brass",
    "pad",
    "synth-lead",
];
const VOICES: [&str; 2] = ["lead-vocal", "backing-vocal"];
const OTHERS: [&str; 2] = ["fx", eq_regions::GENERAL];

/// The menu of the instruments, a person's own at its end, and what hides
/// the regions of all of them.
pub(super) fn instruments(b: &mut Builder<'_>, above: Above) -> NodeId {
    let factory = eq_regions::Profiles::factory();
    let count = factory.iter().len();
    let show = || Command::Set {
        addr: ParamAddr::new(named::SHOWN),
        value: 1.0,
    };
    let row = |n: usize, name: &str| {
        let row = Row::option(name, named::CHOSEN, n as f64).also(vec![show()]);
        row.said_by(named::profile(&n.to_string()))
    };
    let of = |ids: &[&str]| -> Vec<Row> {
        ids.iter()
            .map(|id| {
                let mut all = factory.iter().enumerate();
                let (at, profile) = all.find(|(_, profile)| profile.id == *id).expect("a factory profile");
                row(at + 1, &profile.name)
            })
            .collect()
    };
    let own = (count + 1..=named::PROFILES).map(|n| {
        let there: Vec<f64> = (n..=named::PROFILES).map(|count| count as f64).collect();
        row(n, "").while_there(Condition::any_of(named::PROFILE_COUNT, &there))
    });
    let mut others = of(&OTHERS);
    others.extend(own);
    let family = |name, rows| Family { name, rows };
    let columns = vec![
        vec![
            family(
                "Regions",
                vec![
                    Row::option("By the track's name", named::CHOSEN, 0.0).also(vec![show()]),
                    Row::option("Hidden", named::SHOWN, 0.0),
                ],
            ),
            family("Drums", of(&DRUMS)),
        ],
        vec![family("Instruments", of(&INSTRUMENTS))],
        vec![family("Voices", of(&VOICES)), family("Others", others)],
    ];
    LOOK.menu_in_columns(b, above, "Regions", 172.0, columns)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_instrument_is_in_the_menu_once() {
        let mut listed: Vec<&str> = [&DRUMS[..], &INSTRUMENTS, &VOICES, &OTHERS].concat();
        let factory = eq_regions::Profiles::factory();
        let mut all: Vec<&str> = factory.iter().map(|profile| profile.id.as_str()).collect();
        (listed.sort_unstable(), all.sort_unstable());
        assert_eq!(listed, all);
        assert!(all.len() < named::PROFILES, "there is room for a person's own");
    }
}
