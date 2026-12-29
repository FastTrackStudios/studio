//! Live pitch correction on a phone: the voice as it is sung and as it is
//! played, round the note it is brought to, and the twelve notes to press.

use effect_face::phone::{Page, Phone};

use super::*;
use crate::eclipse_phone::{Deck as Pages, cells, picture};

pub(super) fn drawn() -> Drawn {
    picture("Tuning on a phone", "fts.pitch-correction.pro", |b, root, all| {
        // The note itself, large, left of the voice.
        let g = Room { pane: 104.0, ..all };
        let levels = Levels {
            look: LOOK,
            ns: NS,
            room: g,
            zero: 0.0,
            tall: g.bottom,
            span: LOUD,
            zoom: None,
        };
        let keys = Keys {
            radius: 21.0,
            step: 54.0,
            from: g.w / 2.0 - 3.0 * 54.0,
            low: g.bottom - 64.0,
            high: g.bottom - 110.0,
        };
        let voice = Voice {
            levels: &levels,
            scale: g.w - 6.0,
            top: 10.0,
            size: (g.right - g.pane, keys.top() - 22.0),
        };
        let mut sheet = Sheet::new(NS, pitch_correction::parameters());
        voice.still(b, root);
        voice.moving(b, root);
        note(b, root, g, voice.top + voice.size.1 / 2.0);
        keys.lights(b, root);
        let above = Above {
            root: b.add(root, draw::frame("floating", 0.0, 0.0, g.w, g.on.h)),
            on: g.on,
        };
        let mut deck = Deck {
            look: LOOK,
            room: g,
            sheet: &mut sheet,
            above,
        };
        keys.caps(b, &mut deck, root);
    })
}

pub(super) fn controls() -> Phone {
    let main = cells(
        NS,
        &[
            ("speed", "Speed"),
            ("amount", "Amount"),
            ("humanise", "Humanise"),
            ("vibrato", "Vibrato kept"),
            ("key", "Key"),
            ("scale", "Scale"),
            ("mix", "Mix"),
            ("output", "Output"),
        ],
    );
    let voice = cells(
        NS,
        &[
            ("voice", "Voice"),
            ("target", "Notes from"),
            ("latency", "Mode"),
            ("reference", "Tuned to"),
            ("formant", "Formant"),
        ],
    );
    let notes: Vec<(&str, &str)> = SWITCH_IDS.iter().copied().zip(pitch_correction::KEYS).collect();
    Pages {
        look: LOOK,
        bands: Vec::new(),
        pages: vec![
            Page::new("Main", main),
            Page::new("Voice", voice),
            Page::new("Notes", cells(NS, &notes)),
        ],
    }
    .phone()
}
