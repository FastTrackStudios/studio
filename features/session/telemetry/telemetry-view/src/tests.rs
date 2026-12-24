//! What the switch shows for each thing that can decide, and the notice and
//! the switch pressed in a window with no screen, over a choice held in
//! memory.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use headless_window::Headless;
use telemetry::privacy::Consent;

use super::*;

/// A choice in memory: what is in force, what was asked to be kept, and
/// whether keeping works.
#[derive(Clone)]
struct Held {
    now: Rc<Cell<InForce>>,
    asked: Rc<RefCell<Vec<bool>>>,
    refuses: Rc<Cell<bool>>,
}

impl Held {
    fn at(now: InForce) -> Held {
        Held {
            now: Rc::new(Cell::new(now)),
            asked: Rc::default(),
            refuses: Rc::default(),
        }
    }

    fn keep(&self, on: bool) -> Result<(), String> {
        self.asked.borrow_mut().push(on);
        if self.refuses.get() {
            return Err("the disk is full".to_owned());
        }
        self.now.set(InForce::Choice(if on { Consent::On } else { Consent::Off }));
        Ok(())
    }
}

/// A window as an app's: the button, the sheet and the notice.
#[component]
fn Window() -> Element {
    let held = use_context::<Held>();
    let reading = held.clone();
    let read = use_callback(move |()| reading.now.get());
    let keep = use_callback(move |on: bool| held.keep(on));
    let settings = use_signal(|| false);
    let telemetry = use_context_provider(|| Telemetry { read, keep, settings });
    rsx! {
        div { style: "position:absolute; inset:0;",
            SettingsButton {}
            SettingsSheet { telemetry }
            TelemetryNotice { telemetry }
        }
    }
}

fn window(held: &Held) -> Headless {
    let mut window = Headless::new(VirtualDom::new(Window).with_root_context(held.clone()), (900, 700), 0.0);
    window.settle(16.0);
    let _ = window.pixels();
    window
}

fn press(window: &mut Headless, selector: &str, at_ms: f64) {
    let at = window.middle(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
    window.down(at, at_ms);
    window.up(at, at_ms + 30.0);
    window.settle(at_ms + 60.0);
}

const NOTICE: &str = "[data-telemetry-notice]";
const FAILED: &str = "[data-telemetry-failed]";
const SWITCH: &str = "[data-settings-toggle=telemetry]";

#[test]
fn the_switch_shows_what_decides() {
    for (consent, on) in [(Consent::Unasked, true), (Consent::On, true), (Consent::Off, false)] {
        let now = shown(InForce::Choice(consent));
        assert_eq!((now.on, now.decided_by), (on, None), "{consent:?}");
        assert!(now.note.contains("next time the app opens"), "{}", now.note);
    }
    for name in ["FTS_TELEMETRY", "DO_NOT_TRACK", "OTEL_SDK_DISABLED"] {
        let now = shown(InForce::Environment(name));
        assert_eq!((now.on, now.decided_by), (false, Some(name)));
        assert!(now.note.contains(name), "it says which: {}", now.note);
    }
}

#[test]
fn the_notice_is_shown_once_and_either_answer_is_kept() {
    for (press_on, answer) in [("on", true), ("off", false)] {
        let held = Held::at(InForce::Choice(Consent::Unasked));
        let mut first = window(&held);
        assert!(first.find(NOTICE).is_some(), "a first run");
        press(&mut first, &format!("[data-telemetry-press={press_on}]"), 100.0);
        assert_eq!(*held.asked.borrow(), [answer]);
        assert!(first.find(NOTICE).is_none(), "answered");
        assert!(window(&held).find(NOTICE).is_none(), "and not asked at the next start");
    }
}

#[test]
fn no_notice_when_it_was_answered_or_the_environment_decides() {
    for now in [
        InForce::Choice(Consent::On),
        InForce::Choice(Consent::Off),
        InForce::Environment("DO_NOT_TRACK"),
    ] {
        assert!(window(&Held::at(now)).find(NOTICE).is_none(), "{now:?}");
    }
}

#[test]
fn a_notice_that_cant_be_answered_says_so_and_can_be_closed() {
    let held = Held::at(InForce::Choice(Consent::Unasked));
    held.refuses.set(true);
    let mut window = window(&held);
    press(&mut window, "[data-telemetry-press=off]", 100.0);
    assert!(
        window.find(NOTICE).is_some() && window.find(FAILED).is_some(),
        "still asking, and it says why"
    );
    press(&mut window, "[data-telemetry-press=close]", 1000.0);
    assert!(window.find(NOTICE).is_none());
    assert_eq!(held.now.get(), InForce::Choice(Consent::Unasked), "asked again at the next start");
}

#[test]
fn the_switch_in_the_sheet_keeps_the_choice_and_shows_it() {
    let held = Held::at(InForce::Choice(Consent::On));
    let mut window = window(&held);
    assert!(window.find(SWITCH).is_none(), "the sheet is shut");
    press(&mut window, "[data-settings-open]", 100.0);
    press(&mut window, SWITCH, 1000.0);
    assert_eq!(*held.asked.borrow(), [false]);
    assert!(
        window.find("[data-settings-toggle=telemetry][data-settings-on=false]").is_some(),
        "shown off"
    );
    held.refuses.set(true);
    press(&mut window, SWITCH, 2000.0);
    assert!(
        window.find("[data-settings-toggle=telemetry][data-settings-on=false]").is_some(),
        "not kept: still off"
    );
    assert!(window.find(FAILED).is_some(), "and it says so");
    press(&mut window, "[data-telemetry-press=done]", 3000.0);
    assert!(window.find(SWITCH).is_none(), "put away");
}

#[test]
fn a_switch_the_environment_decides_does_nothing() {
    let held = Held::at(InForce::Environment("FTS_TELEMETRY"));
    let mut window = window(&held);
    press(&mut window, "[data-settings-open]", 100.0);
    assert!(
        window
            .find("[data-telemetry-decides=FTS_TELEMETRY][data-settings-on=false]")
            .is_some()
    );
    press(&mut window, SWITCH, 1000.0);
    assert!(held.asked.borrow().is_empty(), "nothing is written");
}
