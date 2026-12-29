//! An equaliser's regions and its bands' names, on its own Pro.

use std::sync::Arc;

use effect_face::Held;
use effect_face::named::{self, Of};
use eq::id;
use eq_regions::Profiles;
use frame::embed::{Button, Modifiers, Pointer};
use frame::surface::proto::Source;
use frame::surface::runtime::Key;

use super::library;
use super::modulation::row;
use crate::surface::KeyPress;
use crate::{Change, Names, PanelSurface};

/// A new equaliser with nothing on, but these.
fn held(values: &[(&str, usize, f64)]) -> Held {
    let mut held = Held::new();
    for parameter in eq::parameters() {
        if let parameters::ParameterId::Name(name) = &parameter.id {
            held.insert(name.clone(), parameter.default);
        }
    }
    for band in 0..eq::BANDS {
        held.insert(eq::band_id(id::BAND_ON, band), 0.0);
    }
    held.extend(values.iter().map(|(name, band, value)| (eq::band_id(name, *band), *value)));
    held
}

/// Band 5 taking 3 dB away at 280 Hz: in a kick's Mud.
fn mud() -> Held {
    held(&[
        (id::BAND_ON, 4, 1.0),
        (id::BAND_SHAPE, 4, 0.0),
        (id::BAND_FREQ, 4, 280.0),
        (id::BAND_GAIN, 4, -3.0),
    ])
}

fn on(tracks: &[&str], words: &[(&str, &str)]) -> Names {
    Names {
        words: words.iter().map(|(key, text)| ((*key).into(), (*text).into())).collect(),
        tracks: tracks.iter().map(|name| (*name).to_owned()).collect(),
        profiles: Arc::new(Profiles::factory()),
        shown: true,
    }
}

fn panel(held: &Held, names: Names) -> PanelSurface {
    let mut panel = PanelSurface::new(Arc::clone(library().pro("eq").expect("the EQ's Pro")));
    panel.show(held);
    panel.show_names(names);
    panel
}

fn says(panel: &PanelSurface, address: &str) -> String {
    let texts = panel.runtime().texts();
    texts.into_iter().find(|t| t.addr.0 == address).map(|t| t.text).unwrap_or_default()
}

/// A region moves with its frequency and a field with its selected band.
/// Press the drawn control, not the original box or a readout of the same value.
fn drawn_at(panel: &PanelSurface, address: &str) -> Option<(f64, f64)> {
    let scene = panel.scene(0.0);
    let runtime = panel.runtime();
    runtime.surface().controls.iter().find_map(|(&id, control)| {
        let Source::Param { addr } = &control.binding.as_ref()?.source else {
            return None;
        };
        if addr.0 != address {
            return None;
        }
        let node = scene.node(id)?;
        let (mut x, mut y) = (node.size.width / 2.0, node.size.height / 2.0);
        for parent in std::iter::successors(Some(node), |node| scene.node(node.parent?)) {
            let t = &parent.transform;
            (x, y) = (t.a * x + t.b * y + t.tx, t.c * x + t.d * y + t.ty);
        }
        (runtime.hit(x, y) == Some(id)).then_some((x, y))
    })
}

/// Region `name`'s number on the face.
fn number(panel: &PanelSurface, name: &str) -> String {
    let mut all = (1..=named::REGIONS).map(|n| n.to_string());
    all.find(|n| says(panel, &named::region(n, Of::Name)) == name)
        .expect("a region of it")
}

fn word(key: &str, text: Option<&str>) -> Change {
    Change::Word {
        key: key.into(),
        text: text.map(str::to_owned),
    }
}

#[test]
fn a_tracks_name_picks_the_instrument_and_a_band_is_called_as_its_region() {
    let panel = panel(&mud(), on(&["In", "Kick"], &[]));
    assert_eq!(says(&panel, named::INSTRUMENT), "Kick");
    assert_eq!(says(&panel, &named::band("5")), "Mud");
    assert_eq!(says(&panel, &named::band("4")), "", "it isn't on");
}

#[test]
fn there_is_room_for_all_a_profile_has() {
    assert_eq!(named::REGIONS, eq_regions::MOST_REGIONS);
    assert!(Profiles::factory().iter().len() < named::PROFILES);
}

#[test]
fn a_region_turned_moves_its_band() {
    let mut panel = panel(&mud(), on(&["Kick"], &[]));
    let at = named::region(&number(&panel, "Mud"), Of::Amount);
    let from = drawn_at(&panel, &at).expect("its name is on the graph");
    let changes = panel.drag(from, (from.0, from.1 + 20.0), 0.0);
    let [Change::Parameter { id, value }] = &changes[..] else {
        panic!("{changes:?}")
    };
    assert_eq!(*id, eq::band_id(id::BAND_GAIN, 4));
    assert!(*value < -3.0, "down takes more away: {value}");
}

#[test]
fn a_region_with_no_band_gets_one_when_it_is_turned() {
    let mut panel = panel(&mud(), on(&["Kick"], &[]));
    let at = named::region(&number(&panel, "Weight"), Of::Amount);
    let from = drawn_at(&panel, &at).expect("its name is on the graph");
    assert!(panel.click(from, 0.0).is_empty(), "a press alone makes none");
    let changes = panel.drag(from, (from.0, from.1 - 20.0), 1000.0);
    let of = |parameter: &str| {
        let id = eq::band_id(parameter, 0);
        changes.iter().rev().find_map(|change| match change {
            Change::Parameter { id: is, value } if *is == id => Some(*value),
            _ => None,
        })
    };
    assert_eq!(of(id::BAND_ON), Some(1.0));
    assert!((60.0..145.0).contains(&of(id::BAND_FREQ).expect("where it is")));
    assert!(of(id::BAND_GAIN).expect("how much") > 0.0);
    // Before the block is shown again, it is the region's.
    assert_eq!(says(&panel, &named::band("1")), "Weight");
    // And then it is picked, with what else there is of it beside it.
    assert_eq!(panel.runtime().selection(), []);
    let mut now = mud();
    for change in &changes {
        change.apply(&mut now, &mut None);
    }
    panel.show(&now);
    let handle = panel.handle(0).expect("the band's handle");
    assert_eq!(panel.runtime().selection(), [handle]);
    assert!(drawn_at(&panel, &named::band("1")).is_some(), "its panel is open");
}

#[test]
fn a_press_on_a_region_picks_its_band() {
    let mut panel = panel(&mud(), on(&["Kick"], &[]));
    let of = |panel: &PanelSurface, name| named::region(&number(panel, name), Of::Amount);
    let at = drawn_at(&panel, &of(&panel, "Mud")).expect("its name is on the graph");
    assert!(panel.click(at, 0.0).is_empty());
    let handle = panel.handle(4).expect("the band's handle");
    assert_eq!(panel.runtime().selection(), [handle]);
}

#[test]
fn a_band_is_called_by_hand_and_by_its_region_again() {
    let mut panel = panel(&mud(), on(&["Kick"], &[]));
    let of_mud = named::region(&number(&panel, "Mud"), Of::Amount);
    let picks_it = drawn_at(&panel, &of_mud).expect("its name is on the graph");
    panel.click(picks_it, 0.0);
    let field = drawn_at(&panel, &named::band("5")).expect("its panel is open");
    let type_in = |panel: &mut PanelSurface, text: &str, t: f64, finish: Key| {
        // Two presses on it mark all that is there.
        let (x, y) = field;
        let button = Button::Left;
        panel.click(field, t);
        panel.pointer(Pointer::DoubleClick { x, y, button }, t + 40.0);
        panel.pointer(Pointer::Up { x, y, button }, t + 60.0);
        assert!(panel.is_edited());
        let mut press = |key| {
            let press = KeyPress {
                key,
                cap: None,
                mods: Modifiers::default(),
                repeats: false,
            };
            panel.key(press, t + 100.0).unwrap_or_default()
        };
        if text.is_empty() {
            assert!(press(Key::Backspace).is_empty());
        }
        for letter in text.chars() {
            assert!(press(Key::Char(letter)).is_empty());
        }
        press(finish)
    };
    assert!(type_in(&mut panel, "Cancelled", 500.0, Key::Escape).is_empty());
    assert_eq!(says(&panel, &named::band("5")), "Mud");
    assert_eq!(type_in(&mut panel, "Boxy", 1000.0, Key::Enter), [word("name_5", Some("Boxy"))]);
    assert_eq!(type_in(&mut panel, "Boxy", 2000.0, Key::Enter), [], "it is called that");
    assert_eq!(type_in(&mut panel, "", 3000.0, Key::Enter), [word("name_5", None)]);
    assert_eq!(says(&panel, &named::band("5")), "Mud");
}

#[test]
fn a_name_by_hand_stays_wherever_the_band_goes() {
    let mut panel = panel(&mud(), on(&["Kick"], &[("name_5", "Beater")]));
    assert_eq!(says(&panel, &named::band("5")), "Beater");
    let mut elsewhere = mud();
    elsewhere.insert(eq::band_id(id::BAND_FREQ, 4), 3000.0);
    panel.show(&elsewhere);
    assert_eq!(says(&panel, &named::band("5")), "Beater");
    panel.show_names(on(&["Kick"], &[]));
    assert_eq!(says(&panel, &named::band("5")), "Knock");
}

#[test]
fn the_menu_chooses_an_instrument_hides_the_regions_and_goes_back() {
    let mut panel = panel(&mud(), on(&["Kick"], &[]));
    let value = |panel: &PanelSurface, address: &str| {
        let all = panel.runtime().values();
        all.into_iter().find(|v| v.addr.0 == address).map(|v| v.value)
    };
    let pick = |panel: &mut PanelSurface, name: &str, t: f64| {
        let open = panel.centre_of(named::INSTRUMENT).expect("the footer's");
        panel.click(open, t);
        let at = row(panel, name).expect("a row of the open menu");
        panel.click(at, t + 500.0)
    };
    assert_eq!(pick(&mut panel, "Snare", 0.0), [word("profile", Some("snare"))]);
    assert_eq!(says(&panel, named::INSTRUMENT), "Snare");
    assert_eq!(pick(&mut panel, "Hidden", 2000.0), [Change::Regions(false)]);
    assert_eq!(says(&panel, named::INSTRUMENT), "Hidden");
    assert_eq!(value(&panel, &named::region("1", Of::There)), Some(0.0));
    assert_eq!(says(&panel, &named::band("5")), "Body", "its band is still called as its region");
    let back = pick(&mut panel, "By the track's name", 4000.0);
    assert_eq!(back, [word("profile", None), Change::Regions(true)]);
    assert_eq!(says(&panel, named::INSTRUMENT), "Kick");
    assert_eq!(pick(&mut panel, "By the track's name", 6000.0), [], "it is so already");
}
