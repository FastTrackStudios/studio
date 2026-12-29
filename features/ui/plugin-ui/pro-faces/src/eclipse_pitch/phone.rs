//! The pitch shifter on a phone: the interval to pull, over the sound before
//! and after it.

use effect_face::phone::{Page, Phone};

use super::*;
use crate::eclipse_phone::{Deck as Pages, cells, picture, room};

pub(super) fn drawn() -> Drawn {
    let g = room();
    let zero = 88.0;
    let levels = Levels {
        look: LOOK,
        ns: NS,
        room: g,
        zero,
        tall: g.bottom - zero,
        span: DEEP,
        zoom: None,
    };
    let sound = Sound {
        levels: &levels,
        from: 0.0,
        low: 30.0,
        high: 12_000.0,
    };
    let ruler = Ruler {
        line: 34.0,
        from: 26.0,
        size: (g.w - 52.0, 40.0),
        ..Ruler::new(&levels)
    };
    picture("Pitch on a phone", "fts.pitch.pro phone", |b, root| {
        ruler.still(b, root);
        sound.both(b, root, "before", "after");
        ruler.handles(b, root);
    })
}

pub(super) fn controls() -> Phone {
    let main = cells(
        NS,
        &[
            (id::SEMITONES, "Semitones"),
            (id::CENTS, "Fine"),
            (id::MIX, "Mix"),
            (id::OUTPUT, "Output"),
            (id::ENGINE, "Made for"),
        ],
    );
    Pages {
        look: LOOK,
        bands: Vec::new(),
        pages: vec![Page::new("Main", main)],
    }
    .phone()
}
