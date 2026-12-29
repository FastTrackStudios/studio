//! The circuits: the button that says which one is picked, the six families
//! in the bottom bar, and the list of all of them.

use modulation::profiles::Voicing;
use modulation_dsp::profiles::rate_knob_from;

use super::*;
use crate::eclipse_menu::{self as menus, Face, Icon};

/// Each family's sign, drawn from what it does.
const SIGNS: [Icon; CATEGORIES.len() + ADDED_CATEGORIES.len()] = [
    // Two voices, one behind the other.
    Icon::Line(|u| {
        if u < 0.0 {
            4.4 * (u * 2.0 * std::f64::consts::PI).sin()
        } else {
            4.4 * (u * 2.0 * std::f64::consts::PI).sin().abs()
        }
    }),
    // A comb, its teeth ever closer.
    Icon::Line(|u| 5.0 - 10.0 * (-((((u + 1.35).powf(1.8) * 1.5).fract() - 0.5) / 0.2).powi(2)).exp()),
    // A pitch that begins to waver.
    Icon::Line(|u| -5.2 * (u * 2.5 * std::f64::consts::PI).sin() * ((u + 1.0) * 1.2).min(1.0)),
    // A tone that swells.
    Icon::Line(|u| 5.6 * (u * 9.0 * std::f64::consts::PI).sin() * (0.16 + 0.84 * (u * std::f64::consts::PI).cos().abs())),
    // A peak somewhere.
    Icon::Line(|u| 11.0 * (-((u - 0.1) / 0.26).powi(2)).exp() - 5.4),
    // Two notches as wide as each other.
    Icon::Line(|u| 4.6 - 9.8 * ((-((u + 0.42) / 0.13).powi(2)).exp() + (-((u - 0.42) / 0.13).powi(2)).exp())),
];
/// The families as they stand in the bar, by their signs' places: what
/// thickens, what sweeps, then what moves the pitch, the level or a filter.
const IN_THE_BAR: [usize; SIGNS.len()] = [0, 1, 5, 2, 3, 4];

/// What picking `profile` does: it opens as it was designed, but one of the
/// same family keeps the rate, the depth and the mix the hand has set.
fn picks(profile: &Profile, same_family: bool) -> Vec<Command> {
    let Voicing { rate_hz, depth, mix, .. } = profile.voicing;
    let own = [id::KNOB_A, id::KNOB_B, id::KNOB_C, id::KNOB_D].map(|knob| (knob, 50.0));
    let rest = [
        (id::RATE, f64::from(rate_knob_from(rate_hz))),
        (id::DEPTH, 100.0 * f64::from(depth)),
        (id::MIX, 100.0 * f64::from(mix)),
    ];
    [set_to(CIRCUIT, place(profile.id)), set_to(DRAWER, 0.0)]
        .into_iter()
        .chain(own.iter().map(|(id, value)| set_to(format!("{NS}/{id}"), *value)))
        .chain(
            rest.iter()
                .filter(|_| !same_family)
                .map(|(id, value)| set_to(format!("{NS}/{id}"), *value)),
        )
        .collect()
}

fn family_of(profile: &str) -> usize {
    families().position(|c| c.profiles.contains(&profile)).expect("it is in one")
}

/// The one large choice, in the middle of the row. It opens the list.
pub(super) fn button(b: &mut Builder<'_>, g: Room, root: NodeId) {
    let names: Vec<&str> = circuits().map(|p| p.name).collect();
    let signs: Vec<Icon> = circuits().map(|p| SIGNS[family_of(p.id)]).collect();
    // The list is a panel of its own, not a menu under the button.
    let (button, _) = LOOK.choice(b, root, "Circuit", CIRCUIT, knobs::middle(g), Face::Main, &signs, (root, &names));
    let control = b.controls.get_mut(&button).expect("a button");
    let value = control.slots.iter().find(|s| s.role == SlotRole::Value).map(|s| NodeId(s.node));
    *control = Control::new(ControlKind::Button {
        mode: frame::surface::proto::ButtonMode::Trigger,
    })
    .interacting(frame::surface::proto::Interact {
        press: vec![set_to(DRAWER, 1.0)],
        ..Default::default()
    });
    says(b, value.expect("it says its value"), CIRCUIT, ValueFormat::labels(&names));
}

/// The families, and how loud it comes out.
pub(super) fn footer(b: &mut Builder<'_>, g: Room, sheet: &Sheet, root: NodeId) {
    let bar = LOOK.footer(b, root, g.on);
    let k = g.on.pick(1.0, 1.28);
    let size = g.on.pick(12.0, 13.5);
    let mut x = 14.0;
    let all: Vec<&Category> = families().collect();
    for (at, w) in IN_THE_BAR.into_iter().zip([72.0, 72.0, 72.0, 72.0, 78.0, 56.0]) {
        let category = all[at];
        let first = circuit(place(category.profiles[0]) as usize);
        for lit in [false, true] {
            let commands = if lit { Vec::new() } else { picks(first, false) };
            let tab = LOOK.tab(b, bar, category.label, (x, 4.0, w * k, g.on.foot - 8.0), (size, lit), commands);
            let here = picked(category.profiles);
            b.controls.get_mut(&tab).expect("a tab").show_if = Some(if lit { here } else { here.negated() });
        }
        x += (w + 6.0) * k;
    }
    let format = ValueFormat {
        sign: true,
        minus: true,
        ..ValueFormat::decimals(1)
    };
    let output = sheet.address(id::OUTPUT);
    eclipse::footer_item(b, bar, g.on, "Output", &output, (g.w - 172.0, 158.0), None, Some(format));
}

/// Every circuit, by what it moves, over the picture.
pub(super) fn list(b: &mut Builder<'_>, g: Room, above: Above) {
    const ROW: f64 = 31.0;
    const TALL: f64 = 8.0 * ROW + 24.0;
    const WIDE: f64 = 700.0;
    /// Which circuits of which family are in each column.
    const COLUMNS: [&[(usize, std::ops::Range<usize>)]; 4] = [
        &[(0, 0..7)],
        &[(0, 7..11), (1, 0..2)],
        &[(5, 0..2), (2, 0..3)],
        &[(3, 0..3), (4, 0..3)],
    ];
    let holder = shown_while(b, g, above.root, "circuits", Condition::on(DRAWER));
    // A press beside it closes it.
    let ground = b.add(holder, draw::frame("Close", 0.0, 0.0, g.w, g.on.h));
    b.controls.insert(
        ground,
        Control::new(ControlKind::Button {
            mode: frame::surface::proto::ButtonMode::Trigger,
        })
        .interacting(frame::surface::proto::Interact {
            press: vec![set_to(DRAWER, 0.0)],
            ..Default::default()
        }),
    );
    let k = g.on.pick(1.0, 1.18);
    let (left, _, w, _) = knobs::middle(g);
    let x = (left + w / 2.0 - WIDE * k / 2.0).max(14.0);
    let inside = eclipse::enlarged(b, holder, (x, g.row - g.big - 16.0 - TALL * k, WIDE, TALL), k);
    let page = LOOK.panel(b, inside, "circuits", (WIDE, TALL), 1.0).root;
    menus::blocks(b, page, (WIDE, TALL));
    let column = (WIDE - 24.0) / COLUMNS.len() as f64;
    let all: Vec<&Category> = families().collect();
    for (i, groups) in COLUMNS.iter().enumerate() {
        let x = 12.0 + i as f64 * column;
        if i > 1 {
            b.add(page, draw::rect("rule", x - 1.0, 18.0, 1.0, TALL - 36.0, hair(0.09)));
        }
        let mut y = 12.0;
        for (n, (at, of)) in groups.iter().enumerate() {
            let family = all[*at];
            if n > 0 {
                y += 5.0;
            }
            if of.start == 0 {
                menus::icon(b, page, SIGNS[*at], (x + 18.0, y + ROW / 2.0), eclipse::NAME);
                let t = set(12.5, 600.0, eclipse::NAME, TextAlign::Left);
                eclipse::text(b, page, "family", family.label, (x + 38.0, y + ROW / 2.0), 100.0, t);
            }
            y += ROW;
            for id in &family.profiles[of.clone()] {
                let profile = circuit(place(id) as usize);
                row(b, page, profile, (x + 2.0, y, column - 6.0, ROW - 2.0));
                y += ROW;
            }
        }
        assert!(y <= TALL, "column {i} of the circuits runs out of their list");
    }
}

/// A circuit in the list.
fn row(b: &mut Builder<'_>, page: NodeId, profile: &Profile, (x, y, w, h): (f64, f64, f64, f64)) {
    let own = picked(families().nth(family_of(profile.id)).expect("it is in one").profiles);
    let words = |b: &mut Builder<'_>, into: NodeId, colour: &str| {
        let t = quiet(13.0, colour, TextAlign::Left);
        eclipse::text(b, into, "name", profile.name, (36.0, h / 2.0), w - 38.0, t);
    };
    for same in [false, true] {
        let root = b.add(page, draw::frame(profile.name, x, y, w, h));
        let under = eclipse::round(draw::rect("under the pointer", 0.0, 0.0, w, h, hair(0.13)), 11.0);
        let under = b.add(root, under);
        words(b, root, eclipse::NAME);
        let mut control = Control::new(ControlKind::Button {
            mode: frame::surface::proto::ButtonMode::Trigger,
        })
        .interacting(frame::surface::proto::Interact {
            press: picks(profile, same),
            ..Default::default()
        })
        .slot(SlotRole::Hovered, under.0);
        control.show_if = Some(if same { own.clone() } else { own.clone().negated() });
        b.controls.insert(root, control);
    }
    let on = b.add(page, draw::frame("picked", x, y, w, h));
    only_while(b, on, picked(&[profile.id]));
    b.add(on, eclipse::soft_dot("light", (18.0, h / 2.0), 5.0, 3.0, LOOK.light, 0.75));
    b.add(on, draw::circle("bead", 18.0, h / 2.0, 2.6, draw::solid(eclipse::WHITE)));
    words(b, on, eclipse::WHITE);
}
