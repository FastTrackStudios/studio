//! Eclipse on a phone. An effect has two things there: a picture of what it
//! does, [`Screen::PHONE`] large, with what a finger drags in it, and the
//! controls under it, which are data ([`Deck`]) and drawn by the phone's page
//! itself (`effect_panel::phone`), alike for every effect.
//!
//! # A phone face for an effect
//!
//! 1. Draw its picture with the effect's own drawing code on
//!    [`Screen::PHONE`] and hand it to [`picture`]. It stands on the page's
//!    own dark ground: no well, no header, no knobs, no menus. What is
//!    dragged keeps clear of the edges by a finger's width.
//! 2. Put **every** control of the effect on a page of the [`Deck`]
//!    (`every_control_is_on_a_phone` holds it to that), the eight reached for
//!    first on the first page. Four stand in a row and two rows fit, so a
//!    page has eight, or scrolls. Names are one or two short words.
//! 3. Set `phone` of its [`Pro`](crate::Pro) to the two, run
//!    `cargo run -p pro-faces`, and list `phone.frame` and its assets in
//!    `face-library/src/factory/<effect>.rs`.
//!
//! `eclipse_comp::phone` is the one to copy from.

use effect_face::phone::{Bands, Cell, Page, Phone, When};
use frame::document::proto::{NodeId, Size};
use frame::surface::widgets::Builder;

use crate::Drawn;
use crate::eclipse::{self, Screen, Theme};
use crate::eclipse_deck::Room;

/// A picture for a phone, drawn by `inside` in the whole of its place.
pub(crate) fn picture(name: &str, id: &str, inside: impl FnOnce(&mut Builder<'_>, NodeId)) -> Drawn {
    let on = Screen::PHONE;
    let mut scene = plugin_faces::face::canvas(name, |b, root| {
        if let Some(n) = b.scene.node_mut(root) {
            n.size = Size { width: on.w, height: on.h };
            n.clips_content = true;
            n.fills = Vec::new();
        }
        inside(b, root);
        eclipse::for_fingers(b);
    });
    eclipse::carry_font(&mut scene);
    Drawn {
        place: "phone",
        scene: plugin_faces::face::stable_ids(scene, id),
        size: (on.w, on.h),
    }
}

/// The room of a picture that has nothing beside it: all of its place.
pub(crate) fn room() -> Room {
    let on = Screen::PHONE;
    Room {
        right: on.w,
        pane: on.w,
        ..Room::new(on)
    }
}

/// The controls under a picture.
pub(crate) struct Deck {
    pub look: Theme,
    pub bands: Vec<Bands>,
    pub pages: Vec<Page>,
}

impl Deck {
    pub(crate) fn phone(self) -> Phone {
        Phone {
            light: self.look.light.into(),
            pale: self.look.pale.into(),
            bands: self.bands,
            pages: self.pages,
        }
    }
}

/// Cells of controls in `ns`: each its id and what it is called here.
pub(crate) fn cells(ns: &str, of: &[(&str, &str)]) -> Vec<Cell> {
    of.iter().map(|(id, name)| Cell::new(format!("{ns}/{id}"), name)).collect()
}

/// A time that may be a note instead: one cell, the one of the two that is
/// heard while `sync` is off or on.
pub(crate) fn timed(ns: &str, name: &str, (free, sync, note): (&str, &str, &str)) -> [Cell; 2] {
    let while_ = |id: &str, on: f64| Cell::new(format!("{ns}/{id}"), name).while_(When::is(format!("{ns}/{sync}"), &[on]));
    [while_(free, 0.0), while_(note, 1.0)]
}

/// `phone` as the manifest has it.
pub(crate) fn written(phone: &Phone) -> String {
    use std::fmt::Write as _;
    let quoted = crate::quoted;
    let numbers = |values: &[f64]| values.iter().map(|v| crate::number(*v)).collect::<Vec<_>>().join(" ");
    let when = |all: &[When]| {
        let each = all.iter().map(|w| {
            let not = if w.not { ", not true" } else { "" };
            format!("{{at {}, is ({}){not}}}", quoted(&w.at), numbers(&w.is))
        });
        match all {
            [] => String::new(),
            _ => format!(", when ({})", each.collect::<Vec<_>>().join(" ")),
        }
    };
    let mut out = String::new();
    let _ = writeln!(out, "\n// The controls under its picture on a phone, in pages: four in a row.");
    let _ = writeln!(out, "phone {{");
    let _ = writeln!(out, "    light {}\n    pale {}", quoted(&phone.light), quoted(&phone.pale));
    if !phone.bands.is_empty() {
        let _ = writeln!(out, "    bands (");
        for bands in &phone.bands {
            let own = [
                ("used", &bands.used),
                ("count", &bands.count),
                ("picked", &bands.picked),
                ("spread", &bands.spread),
            ];
            let own = own
                .into_iter()
                .filter_map(|(name, at)| Some(format!(", {name} {}", quoted(at.as_ref()?))));
            let shades: Vec<String> = bands.tint.shades.iter().map(|shade| quoted(shade)).collect();
            let _ = writeln!(
                out,
                "        {{name {}, most {}{}{}, tint {{of {}, range ({}){}, shades ({})}}}}",
                quoted(&bands.name),
                bands.most,
                own.collect::<String>(),
                when(&bands.when),
                quoted(&bands.tint.of),
                numbers(&bands.tint.range),
                if bands.tint.log { ", log true" } else { "" },
                shades.join(" ")
            );
        }
        let _ = writeln!(out, "    )");
    }
    let _ = writeln!(out, "    pages (");
    for page in &phone.pages {
        let of = page.of.as_ref().map(|bands| format!(", of {}", quoted(bands)));
        let sets = page.sets.as_ref();
        let sets = sets.map(|set| format!(", sets {{at {}, to {}}}", quoted(&set.at), crate::number(set.to)));
        let each: Vec<String> = (page.each.iter())
            .map(|each| format!("{{name {}, most {}}}", quoted(&each.name), each.most))
            .collect();
        let each = (!each.is_empty()).then(|| format!(", each ({})", each.join(" ")));
        let said: String = [of, each, sets].into_iter().flatten().collect();
        let _ = writeln!(out, "        {{name {}{said}{}, cells (", quoted(&page.name), when(&page.when));
        for cell in &page.cells {
            let _ = writeln!(
                out,
                "            {{at {}, name {}{}}}",
                quoted(&cell.at),
                quoted(&cell.name),
                when(&cell.when)
            );
        }
        let _ = writeln!(out, "        )}}");
    }
    let _ = writeln!(out, "    )\n}}");
    out
}
