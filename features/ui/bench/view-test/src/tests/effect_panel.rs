//! An effect's whole panel (`effect_panel::window`) in a window with no
//! screen: its header, its picker, the face drawn as a widget, real pointer
//! and key events. The effect (`tone`) and its three packages are the tests'
//! own.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use dioxus::prelude::*;
use effect_face::{Held, Schema};
use effect_panel::view::Change;
use effect_panel::window::{EffectPanel, use_faces_provider};
use face_library::{Library, Origin};
use headless_window::Headless;
use parameters::{Parameter, Unit};

/// The Pro that comes with the effect, and another person's.
const BENCH: &str = "test.tone.bench";
const NIGHT: &str = "test.tone.night";
/// A face: the drive alone.
const PEDAL: &str = "test.tone.pedal";

const DRIVE: &str = r#""tone/drive" { label Drive, range (0 10), default 2, writes ({param drive}) }"#;
const HOLD: &str = r#""tone/hold" { label Hold, range (0 1), default 0, labels (Off On), writes ({param hold}) }"#;

/// A control on `address`, `x` along a 400 × 240 face.
fn control(node: u8, address: &str, kind: &str, x: u32) -> String {
    format!(
        r##"<Frame id="00000000-0000-0000-0000-0000000000{node}" name="{address}" x={x} y=20 w=40 h=40 fill="#404448" control={{{{"kind":{kind},"binding":{{"source":{{"Param":{{"addr":"{address}"}}}},"curve":"Linear","min":0.0,"max":1.0}},"slots":[]}}}}></Frame>"##
    )
}

fn write(folder: &Path, (id, name, kind): (&str, &str, &str), controls: &str, ground: &str, body: &str) {
    std::fs::create_dir_all(folder).expect("a package folder");
    let manifest = format!(
        "format 1\nid {id}\nname {name}\nversion 1.0.0\nauthor Test\nlicense CC0-1.0\nkind {kind}\neffect tone\nschema 1\ndocument face.frame\nsize (400 240)\ncontrols {{{controls}}}\nmeters {{}}\n"
    );
    std::fs::write(folder.join("face.styx"), manifest).expect("a manifest");
    let document = format!(
        r#"<Document id="00000000-0000-0000-0000-000000000001" name="t"><Page id="00000000-0000-0000-0000-000000000002" name="p"><Frame id="00000000-0000-0000-0000-000000000009" name="face" w=400 h=240 fill="{ground}">{body}</Frame></Page></Document>"#
    );
    std::fs::write(folder.join("face.frame"), document).expect("a document");
}

/// The factory's Bench and Pedal, and a person's own Night.
fn library(name: &str) -> Library {
    let root = std::env::temp_dir().join(format!("effect-panel-{name}-{}", std::process::id()));
    // It isn't there on a first run.
    let _ = std::fs::remove_dir_all(&root);
    let (factory, own) = (root.join("factory"), root.join("own"));
    let knob = |x| control(20, "tone/drive", r#"{"Knob":{"sweep_degrees":270.0}}"#, x);
    let hold = |x| control(41, "tone/hold", r#"{"Button":{"mode":"Momentary"}}"#, x);
    let both = format!("{DRIVE}\n{HOLD}");
    write(
        &factory.join("bench"),
        (BENCH, "Bench", "pro"),
        &both,
        "#20242c",
        &(knob(80) + &hold(210)),
    );
    write(
        &own.join("night"),
        (NIGHT, "Night", "pro"),
        &both,
        "#3a1430",
        &(knob(180) + &hold(310)),
    );
    write(&factory.join("pedal"), (PEDAL, "Pedal", "face"), DRIVE, "#206040", &knob(180));
    let tone = Schema {
        effect: "tone".into(),
        version: 1,
        parameters: vec![
            Parameter::new("drive", "Drive", Unit::Number { decimals: 1 }, 0.0, 10.0, 2.0),
            Parameter::toggle("hold", "Hold", false),
        ],
        algorithm: None,
        feeds: Vec::new(),
    };
    let library = Library::open(vec![(factory, Origin::Factory), (own, Origin::Local)], vec![tone]);
    assert!(library.refused().is_empty(), "{:#?}", library.refused());
    library
}

/// The block a panel is on, and every change it asked for, in order.
#[derive(Clone, Default)]
struct Host {
    block: Rc<RefCell<(Held, Option<String>)>>,
    asked: Rc<RefCell<Vec<Change>>>,
}

#[component]
fn Root() -> Element {
    let host = use_context::<Host>();
    let library = use_context::<Rc<RefCell<Option<Library>>>>();
    use_faces_provider(|| library.borrow_mut().take().expect("the test's library"));
    let mut shown = use_signal(|| host.block.borrow().clone());
    let (held, face) = shown.read().clone();
    rsx! {
        div { style: "width:800px; height:520px;",
            EffectPanel {
                effect: "tone",
                held,
                face,
                on_change: move |changes: Vec<Change>| {
                    let mut block = host.block.borrow_mut();
                    for change in &changes {
                        let (held, face) = &mut *block;
                        change.apply(held, face);
                    }
                    host.asked.borrow_mut().extend(changes);
                    shown.set(block.clone());
                },
            }
        }
    }
}

struct Opened {
    window: Headless,
    host: Host,
    now: f64,
}

/// A panel on a `tone` block showing `face`, over the small library.
fn opened(name: &str, held: Held, face: Option<&str>) -> Opened {
    let host = Host::default();
    host.block.borrow_mut().0 = held;
    host.block.borrow_mut().1 = face.map(str::to_string);
    let vdom = VirtualDom::new(Root)
        .with_root_context(host.clone())
        .with_root_context(Rc::new(RefCell::new(Some(library(name)))));
    let mut window = Headless::new(vdom, (800, 520), 0.0);
    // Painted once: the face learns where it is.
    window.pixels();
    Opened { window, host, now: 0.0 }
}

impl Opened {
    fn press(&mut self, selector: &str) {
        let at = self.window.middle(selector).unwrap_or_else(|| panic!("no {selector}"));
        self.now += 1000.0;
        self.window.down(at, self.now);
        self.window.up(at, self.now);
        self.window.settle(self.now);
        self.window.pixels();
    }

    fn view(&self) -> String {
        for id in [BENCH, NIGHT, PEDAL] {
            if self.window.find(&format!("[data-face=\"{id}\"]")).is_some() {
                return id.into();
            }
        }
        panic!("no view shown")
    }

    fn face(&self) -> Option<String> {
        self.host.block.borrow().1.clone()
    }
}

#[test]
fn the_picker_switches_between_two_pros_and_a_face_and_keeps_the_values() {
    let mut opened = opened("picker", Held::from([("drive".into(), 7.0)]), None);
    assert_eq!(opened.view(), BENCH);
    let bench = opened.window.pixels();

    opened.press(&format!("[data-view=\"{}\"]", NIGHT));
    assert_eq!(opened.view(), NIGHT);
    assert_eq!(opened.face().as_deref(), Some(NIGHT));
    assert!(opened.window.pixels() != bench, "another picture");

    opened.press(&format!("[data-view=\"{}\"]", PEDAL));
    assert_eq!(opened.view(), PEDAL);
    opened.press("[data-view=\"pro\"]");
    assert_eq!(opened.view(), BENCH);
    assert_eq!(opened.face(), None);

    // The views alone changed.
    let asked = opened.host.asked.borrow().clone();
    assert_eq!(
        asked,
        [
            Change::Face(Some(NIGHT.into())),
            Change::Face(Some(PEDAL.into())),
            Change::Face(None)
        ]
    );
    assert_eq!(opened.host.block.borrow().0["drive"], 7.0);
}

#[test]
fn a_view_that_isnt_installed_is_said_and_kept() {
    let mut opened = opened("missing", Held::new(), Some("someone.tone.gone"));
    assert_eq!(opened.view(), BENCH);
    assert!(opened.window.find("[data-missing-view=\"someone.tone.gone\"]").is_some());
    assert_eq!(opened.face().as_deref(), Some("someone.tone.gone"));
    assert!(opened.host.asked.borrow().is_empty());
    // Picking one is the choice given up.
    opened.press("[data-view=\"pro\"]");
    assert_eq!(opened.face(), None);
    assert!(opened.window.find("[data-missing-view]").is_none());
}

#[test]
fn keys_go_to_the_plugins_keymap_and_what_it_leaves_to_the_face() {
    let mut opened = opened("keys", Held::new(), None);
    // The face is 400 × 240 in a box as wide as the window: find the hold
    // button by its place in the drawing.
    let (left, top, width, height) = opened.window.find("[data-package]").expect("the face");
    let fit = (width / 400.0).min(height / 240.0);
    let (x0, y0) = (left + (width - 400.0 * fit) / 2.0, top + (height - 240.0 * fit) / 2.0);
    let hold = (x0 + 230.0 * fit, y0 + 30.0 * fit);
    opened.window.down(hold, 1000.0);
    opened.window.up(hold, 1000.0);
    opened.window.settle(1000.0);
    opened.host.asked.borrow_mut().clear();

    // Space isn't in the keymap: the button's, held until it comes up.
    opened.window.key_down(" ", 1100.0);
    opened.window.settle(1100.0);
    let down = Change::Parameter {
        id: "hold".into(),
        value: 1.0,
    };
    let up = Change::Parameter {
        id: "hold".into(),
        value: 0.0,
    };
    assert_eq!(*opened.host.asked.borrow(), std::slice::from_ref(&down));
    opened.window.key_up(" ", 1200.0);
    opened.window.settle(1200.0);
    assert_eq!(*opened.host.asked.borrow(), [down, up]);

    // An arrow is: a step on the control last touched.
    let drive = (x0 + 100.0 * fit, y0 + 40.0 * fit);
    opened.window.down(drive, 2000.0);
    opened.window.up(drive, 2000.0);
    opened.window.settle(2000.0);
    opened.host.asked.borrow_mut().clear();
    opened.window.key("ArrowUp", 2100.0);
    opened.window.settle(2100.0);
    let asked = opened.host.asked.borrow().clone();
    let [Change::Parameter { id, value }] = asked.as_slice() else {
        panic!("{asked:?}")
    };
    assert_eq!(id, "drive");
    assert!((value - 2.2).abs() < 1e-6, "{value}");
}
