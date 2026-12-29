//! The bass enhancer on a phone: the lowest octaves with what is made of
//! them, and the band that is made from to pull by either end.

use effect_face::phone::{Cell, Page, Phone, When};

use super::*;
use crate::eclipse_phone::{Deck as Pages, cells, picture};

pub(super) fn drawn() -> Drawn {
    picture("Bass enhancer on a phone", "fts.bass-enhancer.pro", |b, root, all| {
        // Both ends are pulled in the middle of the picture.
        let g = Room { deck: all.bottom, ..all };
        let levels = Levels {
            look: LOOK,
            ns: NS,
            room: g,
            zero: 14.0,
            tall: g.bottom - 14.0,
            span: DEEP,
            zoom: None,
        };
        let sound = Sound {
            levels: &levels,
            from: 0.0,
            low: LOW,
            high: HIGH,
        };
        let band = Band { sound: &sound };
        sound.lines(b, root, &LINES);
        band.still(b, root);
        sound.both(b, root, "before", "after");
        band.handles(b, root);
    })
}

pub(super) fn controls() -> Phone {
    let begins = |id: &str, name: &str, at: f64| Cell::new(format!("{NS}/{id}"), name).while_(When::is(KEY, &[at]));
    let mut main = vec![begins("focus", "Focus", 0.0), begins("note", "Note", 1.0)];
    main.extend(cells(
        NS,
        &[
            ("range", "Octaves"),
            ("harmonics", "Harmonics"),
            ("boost", "Boost"),
            ("output", "Output"),
            ("key", "Begins at"),
            ("slope", "Slope"),
            ("mono", "Mono"),
        ],
    ));
    let more = cells(
        NS,
        &[
            ("input", "Input"),
            ("pre_delay", "Delay"),
            ("solo", "Solo"),
            ("oversampling", "Oversampling"),
            ("power", "Process"),
            ("bypass", "Bypass"),
        ],
    );
    Pages {
        look: LOOK,
        bands: Vec::new(),
        pages: vec![Page::new("Main", main), Page::new("More", more)],
    }
    .phone()
}
