//! The microphones on a phone: from where each hears, and under each how it
//! is turned, to pull.

use effect_face::phone::{Cell, Page, Phone, When};
use frame::surface::proto::{DragMode, HandleAxis};

use super::*;
use crate::eclipse_levels::handle;
use crate::eclipse_phone::{Deck as Pages, cells, picture};

/// How far a picture reaches from its middle.
const REACH: f64 = 69.0;
/// The line it is turned on: how far under that, and how long.
const TURN: (f64, f64) = (28.0, 148.0);

pub(super) fn drawn() -> Drawn {
    picture("Microphones on a phone", "fts.mic-modeling.pro", |b, root, g| {
        let levels = Levels {
            look: LOOK,
            ns: NS,
            room: g,
            zero: 0.0,
            tall: g.bottom,
            span: DEEP,
            zoom: None,
        };
        let half = g.w / 2.0;
        let middle = REACH + 14.0;
        b.add(root, draw::rect("between", half - 0.5, 16.0, 1.0, g.bottom - 32.0, hair(0.1)));
        for (i, one) in BOTH.iter().enumerate() {
            let x = half * (i as f64 + 0.5);
            heard(b, root, one, (x, middle), REACH);
            turn(b, &levels, root, one, (x, middle + REACH + TURN.0));
        }
        missing(b, g, root);
    })
}

/// How one is turned: ahead at the left, away from the sound at the right.
fn turn(b: &mut Builder<'_>, levels: &Levels, root: NodeId, one: &One, (x, y): (f64, f64)) {
    const SIDE: f64 = 44.0;
    let long = TURN.1;
    let track = b.add(root, draw::frame("turned", x - long / 2.0, y - SIDE / 2.0, long, SIDE));
    let line = draw::rect("line", 0.0, SIDE / 2.0 - 1.0, long, 2.0, hair(0.16));
    b.add(track, eclipse::round(line, 1.0));
    let grip = b.add(track, draw::frame(one.name, 0.0, 0.0, SIDE, SIDE));
    levels.ring(b, grip, SIDE);
    let across = HandleAxis::new(Axis::Linear { min: 0.0, max: 180.0 });
    let control = handle(Some((levels.address(one.axis), across)), None, DragMode::XOnly, 1.0 / 36.0);
    b.controls.insert(grip, control);
}

pub(super) fn controls() -> Phone {
    let at = |id: &str| format!("{NS}/{id}");
    let own = |one: &One| {
        let names: Vec<&str> = (0..MICS.len()).map(called).collect();
        vec![
            Cell::new(at(one.kind), "Microphone").says(&names),
            Cell::new(at(one.pattern), "Pattern").says(&PATTERNS),
            Cell::new(at(one.low_cut), "Low cut").says(&["None", "Low", "Mid", "High"]),
            Cell::new(at(one.axis), "Turned"),
        ]
    };
    let mut first = own(&BOTH[0]);
    first.extend(cells(
        NS,
        &[
            (id::PROXIMITY, "Proximity"),
            (id::REAR_TRIM, "Rear"),
            (id::OUTPUT, "Output"),
            (id::SOURCE, "Made with"),
        ],
    ));
    let mut second = cells(NS, &[(id::DUAL, "Two mixed"), (id::STEREO_180, "Back to back")]);
    // The other microphone, its share and its delay are heard only mixed in.
    let mixed = |cell: Cell| cell.while_(When::is(at(id::DUAL), &[1.0]));
    second.extend(own(&BOTH[1]).into_iter().map(mixed));
    let turned = |(id, name, on): (&str, &str, f64)| Cell::new(at(id), name).while_(When::is(at(id::STEREO_180), &[on]));
    second.extend([(id::MIX, "Mix", 0.0), (id::ALIGN, "Align", 0.0)].map(turned).map(mixed));
    second.extend([(id::PAN, "Pan", 1.0), (id::WIDTH, "Width", 1.0)].map(turned));
    let mut more = vec![Cell::new(at(id::SOLO), "Hear").says(&["Both", "First", "Second"])];
    more.extend(cells(
        NS,
        &[(id::LINK, "As the first"), (id::SWAP, "Front / rear"), (id::PHASE, "Invert")],
    ));
    Pages {
        look: LOOK,
        bands: Vec::new(),
        pages: vec![Page::new("First", first), Page::new("Second", second), Page::new("More", more)],
    }
    .phone()
}
