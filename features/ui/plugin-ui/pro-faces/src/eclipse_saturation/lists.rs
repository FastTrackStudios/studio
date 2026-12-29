//! The two long lists, the circuit's profiles and a band's styles: every
//! one in its family, side by side.

use saturation::profiles::{CATEGORIES, profile_index};
use saturation::styles::{STYLE_FAMILIES, STYLES as ALL_STYLES};

use super::*;

const PICKER: &str = "sat/picker";
pub(super) const PROFILES: f64 = 1.0;
pub(super) const STYLES: f64 = 2.0;

/// A family's name, and its members by their place in the contract.
type Family = (String, Vec<(usize, String)>);

/// The button that opens list `opens`: what `address` picks, on it, with
/// light under it.
pub(super) fn opener(b: &mut Builder<'_>, g: Room, parent: NodeId, name: &str, address: &str, opens: f64, says: &[&str]) {
    let (w, h) = (150.0 * g.k, 36.0 * g.k);
    let (x, y) = (g.columns[0] - w / 2.0, g.disc.1 - 30.0 * g.k);
    let tall = h * 0.5;
    for (far, alpha) in eclipse::falloff(tall, 4.5, 0.32 * eclipse::GLOW, 1.2) {
        let by = far - tall / 2.0;
        let (left, top) = (x + 8.0 - by, y + h * 0.55 - by);
        let glow = draw::rect(
            "light",
            left,
            top,
            w - 16.0 + 2.0 * by,
            tall + 2.0 * by,
            draw::solid(&at(LOOK.light, alpha)),
        );
        b.add(parent, eclipse::round(glow, far.min(16.0 + by.max(-8.0))));
    }
    let root = b.add(parent, eclipse::round(draw::frame(name, x, y, w, h), (h / 2.0).min(16.0)));
    LOOK.raised(b, root, (w, h));
    let pressed = Control::new(ControlKind::Button { mode: ButtonMode::Trigger }).interacting(Interact {
        press: vec![to(PICKER, opens)],
        ..Interact::default()
    });
    b.controls.insert(root, pressed);
    // A readout isn't pressed: what is on the button is one of its own.
    let holder = b.add(root, draw::frame("picked", 0.0, 0.0, w, h));
    let (size, wide) = (g.on.pick(14.5, 17.0), w - 30.0);
    let value = eclipse::text(
        b,
        holder,
        "value",
        "",
        (w / 2.0, h / 2.0),
        wide,
        set(size, 600.0, eclipse::TEXT, TextAlign::Center),
    );
    // It stands after the value, however long that is.
    let mark = menus::mark(b, holder, ((w - wide) / 2.0 + 10.0, h / 2.0), eclipse::DIM);
    let mut shown = Control::new(ControlKind::Readout)
        .bound(Binding::param(address))
        .slot(SlotRole::Value, value.0)
        .slot(SlotRole::After, mark.0);
    if !says.is_empty() {
        shown.format = Some(ValueFormat::labels(says));
    }
    b.controls.insert(holder, shown);
}

pub(super) fn profiles(b: &mut Builder<'_>, g: Room, sheet: &Sheet, above: Above) {
    let family = |id: &str| -> Family {
        let category = CATEGORIES.iter().find(|c| c.id == id).expect("a family of the contract");
        let member = |id: &&str| profile_index(id).map(|i| (i, saturation::profiles::PROFILES[i].name.to_string()));
        (category.label.into(), category.profiles.iter().filter_map(member).collect())
    };
    let columns = [
        vec![family("tube"), family("tape")],
        vec![family("transformer"), family("transistor")],
        vec![family("digital"), family("deluxe")],
        vec![family("bluebox")],
    ];
    let page = list(b, g, above, "profiles", PROFILES, &columns);
    rows(b, g, page, &sheet.address(id::PROFILE), &columns);
}

pub(super) fn styles(b: &mut Builder<'_>, g: Room, sheet: &Sheet, above: Above) {
    let family = |id: &str| -> Family {
        let family = STYLE_FAMILIES.iter().find(|f| f.id == id).expect("a family of the contract");
        let members = ALL_STYLES.iter().enumerate().filter(|(_, s)| s.family == id);
        (family.label.into(), members.map(|(i, s)| (i, s.name.to_string())).collect())
    };
    let named = [
        vec!["tube"],
        vec!["tape"],
        vec!["amp"],
        vec!["transformer", "saturation"],
        vec!["clipping", "foldback", "rectify"],
    ];
    // The families of one are together.
    let single = STYLE_FAMILIES.iter().filter(|f| !named.iter().flatten().any(|id| *id == f.id));
    let more: Family = ("More".into(), single.flat_map(|f| family(f.id).1).collect());
    let mut columns: Vec<Vec<Family>> = named.iter().map(|ids| ids.iter().map(|id| family(id)).collect()).collect();
    columns.push(vec![more]);
    let page = list(b, g, above, "styles", STYLES, &columns);
    let each = b.add(page, draw::frame("band {n}", 0.0, 0.0, 1.0, 1.0));
    picked_of(b, each, BANDS, BAND);
    rows(b, g, each, &sheet.address(&format!("{}_{{n}}", mb::id::BAND_STYLE)), &columns);
}

/// How tall a row is, a family's name with it, and how wide a column.
fn measures(g: Room, columns: usize) -> (f64, f64, f64) {
    let wide = if columns > 4 { 154.0 } else { 150.0 };
    (g.on.pick(26.0, 36.0), g.on.pick(30.0, 33.0), wide * g.on.pick(1.0, 1.12))
}

/// A list's sheet over its button, for `which`; pressed beside it, it closes.
fn list(b: &mut Builder<'_>, g: Room, above: Above, name: &str, which: f64, columns: &[Vec<Family>]) -> NodeId {
    let (row, head, wide) = measures(g, columns.len());
    let tall = |column: &Vec<Family>| column.iter().map(|(_, rows)| head + rows.len() as f64 * row).sum::<f64>();
    let h = columns.iter().map(tall).fold(0.0, f64::max) + 18.0;
    let w = wide * columns.len() as f64 + 16.0;
    let holder = shown_while(b, g, above.root, name, Condition::any_of(PICKER, &[which]));
    let beside = b.add(holder, draw::frame("beside", 0.0, 0.0, g.w, g.on.h));
    let shuts = Control::new(ControlKind::Button { mode: ButtonMode::Trigger }).interacting(Interact {
        press: vec![to(PICKER, 0.0)],
        ..Interact::default()
    });
    b.controls.insert(beside, shuts);
    let y = (g.disc.1 - 30.0 * g.k - h - 10.0).max(10.0);
    let page = b.add(holder, draw::frame("list", 16.0, y, w, h));
    for i in 0..6 {
        let by = 22.0 - f64::from(i) * 4.0;
        let shade = draw::rect("shadow", -by, 10.0 - by, w + 2.0 * by, h + 2.0 * by, draw::solid("#0000001f"));
        b.add(page, eclipse::round(shade, 16.0 + by));
    }
    let ground = draw::linear(180.0, &LOOK.ground.menu);
    b.add(page, eclipse::round(draw::rect("body", 0.0, 0.0, w, h, ground), 16.0));
    let edge = eclipse::round(draw::frame("rim", 0.5, 0.5, w - 1.0, h - 1.0), 15.5);
    let rim = eclipse::vertical(&at(eclipse::RIM, 0.32), &at(eclipse::RIM, 0.08));
    b.add(page, eclipse::outline(edge, rim, 1.0));
    menus::blocks(b, page, (w, h));
    page
}

fn rows(b: &mut Builder<'_>, g: Room, page: NodeId, address: &str, columns: &[Vec<Family>]) {
    let (row, head, wide) = measures(g, columns.len());
    let size = g.on.pick(13.0, 14.5);
    for (i, column) in columns.iter().enumerate() {
        let (x, mut y) = (8.0 + i as f64 * wide, 8.0);
        for (family, members) in column {
            let quiet = set(size - 1.5, 500.0, eclipse::DIM, TextAlign::Left);
            eclipse::text(b, page, "family", family, (x + 12.0, y + head / 2.0), wide - 12.0, quiet);
            y += head - 2.0;
            for (value, name) in members {
                let line = b.add(page, draw::frame(name, x, y, wide - 2.0, row));
                let hover = draw::rect("under the pointer", 0.0, 0.0, wide - 2.0, row, hair(0.13));
                let hover = b.add(line, eclipse::round(hover, 11.0));
                let left = 28.0;
                let plain = set(size, 450.0, eclipse::NAME, TextAlign::Left);
                let here = Condition::any_of(address, &[*value as f64]);
                let off = b.add(line, draw::frame("off", 0.0, 0.0, wide - 2.0, row));
                only(b, off, here.clone().negated());
                eclipse::text(b, off, "label", name, (left, row / 2.0), wide - left, plain);
                let on = b.add(line, draw::frame("on", 0.0, 0.0, wide - 2.0, row));
                only(b, on, here);
                b.add(on, eclipse::soft_dot("light", (14.0, row / 2.0), 5.0, 3.0, LOOK.light, 0.75));
                b.add(on, draw::circle("bead", 14.0, row / 2.0, 2.6, draw::solid(eclipse::WHITE)));
                let lit = set(size, 600.0, eclipse::WHITE, TextAlign::Left);
                eclipse::text(b, on, "label", name, (left, row / 2.0), wide - left, lit);
                let picks = Control::new(ControlKind::Button { mode: ButtonMode::Trigger })
                    .interacting(Interact {
                        press: vec![to(address, *value as f64), to(PICKER, 0.0)],
                        ..Interact::default()
                    })
                    .slot(SlotRole::Hovered, hover.0);
                b.controls.insert(line, picks);
                y += row;
            }
            y += 2.0;
        }
    }
}
