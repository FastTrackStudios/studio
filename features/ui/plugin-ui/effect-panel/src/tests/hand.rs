//! A hand on a small package, as a window sends it: the standard controls
//! first, everything else to the face.

use std::sync::Arc;

use frame::embed::{Button, Modifiers, Recording};
use frame::surface::runtime::{Key, KeyCode};
use kurbo::Affine;

use super::small;
use crate::PanelSurface;
use crate::hand::{Hand, Heard, Modifier, Press};
use crate::surface::KeyPress;
use crate::view::{self, Change};
use effect_face::Held;

const NONE: Modifiers = Modifiers {
    fine: false,
    alt: false,
    option: false,
};
const SHIFT: Modifiers = Modifiers { fine: true, ..NONE };
const OPTION: Modifiers = Modifiers { option: true, ..NONE };

/// A block shown on the Bench, played by one hand; what it changes is
/// shown back, as a host does.
struct Bench {
    panel: PanelSurface,
    hand: Hand,
    held: Held,
    t: f64,
}

/// `key` going down, by nothing but its name.
fn pressed(key: Key) -> KeyPress {
    KeyPress {
        key,
        cap: None,
        mods: NONE,
        repeats: false,
    }
}

/// The band [`small`] draws: letters act on it once it's picked.
const BAND: (f64, f64) = (260.0, 190.0);

impl Bench {
    fn new(name: &str) -> Bench {
        let mut panel = PanelSurface::new(small::package(name, &small::BENCH_LOOK));
        panel.show(&Held::new());
        Bench {
            panel,
            hand: Hand::default(),
            held: Held::new(),
            t: 0.0,
        }
    }

    fn echo(&mut self, heard: Heard) -> Heard {
        for change in &heard.changes {
            change.apply(&mut self.held, &mut None);
        }
        self.panel.show(&self.held);
        self.t += 20.0;
        heard
    }

    fn at(&self, address: &str) -> (f64, f64) {
        self.panel.centre_of(address).expect("a control")
    }

    fn down(&mut self, at: (f64, f64), button: Button, mods: Modifiers) -> Heard {
        let heard = self.hand.press(&mut self.panel, Press { at, button, mods }, self.t);
        self.echo(heard)
    }

    fn move_to(&mut self, at: (f64, f64), mods: Modifiers) -> Heard {
        let heard = self.hand.moved(&mut self.panel, at, mods, self.t);
        self.echo(heard);
        // Long enough for the drag's edits held back to be let through.
        self.t += 100.0;
        let polled = self.panel.poll(self.t);
        self.echo(Heard {
            changes: polled,
            ..Heard::default()
        })
    }

    fn up(&mut self, at: (f64, f64), button: Button) -> Heard {
        let heard = self.hand.release(&mut self.panel, at, button, self.t);
        self.echo(heard)
    }

    fn click(&mut self, at: (f64, f64), mods: Modifiers) -> Heard {
        let mut heard = self.down(at, Button::Left, mods);
        heard.and(self.up(at, Button::Left));
        heard
    }

    /// Two clicks at once; what the second did.
    fn double(&mut self, at: (f64, f64), mods: Modifiers) -> Heard {
        self.t += 1000.0;
        self.click(at, mods);
        self.click(at, mods)
    }

    fn key(&mut self, key: Key) -> Option<Heard> {
        self.press_key(pressed(key))
    }

    fn press_key(&mut self, press: KeyPress) -> Option<Heard> {
        let heard = self.hand.key(&mut self.panel, press, self.t)?;
        Some(self.echo(heard))
    }

    /// Painted until it is still, two seconds at most: whether it is.
    fn rests(&mut self) -> bool {
        for _ in 0..125 {
            self.t += 16.0;
            self.panel.paint(&mut Recording::new(), Affine::IDENTITY, self.t);
            if !self.panel.needs_draw() {
                return true;
            }
        }
        false
    }

    fn holds(&self, id: &str) -> f64 {
        self.held.get(id).copied().unwrap_or(f64::NAN)
    }
}

#[test]
fn a_double_click_on_a_knob_resets_it_and_with_alt_types_its_value() {
    let mut bench = Bench::new("standard");
    bench.held.insert("drive".into(), 7.0);
    bench.panel.show(&bench.held);
    let at = bench.at("tone/drive");
    bench.t += 1000.0;
    bench.click(at, OPTION);
    // The field opens as the button comes up: the click would take the
    // keyboard from one already open.
    assert_eq!(bench.down(at, Button::Left, OPTION).entry, None);
    let heard = bench.up(at, Button::Left);
    assert_eq!(heard.entry.as_deref(), Some("tone/drive"));
    assert_eq!(heard.changes, []);
    assert_eq!(bench.up(at, Button::Left).entry, None);
    assert_eq!(bench.holds("drive"), 7.0);
    let heard = bench.double(at, NONE);
    assert_eq!(
        heard.changes,
        [Change::Parameter {
            id: "drive".into(),
            value: 2.0
        }]
    );
}

#[test]
fn a_double_click_off_the_knobs_is_the_faces() {
    let mut bench = Bench::new("pad");
    let heard = bench.double((100.0, 180.0), NONE);
    assert_eq!(heard.touched, None);
    assert_eq!(bench.holds("drive"), 9.0, "{heard:?}");
    // It's over once it's let go: the pointer passing over changes nothing.
    assert_eq!(bench.move_to((120.0, 190.0), NONE).changes, []);
}

#[test]
fn shift_taken_during_a_drag_turns_it_fine() {
    let travel = |name: &str, shift: bool| {
        let mut bench = Bench::new(name);
        let (x, y) = bench.at("tone/drive");
        bench.down((x, y), Button::Left, NONE);
        bench.move_to((x, y - 20.0), NONE);
        let half = bench.holds("drive");
        let mods = if shift {
            // By the key alone, before the pointer moves again.
            bench.hand.modifier(&mut bench.panel, Modifier::Shift, true);
            SHIFT
        } else {
            NONE
        };
        bench.move_to((x, y - 40.0), mods);
        bench.up((x, y - 40.0), Button::Left);
        (half, bench.holds("drive") - half)
    };
    let (half, coarse) = travel("coarse", false);
    let (same, fine) = travel("fine", true);
    assert!((half - same).abs() < 1e-9 && coarse > 0.5, "{half} {same} {coarse}");
    assert!((fine - coarse / 10.0).abs() < coarse * 0.05, "{fine} is a tenth of {coarse}");
}

#[test]
fn a_right_click_opens_the_menu_and_a_row_picks() {
    let mut bench = Bench::new("menu");
    let at = bench.at("tone/mode");
    assert!(!bench.panel.wants_keyboard());
    assert_eq!(bench.down(at, Button::Right, NONE), Heard::default());
    bench.up(at, Button::Right);
    assert!(bench.panel.wants_keyboard(), "the menu is open");
    // The keyboard is the menu's: down to a row, and Enter picks it.
    bench.key(Key::Down).expect("the menu's");
    bench.key(Key::Down).expect("the menu's");
    bench.key(Key::Enter).expect("the menu's");
    assert!(!bench.panel.wants_keyboard());
    assert_eq!(bench.holds("mode"), 1.0);
    // Again, and Escape: nothing picked.
    bench.down(at, Button::Right, NONE);
    bench.up(at, Button::Right);
    bench.key(Key::Escape).expect("the menu's");
    assert!(!bench.panel.wants_keyboard());
    assert_eq!(bench.holds("mode"), 1.0);
}

/// A knob pressed, turned, held still and let go is one gesture, said at
/// its two ends; the menu's button holds nothing.
#[test]
fn a_press_and_its_release_are_said() {
    let mut bench = Bench::new("held");
    let (x, y) = bench.at("tone/drive");
    assert_eq!(bench.down((x, y), Button::Left, NONE).held, Some(true));
    assert_eq!(bench.move_to((x, y - 40.0), NONE).held, None);
    assert_eq!(bench.up((x, y - 40.0), Button::Left).held, Some(false));
    assert_eq!(bench.up((x, y), Button::Left).held, None, "let go once");
    // Later, so neither press is a double click's second.
    bench.t += 1000.0;
    assert_eq!(bench.click((x, y), NONE).held, Some(false));
    bench.t += 1000.0;
    bench.down((x, y), Button::Left, NONE);
    let gone = bench.hand.cancel(&mut bench.panel, bench.t);
    assert_eq!(gone.held, Some(false), "taken away");
    assert_eq!(bench.down((x, y), Button::Right, NONE).held, None);
}

#[test]
fn a_right_or_middle_press_turns_no_knob() {
    let mut bench = Bench::new("other-buttons");
    let (x, y) = bench.at("tone/drive");
    for button in [Button::Right, Button::Middle] {
        bench.down((x, y), button, NONE);
        bench.move_to((x, y - 40.0), NONE);
        bench.up((x, y - 40.0), button);
    }
    assert_eq!(bench.held, Held::new());
}

#[test]
fn space_holds_the_button_last_pressed_until_it_comes_up() {
    let mut bench = Bench::new("space");
    // Nothing touched yet: Space is the host's.
    assert_eq!(bench.key(Key::Space), None);
    let at = bench.at("tone/hold");
    bench.click(at, NONE);
    assert_eq!(bench.holds("hold"), 0.0);
    bench.key(Key::Space).expect("the button's");
    assert_eq!(bench.holds("hold"), 1.0);
    // It repeats while it is held, and is still the button's.
    assert_eq!(bench.key(Key::Space).expect("the button's").changes, []);
    let changes = bench.panel.key_up(Key::Space, None, bench.t);
    assert_eq!(
        changes,
        [Change::Parameter {
            id: "hold".into(),
            value: 0.0
        }]
    );
    // The keyboard gone with the key down: let go too.
    bench.key(Key::Space).expect("the button's");
    let changes = bench.panel.unfocus(bench.t);
    assert_eq!(
        changes,
        [Change::Parameter {
            id: "hold".into(),
            value: 0.0
        }]
    );
}

#[test]
fn space_after_a_click_on_a_switch_is_the_hosts() {
    let mut bench = Bench::new("space-switch");
    for (address, id, on) in [("tone/bright", "bright", 1.0), ("tone/mode", "mode", 1.0)] {
        let at = bench.at(address);
        bench.click(at, NONE);
        assert_eq!(bench.holds(id), on);
        for key in [Key::Space, Key::Enter] {
            assert_eq!(bench.key(key), None, "{key:?} on {id}");
            // Held, it repeats.
            let again = KeyPress {
                repeats: true,
                ..pressed(key)
            };
            assert_eq!(bench.press_key(again), None, "{key:?} on {id}");
            assert_eq!(bench.panel.key_up(key, None, bench.t), []);
        }
        assert_eq!(bench.holds(id), on, "nothing flipped it back");
    }
}

#[test]
fn a_repeating_space_starts_nothing_and_moves_to_nothing() {
    let mut bench = Bench::new("space-repeats");
    let (hold, bright) = (bench.at("tone/hold"), bench.at("tone/bright"));
    let again = KeyPress {
        repeats: true,
        ..pressed(Key::Space)
    };
    // Down before the button was touched: the host's all along.
    bench.click(hold, NONE);
    assert_eq!(bench.press_key(again), None);
    assert_eq!(bench.holds("hold"), 0.0);
    // Down on the button, a switch clicked meanwhile: the switch isn't its.
    bench.key(Key::Space).expect("the button's");
    bench.click(bright, NONE);
    bench.press_key(again);
    assert_eq!(bench.holds("bright"), 1.0);
}

#[test]
fn a_letter_is_the_hosts_and_with_alt_the_picked_bands() {
    let mut bench = Bench::new("letters");
    bench.click(BAND, NONE);
    let held = bench.held.clone();
    for mods in [NONE, SHIFT] {
        let press = KeyPress {
            mods,
            ..pressed(Key::Char('m'))
        };
        assert_eq!(bench.press_key(press), None);
    }
    assert_eq!(bench.held, held);
    let alt = KeyPress {
        mods: OPTION,
        ..pressed(Key::Char('m'))
    };
    bench.press_key(alt).expect("the band's");
    assert_eq!(bench.holds("drive"), 4.0);
}

#[test]
fn a_character_that_comes_up_as_another_is_let_go() {
    // From a window that knows the key cap, and from one that doesn't.
    for (name, cap) in [("cap", Some(KeyCode(2))), ("no-cap", None)] {
        let mut bench = Bench::new(name);
        bench.click(BAND, NONE);
        let one = KeyPress {
            cap,
            mods: OPTION,
            ..pressed(Key::Char('1'))
        };
        bench.press_key(one).expect("the band's");
        assert_eq!(bench.holds("drive"), 5.0);
        // Shift went down meanwhile.
        let changes = bench.panel.key_up(Key::Char('!'), cap, bench.t);
        bench.echo(Heard {
            changes,
            ..Heard::default()
        });
        assert_eq!(bench.holds("drive"), 6.0, "{name}: what its coming up does");
        assert!(bench.rests(), "{name}: painted for good");
    }
}

#[test]
fn a_key_the_face_makes_nothing_of_is_the_hosts() {
    let mut bench = Bench::new("hosts-keys");
    let at = bench.at("tone/drive");
    bench.click(at, NONE);
    assert_eq!(bench.key(Key::Space), None);
    assert_eq!(bench.key(Key::Char('q')), None);
}

#[test]
fn a_panel_closed_mid_drag_gives_the_last_place_dragged_to() {
    // Dragged 40 up in moves too close for each to be given at once.
    let dragged = |name: &str| {
        let mut bench = Bench::new(name);
        let (x, y) = bench.at("tone/drive");
        bench.down((x, y), Button::Left, NONE);
        for up in 1..=40 {
            let heard = bench.hand.moved(&mut bench.panel, (x, y - f64::from(up)), NONE, bench.t);
            bench.t += 0.1;
            for change in &heard.changes {
                change.apply(&mut bench.held, &mut None);
            }
        }
        (bench, (x, y - 40.0))
    };
    let (mut let_go, at) = dragged("let-go");
    let_go.up(at, Button::Left);
    let (mut closed, _) = dragged("closed");
    assert!(closed.holds("drive") < let_go.holds("drive"), "some of it is held back");
    let last = closed.hand.close(&mut closed.panel, closed.t);
    closed.echo(last);
    assert_eq!(closed.holds("drive"), let_go.holds("drive"));
}

#[test]
fn the_pointer_leaving_ends_a_hover_but_not_a_drag() {
    let mut bench = Bench::new("leaves");
    let (x, y) = bench.at("tone/drive");
    bench.down((x, y), Button::Left, NONE);
    bench.move_to((x, y - 20.0), NONE);
    let half = bench.holds("drive");
    bench.hand.leave(&mut bench.panel, bench.t);
    bench.move_to((x, y - 40.0), NONE);
    assert!(bench.holds("drive") > half + 0.5, "the drag went on");
    bench.up((x, y - 40.0), Button::Left);
    // Taken away by the system instead: over.
    bench.down((x, y), Button::Left, NONE);
    bench.hand.cancel(&mut bench.panel, bench.t);
    let after = bench.held.clone();
    bench.move_to((x, y - 60.0), NONE);
    assert_eq!(bench.held, after);
}

#[test]
fn the_wheel_turns_a_knob_and_finer_with_shift() {
    let turned = |name: &str, mods: Modifiers| {
        let mut bench = Bench::new(name);
        let at = bench.at("tone/drive");
        let heard = bench.hand.wheel(&mut bench.panel, at, 1.0, mods, 0.0);
        bench.echo(heard);
        let polled = bench.panel.poll(50.0);
        bench.echo(Heard {
            changes: polled,
            ..Heard::default()
        });
        bench.holds("drive") - 2.0
    };
    let (coarse, fine) = (turned("wheel", NONE), turned("wheel-fine", SHIFT));
    assert!(coarse > 0.0 && fine > 0.0 && fine < coarse / 2.0, "{coarse} {fine}");
}

#[test]
fn a_file_is_asked_for_as_the_button_comes_up() {
    let library = super::library();
    let package = view::shown(&library, "amp-sim", None).expect("the amp's Pro");
    let mut panel = PanelSurface::new(Arc::clone(package));
    panel.show(&Held::new());
    let mut hand = Hand::default();
    let at = super::picker_of(&panel, "amp/choose_amp");
    let press = Press {
        at,
        button: Button::Left,
        mods: NONE,
    };
    let asked = |heard: Heard| heard.changes;
    assert_eq!(asked(hand.press(&mut panel, press, 0.0)), []);
    let picks = [Change::Pick("amp/choose_amp".into())];
    assert_eq!(asked(hand.release(&mut panel, at, Button::Left, 20.0)), picks);
    assert_eq!(asked(hand.release(&mut panel, at, Button::Left, 40.0)), [], "once");
    // A press let go beside the button, one the system took away, or one
    // whose panel went asks for nothing.
    let _ = hand.press(&mut panel, press, 500.0);
    assert_eq!(asked(hand.release(&mut panel, (1.0, 1.0), Button::Left, 520.0)), []);
    let _ = hand.press(&mut panel, press, 1000.0);
    assert_eq!(asked(hand.cancel(&mut panel, 1020.0)), []);
    assert_eq!(asked(hand.release(&mut panel, at, Button::Left, 1040.0)), []);
    let _ = hand.press(&mut panel, press, 2000.0);
    assert_eq!(asked(hand.close(&mut panel, 2020.0)), []);
}

/// A face calls its controls what it likes; a right press on one has to
/// name the effect's own parameter, or nothing can be automated there.
#[test]
fn a_right_press_finds_the_effects_own_parameter_under_it() {
    let library = super::library();
    for (effect, wanted) in [
        ("comp", &["threshold", "ratio", "attack", "release"][..]),
        ("eq", &["output_gain"]),
        ("gate", &["threshold"]),
        ("reverb", &["mix"]),
        ("delay", &["mix"]),
    ] {
        let mut panel = PanelSurface::new(Arc::clone(view::shown(&library, effect, None).expect("its Pro")));
        panel.show(&Held::new());
        let (wide, tall) = panel.package().face.size();
        let places = (0..tall as usize / 6).flat_map(|y| (0..wide as usize / 6).map(move |x| (x as f64 * 6.0, y as f64 * 6.0)));
        let found: std::collections::BTreeSet<String> = places.filter_map(|(x, y)| panel.drives_at(x, y)).collect();
        for wanted in wanted {
            assert!(found.contains(*wanted), "{effect}: no {wanted} among {found:?}");
        }
        let schema = panel.package().face.schema();
        let unknown: Vec<_> = found.iter().filter(|id| schema.parameter(id).is_none()).collect();
        assert!(unknown.is_empty(), "{effect}: {unknown:?}");
    }
}

/// A band's point in the EQ's graph moves a frequency and a gain: the gain is
/// what's ridden.
#[test]
fn a_right_press_on_a_bands_point_finds_its_gain() {
    let library = super::library();
    let mut panel = PanelSurface::new(Arc::clone(view::shown(&library, "eq", None).expect("its Pro")));
    panel.show(&Held::from([("gain_1".to_string(), 6.0)]));
    let (wide, tall) = panel.package().face.size();
    // Above the middle of the face there is only the graph.
    let places = (0..tall as usize / 12).flat_map(|y| (0..wide as usize / 6).map(move |x| (x as f64 * 6.0, y as f64 * 6.0)));
    let found: Vec<_> = places
        .filter(|(x, y)| panel.drives_at(*x, *y).as_deref() == Some("gain_1"))
        .collect();
    let (left, right) = (found.first().expect("its point").0, found.iter().map(|at| at.0).fold(0.0, f64::max));
    assert!(right - left <= 40.0, "one point, not the graph: {found:?}");
}

/// A cut has no gain, and its point only slides across: its frequency is
/// what's ridden.
#[test]
fn a_right_press_on_a_cuts_point_finds_its_frequency() {
    let library = super::library();
    let (x, y) = super::on_graph(400.0, 0.0);
    for (kind, shape, wanted) in [(0.0, "bell", "gain_1"), (3.0, "low cut", "freq_1"), (4.0, "high cut", "freq_1")] {
        let mut held = super::one_bell();
        held.insert("type_1".to_string(), kind);
        let panel = super::eq_pro(&library, &held);
        assert_eq!(panel.drives_at(x, y).as_deref(), Some(wanted), "a {shape}");
    }
}

/// A double-click on a band's point takes its gain back to 0 dB, and leaves
/// the frequency and the Q that were found for it.
#[test]
fn a_double_click_on_a_bands_point_resets_its_gain_alone() {
    let library = super::library();
    let set = [("gain_1", 3.0), ("freq_1", 5000.0), ("q_1", 2.0)];
    let held = Held::from([("on_1", 1.0), ("type_1", 0.0), set[0], set[1], set[2]].map(|(id, value)| (id.to_string(), value)));
    let mut bench = Bench {
        panel: super::eq_pro(&library, &held),
        hand: Hand::default(),
        held,
        t: 0.0,
    };
    let at = super::on_graph(5000.0, 3.0);
    let heard = bench.double(at, OPTION);
    assert!(heard.entry.is_some(), "its gain is typed: {heard:?}");
    // A press writes where the point stands, near enough.
    let stands = |bench: &Bench, gain: f64| {
        let [now, hz, q] = set.map(|(id, _)| bench.holds(id));
        (now - gain).abs() < 1e-6 && (hz - 5000.0).abs() < 1e-6 && q == 2.0
    };
    assert!(stands(&bench, 3.0), "{:?}", bench.held);
    let heard = bench.double(at, NONE);
    assert!(stands(&bench, 0.0), "{heard:?}");
}
