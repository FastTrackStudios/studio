//! The unison on a phone: where each voice sits, the outermost to pull.

use effect_face::phone::{Cell, Page, Phone};

use super::*;
use crate::eclipse_phone::{Deck as Pages, cells, picture};

pub(super) fn drawn() -> Drawn {
    picture("Unison on a phone", "fts.unison.pro", |b, root, g| {
        let levels = Levels {
            look: LOOK,
            ns: NS,
            room: g,
            zero: 0.0,
            tall: g.bottom,
            span: DEEP,
            zoom: None,
        };
        let field = Field {
            levels: &levels,
            size: (g.w, g.bottom),
        };
        let mut window = draw::frame("field", 0.0, 0.0, g.w, g.bottom);
        window.clips_content = true;
        let window = b.add(root, window);
        field.still(b, window);
        field.handle(b, root);
    })
}

pub(super) fn controls() -> Phone {
    let mut main = cells(
        NS,
        &[
            (id::VOICES, "Voices"),
            (id::DETUNE, "Detune"),
            (id::SPREAD, "Spread"),
            (id::DELAY, "Delay"),
            (id::DRY, "Dry"),
            (id::WET, "Voices level"),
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
