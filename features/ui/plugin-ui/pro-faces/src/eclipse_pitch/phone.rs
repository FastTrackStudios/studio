//! The pitch shifter on a phone: the interval to pull, over the sound before
//! and after it.

use effect_face::phone::{Cell, Page, Phone};

use super::*;
use crate::eclipse_phone::{Deck as Pages, cells, picture};

pub(super) fn drawn() -> Drawn {
    picture("Pitch on a phone", "fts.pitch.pro", |b, root, g| {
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
        ruler.still(b, root);
        sound.both(b, root, "before", "after");
        ruler.handles(b, root);
    })
}

pub(super) fn controls() -> Phone {
    let mut main = cells(
        NS,
        &[
            (id::SEMITONES, "Semitones"),
            (id::CENTS, "Fine"),
            (id::MIX, "Mix"),
            (id::OUTPUT, "Output"),
        ],
    );
    main.push(Cell::new(format!("{NS}/{}", id::ENGINE), "Made for").says(&ENGINES));
    Pages {
        look: LOOK,
        bands: Vec::new(),
        pages: vec![Page::new("Main", main)],
    }
    .phone()
}
