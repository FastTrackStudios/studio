//! The transient designer on a phone: what it does to one hit, to pull, and
//! under that what it did to the sound as it was just played.

use effect_face::phone::{Page, Phone};

use super::*;
use crate::eclipse_phone::{Deck as Pages, cells, picture};

/// How much of the picture is the hit; under it is the sound that was played.
const HIT: f64 = 0.65;

pub(super) fn drawn() -> Drawn {
    picture("Transient on a phone", "fts.transient.pro", |b, root, g| {
        let parted = g.bottom * HIT;
        let zero = parted + 12.0;
        let levels = Levels {
            look: LOOK,
            ns: NS,
            room: g,
            zero,
            tall: g.bottom - zero,
            span: 48.0,
            zoom: None,
        };
        let shape = Shape {
            levels: &levels,
            top: 18.0,
            size: (g.w, parted - 22.0),
        };
        let mut part = |name: &str, h: f64| {
            let mut window = draw::frame(name, 0.0, 0.0, g.w, h);
            window.clips_content = true;
            b.add(root, window)
        };
        let (hit, played) = (part("one hit", parted), part("played", g.bottom));
        shape.still(b, hit);
        levels.played(b, played, 0.0);
        b.add(root, draw::rect("line", 0.0, parted - 0.5, g.w, 1.0, hair(0.12)));
        shape.handles(b, root);
    })
}

pub(super) fn controls() -> Phone {
    let main = cells(
        NS,
        &[
            (id::ATTACK, "Attack"),
            (id::ATTACK_TIME, "Attack time"),
            (id::SUSTAIN, "Sustain"),
            (id::SUSTAIN_TIME, "Sustain time"),
            (id::OUTPUT, "Output"),
            (id::KEY_WINDOW, "Key window"),
        ],
    );
    Pages {
        look: LOOK,
        bands: Vec::new(),
        pages: vec![Page::new("Main", main)],
    }
    .phone()
}
