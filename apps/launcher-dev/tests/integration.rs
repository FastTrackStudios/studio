//! The phone's Console against a lights machine, headless: the real
//! Console page (`launcher_view::LightsView` on Ignition, busking) with the
//! phone's contexts (`studio-ios`'s `link::use_remote_console`): its
//! busk is the copy the lights machine sends back and every press goes
//! over the link. Pressed by selector as a finger would; the lights
//! machine here is a `DeskHost` and a `Busk` over the fake carrier,
//! pumped by the test, so nothing waits on wall time.
//!
//! What it shows: a press changes nothing on the phone by itself; it lands
//! on the lights machine's busk, and the phone shows it once that busk
//! comes back; the chip shows the link.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use carrier::{CarrierRef, PeerId};
use carrier_fake::FakeNetwork;
use dioxus::prelude::*;
use headless_window::{Headless, find_in};
use ignition_link::{DESK, DeskHost, DeskLink, Heard};
use launcher_model::busk::{Busk, BuskPress};
use launcher_model::desk::PhoneDesk;
use launcher_model::ignition::{Mode, Shows};
use launcher_model::live_fx::LightAsk;
use launcher_model::navigation::Tab;

/// What the test and the page share: the phone's link, and the busk
/// signal the page shows (set once mounted).
#[derive(Clone)]
struct Phone {
    link: Rc<RefCell<DeskLink>>,
    shown: Rc<RefCell<Option<Signal<Busk>>>>,
}

impl PartialEq for Phone {
    fn eq(&self, other: &Phone) -> bool {
        Rc::ptr_eq(&self.link, &other.link)
    }
}

#[component]
fn LinkedConsole(phone: Phone) -> Element {
    let busk = use_signal(Busk::default);
    use_hook(|| *phone.shown.borrow_mut() = Some(busk));
    use_context_provider(|| launcher_view::BuskShared(busk));
    let link = phone.link.clone();
    let remote = use_callback(move |press: BuskPress| {
        link.borrow().press(press).expect("the lights machine is there");
    });
    use_context_provider(|| launcher_view::RemoteBusk(remote));
    let chip = use_signal(|| Some(("Lights · test ● 3 ms".to_owned(), "green".to_owned())));
    use_context_provider(|| launcher_view::LinkChip(chip, None));
    let asking = phone.link.clone();
    rsx! {
        launcher_view::LightsView {
            tab: Tab::Ignition,
            start: Some(Mode::Manual),
            desk: Some(PhoneDesk::default()),
            shows: Shows::default(),
            venue: Some("Room138".to_owned()),
            status: String::new(),
            on_light: move |ask: LightAsk| {
                let _ = asking.borrow().ask(ask);
            },
            feed: rsx! {},
        }
    }
}

struct Rig {
    window: Headless,
    host: DeskHost,
    lights: Busk,
    phone: Phone,
    now: f64,
    _network: FakeNetwork,
}

impl Rig {
    fn new() -> Rig {
        let network = FakeNetwork::new();
        let host = DeskHost::new(Arc::new(network.join(DESK)) as CarrierRef);
        let phone = Phone { link: Rc::new(RefCell::new(DeskLink::new(Arc::new(network.join(PeerId(42))) as CarrierRef))), shown: Rc::default() };
        let vdom = VirtualDom::new_with_props(LinkedConsole, LinkedConsoleProps { phone: phone.clone() });
        let window = Headless::new(vdom, (402, 874), 0.0);
        let mut rig = Rig { window, host, lights: Busk::default(), phone, now: 0.0, _network: network };
        rig.pump();
        rig
    }

    /// One round: the lights machine does what arrived and sends its busk;
    /// the phone takes it and shows it.
    fn pump(&mut self) {
        self.now += 100.0;
        for heard in self.host.poll(self.now) {
            if let Heard::Press { press, .. } = heard {
                self.lights.press(press);
            }
        }
        self.host.publish_busk(&self.lights, self.now);
        let changed = self.phone.link.borrow_mut().poll(self.now);
        if changed.busk {
            let now = self.phone.link.borrow().busk().cloned().expect("a busk");
            let shown = self.phone.shown.borrow().expect("mounted");
            self.window.in_runtime(|| {
                let mut shown = shown;
                shown.set(now);
            });
        }
        self.window.settle(self.now);
    }

    fn press(&mut self, selector: &str) {
        let at = self.window.middle(selector).unwrap_or_else(|| panic!("nothing at {selector}"));
        self.now += 20.0;
        self.window.down(at, self.now);
        self.now += 20.0;
        self.window.up(at, self.now);
        self.window.settle(self.now);
    }

    /// Whether the key at `selector` shows on (its `data-console-on`).
    fn on(&self, selector: &str) -> bool {
        let tree = self.window.tree();
        let key = find_in(&tree, selector, self.window.size()).unwrap_or_else(|| panic!("nothing at {selector}"));
        key.attr("data-console-on") == Some("true")
    }

    /// What the Console's flash says.
    fn flash(&self) -> String {
        let tree = self.window.tree();
        tree.elements.iter().find(|e| e.attr("data-console-flash").is_some()).and_then(|e| e.attr("data-console-flash").map(str::to_owned)).unwrap_or_default()
    }
}

#[test]
fn a_press_on_the_phones_console_plays_on_the_lights_machine_and_shows_when_it_comes_back() {
    let mut rig = Rig::new();
    let talking = "[data-console-press=talking]";
    assert!(!rig.on(talking));
    rig.press(talking);
    assert!(!rig.on(talking), "nothing changes on the phone by itself");
    assert_eq!(rig.flash(), "Talking on", "the flash says what was asked, not the busk not yet back");
    assert!(!rig.lights.talking, "not there yet");
    rig.pump();
    assert!(rig.lights.talking, "the lights machine's busk took it");
    assert!(rig.on(talking), "and the phone shows it");

    // AUTO starts off (#1189: the operator turns it on), on the lights
    // machine and the phone alike; a press on the phone turns it on there,
    // and the phone shows it back; another turns it off.
    let auto = "[data-console-press=auto]";
    assert!(!rig.lights.auto && !rig.on(auto), "AUTO off by default");
    rig.press(auto);
    rig.pump();
    assert!(rig.lights.auto, "AUTO on on the lights machine");
    assert!(rig.on(auto), "and the phone shows it");
    rig.press(auto);
    rig.pump();
    assert!(!rig.lights.auto, "AUTO off on the lights machine");
    assert!(!rig.on(auto));
}

#[test]
fn the_chip_says_the_link() {
    let rig = Rig::new();
    let tree = rig.window.tree();
    let chip = find_in(&tree, "[data-console-link]", rig.window.size()).expect("the chip");
    assert_eq!(chip.attr("data-console-link"), Some("green"));
    let words = tree.elements.iter().any(|e| e.text.contains("Lights · test ● 3 ms"));
    assert!(words, "its words shown");
}
