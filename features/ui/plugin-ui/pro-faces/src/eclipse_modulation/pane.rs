//! The pane at the left, on the picture's own scale: where each voice stands
//! between the sides and how far it goes, or what a flanger's comb, a phaser's
//! notches and a wah's filter do to each frequency now.

use super::*;
use crate::eclipse_menu::{self as menus, Icon};

/// From the pane's edges to its sides (`effect-panel`'s `PANE_MARGIN`).
const MARGIN: f64 = 34.0;
/// Where 0 dB is, of the pane's width, for a comb and for a wah
/// (`effect-panel`'s `COMB_DB` and `WAH_DB`).
const COMB_ZERO: f64 = 14.0 / 20.0;
const WAH_ZERO: f64 = 42.0 / 78.0;

pub(super) fn pane(b: &mut Builder<'_>, g: Room, reads: &Reads, root: NodeId) {
    let holder = shown_while(b, g, root, "pane", Condition::on(PANE_SHOWN));
    let (w, h) = (g.pane, g.deck + 22.0 - g.head);
    let mut window = draw::frame("pane", 0.0, g.head, w, h);
    window.clips_content = true;
    let window = b.add(holder, window);
    b.add(
        window,
        draw::rect("ground", 0.0, 0.0, w, h, draw::solid(&at(LOOK.ground.floor, 0.5))),
    );
    let size = (w, g.tall());
    let plot = b.add(window, draw::frame("plot", 0.0, g.top - g.head, size.0, size.1));
    let between = shown_while(b, g, plot, "sides", one_of(&["chorus", "vibrato", "tremolo"]));
    sides(b, g, between, &reads.motion(w), size);
    let filtered = shown_while(b, g, plot, "response", one_of(&["flanger", "phaser", "wah"]));
    // The same as the window beside it asks, so that it is worked out once.
    response(b, g, filtered, &reads.now(motion::live(g.right - g.pane), w), size);
    b.add(window, draw::rect("edge", w - 1.0, 0.0, 1.0, h - 22.0, hair(0.14)));
}

fn sides(b: &mut Builder<'_>, g: Room, parent: NodeId, inputs: &[CurveInput], (w, h): (f64, f64)) {
    let reach = w / 2.0 - MARGIN;
    let across = |side: f64| w / 2.0 + side * reach;
    for side in [-1.0, 0.0, 1.0] {
        let alpha = if side == 0.0 { 0.12 } else { 0.07 };
        b.add(parent, draw::rect("line", across(side), -2.0, 1.0, h + 8.0, hair(alpha)));
    }
    let bands = picked(&["trem_harmonic"]);
    for (when, [left, right]) in [(bands.clone().negated(), ["L", "R"]), (bands, ["Low", "High"])] {
        let names = shown_while(b, g, parent, "names", when);
        for (side, name, colour) in [(-1.0, left, LOOK.light), (1.0, right, LOOK.pale)] {
            let t = quiet(11.5, colour, TextAlign::Center);
            eclipse::text(b, names, "side", name, (across(side), h + 17.0), 40.0, t);
        }
    }
    // The dry sound stands at nought, in the middle.
    let dry = shown_while(b, g, parent, "dry", one_of(&["chorus"]));
    let mut ring = eclipse::outline(
        draw::circle("dry", across(0.0) + 0.5, h - 1.0, 4.5, draw::solid(eclipse::WHITE)),
        draw::solid(eclipse::WHITE),
        1.5,
    );
    moves(&mut ring, Target::Opacity, format!("norm({NS}/{})", id::MIX), (0.85, 0.25));
    b.add(dry, ring);
    let t = quiet(11.0, eclipse::DIM, TextAlign::Left);
    eclipse::text(b, dry, "dry", "Dry", (across(0.0) + 13.0, h - 9.0), 40.0, t);

    let of = Plot {
        provider: "modulation.motion",
        inputs,
        size: (w, h),
    };
    for line in 0..LINES {
        let paint = draw::solid(&at(colour(line), 0.22));
        of.line(b, parent, &format!("reach_{}", line + 1), None, (paint, 7.0));
    }
    for line in 0..LINES {
        bead(b, parent, colour(line), 3.8, |n| {
            moves(n, Target::X, fed("place", line), (across(0.0), across(1.0)));
            moves(n, Target::Y, fed("now", line), (h, 0.0));
            moves(n, Target::Opacity, fed("loud", line), (0.0, 1.0));
        });
    }
}

fn response(b: &mut Builder<'_>, g: Room, parent: NodeId, inputs: &[CurveInput], (w, h): (f64, f64)) {
    for (families, zero) in [(&["flanger", "phaser"][..], COMB_ZERO), (&["wah"], WAH_ZERO)] {
        let holder = shown_while(b, g, parent, "0 dB", one_of(families));
        let x = 24.0 + zero * (w - 50.0);
        b.add(holder, draw::rect("line", x, -6.0, 1.0, h + 12.0, hair(0.16)));
        let t = quiet(11.5, eclipse::DIM, TextAlign::Center);
        eclipse::text(b, holder, "0 dB", "0 dB", (x, h + 17.0), 40.0, t);
    }
    let of = Plot {
        provider: "modulation.now",
        inputs,
        size: (w, h),
    };
    let body = draw::linear(90.0, &[(0.1, &at(LOOK.light, 0.0)), (1.0, &at(LOOK.light, 0.2))]);
    of.body(b, parent, "body", body);
    of.body(
        b,
        parent,
        "crowd",
        draw::linear(180.0, &[(0.0, &at(LOOK.light, 0.0)), (1.0, &at(LOOK.light, 0.22))]),
    );
    of.line(b, parent, "second", None, (draw::solid(&at(LOOK.pale, 0.45)), 1.2));
    let core = (draw::solid(&at(eclipse::WHITE, 0.95)), 1.8);
    of.line(b, parent, "first", Some(((4.0, 3.0, 0.55), LOOK.light)), core);
}

/// Opens and shuts the pane, said by what is in it.
pub(super) fn switch(b: &mut Builder<'_>, g: Room, root: NodeId) {
    let kinds = [
        (
            "Stereo",
            88.0,
            picked(&["trem_harmonic"]),
            one_of(&["chorus", "vibrato", "tremolo"]),
        ),
        ("Response", 106.0, picked(&[]), one_of(&["flanger", "phaser", "wah"])),
        ("Bands", 88.0, picked(&[]), picked(&["trem_harmonic"])),
    ];
    for (name, w, but, when) in kinds {
        let mut here = shown_while(b, g, root, "pane's switch", when);
        if !but.any_of.is_empty() {
            here = shown_while(b, g, here, "pane's switch", but.negated());
        }
        for open in [false, true] {
            let sign = if open { Icon::Left } else { Icon::Right };
            let place = (14.0, g.head + 14.0, w * g.on.pick(1.0, 1.22), g.on.pick(28.0, 34.0));
            let switch = menus::labelled(b, here, name, sign, place, vec![set_to(PANE_SHOWN, f64::from(u8::from(!open)))]);
            let shown = Condition::on(PANE_SHOWN);
            b.controls.get_mut(&switch).expect("a button").show_if = Some(if open { shown } else { shown.negated() });
        }
    }
}
