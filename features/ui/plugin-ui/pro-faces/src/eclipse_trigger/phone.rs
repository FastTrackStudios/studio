//! The drum trigger on a phone: what it hears with the hits it found in it,
//! and the level it finds them at to pull.

use effect_face::phone::{Cell, Page, Phone};

use super::*;
use crate::eclipse_phone::{Deck as Pages, SCALE, cells, picture};

pub(super) fn drawn() -> Drawn {
    picture("Drum trigger on a phone", "fts.drum-trigger.pro", |b, root, all| {
        let levels = |right: f64| Levels {
            look: LOOK,
            ns: NS,
            room: Room { right, ..all },
            zero: SCALE.0,
            tall: SCALE.1,
            span: SPAN,
            zoom: None,
        };
        let sound = levels(all.w);
        let marks: Vec<f64> = (1..6).map(|i| -10.0 * f64::from(i)).collect();
        sound.lines(b, root, &marks);
        let window = sound.window(b, root, 0.0, all.bottom);
        hits(b, &sound, window, 0.0);
        // Its handle keeps clear of the picture's side.
        levels(all.w - 20.0).threshold(b, root, (id::THRESHOLD, "Threshold"), 0.0);
    })
}

pub(super) fn controls() -> Phone {
    let mut main = cells(
        NS,
        &[
            (id::THRESHOLD, "Threshold"),
            (id::SENSITIVITY, "Held for"),
            (id::RETRIGGER, "Again after"),
            (id::DYNAMICS, "Dynamics"),
            (id::NOTE, "Note"),
            (id::VELOCITY_MIN, "Softest"),
            (id::VELOCITY_MAX, "Hardest"),
        ],
    );
    main.push(Cell::new(format!("{NS}/{}", id::VELOCITY_CURVE), "Curve").says(&CURVES));
    let mut finds = vec![Cell::new(format!("{NS}/{}", id::ALGORITHM), "Finds hits").says(&FINDS)];
    let filters = [(id::SIDECHAIN_HIGH_PASS, "Low cut"), (id::SIDECHAIN_LOW_PASS, "High cut")];
    finds.extend(filters.map(|(id, name)| Cell::new(format!("{NS}/{id}"), name).off(0.0)));
    finds.extend(cells(NS, &[(id::LISTEN, "Listen")]));
    Pages {
        look: LOOK,
        bands: Vec::new(),
        pages: vec![Page::new("Main", main), Page::new("Hears", finds)],
    }
    .phone()
}
